//! The resolved-style vocabulary shared by all engines.
//!
//! Deliberately minimal: the box model, a color, display mode, and
//! calc() trees. These are the "computed values" layout consumes.

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const TRANSPARENT: Color = Color {
        r: 0,
        g: 0,
        b: 0,
        a: 0,
    };
    pub const BLACK: Color = Color {
        r: 0,
        g: 0,
        b: 0,
        a: 255,
    };

    pub fn rgb(r: u8, g: u8, b: u8) -> Self {
        Color { r, g, b, a: 255 }
    }

    pub fn parse(s: &str) -> Option<Color> {
        Self::parse_nested(s, 0)
    }

    fn parse_nested(s: &str, depth: u8) -> Option<Color> {
        if depth > 32 {
            return None;
        }
        let s = s.trim();
        // Functional notation: rgb(1,2,3), rgba(1,2,3,0.5).
        let lower = s.to_ascii_lowercase();
        if let Some(inner) = lower
            .strip_prefix("color-mix(")
            .and_then(|v| v.strip_suffix(')'))
        {
            let args = crate::decls::split_commas(inner);
            let [space, first, second] = args.as_slice() else {
                return None;
            };
            if !space.split_whitespace().eq(["in", "srgb"]) {
                return None;
            }
            let stop = |arg: &str| {
                let tokens = crate::decls::split_top_level(arg);
                let (color, weight) = match tokens.as_slice() {
                    [color] => (color, None),
                    [a, b] => {
                        let (color, pct) = if a.ends_with('%') { (b, a) } else { (a, b) };
                        let weight = pct.strip_suffix('%')?.parse::<f64>().ok()?;
                        if !(0.0..=100.0).contains(&weight) {
                            return None;
                        }
                        (color, Some(weight))
                    }
                    _ => return None,
                };
                Some((Self::parse_nested(color, depth + 1)?, weight))
            };
            let (a, wa) = stop(first)?;
            let (b, wb) = stop(second)?;
            let wa = wa.unwrap_or(100. - wb.unwrap_or(50.));
            let wb = wb.unwrap_or(100. - wa);
            let sum = wa + wb;
            if sum == 0. {
                return None;
            }
            // Interpolate premultiplied channels. A sum below 100% also
            // scales the result's opacity, without darkening its color.
            let x = wa * f64::from(a.a);
            let y = wb * f64::from(b.a);
            if x + y == 0. {
                return Some(Self::TRANSPARENT);
            }
            let mix =
                |l: u8, r: u8| ((x * f64::from(l) + y * f64::from(r)) / (x + y)).round() as u8;
            return Some(Self {
                r: mix(a.r, b.r),
                g: mix(a.g, b.g),
                b: mix(a.b, b.b),
                a: ((x + y) / sum.max(100.)).round() as u8,
            });
        }
        for (func, has_alpha) in [("rgb(", false), ("rgba(", true)] {
            if let Some(inner) = lower.strip_prefix(func).and_then(|i| i.strip_suffix(')')) {
                let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
                let expected = if has_alpha { 4 } else { 3 };
                if parts.len() != expected {
                    return None;
                }
                let chan = |p: &str| -> Option<u8> {
                    if let Some(pct) = p.strip_suffix('%') {
                        Some((pct.trim().parse::<f32>().ok()? * 255.0 / 100.0).round() as u8)
                    } else {
                        p.parse::<u8>().ok()
                    }
                };
                let r = chan(parts[0])?;
                let g = chan(parts[1])?;
                let b = chan(parts[2])?;
                let a = if has_alpha {
                    let raw = parts[3];
                    if let Some(pct) = raw.strip_suffix('%') {
                        (pct.trim().parse::<f32>().ok()? * 255.0 / 100.0).round() as u8
                    } else {
                        (raw.parse::<f32>().ok()? * 255.0).round() as u8
                    }
                } else {
                    255
                };
                return Some(Color { r, g, b, a });
            }
        }
        if let Some(hex) = s.strip_prefix('#') {
            return match hex.len() {
                6 => Some(Color {
                    r: u8::from_str_radix(&hex[0..2], 16).ok()?,
                    g: u8::from_str_radix(&hex[2..4], 16).ok()?,
                    b: u8::from_str_radix(&hex[4..6], 16).ok()?,
                    a: 255,
                }),
                3 => Some(Color {
                    r: u8::from_str_radix(&hex[0..1], 16).ok()? * 17,
                    g: u8::from_str_radix(&hex[1..2], 16).ok()? * 17,
                    b: u8::from_str_radix(&hex[2..3], 16).ok()? * 17,
                    a: 255,
                }),
                _ => None,
            };
        }
        match s.to_ascii_lowercase().as_str() {
            "black" => Some(Self::BLACK),
            "white" => Some(Self::rgb(255, 255, 255)),
            "red" => Some(Self::rgb(255, 0, 0)),
            "green" => Some(Self::rgb(0, 128, 0)),
            "blue" => Some(Self::rgb(0, 0, 255)),
            "gray" | "grey" => Some(Self::rgb(128, 128, 128)),
            "lightgray" | "lightgrey" => Some(Self::rgb(211, 211, 211)),
            "yellow" => Some(Self::rgb(255, 255, 0)),
            "orange" => Some(Self::rgb(255, 165, 0)),
            "purple" => Some(Self::rgb(128, 0, 128)),
            "pink" => Some(Self::rgb(255, 192, 203)),
            "cyan" => Some(Self::rgb(0, 255, 255)),
            "magenta" => Some(Self::rgb(255, 0, 255)),
            "transparent" => Some(Self::TRANSPARENT),
            _ => None,
        }
    }
}

