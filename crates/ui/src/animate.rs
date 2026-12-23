//! Transitions and keyframe animations (CSS Transitions /
//! css-animations, in Rust shape).
//!
//! The model: on every restyle the engine computes the *natural*
//! styles; this module keeps per-node animation state and rewrites the
//! style map to the *displayed* values. A transition starts when a
//! property's natural value changes while a matching `transition-*`
//! spec exists (the start value is the currently displayed one — so
//! retargeting mid-flight is smooth); a keyframe animation starts when
//! its `animation-name` appears on the node and stops when it
//! disappears. Clock-only frames sample the cached natural styles of
//! animated nodes without running the cascade again.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use dom::NodeId;
use style_core::values::BackgroundImage;
use style_core::{
    AnimationDirection, AnimationSpec, Color, ComputedStyle, KeyframesMap, StyleMap, TimingFn,
    TransformOp, transform_compose,
};

/// An interpolatable property value (px-resolved numbers, colors,
/// transform op lists).
#[derive(Clone, Debug)]
pub enum AnimValue {
    Images(Vec<BackgroundImage>),
    /// Pixel offset and percentage of the remaining positioning area.
    BackgroundPosition(Vec<[f32; 2]>),
    Number(f32),
    /// Horizontal and vertical pixels followed by their box fractions.
    Radius([f32; 4]),
    Color(Color),
    Transform(Vec<TransformOp>),
}

fn interpolate_images(
    a: &[BackgroundImage],
    b: &[BackgroundImage],
    t: f32,
) -> Vec<BackgroundImage> {
    use style_core::GradientKind::*;
    let mix = |a: f32, b: f32| a + (b - a) * t;
    let center = |a: [f32; 2], b: [f32; 2]| [mix(a[0], b[0]), mix(a[1], b[1])];
    let discrete = || if t < 0.5 { a.to_vec() } else { b.to_vec() };
    if a.len() != b.len() {
        return discrete();
    }
    let mut result = a.to_vec();
    for (from, to) in result.iter_mut().zip(b) {
        if from == to {
            continue;
        }
        let (BackgroundImage::Gradient(x), BackgroundImage::Gradient(y)) = (from, to) else {
            return discrete();
        };
        if x.stops.len() != y.stops.len()
            || x.repeating != y.repeating
            || x.interpolation != y.interpolation
        {
            return discrete();
        }
        x.kind = match (x.kind, y.kind) {
            (Linear { angle_deg: a }, Linear { angle_deg: b }) => Linear {
                angle_deg: mix(a, b),
            },
            (Radial { center: a }, Radial { center: b }) => Radial {
                center: center(a, b),
            },
            (Ellipse { center: a }, Ellipse { center: b }) => Ellipse {
                center: center(a, b),
            },
            (
                Conic {
                    center: a,
                    angle_deg: c,
                },
                Conic {
                    center: b,
                    angle_deg: d,
                },
            ) => Conic {
                center: center(a, b),
                angle_deg: mix(c, d),
            },
            (a, b) if a == b => a,
            _ => return discrete(),
        };
        for (s, e) in x.stops.iter_mut().zip(&y.stops) {
            s.offset = mix(s.offset, e.offset);
            s.px = mix(s.px, e.px);
            s.implicit &= e.implicit;
            if let AnimValue::Color(c) =
                AnimValue::lerp(&AnimValue::Color(s.color), &AnimValue::Color(e.color), t)
            {
                s.color = c
            }
        }
    }
    result
}

