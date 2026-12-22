//! Canvas drawing commands and scene replay.
use super::{ImagesMap, Scene, fade, style};
use std::{
    collections::HashMap,
    f32::consts::{FRAC_PI_2, TAU},
};
use tiny_skia::{PathBuilder, Transform};

/// A 2D drawing context for a `<canvas>` element — the platform's
/// CanvasRenderingContext2D in miniature: commands record into a scene
/// fragment, replayed at the canvas box on the next scene build
/// (clipped to it). Canvas coordinates are CSS pixels; the canvas is
/// NOT scaled when CSS stretches the box (a documented v1 gap).
pub struct Canvas2d {
    scene: Scene,
    keys: HashMap<u32, String>,
    size: [f32; 2],
    matrix: paint::Transform,
    stack: Vec<paint::Transform>,
    path: PathBuilder,
    start: Option<(f32, f32)>,
    current: Option<(f32, f32)>,
}

impl Canvas2d {
    pub(super) fn new(width: f32, height: f32) -> Self {
        Canvas2d {
            scene: Scene::new(),
            keys: HashMap::new(),
            size: [width, height],
            matrix: paint::TRANSFORM_IDENTITY,
            stack: Vec::new(),
            path: PathBuilder::new(),
            start: None,
            current: None,
        }
    }

    /// `fillRect`.
    pub fn fill_rect(&mut self, x: f32, y: f32, width: f32, height: f32, color: [f32; 4]) {
        let mut item = paint::RectItem::filled(x, y, width, height, color);
        item.transform = self.matrix;
        self.scene.push_rect(item);
    }

    /// `strokeRect` (solid edges; the SDF border shader draws them).
    pub fn stroke_rect(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        color: [f32; 4],
        line_width: f32,
    ) {
        let mut item = paint::RectItem::filled(x, y, width, height, [0.0, 0.0, 0.0, 0.0]);
        item.transform = self.matrix;
        item.border_width = line_width;
        item.border_color = [color; 4];
        self.scene.push_rect(item);
    }

    /// `fillText` (y is the line top, matching scene text items).
    pub fn fill_text(&mut self, x: f32, y: f32, text: &str, size: f32, color: [f32; 4]) {
        self.scene.push_text(paint::TextItem {
            x,
            y,
            content: text.to_string(),
            color,
            size,
            clip: None,
            font: style::FontSpec::default(),
            transform: self.matrix,
            filter_matrix: paint::FILTER_MATRIX_IDENTITY,
            filter_translation: [0.0, 0.0, 0.0, 0.0],
        });
    }

    /// `drawImage` over an embedder-provided image key (see
    /// [`crate::Document::provide_image`]).
    pub fn draw_image(&mut self, key: &str, x: f32, y: f32, width: f32, height: f32) {
        self.keys
            .insert(self.scene.images.len() as u32, key.to_owned());
        let mut item = paint::ImageItem::plain(x, y, width, height, Default::default());
        item.transform = self.matrix;
        self.scene.push_image(item);
    }

    /// Save the drawing transform. The current path is independent of this stack.
    pub fn save(&mut self) {
        self.stack.push(self.matrix);
    }
    pub fn restore(&mut self) {
        if let Some(m) = self.stack.pop() {
            self.matrix = m;
        }
    }
    pub fn get_transform(&self) -> paint::Transform {
        self.matrix
    }
    pub fn reset_transform(&mut self) {
        self.matrix = paint::TRANSFORM_IDENTITY;
    }
    /// Replace the affine matrix in Canvas order (a, b, c, d, e, f).
    pub fn set_transform(&mut self, a: f32, b: f32, c: f32, d: f32, e: f32, f: f32) {
        let m = [a, b, c, d, e, f];
        if m.iter().all(|v| v.is_finite()) {
            self.matrix = m;
        }
    }
    /// Post-multiply the current transform.
    pub fn transform(&mut self, a: f32, b: f32, c: f32, d: f32, e: f32, f: f32) {
        let [a, b, c, d, e, f] = style::transform_mul(self.matrix, [a, b, c, d, e, f]);
        self.set_transform(a, b, c, d, e, f);
    }
    pub fn translate(&mut self, x: f32, y: f32) {
        self.transform(1., 0., 0., 1., x, y);
    }
    pub fn scale(&mut self, x: f32, y: f32) {
        self.transform(x, 0., 0., y, 0., 0.);
    }
    /// Clockwise rotation in radians.
    pub fn rotate(&mut self, angle: f32) {
        let (s, c) = angle.sin_cos();
        self.transform(c, s, -s, c, 0., 0.);
    }

