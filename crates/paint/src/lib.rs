//! The painting abstraction.
//!
//! `paint` knows nothing about wgpu, vello, or any renderer. It
//! defines the retained [`Scene`] (the vocabulary renderers draw)
//! and the [`PaintBackend`] trait (how a renderer consumes it).
//! Swapping wgpu for vello means writing one new crate that
//! implements `PaintBackend`; nothing here changes.

use std::sync::Arc;

/// A clip rectangle (CSS pixels) applied to an item; the backend
/// implements it with a scissor rect.
pub type Clip = [f32; 4];

/// A 2D affine transform applied to an item at draw time
/// (`style_core::Transform2D`). Items carry their accumulated CSS
/// transform; identity means "draw as placed".
pub type Transform = style_core::Transform2D;

/// The identity transform.
pub const TRANSFORM_IDENTITY: Transform = style_core::TRANSFORM_IDENTITY;

/// Stroke pattern for one side of a rectangle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BorderPattern {
    #[default]
    Solid,
    Dashed,
    Dotted,
    Double,
    Groove,
    Ridge,
    Inset,
    Outset,
}

/// An axis-aligned rectangle with rounded corners and an optional
/// border with independent side widths, colors and patterns.
#[derive(Clone, Copy, Debug)]
pub struct RectItem {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// Corner radii `[top_left, top_right, bottom_right, bottom_left]`.
    pub radius: [f32; 4],
    /// Vertical radii in the same order. None uses circular corners.
    pub radius_y: Option<[f32; 4]>,
    /// Fill color, straight alpha sRGB.
    pub color: [f32; 4],
    /// Uniform border width; 0 means no border.
    pub border_width: f32,
    /// Overrides the uniform width in top, right, bottom, left order.
    pub border_widths: Option<[f32; 4]>,
    /// Patterns in top, right, bottom, left order.
    pub border_patterns: [BorderPattern; 4],
    /// Clip rect (content-box clip when inside a scroll container).
    pub clip: Option<Clip>,
    /// Border colors `[top, right, bottom, left]` (any may be
    /// transparent — the fill shows through, composited per CSS's
    /// border-over-background model).
    pub border_color: [[f32; 4]; 4],
    /// Affine transform applied at draw time (identity = none).
    pub transform: Transform,
    /// Gaussian sigma for filter markers. For box shadows this is the
    /// CSS blur radius (twice sigma), included in outer quad expansion.
    pub blur: f32,
    /// Inset box-shadow: the band falls INSIDE the box edge, and the
    /// shadow clips to the box interior (painted over the box's
    /// background, under its content).
    pub inset: bool,
    /// Pre-computed CSS filter color matrix (row-major 4x4).
    /// Identity = no filter. Set by the UI crate from `ComputedStyle::filter`.
    pub filter_matrix: [[f32; 4]; 4],
    /// Pre-computed CSS filter translation vector.
    pub filter_translation: [f32; 4],
}

impl RectItem {
    pub fn filled(x: f32, y: f32, width: f32, height: f32, color: [f32; 4]) -> Self {
        RectItem {
            x,
            y,
            width,
            height,
            radius: [0.0; 4],
            radius_y: None,
            color,
            border_width: 0.0,
            border_widths: None,
            border_patterns: [BorderPattern::Solid; 4],
            clip: None,
            border_color: [[0.0; 4]; 4],
            transform: TRANSFORM_IDENTITY,
            blur: 0.0,
            inset: false,
            filter_matrix: FILTER_MATRIX_IDENTITY,
            filter_translation: [0.0, 0.0, 0.0, 0.0],
        }
    }
}