impl AnimValue {
    fn lerp(a: &AnimValue, b: &AnimValue, t: f32) -> AnimValue {
        match (a, b) {
            (Self::BackgroundPosition(a), Self::BackgroundPosition(b)) => {
                let n = a.len().max(b.len());
                Self::BackgroundPosition(
                    (0..n)
                        .map(|i| {
                            let (x, y) = (a[i % a.len()], b[i % b.len()]);
                            std::array::from_fn(|j| x[j] + (y[j] - x[j]) * t)
                        })
                        .collect(),
                )
            }
            (Self::Images(a), Self::Images(b)) => Self::Images(interpolate_images(a, b, t)),
            (AnimValue::Number(a), AnimValue::Number(b)) => AnimValue::Number(a + (b - a) * t),
            (AnimValue::Radius(a), AnimValue::Radius(b)) => {
                AnimValue::Radius(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t))
            }
            (AnimValue::Color(a), AnimValue::Color(b)) => {
                let l = |x: u8, y: u8| {
                    (x as f32 + (y as f32 - x as f32) * t)
                        .round()
                        .clamp(0.0, 255.0) as u8
                };
                AnimValue::Color(Color {
                    r: l(a.r, b.r),
                    g: l(a.g, b.g),
                    b: l(a.b, b.b),
                    a: l(a.a, b.a),
                })
            }
            (AnimValue::Transform(a), AnimValue::Transform(b)) => {
                // Function-matched lists interpolate per function;
                // anything else degrades to a matrix lerp.
                let matched = a.len() == b.len()
                    && a.iter()
                        .zip(b)
                        .all(|(x, y)| std::mem::discriminant(x) == std::mem::discriminant(y));
                if matched {
                    let ops = a
                        .iter()
                        .zip(b)
                        .map(|(x, y)| match (*x, *y) {
                            (TransformOp::Translate(p, q), TransformOp::Translate(r, s)) => {
                                TransformOp::Translate(p + (r - p) * t, q + (s - q) * t)
                            }
                            (TransformOp::TranslatePct(p, q), TransformOp::TranslatePct(r, s)) => {
                                TransformOp::TranslatePct(p + (r - p) * t, q + (s - q) * t)
                            }
                            (TransformOp::Scale(p, q), TransformOp::Scale(r, s)) => {
                                TransformOp::Scale(p + (r - p) * t, q + (s - q) * t)
                            }
                            (TransformOp::Rotate(p), TransformOp::Rotate(r)) => {
                                TransformOp::Rotate(p + (r - p) * t)
                            }
                            (TransformOp::Skew(p, q), TransformOp::Skew(r, s)) => {
                                TransformOp::Skew(p + (r - p) * t, q + (s - q) * t)
                            }
                            (TransformOp::Matrix(p), TransformOp::Matrix(r)) => {
                                TransformOp::Matrix(std::array::from_fn(|i| {
                                    p[i] + (r[i] - p[i]) * t
                                }))
                            }
                            _ => *x,
                        })
                        .collect();
                    AnimValue::Transform(ops)
                } else {
                    let ma = transform_compose(a, 0.0, 0.0);
                    let mb = transform_compose(b, 0.0, 0.0);
                    AnimValue::Transform(vec![TransformOp::Matrix(std::array::from_fn(|i| {
                        ma[i] + (mb[i] - ma[i]) * t
                    }))])
                }
            }
            _ => b.clone(), // kind mismatch: snap to the target
        }
    }

    fn approx_eq(&self, other: &AnimValue) -> bool {
        match (self, other) {
            (Self::BackgroundPosition(a), Self::BackgroundPosition(b)) => a == b,
            (Self::Images(a), Self::Images(b)) => a == b,
            (AnimValue::Number(a), AnimValue::Number(b)) => (a - b).abs() < 1e-3,
            (AnimValue::Radius(a), AnimValue::Radius(b)) => a == b,
            (AnimValue::Color(a), AnimValue::Color(b)) => a == b,
            (AnimValue::Transform(a), AnimValue::Transform(b)) => a == b,
            _ => false,
        }
    }
}

/// A length as px for animation: em against the element's font size,
/// rem against the root, viewport units against the viewport. Percent
/// (containing-block-relative) can't resolve here — it snaps.
fn length_px(l: &style_core::Length, font: f32, vp: (f32, f32)) -> Option<f32> {
    use style_core::Length as L;
    match l {
        L::Px(v) => Some(*v),
        L::Em(v) => Some(v * font),
        L::Ex(v) | L::Ch(v) => Some(v * 0.5 * font),
        L::Lh(v) => Some(v * font * 1.2),
        L::Rlh(v) => Some(v * style_core::ROOT_FONT_SIZE * 1.2),
        L::Rem(v) => Some(v * style_core::ROOT_FONT_SIZE),
        L::Vw(v) => Some(vp.0 * v / 100.0),
        L::Vh(v) => Some(vp.1 * v / 100.0),
        L::Vmin(v) => Some(vp.0.min(vp.1) * v / 100.0),
        L::Vmax(v) => Some(vp.0.max(vp.1) * v / 100.0),
        L::Calc(_) | L::Percent(_) | L::Auto => None,
    }
}

