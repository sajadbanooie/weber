//! Transient, post-CSS motion. Only frame presentation advances a driver,
//! so input between frames always takes over the last displayed sample.
use super::{Document, NodeId, visual_connected};
use std::time::Duration;
pub use style_core::TimingFn as Easing;

type Pair = (f32, f32);

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Effects {
    scale: f32,
    degrees: f32,
    pub opacity: f32,
    horizontal: Pair,
    origin: Pair,
    offset: Pair,
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            scale: 1.,
            degrees: 0.,
            opacity: 1.,
            horizontal: (0., 1.),
            origin: (0., 0.),
            offset: (0., 0.),
        }
    }
}

impl Effects {
    pub fn transformed(self) -> bool {
        self.horizontal != (0., 1.)
            || self.scale != 1.
            || self.degrees != 0.
            || self.offset != (0., 0.)
    }

    pub fn box_matrix(self, x: f32, width: f32) -> [f32; 6] {
        let (shift, scale) = self.horizontal;
        let local = [scale, 0., 0., 1., x * (1. - scale) + width * shift, 0.];
        style_core::transform_mul(self.matrix(), local)
    }

    fn matrix(self) -> [f32; 6] {
        let (sin, cos) = self.degrees.to_radians().sin_cos();
        let (a, b) = (cos * self.scale, sin * self.scale);
        let (x, y) = self.origin;
        [
            a,
            b,
            -b,
            a,
            (1. - a) * x + b * y + self.offset.0,
            (1. - a) * y - b * x + self.offset.1,
        ]
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Property {
    Translate,
    Scale,
    Rotate,
    Opacity,
    Scroll,
}

#[derive(Clone, Copy)]
enum Curve {
    Timed(Duration, Easing),
    Spring,
    Momentum,
}

pub(super) struct Driver {
    node: NodeId,
    property: Property,
    start: Duration,
    from: Pair,
    to: Pair,
    curve: Curve,
}

/// A transient presentation layer. Direct writes replace just that property's
/// driver. Translation is applied last, in parent CSS pixels.
pub struct Motion<'a> {
    pub(super) document: &'a mut Document,
    pub(super) node: NodeId,
    pub(super) now: Duration,
}

impl<'a> Motion<'a> {
    fn live(&self) -> bool {
        self.document.doc.is_element(self.node) && visual_connected(&self.document.doc, self.node)
    }

    fn effects(&self) -> Effects {
        self.document
            .effects
            .get(&self.node)
            .copied()
            .unwrap_or_default()
    }

    fn value(&self, p: Property) -> Pair {
        match p {
            Property::Translate => self
                .document
                .translations
                .get(&self.node)
                .copied()
                .unwrap_or_default(),
            Property::Scale => (self.effects().scale, 0.),
            Property::Rotate => (self.effects().degrees, 0.),
            Property::Opacity => (self.effects().opacity, 0.),
            Property::Scroll => self.document.scroll_offset(self.node),
        }
    }

    /// Read the displayed displacement, e.g. as the baseline for a new drag.
    pub fn translation(&self) -> Pair {
        self.value(Property::Translate)
    }
    pub fn scale_factor(&self) -> f32 {
        self.effects().scale
    }
    pub fn rotation(&self) -> f32 {
        self.effects().degrees
    }
    pub fn opacity_factor(&self) -> f32 {
        self.effects().opacity
    }

    fn stop(&mut self, p: Property) {
        self.document
            .drivers
            .retain(|d| d.node != self.node || d.property != p);
    }

    fn store(&mut self, e: Effects) {
        if e == Effects::default() {
            self.document.effects.remove(&self.node);
        } else {
            self.document.effects.insert(self.node, e);
        }
    }

    fn write(&mut self, p: Property, v: Pair) {
        let old = self.value(p);
        if old == v {
            return;
        }
        match p {
            Property::Translate => {
                if v == (0., 0.) {
                    self.document.translations.remove(&self.node);
                } else {
                    self.document.translations.insert(self.node, v);
                }
            }
            Property::Scroll => {
                self.document.ensure_scroll_ranges();
                self.document.apply_scroll(self.node, v.0, v.1);
                return;
            }
            _ => {
                let mut e = self.effects();
                match p {
                    Property::Scale => e.scale = v.0.max(0.),
                    Property::Rotate => e.degrees = v.0,
                    Property::Opacity => e.opacity = v.0.clamp(0., 1.),
                    _ => unreachable!(),
                }
                self.store(e);
            }
        }
        if p == Property::Opacity {
            self.document.mark_repaint();
        } else {
            self.transform_changed();
        }
    }