/// Identity 4x4 color matrix (no filter applied).
pub const FILTER_MATRIX_IDENTITY: [[f32; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// Compute the combined CSS filter color matrix + translation from a
/// [`style_core::Filter`] list (`ComputedStyle::filter`). Operates on
/// straight-alpha sRGB `[R, G, B, A]`; filters compose left-to-right
/// per the CSS Filter Effects spec.
///
/// `blur()` contributes nothing here — it uses an isolated scene
/// group (see [`Scene::begin_blur`]). `drop-shadow()` and `url()` are
/// parsed but not rendered (identity).
///
/// Storing the pre-computed matrix keeps [`RectItem`] `Copy` (a
/// `Vec<Filter>` is not) and lets every backend apply filters without
/// re-deriving the math.
pub fn filter_matrix(filters: &[style_core::Filter]) -> ([[f32; 4]; 4], [f32; 4]) {
    let mut m = FILTER_MATRIX_IDENTITY;
    let mut t = [0.0, 0.0, 0.0, 0.0];
    for f in filters {
        let (fm, ft) = filter_single(f);
        m = mul_matrix(fm, m);
        t = add_vec(mul_matrix_vec(fm, t), ft);
    }
    (m, t)
}

/// One filter function's matrix + translation.
fn filter_single(f: &style_core::Filter) -> ([[f32; 4]; 4], [f32; 4]) {
    use style_core::Filter as F;
    match *f {
        F::Blur(_) | F::DropShadow | F::Url => (FILTER_MATRIX_IDENTITY, [0.0; 4]),
        F::Brightness(s) => (
            [
                [s, 0.0, 0.0, 0.0],
                [0.0, s, 0.0, 0.0],
                [0.0, 0.0, s, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            [0.0, 0.0, 0.0, 0.0],
        ),
        F::Contrast(s) => (
            [
                [s, 0.0, 0.0, 0.0],
                [0.0, s, 0.0, 0.0],
                [0.0, 0.0, s, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            [0.5 - 0.5 * s, 0.5 - 0.5 * s, 0.5 - 0.5 * s, 0.0],
        ),
        F::Grayscale(amount) => {
            let s = 1.0 - amount;
            (
                [
                    [
                        0.2126 + 0.7874 * s,
                        0.7152 - 0.7152 * s,
                        0.0722 - 0.0722 * s,
                        0.0,
                    ],
                    [
                        0.2126 - 0.2126 * s,
                        0.7152 + 0.2848 * s,
                        0.0722 - 0.0722 * s,
                        0.0,
                    ],
                    [
                        0.2126 - 0.2126 * s,
                        0.7152 - 0.7152 * s,
                        0.0722 + 0.9278 * s,
                        0.0,
                    ],
                    [0.0, 0.0, 0.0, 1.0],
                ],
                [0.0, 0.0, 0.0, 0.0],
            )
        }
        F::HueRotate(deg) => {
            let a = deg.to_radians();
            let c = a.cos();
            let s = a.sin();
            (
                [
                    [
                        0.213 + 0.787 * c - 0.213 * s,
                        0.715 - 0.715 * c - 0.715 * s,
                        0.072 - 0.072 * c + 0.928 * s,
                        0.0,
                    ],
                    [
                        0.213 - 0.213 * c + 0.143 * s,
                        0.715 + 0.285 * c + 0.140 * s,
                        0.072 - 0.072 * c - 0.283 * s,
                        0.0,
                    ],
                    [
                        0.213 - 0.213 * c - 0.787 * s,
                        0.715 - 0.715 * c + 0.715 * s,
                        0.072 + 0.928 * c + 0.072 * s,
                        0.0,
                    ],
                    [0.0, 0.0, 0.0, 1.0],
                ],
                [0.0, 0.0, 0.0, 0.0],
            )
        }
        F::Invert(s) => (
            [
                [1.0 - 2.0 * s, 0.0, 0.0, 0.0],
                [0.0, 1.0 - 2.0 * s, 0.0, 0.0],
                [0.0, 0.0, 1.0 - 2.0 * s, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            [s, s, s, 0.0],
        ),
        F::Opacity(s) => (
            [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, s],
            ],
            [0.0, 0.0, 0.0, 0.0],
        ),
        F::Saturate(s) => (
            [
                [0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s, 0.0],
                [0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s, 0.0],
                [0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            [0.0, 0.0, 0.0, 0.0],
        ),
        F::Sepia(amount) => {
            let s = 1.0 - amount;
            (
                [
                    [0.393 + 0.607 * s, 0.769 - 0.769 * s, 0.189 - 0.189 * s, 0.0],
                    [0.349 - 0.349 * s, 0.686 + 0.314 * s, 0.168 - 0.168 * s, 0.0],
                    [0.272 - 0.272 * s, 0.534 - 0.534 * s, 0.131 + 0.869 * s, 0.0],
                    [0.0, 0.0, 0.0, 1.0],
                ],
                [0.0, 0.0, 0.0, 0.0],
            )
        }
    }
}

fn mul_matrix(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut r = [[0.0; 4]; 4];
    for (i, row) in r.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j] + a[i][3] * b[3][j];
        }
    }
    r
}

fn mul_matrix_vec(m: [[f32; 4]; 4], v: [f32; 4]) -> [f32; 4] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2] + m[0][3] * v[3],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2] + m[1][3] * v[3],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2] + m[2][3] * v[3],
        m[3][0] * v[0] + m[3][1] * v[1] + m[3][2] * v[2] + m[3][3] * v[3],
    ]
}

fn add_vec(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]]
}