/// The animatable property get: a value in animation space (px
/// numbers, colors, transform ops). `None` = not animatable (snaps).
pub fn anim_get(style: &ComputedStyle, prop: &str, vp: (f32, f32)) -> Option<AnimValue> {
    let f = style.font_size;
    let len = |l: &style_core::Length| length_px(l, f, vp).map(AnimValue::Number);
    let radius = |i: usize| {
        AnimValue::Radius([
            style.border_radius.as_array()[i],
            style.border_radius_y.as_array()[i],
            style.radius_fraction[0].as_array()[i],
            style.radius_fraction[1].as_array()[i],
        ])
    };
    Some(match prop {
        "opacity" => AnimValue::Number(style.opacity),
        "font-size" => AnimValue::Number(f),
        "line-height" => AnimValue::Number(style.line_height.unwrap_or(f * 1.2)),
        "width" => len(&style.width)?,
        "height" => len(&style.height)?,
        "min-width" => len(&style.min_width)?,
        "max-width" => len(&style.max_width)?,
        "min-height" => len(&style.min_height)?,
        "max-height" => len(&style.max_height)?,
        "margin-top" => len(&style.margin.top)?,
        "margin-right" => len(&style.margin.right)?,
        "margin-bottom" => len(&style.margin.bottom)?,
        "margin-left" => len(&style.margin.left)?,
        "padding-top" => len(&style.padding.top)?,
        "padding-right" => len(&style.padding.right)?,
        "padding-bottom" => len(&style.padding.bottom)?,
        "padding-left" => len(&style.padding.left)?,
        "border-width" | "border-top-width" => AnimValue::Number(style.border_width.top),
        "border-right-width" => AnimValue::Number(style.border_width.right),
        "border-bottom-width" => AnimValue::Number(style.border_width.bottom),
        "border-left-width" => AnimValue::Number(style.border_width.left),
        "border-radius" | "border-top-left-radius" => radius(0),
        "border-top-right-radius" => radius(1),
        "border-bottom-right-radius" => radius(2),
        "border-bottom-left-radius" => radius(3),
        "background-position-x" | "background-position-y" => {
            let axis = usize::from(prop.ends_with('y'));
            let positions = &style.backgrounds.positions[axis];
            let mut values: Vec<_> = positions
                .iter()
                .map(|(end, l)| {
                    let px = l.resolve_viewport(0., f, 0., vp);
                    let pct = l.resolve_viewport(100., f, 0., vp) - px;
                    if *end { [-px, 100. - pct] } else { [px, pct] }
                })
                .collect();
            if values.is_empty() {
                values.push([0.; 2]);
            }
            AnimValue::BackgroundPosition(values)
        }
        "background-image" => AnimValue::Images(style.backgrounds.images.clone()),
        "background" | "background-color" => AnimValue::Color(style.background),
        "color" => AnimValue::Color(style.color),
        "border-color" | "border-top-color" => AnimValue::Color(style.border_color.top),
        "border-right-color" => AnimValue::Color(style.border_color.right),
        "border-bottom-color" => AnimValue::Color(style.border_color.bottom),
        "border-left-color" => AnimValue::Color(style.border_color.left),
        "transform" => AnimValue::Transform(style.transform_ops.clone()),
        _ => return None,
    })
}