/// A CSS length. px/percent/em/rem plus `calc()` trees; resolved at
/// used-value time by whoever knows the percent base (layout for box
/// geometry, the cascade for font sizes).
#[derive(Clone, PartialEq, Debug)]
pub enum Length {
    Px(f32),
    Percent(f32),
    Em(f32),
    Rem(f32),
    /// Viewport-relative units; resolved by callers that know the
    /// viewport (layout). [`Length::resolve`] maps them to 0 — use
    /// [`Length::resolve_viewport`] where the viewport is available.
    Vw(f32),
    Vh(f32),
    Vmin(f32),
    Vmax(f32),
    /// `ex` — the font's x-height (0.5em approximation, allowed by
    /// css-values-4 §6.2 when metrics are unavailable).
    Ex(f32),
    /// `ch` — the "0" advance (0.5em approximation, same clause).
    Ch(f32),
    /// `lh` — the element's line height (1.2em approximation).
    Lh(f32),
    /// `rlh` — the root line height (1.2rem approximation).
    Rlh(f32),
    /// A `calc()` expression. Evaluated by [`Length::resolve`];
    /// percent leaves take the caller's percent base.
    Calc(Box<CalcNode>),
    Auto,
}

/// A `calc()` expression tree: leaves are lengths, nodes are the
/// arithmetic the spec allows (`+ - * /`).
#[derive(Clone, PartialEq, Debug)]
pub enum CalcNode {
    Leaf(Length),
    Add(Box<CalcNode>, Box<CalcNode>),
    Sub(Box<CalcNode>, Box<CalcNode>),
    Mul(Box<CalcNode>, f32),
    Div(Box<CalcNode>, f32),
    /// `min(a, b, …)`.
    Min(Vec<CalcNode>),
    /// `max(a, b, …)`.
    Max(Vec<CalcNode>),
    /// `clamp(min, preferred, max)`.
    Clamp(Box<CalcNode>, Box<CalcNode>, Box<CalcNode>),
}

/// Root font size for `rem` (the spec default; a styled `<html>`
/// doesn't influence it yet — docs/spec-coverage.md).
pub const ROOT_FONT_SIZE: f32 = 16.0;

impl Length {
    pub const AUTO: Length = Length::Auto;
    pub const ZERO: Length = Length::Px(0.0);

    pub fn px(v: f32) -> Self {
        Length::Px(v)
    }

    /// Evaluate a calc tree. `percent_base` is what `%` resolves
    /// against (containing-block size for box geometry, parent font
    /// for font sizes); `font_size` resolves `em`.
    /// Resolve a leaf-ish length in font/percent context.
    fn resolve_leaf(leaf: &Length, percent_base: f32, font_size: f32) -> f32 {
        match leaf {
            Length::Px(v) => *v,
            Length::Percent(p) => percent_base * p / 100.0,
            Length::Em(v) => font_size * v,
            Length::Rem(v) => ROOT_FONT_SIZE * v,
            Length::Ex(v) | Length::Ch(v) => 0.5 * font_size * v,
            Length::Lh(v) => font_size * 1.2 * v,
            Length::Rlh(v) => ROOT_FONT_SIZE * 1.2 * v,
            // Viewport units: callers without a viewport treat as 0.
            Length::Vw(_) | Length::Vh(_) | Length::Vmin(_) | Length::Vmax(_) => 0.0,
            Length::Calc(inner) => Length::eval_calc(inner, percent_base, font_size),
            Length::Auto => 0.0,
        }
    }

    pub fn eval_calc(node: &CalcNode, percent_base: f32, font_size: f32) -> f32 {
        match node {
            CalcNode::Leaf(leaf) => Self::resolve_leaf(leaf, percent_base, font_size),
            CalcNode::Add(a, b) => {
                Self::eval_calc(a, percent_base, font_size)
                    + Self::eval_calc(b, percent_base, font_size)
            }
            CalcNode::Sub(a, b) => {
                Self::eval_calc(a, percent_base, font_size)
                    - Self::eval_calc(b, percent_base, font_size)
            }
            CalcNode::Mul(a, f) => Self::eval_calc(a, percent_base, font_size) * f,
            CalcNode::Div(a, f) => Self::eval_calc(a, percent_base, font_size) / f,
            CalcNode::Min(nodes) => nodes
                .iter()
                .map(|n| Self::eval_calc(n, percent_base, font_size))
                .fold(f32::INFINITY, f32::min),
            CalcNode::Max(nodes) => nodes
                .iter()
                .map(|n| Self::eval_calc(n, percent_base, font_size))
                .fold(f32::NEG_INFINITY, f32::max),
            CalcNode::Clamp(lo, v, hi) => {
                let lo = Self::eval_calc(lo, percent_base, font_size);
                let v = Self::eval_calc(v, percent_base, font_size);
                let hi = Self::eval_calc(hi, percent_base, font_size);
                v.clamp(lo.min(hi), lo.max(hi))
            }
        }
    }

    /// Resolve against an available size (percent) and the relevant
    /// computed font size (`em`); `Auto` maps to `auto_fallback`.
    /// Viewport units resolve to 0 here — see [`Length::resolve_viewport`].
    pub fn resolve(&self, available: f32, font_size: f32, auto_fallback: f32) -> f32 {
        match self {
            Length::Px(v) => *v,
            Length::Percent(p) => available * p / 100.0,
            Length::Em(v) => font_size * v,
            Length::Rem(v) => ROOT_FONT_SIZE * v,
            Length::Ex(v) | Length::Ch(v) => 0.5 * font_size * v,
            Length::Lh(v) => font_size * 1.2 * v,
            Length::Rlh(v) => ROOT_FONT_SIZE * 1.2 * v,
            Length::Vw(_) | Length::Vh(_) | Length::Vmin(_) | Length::Vmax(_) => 0.0,
            Length::Calc(node) => Length::eval_calc(node, available, font_size),
            Length::Auto => auto_fallback,
        }
    }