    fn transform_changed(&mut self) {
        let retention = &mut self.document.retention;
        let keeps_context = retention.reserved.contains(&self.node)
            || self.document.translations.contains_key(&self.node)
            || self
                .document
                .effects
                .get(&self.node)
                .is_some_and(|e| e.transformed() || e.opacity != 1.);
        if keeps_context && retention.panels.contains_key(&self.node) {
            retention.pending.insert(self.node);
        } else {
            self.document.mark_repaint();
        }
    }

    /// Keep a stacking context for this node, even at an identity transform,
    /// so independent drag targets can reuse their existing paint ranges.
    ///
    /// Enable on each independent target before presenting the first frame of
    /// the gesture. Subsequent translation, scale, rotation, and box-relative
    /// horizontal writes coalesce until redraw. The renderer rebuilds normally
    /// whenever the ranges are unavailable. Pass false to release the stacking
    /// context reservation while keeping the current motion values.
    pub fn retain_transform(self, retain: bool) -> Self {
        if self.live() {
            let reserved = &mut self.document.retention.reserved;
            let changed = if retain {
                reserved.insert(self.node)
            } else {
                reserved.remove(&self.node)
            };
            if changed {
                self.document.mark_repaint();
            }
        }
        self
    }

    fn direct(mut self, p: Property, v: Pair) -> Self {
        if valid(p, v) && self.live() {
            self.stop(p);
            self.write(p, v);
        }
        self
    }

    pub fn translate(self, x: f32, y: f32) -> Self {
        self.direct(Property::Translate, (x, y))
    }
    pub fn scale(self, factor: f32) -> Self {
        self.direct(Property::Scale, (factor, 0.))
    }
    /// Clockwise degrees.
    pub fn rotate(self, degrees: f32) -> Self {
        self.direct(Property::Rotate, (degrees, 0.))
    }
    /// Multiply CSS opacity by a factor in 0..=1.
    pub fn opacity(self, factor: f32) -> Self {
        self.direct(Property::Opacity, (factor, 0.))
    }

    /// Scale horizontally from the left edge and shift by a fraction of
    /// the box width. Re-resolved after layout, before gesture transforms.
    pub fn horizontal(mut self, shift: f32, scale: f32) -> Self {
        let mut e = self.effects();
        if self.live()
            && shift.is_finite()
            && scale.is_finite()
            && scale >= 0.
            && e.horizontal != (shift, scale)
        {
            e.horizontal = (shift, scale);
            self.store(e);
            self.transform_changed();
        }
        self
    }

    /// Pin the content currently under this parent-space point for subsequent
    /// scale and rotation. Set before panning. Default origin is (0, 0).
    pub fn anchor(mut self, x: f32, y: f32) -> Self {
        if self.live() && x.is_finite() && y.is_finite() {
            let (dx, dy) = self.translation();
            let mut e = self.effects();
            // The new pivot is the preimage of the requested point. Keep
            // the old matrix unchanged when switching gesture anchors.
            let (x, y) = (x - dx, y - dy);
            let [a, b, _, _, tx, ty] = e.matrix();
            let det = a * a + b * b;
            if det > 0. && det.is_finite() {
                let u = (a * (x - tx) + b * (y - ty)) / det;
                let v = (a * (y - ty) - b * (x - tx)) / det;
                if !u.is_finite() || !v.is_finite() {
                    return self;
                }
                e.origin = (u, v);
                e.offset = (x - u, y - v);
                self.store(e);
            }
        }
        self
    }

    /// Freeze all drivers on this node at their displayed values.
    pub fn cancel(self) -> Self {
        self.document.drivers.retain(|d| d.node != self.node);
        self
    }

    /// Stop motion, release paint retention, and reveal the current CSS sample.
    /// Scroll position persists.
    pub fn clear(self) {
        let this = self.cancel();
        let translated = this.document.translations.remove(&this.node).is_some();
        let reserved = this.document.retention.reserved.remove(&this.node);
        if this.document.effects.remove(&this.node).is_some() || translated || reserved {
            this.document.mark_repaint();
        }
    }

    /// Start when the builder is dropped. Defaults to 250ms and CSS ease.
    pub fn animate(self) -> Animation<'a> {
        Animation {
            motion: self,
            targets: Vec::new(),
            duration: Duration::from_millis(250),
            easing: Easing::Ease,
            spring: false,
        }
    }