/// The animatable property set (the inverse of [`anim_get`]). Number
/// values land as px.
pub fn anim_set(style: &mut ComputedStyle, prop: &str, v: &AnimValue) {
    let px = |v: &AnimValue| match v {
        AnimValue::Number(n) => style_core::Length::Px(*n),
        _ => style_core::Length::Auto,
    };
    let num = |v: &AnimValue| match v {
        AnimValue::Number(n) => *n,
        _ => 0.0,
    };
    let color = |v: &AnimValue| match v {
        AnimValue::Color(c) => *c,
        _ => Color::TRANSPARENT,
    };
    match prop {
        "opacity" => style.opacity = num(v).clamp(0.0, 1.0),
        "font-size" => style.font_size = num(v),
        "line-height" => style.line_height = Some(num(v)),
        "width" => style.width = px(v),
        "height" => style.height = px(v),
        "min-width" => style.min_width = px(v),
        "max-width" => style.max_width = px(v),
        "min-height" => style.min_height = px(v),
        "max-height" => style.max_height = px(v),
        "margin-top" => style.margin.top = px(v),
        "margin-right" => style.margin.right = px(v),
        "margin-bottom" => style.margin.bottom = px(v),
        "margin-left" => style.margin.left = px(v),
        "padding-top" => style.padding.top = px(v),
        "padding-right" => style.padding.right = px(v),
        "padding-bottom" => style.padding.bottom = px(v),
        "padding-left" => style.padding.left = px(v),
        "border-width" | "border-top-width" => style.border_width.top = num(v),
        "border-right-width" => style.border_width.right = num(v),
        "border-bottom-width" => style.border_width.bottom = num(v),
        "border-left-width" => style.border_width.left = num(v),
        "border-radius"
        | "border-top-left-radius"
        | "border-top-right-radius"
        | "border-bottom-right-radius"
        | "border-bottom-left-radius" => {
            let set = |c: &mut style_core::Corners, value| match prop {
                "border-top-right-radius" => c.top_right = value,
                "border-bottom-right-radius" => c.bottom_right = value,
                "border-bottom-left-radius" => c.bottom_left = value,
                _ => c.top_left = value,
            };
            let [x, y, fx, fy] = match v {
                AnimValue::Radius(r) => *r,
                _ => [num(v), num(v), 0., 0.],
            };
            set(&mut style.border_radius, x);
            set(&mut style.border_radius_y, y);
            set(&mut style.radius_fraction[0], fx);
            set(&mut style.radius_fraction[1], fy);
        }
        "background-position-x" | "background-position-y" => {
            use style_core::{CalcNode, Length};
            if let AnimValue::BackgroundPosition(values) = v {
                let axis = usize::from(prop.ends_with('y'));
                style.backgrounds.positions[axis] = values
                    .iter()
                    .map(|&[px, pct]| {
                        let len = if px == 0. {
                            Length::Percent(pct)
                        } else if pct == 0. {
                            Length::Px(px)
                        } else {
                            Length::Calc(Box::new(CalcNode::Add(
                                Box::new(CalcNode::Leaf(Length::Px(px))),
                                Box::new(CalcNode::Leaf(Length::Percent(pct))),
                            )))
                        };
                        (false, len)
                    })
                    .collect();
            }
        }
        "background-image" => {
            if let AnimValue::Images(images) = v {
                style.backgrounds.images.clone_from(images);
                style.background_image = match images.first() {
                    Some(BackgroundImage::Gradient(g)) => Some(g.clone()),
                    _ => None,
                };
            }
        }
        "background" | "background-color" => style.background = color(v),
        "color" => style.color = color(v),
        "border-color" | "border-top-color" => style.border_color.top = color(v),
        "border-right-color" => style.border_color.right = color(v),
        "border-bottom-color" => style.border_color.bottom = color(v),
        "border-left-color" => style.border_color.left = color(v),
        "transform" => {
            if let AnimValue::Transform(ops) = v {
                style.transform_ops = ops.clone();
            }
        }
        _ => {}
    }
}

/// A running transition on one property.
struct ActiveTransition {
    property: String,
    from: AnimValue,
    to: AnimValue,
    start: Duration,
    duration: f32,
    delay: f32,
    timing: TimingFn,
}

struct PropertyStop {
    offset: f32,
    value: AnimValue,
    timing: Option<TimingFn>,
}

/// A running keyframe animation.
struct ActiveAnimation {
    spec: AnimationSpec,
    tracks: BTreeMap<String, Vec<PropertyStop>>,
    // Track values can contain viewport lengths resolved to pixels.
    track_viewport: (f32, f32),
    start: Duration,
    paused_since: Option<Duration>,
    needs_frame: bool,
}

impl ActiveAnimation {
    fn update_spec(&mut self, spec: &AnimationSpec, now: Duration) {
        if spec.paused {
            self.paused_since.get_or_insert(now);
        } else if let Some(paused_since) = self.paused_since.take() {
            self.start += now - paused_since;
        }
        self.spec.clone_from(spec);
    }