/// A decoded-by-the-backend bitmap drawn into a rectangle.
/// The bytes are the encoded image (PNG/JPEG/…); the backend owns
/// decoding and caching, keyed by content. Stretch-to-fit for now —
/// object-fit arrives with richer replaced-element support.
#[derive(Clone, Debug)]
pub struct ImageItem {
    pub tile: Option<Tile>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// Encoded image bytes. `Arc` so Scenes are cheap to hold and
    /// rebuild; backends cache on content, not identity.
    pub bytes: Arc<Vec<u8>>,
    /// `border-radius` masking: [tl, tr, br, bl] in CSS px. Backends
    /// clip the bitmap to this rounded rectangle (zero = square).
    pub radius: [f32; 4],
    /// Vertical radii in the same order. None uses circular corners.
    pub radius_y: Option<[f32; 4]>,
    pub clip: Option<Clip>,
    /// Affine transform applied at draw time (identity = none).
    pub transform: Transform,
    /// Alpha multiplier (element opacity; 1 = opaque).
    pub opacity: f32,
    /// Pre-computed CSS filter color matrix (row-major 4x4).
    pub filter_matrix: [[f32; 4]; 4],
    /// Pre-computed CSS filter translation vector.
    pub filter_translation: [f32; 4],
}

/// A convenience constructor for an image item without filters.
impl ImageItem {
    pub fn plain(x: f32, y: f32, width: f32, height: f32, bytes: Arc<Vec<u8>>) -> Self {
        ImageItem {
            tile: None,
            x,
            y,
            width,
            height,
            bytes,
            radius: [0.0; 4],
            radius_y: None,
            clip: None,
            transform: TRANSFORM_IDENTITY,
            opacity: 1.0,
            filter_matrix: FILTER_MATRIX_IDENTITY,
            filter_translation: [0.0, 0.0, 0.0, 0.0],
        }
    }
}

/// One color stop of a gradient, position `0..=1` along its line.
#[derive(Clone, Copy, Debug)]
pub struct GradientStop {
    pub offset: f32,
    pub color: [f32; 4],
}

/// Texture coordinates relative to the painted (clipping) box.
/// A zero stride disables repetition on that axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub offset: [f32; 2],
    pub size: [f32; 2],
    pub stride: [f32; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Hash)]
pub enum Interpolation {
    #[default]
    Srgb,
    Linear,
    Oklab,
}

/// The shape of a gradient inside its box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GradientKind {
    Conic {
        center: [f32; 2],
        angle_deg: f32,
    },
    /// CSS angle in degrees (`0` up, `90` right, `180` down).
    Linear {
        angle_deg: f32,
    },
    /// Center in box-relative coordinates (`0..=1`); the radius
    /// reaches the farthest corner.
    Radial {
        center: [f32; 2],
    },
    /// Default radial shape, sized to the farthest corner.
    Ellipse {
        center: [f32; 2],
    },
}