    pub fn begin_path(&mut self) {
        self.path = PathBuilder::new();
        self.start = None;
        self.current = None;
    }
    pub fn close_path(&mut self) {
        self.path.close();
        self.current = self.start;
    }
    // Freeze each point under the transform active when it was added.
    fn point(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let p = style::transform_point(self.matrix, x, y);
        (p.0.is_finite() && p.1.is_finite()).then_some(p)
    }
    pub fn move_to(&mut self, x: f32, y: f32) {
        if let Some(p) = self.point(x, y) {
            self.path.move_to(p.0, p.1);
            self.current = Some(p);
            self.start = Some(p);
        }
    }
    pub fn line_to(&mut self, x: f32, y: f32) {
        if self.current.is_none() {
            self.move_to(x, y);
        } else if let Some(p) = self.point(x, y) {
            self.path.line_to(p.0, p.1);
            self.current = Some(p);
        }
    }
    /// Append a closed rectangular subpath.
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        if ![x, y, x + w, y + h].iter().all(|v| v.is_finite()) {
            return;
        }
        self.move_to(x, y);
        self.line_to(x + w, y);
        self.line_to(x + w, y + h);
        self.line_to(x, y + h);
        self.close_path();
    }
    pub fn quadratic_curve_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (Some(c), Some(p)) = (self.point(cx, cy), self.point(x, y)) else {
            return;
        };
        if self.current.is_none() {
            self.move_to(cx, cy);
        }
        self.path.quad_to(c.0, c.1, p.0, p.1);
        self.current = Some(p);
    }
    pub fn bezier_curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (Some(a), Some(b), Some(p)) =
            (self.point(x1, y1), self.point(x2, y2), self.point(x, y))
        else {
            return;
        };
        if self.current.is_none() {
            self.move_to(x1, y1);
        }
        self.path.cubic_to(a.0, a.1, b.0, b.1, p.0, p.1);
        self.current = Some(p);
    }
    /// Circular arc in radians. Invalid radii are ignored.
    pub fn arc(
        &mut self,
        x: f32,
        y: f32,
        radius: f32,
        start: f32,
        end: f32,
        counterclockwise: bool,
    ) {
        self.ellipse(x, y, radius, radius, 0., start, end, counterclockwise);
    }

    /// Rotated elliptical arc. All angles are in radians.
    #[allow(clippy::too_many_arguments)]
    pub fn ellipse(
        &mut self,
        x: f32,
        y: f32,
        rx: f32,
        ry: f32,
        rotation: f32,
        start: f32,
        end: f32,
        counterclockwise: bool,
    ) {
        let delta = end - start;
        if rx < 0.
            || ry < 0.
            || ![x, y, rx, ry, rotation, start, delta]
                .iter()
                .all(|v| v.is_finite())
        {
            return;
        }
        let sweep = if counterclockwise {
            if delta <= -TAU {
                -TAU
            } else {
                -(-delta).rem_euclid(TAU)
            }
        } else if delta >= TAU {
            TAU
        } else {
            delta.rem_euclid(TAU)
        };
        let (s, c) = rotation.sin_cos();
        // Position and derivative give the controls for each cubic (at most 90°).
        let sample = |angle: f32| {
            let (v, u) = angle.sin_cos();
            (
                x + c * rx * u - s * ry * v,
                y + s * rx * u + c * ry * v,
                -c * rx * v - s * ry * u,
                -s * rx * v + c * ry * u,
            )
        };
        let start = start % TAU;
        let mut a = sample(start);
        self.line_to(a.0, a.1);
        if sweep == 0. {
            return;
        }
        let n = (sweep.abs() / FRAC_PI_2).ceil() as usize;
        let step = sweep / n as f32;
        let k = 4. / 3. * (step / 4.).tan();
        for i in 1..=n {
            let b = if i == n && sweep.abs() == TAU {
                sample(start)
            } else {
                sample(start + step * i as f32)
            };
            self.bezier_curve_to(
                a.0 + k * a.2,
                a.1 + k * a.3,
                b.0 - k * b.2,
                b.1 - k * b.3,
                b.0,
                b.1,
            );
            a = b;
        }
    }

    /// Round the corner between the incoming and outgoing tangent lines.
    pub fn arc_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, r: f32) {
        if r < 0. || ![x1, y1, x2, y2, r].iter().all(|v| v.is_finite()) {
            return;
        }
        let Some(p) = self.current else {
            return self.move_to(x1, y1);
        };
        let Some(inv) = style::transform_invert(self.matrix) else {
            return;
        };
        let (x, y) = style::transform_point(inv, p.0, p.1);
        let (ax, ay, bx, by) = (x - x1, y - y1, x2 - x1, y2 - y1);
        let cross = ax * by - ay * bx;
        if r == 0. || cross == 0. {
            return self.line_to(x1, y1);
        }
        let half = cross.abs().atan2(ax * bx + ay * by) * 0.5;
        let distance = r / half.tan();
        let (u, v) = (ax / ax.hypot(ay), ay / ax.hypot(ay));
        let sign = cross.signum();
        let cx = x1 + distance * u - sign * r * v;
        let cy = y1 + distance * v + sign * r * u;
        let start = (-sign * u).atan2(sign * v);
        self.arc(
            cx,
            cy,
            r,
            start,
            start - sign * (std::f32::consts::PI - 2. * half),
            cross > 0.,
        );
    }

    /// Fill using nonzero winding, retaining the current path.
    pub fn fill(&mut self, color: [f32; 4]) {
        self.paint_path(color, None);
    }
    pub fn stroke(&mut self, color: [f32; 4], line_width: f32) {
        if line_width.is_finite() && line_width > 0. {
            self.paint_path(color, Some(line_width));
        }
    }

    fn paint_path(&mut self, color: [f32; 4], width: Option<f32>) {
        let Some(mut path) = self.path.clone().finish() else {
            return;
        };
        if let Some(width) = width {
            // Stroke in current user space so nonuniform scales also affect the pen.
            let [a, b, c, d, e, f] = self.matrix;
            let m = Transform::from_row(a, b, c, d, e, f);
            let Some(inv) = m.invert() else { return };
            let stroke = tiny_skia::Stroke {
                width,
                miter_limit: 10.,
                ..Default::default()
            };
            let Some(outline) = path
                .transform(inv)
                .and_then(|p| p.stroke(&stroke, a.hypot(b).max(c.hypot(d)).max(1.)))
                .and_then(|p| p.transform(m))
            else {
                return;
            };
            path = outline;
        }
        let b = path.bounds();
        let x = b.left().floor().max(0.);
        let y = b.top().floor().max(0.);
        let w = (b.right().min(self.size[0]).ceil() - x) as u32;
        let h = (b.bottom().min(self.size[1]).ceil() - y) as u32;
        if w == 0 || h == 0 {
            return;
        }
        let [r, g, b, a] = color.map(|v| v.clamp(0., 1.));
        let Some(color) = tiny_skia::Color::from_rgba(r, g, b, a) else {
            return;
        };
        let mut paint = tiny_skia::Paint::default();
        paint.set_color(color);
        // Bound temporary allocations even for oversized layout boxes.
        const TILE: u32 = 2048;
        for dy in (0..h).step_by(TILE as usize) {
            for dx in (0..w).step_by(TILE as usize) {
                let (x, y) = (x + dx as f32, y + dy as f32);
                let (w, h) = ((w - dx).min(TILE), (h - dy).min(TILE));
                let Some(mut pixmap) = tiny_skia::Pixmap::new(w, h) else {
                    return;
                };
                pixmap.fill_path(
                    &path,
                    &paint,
                    tiny_skia::FillRule::Winding,
                    Transform::from_translate(-x, -y),
                    None,
                );
                if let Ok(bytes) = pixmap.encode_png() {
                    self.scene.push_image(paint::ImageItem::plain(
                        x,
                        y,
                        w as f32,
                        h as f32,
                        bytes.into(),
                    ));
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn replay(
        &self,
        scene: &mut Scene,
        images: &ImagesMap,
        own: [f32; 4],
        clip: Option<paint::Clip>,
        xf: paint::Transform,
        opacity: f32,
        filters: &[style::Filter],
    ) {
        let [ox, oy, _, _] = own;
        let (fm, ft) = paint::filter_matrix(filters);
        // Scene positions include the box offset. Apply local transforms
        // around that origin, then the accumulated CSS transform.
        let place = |m: paint::Transform| {
            let [a, b, c, d, e, f] = m;
            style::transform_mul(
                xf,
                [
                    a,
                    b,
                    c,
                    d,
                    e + (1. - a) * ox - c * oy,
                    f - b * ox + (1. - d) * oy,
                ],
            )
        };
        for &(kind, index) in &self.scene.order {
            let i = index as usize;
            match kind {
                paint::ORDER_RECT => {
                    let mut r = self.scene.rects[i];
                    r.x += ox;
                    r.y += oy;
                    r.clip = clip;
                    r.transform = place(r.transform);
                    r.color = fade(r.color, opacity);
                    r.filter_matrix = fm;
                    r.filter_translation = ft;
                    for bc in &mut r.border_color {
                        *bc = fade(*bc, opacity);
                    }
                    scene.push_rect(r);
                }
                paint::ORDER_TEXT => {
                    let mut t = self.scene.texts[i].clone();
                    t.x += ox;
                    t.y += oy;
                    t.clip = clip;
                    t.transform = place(t.transform);
                    t.color = fade(t.color, opacity);
                    t.filter_matrix = fm;
                    t.filter_translation = ft;
                    scene.push_text(t);
                }
                paint::ORDER_IMAGE => {
                    let mut img = self.scene.images[i].clone();
                    if let Some(key) = self.keys.get(&index) {
                        let Some((bytes, _)) = images.get(key) else {
                            continue;
                        };
                        img.bytes = bytes.clone();
                    }
                    img.x += ox;
                    img.y += oy;
                    img.clip = clip;
                    img.transform = place(img.transform);
                    img.opacity = opacity;
                    img.filter_matrix = fm;
                    img.filter_translation = ft;
                    scene.push_image(img);
                }
                _ => unreachable!("unsupported canvas command"),
            }
        }
    }
}