    fn sample(&mut self, now: Duration) -> Option<f32> {
        let elapsed = (self.paused_since.unwrap_or(now) - self.start).as_secs_f32();
        let local = elapsed - self.spec.delay;
        // Handle zero duration before multiplying by an infinite iteration count.
        let active_duration = if self.spec.duration == 0.0 {
            0.0
        } else {
            self.spec.duration * self.spec.iterations
        };
        let before = local < 0.0;
        let after = !before && local >= active_duration;
        self.needs_frame = !self.spec.paused && !after;
        if (before && !self.spec.fill_backwards) || (after && !self.spec.fill_forwards) {
            return None;
        }

        let position = if before || (after && !self.spec.iterations.is_finite()) {
            0.0
        } else if after {
            self.spec.iterations
        } else {
            local / self.spec.duration
        };
        let (iteration, phase) = if after && position > 0.0 && position.fract() == 0.0 {
            (position - 1.0, 1.0)
        } else {
            (position.floor(), position.fract())
        };
        let odd = iteration % 2.0 == 1.0;
        let reverse = match self.spec.direction {
            AnimationDirection::Normal => false,
            AnimationDirection::Reverse => true,
            AnimationDirection::Alternate => odd,
            AnimationDirection::AlternateReverse => !odd,
        };
        Some(if reverse { 1.0 - phase } else { phase })
    }
}

/// Per-node animation state.
#[derive(Default)]
struct NodeAnims {
    transitions: Vec<ActiveTransition>,
    animations: Vec<ActiveAnimation>,
}

impl NodeAnims {
    fn active(&self) -> bool {
        !self.transitions.is_empty() || self.animations.iter().any(|a| a.needs_frame)
    }

    fn reconcile(
        &mut self,
        natural_style: &ComputedStyle,
        prev: Option<&ComputedStyle>,
        now: Duration,
        keyframes: &KeyframesMap,
        vp: (f32, f32),
    ) {
        // Match animation names against the previous list from the end.
        // A name can occur more than once, and later entries paint on top.
        let mut previous = std::mem::take(&mut self.animations);
        for spec in natural_style.animations.iter().rev() {
            let Some(stops_src) = keyframes.get(&spec.name) else {
                continue;
            };
            let (start, paused_since) =
                if let Some(index) = previous.iter().rposition(|a| a.spec.name == spec.name) {
                    let mut animation = previous.remove(index);
                    animation.update_spec(spec, now);
                    if animation.track_viewport == vp {
                        self.animations.push(animation);
                        continue;
                    }
                    // Re-resolve the stops without restarting playback.
                    (animation.start, animation.paused_since)
                } else {
                    (now, spec.paused.then_some(now))
                };
            let mut tracks: BTreeMap<String, Vec<PropertyStop>> = Default::default();
            // Merge duplicate offsets before applying declarations, so the
            // last declaration of each property at that offset wins.
            let mut ordered: Vec<_> = stops_src.iter().collect();
            ordered.sort_by(|(a, _), (b, _)| a.total_cmp(b));
            let mut remaining = ordered.as_slice();
            while let Some((offset, _)) = remaining.first() {
                let end = remaining.partition_point(|(other, _)| other.total_cmp(offset).is_eq());
                let decls: Vec<_> = remaining[..end]
                    .iter()
                    .flat_map(|(_, decls)| decls.iter().cloned())
                    .collect();
                remaining = &remaining[end..];
                let timing = decls
                    .iter()
                    .rev()
                    .find(|(name, _)| name == "animation-timing-function")
                    .map(|(_, value)| style_core::decls::parse_timing(value));
                let mut style = natural_style.clone();
                style_core::apply_declarations(&mut style, &decls);
                for name in decls.into_iter().flat_map(|(name, _)| {
                    if matches!(name.as_str(), "background" | "background-position") {
                        expand_shorthand(&name)
                    } else {
                        vec![name]
                    }
                }) {
                    let Some(value) = anim_get(&style, &name, vp) else {
                        continue;
                    };
                    let track = tracks.entry(name).or_default();
                    if track.last().is_none_or(|stop| stop.offset != *offset) {
                        track.push(PropertyStop {
                            offset: *offset,
                            value,
                            timing,
                        });
                    }
                }
            }
            self.animations.push(ActiveAnimation {
                spec: spec.clone(),
                tracks,
                track_viewport: vp,
                start,
                paused_since,
                needs_frame: false,
            });
        }
        self.animations.reverse();

        // --- transitions: (re)start on natural-value changes.
        // Current displayed values for transition start points.
        // Finished transitions settle at their target: drop them
        // and do NOT restart from the mid-flight value this frame.
        let mut just_finished: Vec<String> = Vec::new();
        let mut keep = Vec::new();
        for tr in self.transitions.drain(..) {
            let natural_now = anim_get(natural_style, &tr.property, vp);
            let alive = match natural_now {
                Some(nv) => nv.approx_eq(&tr.to),
                None => false,
            };
            if !alive {
                continue; // retargeted away: may restart below
            }
            if tr.finished(now) {
                just_finished.push(tr.property.clone());
                continue;
            }
            keep.push(tr);
        }
        self.transitions = keep;
        for spec in &natural_style.transitions {
            if spec.duration <= 0.0 {
                continue;
            }
            let props: Vec<String> = if spec.property == "all" {
                ANIMATABLE.iter().map(|s| s.to_string()).collect()
            } else {
                expand_shorthand(&spec.property)
            };
            for prop in props {
                let Some(nv) = anim_get(natural_style, &prop, vp) else {
                    continue;
                };
                // Already animating toward this value: keep it;
                // just-finished: settled at the target.
                if self.transitions.iter().any(|t| t.property == prop)
                    || just_finished.contains(&prop)
                {
                    continue;
                }
                let current = prev
                    .and_then(|p| anim_get(p, &prop, vp))
                    .unwrap_or_else(|| nv.clone());
                if current.approx_eq(&nv) {
                    continue; // no change — nothing to animate
                }
                self.transitions.push(ActiveTransition {
                    property: prop,
                    from: current,
                    to: nv,
                    start: now,
                    duration: spec.duration,
                    delay: spec.delay,
                    timing: spec.timing,
                });
            }
        }
    }