    /// Like [`Length::resolve`], with the viewport for `vw`/`vh`/
    /// `vmin`/`vmax` (percent of the respective viewport axis).
    pub fn resolve_viewport(
        &self,
        available: f32,
        font_size: f32,
        auto_fallback: f32,
        viewport: (f32, f32),
    ) -> f32 {
        match self {
            Length::Vw(v) => viewport.0 * v / 100.0,
            Length::Vh(v) => viewport.1 * v / 100.0,
            Length::Vmin(v) => viewport.0.min(viewport.1) * v / 100.0,
            Length::Vmax(v) => viewport.0.max(viewport.1) * v / 100.0,
            _ => self.resolve(available, font_size, auto_fallback),
        }
    }

    /// Resolve as a *font size*: percent/em against the parent font
    /// (`percent_base` = parent font), `rem` against the root font,
    /// `auto` → the parent font.
    pub fn resolve_font_size(&self, parent_font: f32) -> f32 {
        match self {
            Length::Px(v) => *v,
            Length::Percent(p) => parent_font * p / 100.0,
            Length::Em(v) => parent_font * v,
            Length::Rem(v) => ROOT_FONT_SIZE * v,
            Length::Ex(v) | Length::Ch(v) => 0.5 * parent_font * v,
            Length::Lh(v) => parent_font * 1.2 * v,
            Length::Rlh(v) => ROOT_FONT_SIZE * 1.2 * v,
            Length::Vw(_) | Length::Vh(_) | Length::Vmin(_) | Length::Vmax(_) => 0.0,
            Length::Calc(node) => Length::eval_calc(node, parent_font, parent_font),
            Length::Auto => parent_font,
        }
    }

    pub fn is_auto(&self) -> bool {
        matches!(self, Length::Auto)
    }

    pub fn or_zero(&self, font_size: f32) -> f32 {
        self.resolve(0.0, font_size, 0.0)
    }
}

/// Per-side box values (top/right/bottom/left).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Sides<T> {
    pub top: T,
    pub right: T,
    pub bottom: T,
    pub left: T,
}

impl<T: Clone> Sides<T> {
    pub fn new(all: T) -> Self {
        Sides {
            top: all.clone(),
            right: all.clone(),
            bottom: all.clone(),
            left: all,
        }
    }
}

/// Per-corner radii (top-left, top-right, bottom-right, bottom-left).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Corners {
    pub top_left: f32,
    pub top_right: f32,
    pub bottom_right: f32,
    pub bottom_left: f32,
}

impl Corners {
    pub fn new(all: f32) -> Self {
        Corners {
            top_left: all,
            top_right: all,
            bottom_right: all,
            bottom_left: all,
        }
    }

    /// `[top_left, top_right, bottom_right, bottom_left]`.
    pub fn as_array(self) -> [f32; 4] {
        [
            self.top_left,
            self.top_right,
            self.bottom_right,
            self.bottom_left,
        ]
    }
}

/// `overflow` behavior per axis.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum OverflowMode {
    #[default]
    Visible,
    Hidden,
    Auto,
    Scroll,
}

impl OverflowMode {
    pub fn clips(self) -> bool {
        !matches!(self, OverflowMode::Visible)
    }
}

/// Per-axis `overflow` (shorthand sets both).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Overflow {
    pub x: OverflowMode,
    pub y: OverflowMode,
}

/// `position` — static (flow), relative (flow + offset), absolute
/// (out of flow, containing block), fixed (out of flow, viewport).
/// `text-align`.
/// The font description layout and paint share, so the shaper's
/// measurements and the rasterizer's glyphs come from identical
/// parameters. (`text-align` is layout-only and stays in
/// `ComputedStyle`.)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FontSpec {
    /// First family name; empty = platform default.
    pub family: String,
    /// 100–900 (400 normal, 700 bold).
    pub weight: u16,
    /// Resolved px line height; `None` = 1.2 × font size.
    pub line_height: Option<f32>,
    /// Slanted rendering: a real italic face when the shaper finds
    /// one, synthetic oblique at paint time otherwise.
    pub italic: bool,
    /// Extra advance per character (`letter-spacing`), px.
    pub letter_spacing: f32,
    /// Extra advance per whitespace (`word-spacing`), px.
    pub word_spacing: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TextAlign {
    #[default]
    Left,
    /// Full justification (the flow breaker falls back to left —
    /// documented deviation).
    Justify,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Position {
    #[default]
    Static,
    Relative,
    Absolute,
    Fixed,
    /// Flows like relative until its inset threshold crosses the
    /// scroll container's edge, then sticks within it.
    Sticky,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Display {
    #[default]
    Block,
    Inline,
    /// `display: inline-block` — an atomic inline-level box: it joins
    /// the surrounding inline flow as a single object but lays out
    /// its own contents as a block container.
    InlineBlock,
    None,
    /// Inline-level flex container (`display: inline-flex`).
    InlineFlex,
    /// Inline-level grid container (`display: inline-grid`).
    InlineGrid,
    /// `display: flex` / `inline-flex` (a flex container).
    Flex,
    /// `display: grid` / `inline-grid` (a grid container).
    Grid,
}

/// `vertical-align` for inline-level boxes. `Length` includes
/// percentages (resolved against the element's line-height).
#[derive(Clone, PartialEq, Debug, Default)]
pub enum VerticalAlign {
    #[default]
    Baseline,
    Sub,
    Super,
    TextTop,
    TextBottom,
    Middle,
    /// Align with the line box's top / bottom edge.
    Top,
    Bottom,
    /// Raise (positive) by this length above the baseline.
    Length(Length),
}

// ---- flexbox (css-flexbox-1) -------------------------------------------------

/// `flex-direction`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FlexDirection {
    #[default]
    Row,
    RowReverse,
    Column,
    ColumnReverse,
}

/// `flex-wrap`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FlexWrap {
    #[default]
    NoWrap,
    Wrap,
    WrapReverse,
}

/// `justify-content` (content distribution along the main axis).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ContentDistribution {
    Start,
    Center,
    End,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