    /// Release with a velocity in CSS pixels per second. Exponential drag
    /// with a 200ms time constant, integrated independently of frame rate.
    pub fn momentum(self, vx: f32, vy: f32) {
        self.release(Property::Translate, (vx, vy));
    }
    /// Apply momentum through the normal element scroll and notification path.
    pub fn scroll_momentum(self, vx: f32, vy: f32) {
        self.release(Property::Scroll, (vx, vy));
    }

    fn release(mut self, p: Property, v: Pair) {
        let (x, y) = self.value(p);
        self.start(p, (x + v.0 / 5., y + v.1 / 5.), Curve::Momentum);
    }

    fn start(&mut self, p: Property, to: Pair, curve: Curve) {
        if !valid(p, to) || !self.live() {
            return;
        }
        self.stop(p);
        let from = self.value(p);
        if from == to {
            return;
        }
        if matches!(curve, Curve::Timed(Duration::ZERO, _)) {
            self.write(p, to);
        } else {
            self.document.drivers.push(Driver {
                node: self.node,
                property: p,
                start: self.now,
                from,
                to,
                curve,
            });
        }
    }
}

fn valid(p: Property, v: Pair) -> bool {
    v.0.is_finite()
        && v.1.is_finite()
        && match p {
            Property::Scale => v.0 >= 0.,
            Property::Opacity => (0. ..=1.).contains(&v.0),
            _ => true,
        }
}

/// A group of property targets with a common clock and easing.
pub struct Animation<'a> {
    motion: Motion<'a>,
    targets: Vec<(Property, Pair)>,
    duration: Duration,
    easing: Easing,
    spring: bool,
}

impl Animation<'_> {
    pub fn translate(mut self, x: f32, y: f32) -> Self {
        self.targets.push((Property::Translate, (x, y)));
        self
    }
    pub fn scale(mut self, value: f32) -> Self {
        self.targets.push((Property::Scale, (value, 0.)));
        self
    }
    pub fn rotate(mut self, degrees: f32) -> Self {
        self.targets.push((Property::Rotate, (degrees, 0.)));
        self
    }
    pub fn opacity(mut self, value: f32) -> Self {
        self.targets.push((Property::Opacity, (value, 0.)));
        self
    }
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }
    pub fn ease(mut self, easing: Easing) -> Self {
        self.easing = easing;
        self.spring = false;
        self
    }
    /// Critically damped release from rest, with its own settling time.
    pub fn spring(mut self) -> Self {
        self.spring = true;
        self
    }
}

impl Drop for Animation<'_> {
    fn drop(&mut self) {
        let curve = if self.spring {
            Curve::Spring
        } else {
            Curve::Timed(self.duration, self.easing)
        };
        for &(p, to) in &self.targets {
            self.motion.start(p, to, curve);
        }
    }
}

impl Document {
    pub(super) fn motion_active(&self) -> bool {
        self.drivers
            .iter()
            .any(|d| visual_connected(&self.doc, d.node))
    }

    pub(super) fn cancel_scroll_motion(&mut self, node: NodeId) {
        self.drivers
            .retain(|d| d.node != node || d.property != Property::Scroll);
    }

    pub(super) fn tick_motion(&mut self, now: Duration) {
        let mut drivers = std::mem::take(&mut self.drivers);
        drivers.retain(|d| {
            if !visual_connected(&self.doc, d.node) {
                return false;
            }
            let elapsed = now.saturating_sub(d.start);
            if elapsed.is_zero() {
                return true;
            }
            let t = elapsed.as_secs_f32();
            let progress = match d.curve {
                Curve::Timed(duration, ease) if elapsed < duration => {
                    ease.eval(t / duration.as_secs_f32())
                }
                Curve::Spring if t < 0.8 => 1. - (1. + 16. * t) * (-16. * t).exp(),
                Curve::Momentum if t < 2. => 1. - (-5. * t).exp(),
                _ => {
                    Motion {
                        document: self,
                        node: d.node,
                        now,
                    }
                    .write(d.property, d.to);
                    return false;
                }
            };
            let mix = |a: f32, b: f32| a * (1. - progress) + b * progress;
            let sample = (mix(d.from.0, d.to.0), mix(d.from.1, d.to.1));
            let mut motion = Motion {
                document: self,
                node: d.node,
                now,
            };
            motion.write(d.property, sample);
            if d.property == Property::Scroll {
                let actual = motion.value(d.property);
                return (actual.0 == sample.0 && actual.0 != d.to.0)
                    || (actual.1 == sample.1 && actual.1 != d.to.1);
            }
            true
        });
        self.drivers = drivers;
    }
}