    fn sample(
        &mut self,
        natural_style: &ComputedStyle,
        now: Duration,
        vp: (f32, f32),
    ) -> ComputedStyle {
        let mut displayed = natural_style.clone();
        // --- apply running transitions, then animations on top.
        for tr in &self.transitions {
            let t = ((now - tr.start).as_secs_f32() - tr.delay) / tr.duration;
            let t = t.clamp(0.0, 1.0);
            let v = AnimValue::lerp(&tr.from, &tr.to, tr.timing.eval(t));
            anim_set(&mut displayed, &tr.property, &v);
        }
        for an in &mut self.animations {
            let Some(phase) = an.sample(now) else {
                continue;
            };
            for (property, stops) in &an.tracks {
                let next = stops.partition_point(|stop| stop.offset < phase);
                let after = stops.get(next);
                if let Some(stop) = after.filter(|stop| stop.offset == phase) {
                    anim_set(&mut displayed, property, &stop.value);
                    continue;
                }
                let before = next.checked_sub(1).map(|i| &stops[i]);
                let underlying = || anim_get(natural_style, property, vp);
                let (from, start, timing) = match before {
                    Some(stop) => (Some(stop.value.clone()), stop.offset, stop.timing),
                    None => (underlying(), 0.0, None),
                };
                let (to, end) = match after {
                    Some(stop) => (Some(stop.value.clone()), stop.offset),
                    None => (underlying(), 1.0),
                };
                if let (Some(from), Some(to)) = (from, to) {
                    let local = if start < end {
                        (phase - start) / (end - start)
                    } else {
                        1.0
                    };
                    let eased = timing.unwrap_or(an.spec.timing).eval(local);
                    let value = AnimValue::lerp(&from, &to, eased);
                    anim_set(&mut displayed, property, &value);
                }
            }
        }

        displayed
    }
}

/// Keep the unanimated base only for nodes with transitions or keyframes.
#[derive(Default)]
pub struct Animator {
    nodes: HashMap<NodeId, (ComputedStyle, NodeAnims)>,
}

impl Animator {
    /// Even paused or filled animations can retain sampled pixel lengths.
    pub fn has_samples(&self) -> bool {
        !self.nodes.is_empty()
    }

    pub fn active(&self) -> bool {
        self.nodes.values().any(|(_, state)| state.active())
    }

    pub fn base(&self, node: NodeId) -> Option<&ComputedStyle> {
        self.nodes.get(&node).map(|(base, _)| base)
    }

    /// Retarget only the nodes that participated in the hover cascade.
    pub fn apply_hover(
        &mut self,
        styles: &mut StyleMap,
        updates: Vec<(NodeId, style_core::ElementStyle)>,
        now: Duration,
        keyframes: &KeyframesMap,
        vp: (f32, f32),
    ) -> bool {
        // Sample unaffected animations once. Updated nodes reconcile
        // against the previous frame before sampling their new targets.
        let mut pending = HashMap::new();
        for (node, _) in &updates {
            if let Some((_, state)) = self.nodes.remove(node) {
                pending.insert(*node, state);
            }
        }
        let mut needs_layout = self.tick(styles, now, vp);
        for (node, mut update) in updates {
            let mut state = pending.remove(&node).unwrap_or_default();
            let prev = styles.get(node);
            state.reconcile(&update.style, prev, now, keyframes, vp);
            if !state.transitions.is_empty() || !state.animations.is_empty() {
                let base = update.style;
                update.style = state.sample(&base, now, vp);
                self.nodes.insert(node, (base, state));
            }
            needs_layout |= prev.is_none_or(|old| !old.layout_eq(&update.style))
                || !super::generated_layout_eq(styles.pseudo(node), update.pseudo.as_ref());
            styles.set_element(node, update);
        }
        needs_layout
    }