/// `align-items` / `align-self` / `align-content` (cross axis).
/// `baseline` parses but maps to `Stretch` in layout v1.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ItemAlign {
    Stretch,
    Start,
    Center,
    End,
    Baseline,
}

// ---- grid (css-grid-1) --------------------------------------------------------

/// A grid track size, as parsed from `grid-template-*` / `grid-auto-*`.
#[derive(Clone, PartialEq, Debug)]
pub enum TrackSize {
    /// `auto` (minmax(auto, auto)).
    Auto,
    /// A fixed length or percentage.
    Fixed(Length),
    /// The smallest intrinsic track size.
    MinContent,
    /// The largest intrinsic track size.
    MaxContent,
    /// `fit-content(limit)`.
    FitContent(Length),
    /// An `fr` fraction of the leftover space.
    Fr(f32),
    /// `minmax(min, max)`.
    MinMax(Box<TrackSize>, Box<TrackSize>),
    /// `repeat(N, ...)` — counted repetition (auto-fill/auto-fit are
    /// not supported).
    Repeat(u16, Vec<TrackSize>),
}

/// One end of a `grid-column` / `grid-row` placement.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum LinePlacement {
    #[default]
    Auto,
    /// A 1-based line index; negative counts from the end.
    Line(i16),
    /// `span N`.
    Span(u16),
}

/// `grid-auto-flow`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum GridFlow {
    #[default]
    Row,
    Column,
    RowDense,
    ColumnDense,
}

/// A 2D affine transform `[a, b, c, d, e, f]`:
/// `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.
pub type Transform2D = [f32; 6];

/// The identity transform.
pub const TRANSFORM_IDENTITY: Transform2D = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// Compose two transforms: `mul(m, n)` applies `n` first, then `m`
/// (column-vector convention).
pub fn transform_mul(m: Transform2D, n: Transform2D) -> Transform2D {
    [
        m[0] * n[0] + m[2] * n[1],
        m[1] * n[0] + m[3] * n[1],
        m[0] * n[2] + m[2] * n[3],
        m[1] * n[2] + m[3] * n[3],
        m[0] * n[4] + m[2] * n[5] + m[4],
        m[1] * n[4] + m[3] * n[5] + m[5],
    ]
}

/// The inverse transform, if invertible.
pub fn transform_invert(m: Transform2D) -> Option<Transform2D> {
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-8 {
        return None;
    }
    Some([
        m[3] / det,
        -m[1] / det,
        -m[2] / det,
        m[0] / det,
        (m[2] * m[5] - m[3] * m[4]) / det,
        (m[1] * m[4] - m[0] * m[5]) / det,
    ])
}

/// Apply a transform to a point.
pub fn transform_point(m: Transform2D, x: f32, y: f32) -> (f32, f32) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// One `transform` function, kept structured so animations can
/// interpolate per-function (rotate spins; a matrix lerp can't).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum TransformOp {
    /// translate in px.
    Translate(f32, f32),
    /// translate in % of the box size.
    TranslatePct(f32, f32),
    Scale(f32, f32),
    /// rotate, radians.
    Rotate(f32),
    /// skew (x, y), radians.
    Skew(f32, f32),
    Matrix(Transform2D),
}

/// Compose a transform list into a matrix (px space; `w`/`h` are the
/// box size for percentage translates).
pub fn transform_compose(ops: &[TransformOp], w: f32, h: f32) -> Transform2D {
    let mut acc = TRANSFORM_IDENTITY;
    for op in ops {
        let m = match *op {
            TransformOp::Translate(x, y) => [1.0, 0.0, 0.0, 1.0, x, y],
            TransformOp::TranslatePct(x, y) => [1.0, 0.0, 0.0, 1.0, x * w / 100.0, y * h / 100.0],
            TransformOp::Scale(x, y) => [x, 0.0, 0.0, y, 0.0, 0.0],
            TransformOp::Rotate(a) => {
                let (s, c) = a.sin_cos();
                [c, s, -s, c, 0.0, 0.0]
            }
            TransformOp::Skew(x, y) => [1.0, y.tan(), x.tan(), 1.0, 0.0, 0.0],
            TransformOp::Matrix(m) => m,
        };
        acc = transform_mul(acc, m);
    }
    acc
}

/// An eased timing function (transition-timing-function /
/// animation-timing-function).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum TimingFn {
    #[default]
    Ease,
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    CubicBezier(f32, f32, f32, f32),
}

impl TimingFn {
    /// The eased progress for linear progress `t` (0..1).
    pub fn eval(&self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        let (x1, y1, x2, y2) = match *self {
            TimingFn::Linear => return t,
            TimingFn::Ease => (0.25, 0.1, 0.25, 1.0),
            TimingFn::EaseIn => (0.42, 0.0, 1.0, 1.0),
            TimingFn::EaseOut => (0.0, 0.0, 0.58, 1.0),
            TimingFn::EaseInOut => (0.42, 0.0, 0.58, 1.0),
            TimingFn::CubicBezier(a, b, c, d) => (a, b, c, d),
        };
        // Solve the cubic x(u) = t for u by bisection, then y(u).
        let bx = |u: f32| {
            let v = 1.0 - u;
            3.0 * v * v * u * x1 + 3.0 * v * u * u * x2 + u * u * u
        };
        let by = |u: f32| {
            let v = 1.0 - u;
            3.0 * v * v * u * y1 + 3.0 * v * u * u * y2 + u * u * u
        };
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        for _ in 0..32 {
            let mid = (lo + hi) / 2.0;
            if bx(mid) < t {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        by((lo + hi) / 2.0)
    }
}

/// One `transition` entry (longhand-decomposed).
#[derive(Clone, PartialEq, Debug)]
pub struct TransitionSpec {
    /// Canonical property name ("all" covered by expansion at parse).
    pub property: String,
    pub duration: f32,
    pub delay: f32,
    pub timing: TimingFn,
}

/// Playback direction for each iteration of a CSS animation.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum AnimationDirection {
    #[default]
    Normal,
    Reverse,
    Alternate,
    AlternateReverse,
}

/// One `animation` entry (longhand-decomposed).
#[derive(Clone, PartialEq, Debug)]
pub struct AnimationSpec {
    pub name: String,
    pub duration: f32,
    pub delay: f32,
    pub timing: TimingFn,
    /// `f32::INFINITY` = infinite.
    pub iterations: f32,
    pub direction: AnimationDirection,
    pub fill_forwards: bool,
    pub fill_backwards: bool,
    pub paused: bool,
}

/// One box-shadow: `[inset] dx dy [blur] [spread] [color]`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct BoxShadow {
    pub dx: f32,
    pub dy: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
    /// `inset` shadows are parsed but not rendered (v1).
    pub inset: bool,
}