/// A CSS gradient painted into a box (over the background color,
/// under the border and content).
#[derive(Clone, Debug)]
pub struct GradientItem {
    pub tile: Option<Tile>,
    pub repeating: bool,
    pub interpolation: Interpolation,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// `border-radius` mask `[tl, tr, br, bl]` in CSS px.
    pub radius: [f32; 4],
    /// Vertical radii in the same order. None uses circular corners.
    pub radius_y: Option<[f32; 4]>,
    pub kind: GradientKind,
    /// Color stops in ascending offset order (at least two).
    pub stops: Vec<GradientStop>,
    pub clip: Option<Clip>,
    /// Affine transform applied at draw time (identity = none).
    pub transform: Transform,
    /// Alpha multiplier (element opacity; 1 = opaque).
    pub opacity: f32,
    /// Pre-computed CSS filter color matrix (row-major 4x4).
    pub filter_matrix: [[f32; 4]; 4],
    /// Pre-computed CSS filter translation vector.
    pub filter_translation: [f32; 4],
}

/// A run of text placed at a position. Backends with text support
/// (vello) draw it natively; the wgpu backend rasterizes glyph
/// coverage via its text pipeline.
#[derive(Clone, Debug)]
pub struct TextItem {
    pub x: f32,
    pub y: f32,
    pub content: String,
    pub color: [f32; 4],
    pub size: f32,
    pub clip: Option<Clip>,
    /// Font parameters the rasterizer must reproduce exactly
    /// (layout measured with the same spec).
    pub font: style_core::FontSpec,
    /// Affine transform applied at draw time (identity = none).
    pub transform: Transform,
    /// Pre-computed CSS filter color matrix (row-major 4x4).
    pub filter_matrix: [[f32; 4]; 4],
    /// Pre-computed CSS filter translation vector.
    pub filter_translation: [f32; 4],
}

/// Stable identity for an externally-rendered surface (an `<iframe>`'s
/// content box). The embedder uses it to associate its own texture or
/// compositor layer with the scene placeholder.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct SurfaceId(pub u64);

/// A rectangle in CSS pixels (surface geometry).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SurfaceRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// A placeholder for an externally-rendered surface (an `<iframe>`'s
/// content box). The engine paints the element's background and border
/// itself; this item marks the content hole and carries the geometry
/// an embedder needs to composite its own texture there, in the
/// correct paint order. Backends that don't handle surfaces ignore
/// them (the hole stays transparent).
#[derive(Clone, Debug)]
pub struct SurfaceItem {
    /// Stable surface identity (see [`SurfaceId`]).
    pub id: SurfaceId,
    /// The element's border box (outer rect, includes border/padding).
    pub border: SurfaceRect,
    /// The content box — the nested surface's viewport.
    pub content: SurfaceRect,
    /// `border-radius` masking for the content box: [tl, tr, br, bl]
    /// in CSS px. Compositors clip the host texture to this rounded
    /// rectangle (zero = square).
    pub radius: [f32; 4],
    /// Vertical radii in the same order. None uses circular corners.
    pub radius_y: Option<[f32; 4]>,
    /// Screen-space clip (ancestor overflow and the content box),
    /// already mapped through `transform`.
    pub clip: Option<Clip>,
    /// Affine transform applied at draw time (identity = none).
    pub transform: Transform,
    /// Alpha multiplier (element opacity; 1 = opaque).
    pub opacity: f32,
}

/// What a frame should contain. Rebuilt from the layout tree
/// whenever the UI is dirty.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub rects: Vec<RectItem>,
    pub gradients: Vec<GradientItem>,
    pub images: Vec<ImageItem>,
    pub texts: Vec<TextItem>,
    /// External surfaces (`<iframe>` content boxes). A compositing
    /// backend draws the embedder's texture at each item's content
    /// rect; the default wgpu backend leaves the hole transparent.
    pub surfaces: Vec<SurfaceItem>,
    /// Global paint order across the typed lists: `(kind, index)` in
    /// emission order. CSS paint order (App E) interleaves the types —
    /// a z-indexed box's background rect covers text emitted before
    /// it — so backends draw in THIS order, not per-type.
    pub order: Vec<(u8, u32)>,
    /// `@font-face` registrations: (descriptor alias, font bytes).
    /// The backend registers faces it hasn't seen (idempotent by
    /// content hash) and adds the alias family. Empty unless custom
    /// fonts are registered.
    pub fonts: Vec<(String, std::sync::Arc<Vec<u8>>)>,
}