    /// Sample only moving nodes. Return whether any box needs layout.
    pub fn tick(&mut self, styles: &mut StyleMap, now: Duration, vp: (f32, f32)) -> bool {
        let mut needs_layout = false;
        self.nodes.retain(|&node, (base, state)| {
            if state.active() {
                state.transitions.retain(|tr| !tr.finished(now));
                let next = state.sample(base, now, vp);
                let current = styles.ensure(node);
                needs_layout |= !current.layout_eq(&next);
                *current = next;
            }
            !state.transitions.is_empty() || !state.animations.is_empty()
        });
        needs_layout
    }

    /// Reconcile the natural styles with the running state and produce
    /// the displayed styles for time `now`.
    pub fn animate(
        &mut self,
        displayed: &StyleMap,
        mut natural: StyleMap,
        now: Duration,
        keyframes: &KeyframesMap,
        vp: (f32, f32),
    ) -> StyleMap {
        // Only nodes still styled can carry playback state into this cascade.
        let mut old = std::mem::take(&mut self.nodes);
        for (node, natural_style) in natural.iter() {
            let mut entry = old
                .remove(&node)
                .map(|(_, state)| state)
                .unwrap_or_default();

            entry.reconcile(natural_style, displayed.get(node), now, keyframes, vp);
            if !entry.transitions.is_empty() || !entry.animations.is_empty() {
                self.nodes.insert(node, (natural_style.clone(), entry));
            }
        }
        // Reuse the cascade's map, including unchanged nodes and pseudo styles.
        for (&node, (base, state)) in &mut self.nodes {
            *natural.ensure(node) = state.sample(base, now, vp);
        }
        natural
    }
}

/// The animatable property list for `transition-property: all`.
const ANIMATABLE: &[&str] = &[
    "opacity",
    "font-size",
    "line-height",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "margin-top",
    "margin-right",
    "margin-bottom",
    "margin-left",
    "padding-top",
    "padding-right",
    "padding-bottom",
    "padding-left",
    "border-width",
    "border-radius",
    "background-color",
    "background-image",
    "background-position-x",
    "background-position-y",
    "color",
    "border-color",
    "transform",
];

/// Expand shorthands in `transition-property` to their longhands.
fn expand_shorthand(prop: &str) -> Vec<String> {
    match prop {
        "margin" => ["margin-top", "margin-right", "margin-bottom", "margin-left"]
            .iter()
            .map(|s| s.to_string())
            .collect(),
        "padding" => [
            "padding-top",
            "padding-right",
            "padding-bottom",
            "padding-left",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect(),
        "border-width" => [
            "border-top-width",
            "border-right-width",
            "border-bottom-width",
            "border-left-width",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect(),
        "border-radius" => [
            "border-top-left-radius",
            "border-top-right-radius",
            "border-bottom-right-radius",
            "border-bottom-left-radius",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect(),
        "border-color" => [
            "border-top-color",
            "border-right-color",
            "border-bottom-color",
            "border-left-color",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect(),
        "background-position" => vec![
            "background-position-x".into(),
            "background-position-y".into(),
        ],
        "background" => vec![
            "background-position-x".into(),
            "background-position-y".into(),
            "background-color".to_string(),
            "background-image".to_string(),
        ],
        other => vec![other.to_string()],
    }
}

impl ActiveTransition {
    fn finished(&self, now: Duration) -> bool {
        (now - self.start).as_secs_f32() - self.delay >= self.duration
    }
}

impl Clone for ActiveTransition {
    fn clone(&self) -> Self {
        ActiveTransition {
            property: self.property.clone(),
            from: self.from.clone(),
            to: self.to.clone(),
            start: self.start,
            duration: self.duration,
            delay: self.delay,
            timing: self.timing,
        }
    }
}