/// A CSS filter function. `blur()` is rendered via the SDF blur band
/// on rect items; the per-pixel color-matrix filters
/// (brightness/contrast/grayscale/hue-rotate/invert/opacity/saturate/
/// sepia) are applied in the wgpu fragment shaders. `drop-shadow()` and
/// `url()` are parsed but not rendered (documented v1 gaps).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Filter {
    /// `blur(<length>)` — blur radius in px (0 = no-op). Rendered as
    /// an SDF edge band on rect items (box-shadow mechanism reused).
    Blur(f32),
    /// `brightness(<number-percentage>)` — 0 = black, 1 = normal.
    Brightness(f32),
    /// `contrast(<number-percentage>)` — 0 = solid gray, 1 = normal.
    Contrast(f32),
    /// `grayscale(<number-percentage>)` — 0 = no-op, 1 = full gray.
    Grayscale(f32),
    /// `hue-rotate(<angle>)` — degrees.
    HueRotate(f32),
    /// `invert(<number-percentage>)` — 0 = no-op, 1 = full invert.
    Invert(f32),
    /// `opacity(<number-percentage>)` — multiplies the item's alpha.
    Opacity(f32),
    /// `saturate(<number-percentage>)` — 0 = grayscale, 1 = normal.
    Saturate(f32),
    /// `sepia(<number-percentage>)` — 0 = no-op, 1 = full sepia.
    Sepia(f32),
    /// `drop-shadow(...)` — parsed but not rendered in v1.
    DropShadow,
    /// `url(...)` — SVG filter reference, parsed but not rendered.
    Url,
}

/// One text-shadow: `dx dy [blur] [color]`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TextShadow {
    pub dx: f32,
    pub dy: f32,
    pub blur: f32,
    pub color: Color,
}

/// `border-style` per side.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BorderStyle {
    #[default]
    Solid,
    Dashed,
    Dotted,
    Double,
    Groove,
    Ridge,
    Inset,
    Outset,

    /// No border on this side (width forced to 0).
    None,
    /// Suppresses competing collapsed table borders.
    Hidden,
    /// Rendered as solid for now.
    Other,
}

/// `white-space` (inherited): collapsing and wrapping behavior.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum WhiteSpace {
    /// Collapse whitespace, wrap lines.
    #[default]
    Normal,
    /// Collapse whitespace, never wrap.
    NoWrap,
    /// Preserve whitespace and newlines, never wrap.
    Pre,
    /// Preserve whitespace and newlines, wrap lines.
    PreWrap,
    /// Collapse spaces/tabs, preserve newlines, wrap lines.
    PreLine,
}

/// `font-style` (inherited).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FontStyle {
    #[default]
    Normal,
    /// Real italic font when available, synthetic oblique otherwise.
    Italic,
}

/// `text-decoration` (inherited — a deviation; per spec it
/// propagates to inline descendants rather than inheriting).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct TextDecoration {
    pub underline: bool,
    pub overline: bool,
    pub line_through: bool,
    /// `None` = the text's own color (currentColor).
    pub color: Option<Color>,
}

/// One `content` item for generated content (::before/::after).
#[derive(Clone, PartialEq, Debug)]
pub enum ContentItem {
    /// A quoted string.
    Str(String),
    /// `attr(name)` — the host attribute's value.
    Attr(String),
}

/// The `content` property value.
#[derive(Clone, PartialEq, Debug, Default)]
pub enum ContentValue {
    /// `normal` (no generated content).
    #[default]
    Normal,
    /// `none` (explicitly no generated content).
    None,
    /// Generated inline content items.
    Items(Vec<ContentItem>),
}

/// One color stop of a gradient (`<color> <position>`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct GradientStop {
    pub color: Color,
    pub px: f32,
    pub implicit: bool,
    /// Fraction of the gradient line, before pixel offsets.
    pub offset: f32,
}

/// The shape/direction of a `background-image` gradient.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum GradientKind {
    Conic {
        center: [f32; 2],
        angle_deg: f32,
    },
    /// `linear-gradient(<angle>, …)`: the CSS angle in degrees
    /// (`0deg` points up, `90deg` points right, `180deg` down).
    Linear {
        angle_deg: f32,
    },
    /// Resolve corner directions against the final box dimensions.
    Corner {
        right: bool,
        bottom: bool,
    },
    /// `radial-gradient(circle at <pos>, …)`: center in box-relative
    /// coordinates (`0..=1` on each axis). The radius reaches the
    /// farthest corner.
    Radial {
        center: [f32; 2],
    },
    /// Default radial shape, sized to the farthest corner.
    Ellipse {
        center: [f32; 2],
    },
}

/// Gradient geometry and color stops before layout resolves pixel positions.
#[derive(Clone, PartialEq, Debug)]
pub struct Gradient {
    pub repeating: bool,
    pub interpolation: Interpolation,
    pub kind: GradientKind,
    pub stops: Vec<GradientStop>,
}

/// `float` (out-of-flow side).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Float {
    #[default]
    None,
    Left,
    Right,
}

/// `clear` (move below earlier floats).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Clear {
    #[default]
    None,
    Left,
    Right,
    Both,
}