/// `Scene::order` kind tags.
pub const ORDER_RECT: u8 = 0;
pub const ORDER_IMAGE: u8 = 1;
pub const ORDER_TEXT: u8 = 2;
pub const ORDER_SURFACE: u8 = 3;
pub const ORDER_GRADIENT: u8 = 4;
/// Index into rects. Blur prior content inside the unexpanded rounded
/// box, using blur as Gaussian sigma and color alpha as effect opacity.
pub const ORDER_BACKDROP: u8 = 5;
/// Begin an isolated transparent group. The rect index supplies Gaussian
/// sigma in CSS pixels and the ancestor clip for the final composite.
pub const ORDER_BLUR_START: u8 = 6;
/// Composite the innermost group. The index is unused.
pub const ORDER_BLUR_END: u8 = 7;

impl Scene {
    pub fn new() -> Self {
        Scene::default()
    }

    pub fn push_rect(&mut self, rect: RectItem) {
        self.order.push((ORDER_RECT, self.rects.len() as u32));
        self.rects.push(rect);
    }

    pub fn begin_blur(&mut self, sigma: f32, clip: Option<Clip>) {
        let mut mask = RectItem::filled(0., 0., 0., 0., [0.; 4]);
        mask.blur = sigma;
        mask.clip = clip;
        self.order.push((ORDER_BLUR_START, self.rects.len() as u32));
        self.rects.push(mask);
    }

    pub fn end_blur(&mut self) {
        self.order.push((ORDER_BLUR_END, 0));
    }

    pub fn push_backdrop(&mut self, mask: RectItem) {
        self.order.push((ORDER_BACKDROP, self.rects.len() as u32));
        self.rects.push(mask);
    }

    pub fn push_image(&mut self, image: ImageItem) {
        self.order.push((ORDER_IMAGE, self.images.len() as u32));
        self.images.push(image);
    }

    pub fn push_gradient(&mut self, gradient: GradientItem) {
        self.order
            .push((ORDER_GRADIENT, self.gradients.len() as u32));
        self.gradients.push(gradient);
    }

    pub fn push_text(&mut self, text: TextItem) {
        self.order.push((ORDER_TEXT, self.texts.len() as u32));
        self.texts.push(text);
    }

    pub fn push_surface(&mut self, surface: SurfaceItem) {
        self.order.push((ORDER_SURFACE, self.surfaces.len() as u32));
        self.surfaces.push(surface);
    }

    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
            && self.gradients.is_empty()
            && self.images.is_empty()
            && self.texts.is_empty()
            && self.surfaces.is_empty()
    }
}

/// A concrete renderer: wgpu today, vello tomorrow.
///
/// Implementations own whatever GPU/window resources they need.
/// `present` is synchronous by contract — async runtimes stay an
/// embedder concern.
pub trait PaintBackend {
    /// Viewport size in physical pixels; called when it changes.
    fn set_viewport(&mut self, width: u32, height: u32);

    /// Draw the scene to the window/surface now.
    fn present(&mut self, scene: &Scene);
}

/// Convert straight-alpha 8-bit sRGB to the `[f32; 4]` Scene colors.
pub fn color_u8(r: u8, g: u8, b: u8, a: u8) -> [f32; 4] {
    [
        r as f32 / 255.0,
        g as f32 / 255.0,
        b as f32 / 255.0,
        a as f32 / 255.0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grayscale_matrix_not_identity() {
        let (m, t) = filter_matrix(&[style_core::Filter::Grayscale(1.0)]);
        assert_ne!(m, FILTER_MATRIX_IDENTITY);
        assert_eq!(t, [0.0, 0.0, 0.0, 0.0]);
    }
}