/// Author declarations carried from a widget host to its visible shadow box.
#[derive(Clone, Debug, PartialEq)]
pub struct ControlStyle {
    pub target: dom::NodeId,
    pub declarations: Vec<(String, String)>,
}

/// Computed style for one element — what layout needs, nothing more.
#[derive(Clone, Debug)]
pub struct ComputedStyle {
    pub display: Display,
    /// Explicit content-box sizing. Weber defaults to border-box.
    pub content_box: bool,
    /// Preferred width divided by height, or None for auto.
    pub aspect_ratio: Option<f32>,
    pub width: Length,
    /// Preferred intrinsic width, used when `width` is auto/indefinite
    /// (form controls have a UA preferred width independent of CSS
    /// `width`).
    pub intrinsic_width: Option<Length>,
    pub height: Length,
    pub min_width: Length,
    pub max_width: Length,
    pub min_height: Length,
    pub max_height: Length,
    /// Per-side margins; `Auto` participates in stretch.
    pub margin: Sides<Length>,
    /// Per-side padding.
    pub padding: Sides<Length>,
    /// Inherited CSS border-collapse model for tables.
    pub border_collapse: bool,
    /// Inherited horizontal and vertical spacing between separate table borders.
    pub border_spacing: (Length, Length),
    /// Per-side border widths (px).
    pub border_width: Sides<f32>,
    /// Per-side border colors.
    pub border_color: Sides<Color>,
    /// Per-side border styles (`none` forces the width to 0).
    pub border_style: Sides<BorderStyle>,
    /// Horizontal and vertical pixel components of each corner radius.
    pub border_radius: Corners,
    pub border_radius_y: Corners,
    /// Fractions resolved against border-box width and height at paint time.
    pub radius_fraction: [Corners; 2],
    /// `overflow-x` / `overflow-y` (shorthand sets both).
    pub overflow: Overflow,
    /// `position`.
    pub position: Position,
    /// `float` (out-of-flow side).
    pub float: Float,
    /// `clear`.
    pub clear: Clear,
    /// `top`/`right`/`bottom`/`left` (auto = Length::Auto).
    pub inset: Sides<Length>,
    /// `z-index: auto` = `None`.
    pub z_index: Option<i32>,
    /// `transform` as a function list (empty = `none`); compose to a
    /// matrix with [`ComputedStyle::transform_matrix`].
    pub transform_ops: Vec<TransformOp>,
    /// Individual 2D transforms compose before the transform list.
    pub translate: Option<(Length, Length)>,
    pub rotate: Option<f32>,
    pub scale: Option<(f32, f32)>,
    /// `transform-origin` (default 50% 50%).
    pub transform_origin: (Length, Length),
    /// `opacity` (1 = opaque).
    pub opacity: f32,
    /// `filter` function list (empty = `none`). Paint-only; not
    /// inherited. Only `blur()` is currently modeled.
    pub filter: Vec<Filter>,
    /// `backdrop-filter` function list (empty = `none`); applies to
    /// content already painted behind the element. Only `blur()`.
    pub backdrop_filter: Vec<Filter>,
    /// `transition-*` entries (empty = no transitions).
    pub transitions: Vec<TransitionSpec>,
    /// `animation-*` entries (empty = no animations).
    pub animations: Vec<AnimationSpec>,
    /// `box-shadow` list (first is topmost; empty = none).
    pub box_shadow: Vec<BoxShadow>,
    /// `text-shadow` list (inherited).
    pub text_shadow: Vec<TextShadow>,
    /// SVG presentation properties (apply to SVG content; inherit per
    /// SVG). `None` = unset (XML attribute or library default wins).
    pub fill: Option<Color>,
    pub fill_opacity: Option<f32>,
    /// `evenodd` (true) or `nonzero` (false).
    pub fill_rule_evenodd: Option<bool>,
    pub stroke: Option<Color>,
    pub stroke_opacity: Option<f32>,
    pub stroke_width: Option<f32>,
    /// SVG geometry and stroke values interpreted by the SVG renderer.
    pub svg_attributes: Vec<(String, String)>,
    pub background: Color,
    /// Compatibility view of the first layer when it is a gradient.
    /// Use `backgrounds.images` for the complete list, including URLs.
    pub background_image: Option<Gradient>,
    pub backgrounds: Backgrounds,
    pub color: Color,
    /// An explicit insertion caret color. Auto uses the widget's default.
    pub caret_color: Option<Color>,
    /// Computed font size in px (em/% resolved against the parent
    /// during cascade).
    pub font_size: f32,
    /// `font-family` — the first family name (generic families are
    /// resolved by the shaper). Empty = platform default.
    pub font_family: String,
    /// `font-weight` (100–900; 400 normal, 700 bold).
    pub font_weight: u16,
    /// `line-height` in px, resolved against the element's own font
    /// size during cascade (unitless multipliers, px, %, em);
    /// `None` = the 1.2 default.
    pub line_height: Option<f32>,
    /// `text-align`.
    pub text_align: TextAlign,
    /// `white-space` collapsing/wrapping mode (inherited).
    pub white_space: WhiteSpace,
    /// `font-style` (inherited).
    pub font_style: FontStyle,
    /// `text-decoration` lines (inherited, per the deviation note).
    pub text_decoration: TextDecoration,
    /// `letter-spacing` in px (`normal` = None). Inherited.
    pub letter_spacing: Option<f32>,
    /// `word-spacing` in px (`normal` = None). Inherited.
    pub word_spacing: Option<f32>,
    pub control_style: Option<std::sync::Arc<ControlStyle>>,
    /// Custom properties (`--*`), inherited per css-variables-1;
    /// `var()` references are substituted at computed-value time.
    pub custom: std::collections::HashMap<String, String>,
    /// `content` (only meaningful on pseudo-element styles).
    pub content: ContentValue,
    /// Repeat inline decorations at every line break (default: slice).
    pub clone_decoration: bool,
    /// `vertical-align` (inline-level boxes; not inherited).
    pub vertical_align: VerticalAlign,
    /// Keep the two independently cascaded components for subsequent resets.
    pub alignment_baseline: VerticalAlign,
    pub baseline_shift: VerticalAlign,
    // ---- flexbox ----
    /// `flex-direction`.
    pub flex_direction: FlexDirection,
    /// `flex-wrap`.
    pub flex_wrap: FlexWrap,
    /// `justify-content`.
    pub justify_content: Option<ContentDistribution>,
    /// `align-items`.
    pub align_items: Option<ItemAlign>,
    /// `align-self`.
    pub align_self: Option<ItemAlign>,
    /// `align-content`.
    pub align_content: Option<ItemAlign>,
    /// `gap` as (row, column).
    pub gap: (Length, Length),
    /// Visual order of a flex or grid item.
    pub order: i32,
    /// `flex-grow`.
    pub flex_grow: f32,
    /// `flex-shrink`.
    pub flex_shrink: f32,
    /// `flex-basis`.
    pub flex_basis: Length,
    // ---- grid ----
    /// `justify-items`.
    pub justify_items: Option<ItemAlign>,
    /// `justify-self`.
    pub justify_self: Option<ItemAlign>,
    /// `grid-template-columns`.
    pub grid_template_columns: Vec<TrackSize>,
    /// `grid-template-rows`.
    pub grid_template_rows: Vec<TrackSize>,
    /// `grid-auto-flow`.
    pub grid_auto_flow: GridFlow,
    /// `grid-auto-rows` (non-repeated track sizes).
    pub grid_auto_rows: Vec<TrackSize>,
    /// `grid-auto-columns` (non-repeated track sizes).
    pub grid_auto_columns: Vec<TrackSize>,
    /// `grid-column` as (start, end).
    pub grid_column: (LinePlacement, LinePlacement),
    /// `grid-row` as (start, end).
    pub grid_row: (LinePlacement, LinePlacement),
}

impl Default for ComputedStyle {
    fn default() -> Self {
        ComputedStyle {
            display: Display::Block,
            content_box: false,
            aspect_ratio: None,
            width: Length::Auto,
            intrinsic_width: None,
            height: Length::Auto,
            min_width: Length::ZERO,
            max_width: Length::Auto,
            min_height: Length::ZERO,
            max_height: Length::Auto,
            margin: Sides::new(Length::ZERO),
            padding: Sides::new(Length::ZERO),
            border_collapse: false,
            border_spacing: (Length::px(2.0), Length::px(2.0)),
            border_width: Sides::new(0.0),
            border_color: Sides::new(Color::BLACK),
            border_style: Sides::new(BorderStyle::Solid),
            border_radius: Corners::default(),
            border_radius_y: Corners::default(),
            radius_fraction: [Corners::default(); 2],
            overflow: Overflow::default(),
            position: Position::Static,
            float: Float::None,
            clear: Clear::None,
            inset: Sides::new(Length::Auto),
            z_index: None,
            transform_ops: Vec::new(),
            translate: None,
            rotate: None,
            scale: None,
            transform_origin: (Length::Percent(50.0), Length::Percent(50.0)),
            opacity: 1.0,
            filter: Vec::new(),
            backdrop_filter: Vec::new(),
            transitions: Vec::new(),
            animations: Vec::new(),
            box_shadow: Vec::new(),
            text_shadow: Vec::new(),
            fill: None,
            fill_opacity: None,
            fill_rule_evenodd: None,
            stroke: None,
            stroke_opacity: None,
            stroke_width: None,
            svg_attributes: Vec::new(),
            background: Color::TRANSPARENT,
            background_image: None,
            backgrounds: Backgrounds::default(),
            color: Color::BLACK,
            caret_color: None,
            font_size: 16.0,
            font_family: String::new(),
            font_weight: 400,
            line_height: None,
            text_align: TextAlign::Left,
            white_space: WhiteSpace::Normal,
            font_style: FontStyle::Normal,
            text_decoration: TextDecoration::default(),
            letter_spacing: None,
            word_spacing: None,
            control_style: None,
            custom: std::collections::HashMap::new(),
            content: ContentValue::Normal,
            clone_decoration: false,
            vertical_align: VerticalAlign::Baseline,
            alignment_baseline: VerticalAlign::Baseline,
            baseline_shift: VerticalAlign::Baseline,
            flex_direction: FlexDirection::default(),
            flex_wrap: FlexWrap::default(),
            justify_content: None,
            align_items: None,
            align_self: None,
            align_content: None,
            gap: (Length::ZERO, Length::ZERO),
            order: 0,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Length::Auto,
            justify_items: None,
            justify_self: None,
            grid_template_columns: Vec::new(),
            grid_template_rows: Vec::new(),
            grid_auto_flow: GridFlow::default(),
            grid_auto_rows: Vec::new(),
            grid_auto_columns: Vec::new(),
            grid_column: (LinePlacement::Auto, LinePlacement::Auto),
            grid_row: (LinePlacement::Auto, LinePlacement::Auto),
        }
    }
}

impl ComputedStyle {
    pub fn has_image(&self) -> bool {
        self.background_image.is_some()
            || self
                .backgrounds
                .images
                .iter()
                .any(|i| !matches!(i, BackgroundImage::None))
    }
    pub fn has_inline_fill(&self) -> bool {
        self.background.a > 0 || self.has_image()
    }

    /// Do the two styles agree on everything that affects GEOMETRY?
    /// The excluded fields are paint-only — they change the scene but
    /// never the layout tree, so a restyle producing only those
    /// differences can reuse the cached layout: `background`, `color`,
    /// `border_color`, the shadow lists, `opacity`, the SVG paint
    /// servers (`fill*`/`stroke*`), `text-decoration`, and
    /// `transform`/`transform-origin`
    /// (visual only in this engine — layout is unaffected).
    /// `transitions`/`animations` are animation inputs, not geometry;
    /// the caller compares the ANIMATED styles anyway.
    pub fn layout_eq(&self, other: &Self) -> bool {
        self.display == other.display
            && self.content_box == other.content_box
            && self.aspect_ratio == other.aspect_ratio
            && self.has_transform() == other.has_transform()
            && self.width == other.width
            && self.intrinsic_width == other.intrinsic_width
            && self.height == other.height
            && self.min_width == other.min_width
            && self.max_width == other.max_width
            && self.min_height == other.min_height
            && self.max_height == other.max_height
            && self.margin == other.margin
            && self.padding == other.padding
            && self.border_collapse == other.border_collapse
            && self.border_spacing == other.border_spacing
            && self.border_width == other.border_width
            && self.border_style == other.border_style
            && self.border_radius == other.border_radius
            && self.border_radius_y == other.border_radius_y
            && self.radius_fraction == other.radius_fraction
            && self.overflow == other.overflow
            && self.position == other.position
            && self.float == other.float
            && self.clear == other.clear
            && self.inset == other.inset
            && self.z_index == other.z_index
            && self.font_size == other.font_size
            && self.font_family == other.font_family
            && self.font_weight == other.font_weight
            && self.line_height == other.line_height
            && self.text_align == other.text_align
            && self.white_space == other.white_space
            && self.letter_spacing == other.letter_spacing
            && self.word_spacing == other.word_spacing
            && self.font_style == other.font_style
            && self.content == other.content
            && self.vertical_align == other.vertical_align
            && self.clone_decoration == other.clone_decoration
            && (self.display != Display::Inline
                || self.has_inline_fill() == other.has_inline_fill())
            && self.flex_direction == other.flex_direction
            && self.flex_wrap == other.flex_wrap
            && self.justify_content == other.justify_content
            && self.align_items == other.align_items
            && self.align_self == other.align_self
            && self.align_content == other.align_content
            && self.gap == other.gap
            && self.order == other.order
            && self.flex_grow == other.flex_grow
            && self.flex_shrink == other.flex_shrink
            && self.flex_basis == other.flex_basis
            && self.justify_items == other.justify_items
            && self.justify_self == other.justify_self
            && self.grid_template_columns == other.grid_template_columns
            && self.grid_template_rows == other.grid_template_rows
            && self.grid_auto_flow == other.grid_auto_flow
            && self.grid_auto_rows == other.grid_auto_rows
            && self.grid_auto_columns == other.grid_auto_columns
            && self.grid_column == other.grid_column
            && self.grid_row == other.grid_row
    }
}

impl ComputedStyle {
    /// The transition spec list (mutable, for the declaration parser).
    pub fn transitions_mut(&mut self) -> &mut Vec<TransitionSpec> {
        &mut self.transitions
    }

    /// The animation spec list (mutable, for the declaration parser).
    pub fn animations_mut(&mut self) -> &mut Vec<AnimationSpec> {
        &mut self.animations
    }

    /// Even an explicit identity transform establishes a containing block.
    pub fn has_transform(&self) -> bool {
        self.translate.is_some()
            || self.rotate.is_some()
            || self.scale.is_some()
            || !self.transform_ops.is_empty()
    }

    /// The composed transform matrix for a box of size (`w`, `h`),
    /// with the transform-origin sandwich applied by the caller.
    /// `None` when there is no transform.
    pub fn transform_matrix(&self, w: f32, h: f32) -> Option<Transform2D> {
        if !self.has_transform() {
            return None;
        }
        let mut matrix = transform_compose(&self.transform_ops, w, h);
        if let Some((x, y)) = self.scale {
            matrix = transform_mul([x, 0., 0., y, 0., 0.], matrix);
        }
        if let Some(angle) = self.rotate {
            let (s, c) = angle.sin_cos();
            matrix = transform_mul([c, s, -s, c, 0., 0.], matrix);
        }
        if let Some((x, y)) = &self.translate {
            matrix[4] += x.resolve(w, self.font_size, 0.);
            matrix[5] += y.resolve(h, self.font_size, 0.);
        }
        Some(matrix)
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Interpolation {
    #[default]
    Srgb,
    Linear,
    Oklab,
}

#[derive(Clone, PartialEq, Debug)]
pub enum BackgroundImage {
    None,
    Url(String),
    Gradient(Gradient),
}

#[derive(Clone, PartialEq, Debug)]
pub enum BackgroundSize {
    Cover,
    Contain,
    Explicit([Length; 2]),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum BackgroundBox {
    Border,
    Padding,
    Content,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Repeat {
    Repeat,
    NoRepeat,
    Round,
    Space,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Attachment {
    Scroll,
    Local,
    Fixed,
}

/// Each longhand cycles independently over the image list.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Backgrounds {
    pub images: Vec<BackgroundImage>,
    pub positions: [Vec<(bool, Length)>; 2],
    pub sizes: Vec<BackgroundSize>,
    pub repeats: Vec<[Repeat; 2]>,
    pub origins: Vec<BackgroundBox>,
    pub clips: Vec<BackgroundBox>,
    pub attachments: Vec<Attachment>,
}

impl Gradient {
    /// CSS stop fixup must occur after the gradient line length is known.
    pub fn offsets(&self, length: f32) -> Vec<f32> {
        let mut offsets: Vec<_> = self
            .stops
            .iter()
            .map(|s| s.offset + s.px / length.max(f32::EPSILON))
            .collect();
        let mut prev = 0;
        for i in 1..offsets.len() {
            if self.stops[i].implicit && i + 1 < offsets.len() {
                continue;
            }
            offsets[i] = offsets[i].max(offsets[prev]);
            for j in prev + 1..i {
                offsets[j] = offsets[prev]
                    + (offsets[i] - offsets[prev]) * (j - prev) as f32 / (i - prev) as f32;
            }
            prev = i;
        }
        offsets
    }
}
