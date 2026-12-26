//! Text shaping and line breaking via cosmic-text (layout only — no
//! rasterization; paint re-shapes run content per line).
//!
//! Supports rich (multi-span) text: a paragraph's spans (the source
//! text nodes of an inline flow, each with its own font) shape
//! together, so text wraps across element boundaries on shared lines.
//! Runs record which span they came from, and offsets are span-local.

use std::cell::RefCell;

use cosmic_text::{Align, Attrs, Buffer as TextBuffer, Family, FontSystem, Metrics, Weight};
use style_core::{FontSpec, TextAlign};

thread_local! {
    static FONT_SYSTEM: RefCell<Option<FontSystem>> = const { RefCell::new(None) };
}

fn with_font_system<R>(f: impl FnOnce(&mut FontSystem) -> R) -> R {
    FONT_SYSTEM.with(|fs| {
        let mut fs = fs.borrow_mut();
        if fs.is_none() {
            *fs = Some(FontSystem::new());
        }
        f(fs.as_mut().unwrap())
    })
}

thread_local! {
    /// Registered (`@font-face` / embedder-provided) font bytes,
    /// deduped by content hash. The value is the face's alias name
    /// when it came from a descriptor (`ff-{family}-w{weight}-i{italic}`),
    /// else the empty string.
    static REGISTERED_FONTS: RefCell<HashMap<u64, String>> = RefCell::new(HashMap::new());
    /// Leaked alias strings, one per unique name (bounded: the set
    /// of @font-face aliases actually used in styles).
    static LEAKED: RefCell<std::collections::HashSet<&'static str>> =
        RefCell::new(std::collections::HashSet::new());
}

/// Register font bytes with the thread's fontdb (idempotent). With
/// `alias`, the face is ALSO findable under the alias name — the
/// `@font-face` descriptor form (`ff-Family-w700-i1`).
pub fn provide_font(bytes: &[u8], alias: Option<&str>) {
    let key = {
        let mut h = DefaultHasher::new();
        bytes.hash(&mut h);
        h.finish()
    };
    REGISTERED_FONTS.with(|rf| {
        if rf.borrow().contains_key(&key) {
            return;
        }
        with_font_system(|fs| {
            let ids = fs.db_mut().load_font_source(fontdb_source(bytes));
            // The descriptor alias becomes a family of its own
            // (clone the face entry so the real family stays too).
            if let Some(alias) = alias {
                for id in ids {
                    if let Some(info) = fs.db().face(id).cloned() {
                        let mut aliased = info;
                        aliased
                            .families
                            .push((alias.to_string(), fontdb_language()));
                        fs.db_mut().push_face_info(aliased);
                    }
                }
            }
        });
        rf.borrow_mut().insert(key, alias.unwrap_or("").to_string());
    });
}

/// Is `name` a registered `@font-face` alias?
fn registered_alias(name: &str) -> bool {
    REGISTERED_FONTS.with(|rf| rf.borrow().values().any(|a| a == name))
}

fn fontdb_language() -> fontdb::Language {
    fontdb::Language::English_UnitedStates
}

fn fontdb_source(bytes: &[u8]) -> fontdb::Source {
    fontdb::Source::Binary(std::sync::Arc::new(bytes.to_vec()))
}

/// Intern a string for cosmic's borrowed `Family::Name`.
fn leak_once(s: String) -> &'static str {
    LEAKED.with(|l| {
        let mut l = l.borrow_mut();
        if let Some(&existing) = l.get(s.as_str()) {
            return existing;
        }
        let leaked: &'static str = Box::leak(s.into_boxed_str());
        l.insert(leaked);
        leaked
    })
}

// ---- shape cache -------------------------------------------------------------
//
// Shaping dominates relayouts, and most relayouts (a `:hover` flip, a
// scroll step, a caret blink) reshape the very same texts at the very
// same widths. Cache `ShapedText` by a hash of everything that
// determines it: span texts + fonts + sizes, the wrap width, and the
// alignment. u64 keys: a collision is a wrong-frame risk of ~2^-64
// per lookup, accepted (the same tradeoff as content-addressed glyph
// caches).

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

thread_local! {
    static SHAPE_CACHE: RefCell<HashMap<u64, ShapedText>> = RefCell::new(HashMap::new());
}

/// Bound memory: clear wholesale rather than tracking recency (the
/// working set between two cache states is far below the cap).
const SHAPE_CACHE_CAP: usize = 4096;

fn cache_get(key: u64) -> Option<ShapedText> {
    SHAPE_CACHE.with(|c| c.borrow().get(&key).cloned())
}

fn cache_put(key: u64, shaped: &ShapedText) {
    SHAPE_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= SHAPE_CACHE_CAP {
            c.clear();
        }
        c.insert(key, shaped.clone());
    });
}

/// Resolve a CSS font-family stack to the first family the fontdb
/// actually has (generic families map directly, per css-fonts-4).
/// Resolution is per run, cached per stack — per-glyph fallback is a
/// documented deviation.
pub fn resolve_family<'a>(fs: &mut FontSystem, stack: &'a str) -> Family<'a> {
    resolve_family_styled(fs, stack, 400, false)
}

/// Resolve a CSS font-family stack for a given weight/italic,
/// preferring registered `@font-face` aliases (descriptor-exact
/// match, then any weight, then the plain name), then installed
/// families, then the generic fallback.
pub fn resolve_family_styled<'a>(
    fs: &mut FontSystem,
    stack: &'a str,
    weight: u16,
    italic: bool,
) -> Family<'a> {
    for part in stack.split(',') {
        let name = part.trim().trim_matches(|c| c == '"' || c == '\'');
        if name.is_empty() {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        let generic = match lower.as_str() {
            "serif" => Some(Family::Serif),
            "sans-serif" | "system-ui" => Some(Family::SansSerif),
            "monospace" => Some(Family::Monospace),
            "cursive" => Some(Family::Cursive),
            "fantasy" => Some(Family::Fantasy),
            _ => None,
        };
        if let Some(g) = generic {
            return g;
        }
        // Registered @font-face aliases, most specific first.
        for alias in [
            format!("ff-{name}-w{weight}-i{}", italic as u8),
            format!("ff-{name}-w400-i{}", italic as u8),
            format!("ff-{name}-w{weight}-i0"),
            format!("ff-{name}-w400-i0"),
        ] {
            if registered_alias(&alias) {
                return Family::Name(leak_once(alias));
            }
        }
        let found = fs.db().faces().any(|f| {
            f.families
                .iter()
                .any(|(fam, _)| fam.eq_ignore_ascii_case(name))
        });
        if found {
            return Family::Name(name);
        }
    }
    Family::SansSerif
}

fn hash_font(h: &mut DefaultHasher, font: &FontSpec) {
    font.family.hash(h);
    font.weight.hash(h);
    font.line_height.map(f32::to_bits).hash(h);
    font.italic.hash(h);
    font.letter_spacing.to_bits().hash(h);
    font.word_spacing.to_bits().hash(h);
}

fn hash_vshift(h: &mut DefaultHasher, vshift: &VShift) {
    match vshift {
        VShift::Fixed(v) => {
            0u8.hash(h);
            v.to_bits().hash(h);
        }
        VShift::Sub => 1u8.hash(h),
        VShift::Super => 2u8.hash(h),
        VShift::Middle => 3u8.hash(h),
        VShift::TextTop => 4u8.hash(h),
        VShift::TextBottom => 5u8.hash(h),
        VShift::Top => 6u8.hash(h),
        VShift::Bottom => 7u8.hash(h),
    }
}

/// A horizontally-contiguous shaped run inside a line, from one span.
#[derive(Clone, Debug)]
pub struct ShapedRun {
    pub x: f32,
    pub width: f32,
    pub content: String,
    /// Which input span this run came from.
    pub span: usize,
    /// Char offset of the run's content within its span's text.
    pub start: usize,
    /// X of each char boundary, in line coordinates (the same space
    /// as `x`). `carets.len() == content.chars().count() + 1`,
    /// monotonic non-decreasing (LTR assumption).
    pub carets: Vec<f32>,
    /// The run font's ascent/descent at the run's size (for baseline
    /// alignment and `vertical-align`).
    pub ascent: f32,
    pub descent: f32,
    /// Vertical-align shift, resolved: positive = raised above the
    /// line's baseline.
    pub vshift: f32,
    /// Set when this "run" is an atomic inline box (inline-block,
    /// replaced element): the index into the paragraph's atom table.
    /// Atoms have empty `content`/`carets`; `ascent` is their height.
    pub atom: Option<usize>,
}

/// One line of wrapped text.
#[derive(Clone, Debug)]
pub struct ShapedLine {
    pub fragments: Vec<InlineFragment>,
    pub advance: f32,
    /// Baseline Y relative to the text block's top.
    pub baseline: f32,
    /// Line box height.
    pub height: f32,
    pub runs: Vec<ShapedRun>,
}

/// The ascent/descent of a glyph's font at its size (positive
/// descent = below the baseline). Falls back to an 80/20 split.
fn font_metrics(fs: &mut FontSystem, g: &cosmic_text::LayoutGlyph) -> (f32, f32) {
    let m = fs.get_font(g.font_id).map(|f| {
        let face = f.rustybuzz();
        let upem = face.units_per_em() as f32;
        if upem <= 0.0 {
            return (g.font_size * 0.8, g.font_size * 0.2);
        }
        (
            g.font_size * face.ascender() as f32 / upem,
            g.font_size * (-face.descender()) as f32 / upem,
        )
    });
    m.unwrap_or((g.font_size * 0.8, g.font_size * 0.2))
}

/// Build one run from a contiguous, same-span glyph group:
/// concatenated content, span-local char offset, caret positions.
fn build_run(
    fs: &mut FontSystem,
    spans: &[RichSpan],
    span_starts: &[usize],
    glyphs: &[&cosmic_text::LayoutGlyph],
    vshift: f32,
    // Byte offset of the glyphs' buffer line in the concatenated
    // text (glyph offsets are buffer-line-relative).
    base: usize,
) -> ShapedRun {
    let first = glyphs[0];
    let last = glyphs[glyphs.len() - 1];
    let span = span_of(span_starts, first.start + base);
    let span_text = spans[span].text;
    let span_start = span_starts[span];
    let mut content = String::new();
    for g in glyphs {
        content.push_str(&span_text[g.start + base - span_start..g.end + base - span_start]);
    }
    let start = span_text[..first.start + base - span_start].chars().count();
    let mut carets = Vec::with_capacity(content.chars().count() + 1);
    for (b, _) in content.char_indices() {
        carets.push(boundary_x(glyphs, first.start + b));
    }
    carets.push(boundary_x(glyphs, first.start + content.len()));
    let (ascent, descent) = font_metrics(fs, first);
    ShapedRun {
        x: first.x,
        width: last.x + last.w - first.x,
        content,
        span,
        start,
        carets,
        ascent,
        descent,
        vshift,
        atom: None,
    }
}

/// Which span a global byte offset falls into (empty spans can never
/// own a glyph — a later span with the same start wins).
fn span_of(span_starts: &[usize], byte: usize) -> usize {
    let mut idx = 0;
    for (i, &s) in span_starts.iter().enumerate() {
        if s <= byte {
            idx = i;
        } else {
            break;
        }
    }
    idx
}

/// X of the char boundary at absolute byte offset `b`: exact at glyph
/// edges; linearly interpolated inside a multi-char glyph (cluster).
fn boundary_x(glyphs: &[&cosmic_text::LayoutGlyph], b: usize) -> f32 {
    for g in glyphs {
        if b == g.start {
            return g.x;
        }
        if b > g.start && b <= g.end {
            let span = (g.end - g.start).max(1) as f32;
            return g.x + g.w * ((b - g.start) as f32 / span);
        }
    }
    glyphs.last().map_or(0.0, |g| g.x + g.w)
}

/// The result of shaping a text node.
#[derive(Clone, Debug)]
pub struct ShapedText {
    /// Total block height (all lines).
    pub height: f32,
    pub lines: Vec<ShapedLine>,
}

/// A text span with its own font: one source text node's contribution
/// to a paragraph (inline flow).
pub struct RichSpan<'a> {
    pub text: &'a str,
    pub font: FontSpec,
    pub size: f32,
}

/// Shape a paragraph of styled spans. When `width` is `Some`, lines
/// wrap at that width; `None` lays out a single line. Alignment
/// positions runs within `width` (layout-time only).
pub fn shape_rich(spans: &[RichSpan], width: Option<f32>, align: TextAlign) -> ShapedText {
    shape_rich_with_strut(spans, width, align, (16.0, 19.2))
}

/// Shape rich text while including the container's CSS strut in each line.
/// `strut` contains the container font size and used line-height.
pub fn shape_rich_with_strut(
    spans: &[RichSpan],
    width: Option<f32>,
    align: TextAlign,
    strut: (f32, f32),
) -> ShapedText {
    let mut h = DefaultHasher::new();
    0u8.hash(&mut h);
    for sp in spans {
        sp.text.hash(&mut h);
        hash_font(&mut h, &sp.font);
        sp.size.to_bits().hash(&mut h);
    }
    width.map(f32::to_bits).hash(&mut h);
    (align as u8).hash(&mut h);
    strut.0.to_bits().hash(&mut h);
    strut.1.to_bits().hash(&mut h);
    let key = h.finish();
    if let Some(hit) = cache_get(key) {
        return hit;
    }
    let shaped = shape_rich_uncached(spans, width, align, strut);
    cache_put(key, &shaped);
    shaped
}

fn shape_rich_uncached(
    spans: &[RichSpan],
    width: Option<f32>,
    align: TextAlign,
    strut: (f32, f32),
) -> ShapedText {
    with_font_system(|fs| {
        // Buffer metrics: the largest span's, so its line height
        // bounds the rest; per-span metrics override per glyph.
        let (buffer_size, buffer_lh) = spans.iter().fold((16.0f32, 19.2f32), |(s, lh), sp| {
            (
                s.max(sp.size),
                lh.max(sp.font.line_height.unwrap_or(sp.size * 1.2)),
            )
        });
        let mut buffer = TextBuffer::new(fs, Metrics::new(buffer_size, buffer_lh));
        if width == Some(0.0) {
            // At min-content width, keep unbreakable words intact.
            buffer.set_wrap(fs, cosmic_text::Wrap::Word);
        }
        buffer.set_size(fs, width, None);
        let cosmic_spans: Vec<(&str, Attrs)> = spans
            .iter()
            .map(|sp| {
                let mut a = Attrs::new().weight(Weight(sp.font.weight));
                if sp.font.italic {
                    a = a.style(cosmic_text::Style::Italic);
                }
                if !sp.font.family.is_empty() {
                    a = a.family(resolve_family_styled(
                        fs,
                        &sp.font.family,
                        sp.font.weight,
                        sp.font.italic,
                    ));
                }
                a.metrics_opt = Some(
                    Metrics::new(sp.size, sp.font.line_height.unwrap_or(sp.size * 1.2)).into(),
                );
                (sp.text, a)
            })
            .collect();
        buffer.set_rich_text(
            fs,
            cosmic_spans,
            Attrs::new(),
            cosmic_text::Shaping::Advanced,
        );
        match align {
            TextAlign::Left => {}
            TextAlign::Center => {
                for line in &mut buffer.lines {
                    line.set_align(Some(Align::Center));
                }
            }
            TextAlign::Right => {
                for line in &mut buffer.lines {
                    line.set_align(Some(Align::Right));
                }
            }
            TextAlign::Justify => {
                for line in &mut buffer.lines {
                    line.set_align(Some(Align::Justified));
                }
            }
        }
        buffer.shape_until_scroll(fs, false);

        // Span byte ranges in the concatenated text.
        let mut span_starts = Vec::with_capacity(spans.len());
        {
            let mut byte = 0;
            for sp in spans {
                span_starts.push(byte);
                byte += sp.text.len();
            }
        }

        let mut lines = Vec::new();
        // Glyph offsets are relative to their BUFFER LINE (hard
        // segments split at newlines); iterate the buffer lines so
        // each layout line's runs map back to the concatenated text
        // through the running `base` offset. Baselines replicate
        // cosmic's LayoutRunIterator: line_top accumulates line
        // heights, the baseline centers the glyphs in the line.
        let mut base = 0usize;
        let mut line_top = 0.0f32;
        for buffer_line in &buffer.lines {
            let layouts: &[cosmic_text::LayoutLine] =
                buffer_line.layout_opt().as_deref().unwrap_or(&[]);
            for line in layouts {
                let line_height = line.line_height_opt.unwrap_or(buffer_lh);
                let glyph_height = line.max_ascent + line.max_descent;
                let baseline = line_top + (line_height - glyph_height) / 2.0 + line.max_ascent;
                line_top += line_height;
                let mut runs: Vec<ShapedRun> = Vec::new();
                // Group consecutive same-span glyphs into runs; glyph
                // start/end are byte offsets into the concatenated text.
                let mut group: Vec<&cosmic_text::LayoutGlyph> = Vec::new();
                for glyph in &line.glyphs {
                    let contiguous = group.last().is_some_and(|g| {
                        (g.x + g.w - glyph.x).abs() < 0.5
                            && span_of(&span_starts, g.start + base)
                                == span_of(&span_starts, glyph.start + base)
                    });
                    if !contiguous && !group.is_empty() {
                        runs.push(build_run(fs, spans, &span_starts, &group, 0.0, base));
                        group.clear();
                    }
                    group.push(glyph);
                }
                if !group.is_empty() {
                    runs.push(build_run(fs, spans, &span_starts, &group, 0.0, base));
                }
                lines.push(ShapedLine {
                    fragments: Vec::new(),
                    advance: 0.,
                    baseline,
                    height: line_height,
                    runs,
                });
            }
            base += buffer_line.text().len() + buffer_line.ending().as_str().len();
        }
        if lines.is_empty() {
            lines.push(ShapedLine {
                fragments: Vec::new(),
                advance: 0.,
                baseline: buffer_size,
                height: buffer_lh,
                runs: Vec::new(),
            });
        }
        apply_strut(&mut lines, strut);
        let height = lines.iter().map(|l| l.height).sum();
        ShapedText { height, lines }
    })
}

/// Enlarge each shaped line to contain the container's CSS strut while
/// preserving the child baseline and descent where they are larger.
fn apply_strut(lines: &mut [ShapedLine], (font_size, line_height): (f32, f32)) {
    let leading = (line_height - font_size) * 0.5;
    let strut_ascent = (font_size * 0.8 + leading).max(0.0);
    let strut_descent = (font_size * 0.2 + leading).max(0.0);
    let mut old_top = 0.0;
    let mut new_top = 0.0;
    for line in lines {
        let old_height = line.height;
        let child_baseline = (line.baseline - old_top).max(0.0);
        let child_descent = (old_height - child_baseline).max(0.0);
        let baseline = child_baseline.max(strut_ascent);
        let height = baseline + child_descent.max(strut_descent);
        line.baseline = new_top + baseline;
        line.height = height;
        old_top += old_height;
        new_top += height;
    }
}

/// Shape `text` per `font` — the single-span case of [`shape_rich`].
pub fn shape_text(
    text: &str,
    font_size: f32,
    width: Option<f32>,
    font: &FontSpec,
    align: TextAlign,
) -> ShapedText {
    shape_rich(
        &[RichSpan {
            text,
            font: font.clone(),
            size: font_size,
        }],
        width,
        align,
    )
}

// ---- flow shaping: mixed text + atomic inline boxes --------------------------
//
// `shape_flow` lays out an inline flow containing more than plain
// text: atomic inline boxes (inline-block, replaced elements) and
// zero-content glue (the horizontal padding/border/margin of inline
// elements), with per-item vertical-align. Unlike `shape_rich` it
// breaks lines itself (greedy, at whitespace break opportunities), so
// atomics and glue participate in wrapping.
//
// Model per line: every item sits on the line's shared baseline,
// shifted up by its resolved vertical shift. The line's baseline is
// the maximum over items of (baseline offset + shift); its height
// grows to fit the deepest descent below it.

/// A vertical-align value that needs only the item's own metrics (or
/// the line) — resolved to a shift (up positive) inside `shape_flow`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VShift {
    /// `baseline` (0) or a resolved length.
    Fixed(f32),
    Sub,
    Super,
    Middle,
    TextTop,
    TextBottom,
    /// Align with the line box's top / bottom edge.
    Top,
    Bottom,
}

/// Horizontal advances include margins. Only the border box is painted.
#[derive(Clone, Copy, Debug)]
pub struct InlineEdges {
    pub span: usize,
    pub left: f32,
    pub right: f32,
    pub repeat: bool,
}

#[derive(Clone, Debug)]
pub struct InlineFragment {
    pub span: usize,
    pub x: f32,
    pub end: f32,
    pub left: bool,
    pub right: bool,
    pub shift: f32,
    pub ascent_fraction: f32,
}

/// One item of an inline flow.
pub enum FlowItem<'a> {
    Break,
    Open(InlineEdges),
    Close,
    /// A text span (one source text node's contribution), breakable
    /// at whitespace.
    Text {
        span: usize,
        text: &'a str,
        font: FontSpec,
        size: f32,
        vshift: VShift,
        wrap: bool,
    },
    /// Unbreakable zero-content spacing (inline box horizontal
    /// padding/border/margin). No runs are emitted for glue.
    Glue {
        width: f32,
    },
    /// An atomic inline box (inline-block, replaced element). Its
    /// horizontal margins are separate glue items (layout emits
    /// them). The baseline is measured from the top of the box.
    Atom {
        width: f32,
        height: f32,
        baseline: f32,
        margin_top: f32,
        margin_bottom: f32,
        atom: usize,
        vshift: VShift,
    },
}

struct PieceBox {
    edges: InlineEdges,
    first: bool,
    last: bool,
}

impl Piece {
    fn advance(&self, start: bool, end: bool) -> f32 {
        let mut width = self.width;
        for b in &self.boxes {
            if b.first || (start && b.edges.repeat) {
                width += b.edges.left;
            }
            if b.last || (end && b.edges.repeat) {
                width += b.edges.right;
            }
        }
        width
    }
}

/// A breakable piece of one item (a word with its trailing spaces),
/// or a whole glue/atom item.
#[derive(Default)]
struct Piece {
    hard_break: bool,
    // Inner to outer, with boundaries attached to the adjacent content
    // so a break can never strand a border on a line by itself.
    boxes: Vec<PieceBox>,
    /// Width as laid out; text pieces include trailing whitespace.
    width: f32,
    /// Trailing / leading whitespace width (text pieces).
    trailing_ws: f32,
    leading_ws: f32,
    /// Whether this piece contributes CSS soft-wrap opportunities.
    can_wrap: bool,
    /// First-glyph x within the piece's own buffer (text only).
    origin_x: f32,
    /// None for glue (spacing only).
    run: Option<PieceRun>,
}

struct PieceRun {
    span: usize,
    content: String,
    /// Char offset of `content` within the span's text.
    start: usize,
    /// Caret x's in the piece buffer's coordinates.
    carets: Vec<f32>,
    /// Font size in px (sub/super shifts scale with it).
    size: f32,
    ascent: f32,
    descent: f32,
    /// The span's leaded line height (font's `line-height` or 1.2×).
    line_height: f32,
    /// Distance from the piece's leaded-box top to its baseline.
    baseline: f32,
    /// Box height for the line-height math (atoms: box height).
    height: f32,
    vshift: VShift,
    /// Atom index when the piece is an atomic box.
    atom: Option<usize>,
}

fn is_css_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{000c}')
}

/// Split a shaped text item's glyphs into pieces at whitespace break
/// opportunities (a piece ends after its trailing whitespace).
fn text_pieces(
    fs: &mut FontSystem,
    span: usize,
    text: &str,
    font: &FontSpec,
    size: f32,
    vshift: VShift,
    wrap: bool,
) -> Vec<Piece> {
    let line_height = font.line_height.unwrap_or(size * 1.2);
    let mut attrs = Attrs::new().weight(Weight(font.weight));
    if !font.family.is_empty() {
        attrs = attrs.family(Family::Name(&font.family));
    }
    attrs.metrics_opt = Some(Metrics::new(size, line_height).into());
    let mut buffer = TextBuffer::new(fs, Metrics::new(size, line_height));
    buffer.set_size(fs, None, None);
    buffer.set_rich_text(
        fs,
        [(text, attrs)],
        Attrs::new(),
        cosmic_text::Shaping::Advanced,
    );
    buffer.shape_until_scroll(fs, false);
    let glyphs: Vec<&cosmic_text::LayoutGlyph> =
        buffer.layout_runs().flat_map(|l| l.glyphs.iter()).collect();
    if glyphs.is_empty() {
        return Vec::new();
    }

    let is_space =
        |g: &cosmic_text::LayoutGlyph| text[g.start..g.end].chars().all(is_css_whitespace);
    let mut pieces = Vec::new();
    let mut chunk: Vec<&cosmic_text::LayoutGlyph> = Vec::new();
    let flush = |fs: &mut FontSystem,
                 chunk: &mut Vec<&cosmic_text::LayoutGlyph>,
                 pieces: &mut Vec<Piece>| {
        if chunk.is_empty() {
            return;
        }
        let first = chunk[0];
        let last = chunk[chunk.len() - 1];
        let mut content = String::new();
        for g in chunk.iter() {
            content.push_str(&text[g.start..g.end]);
        }
        let start = text[..first.start].chars().count();
        let mut carets = Vec::with_capacity(content.chars().count() + 1);
        for (b, _) in content.char_indices() {
            carets.push(boundary_x(chunk, first.start + b));
        }
        carets.push(boundary_x(chunk, first.start + content.len()));
        // letter-spacing advances every char; word-spacing advances
        // whitespace. Carets shift by everything before them.
        let ls = font.letter_spacing;
        let ws = font.word_spacing;
        let mut extra = 0.0;
        if ls != 0.0 || ws != 0.0 {
            let mut ws_before = 0usize;
            for (i, c) in content.chars().enumerate() {
                carets[i] += i as f32 * ls + ws_before as f32 * ws;
                if is_css_whitespace(c) {
                    ws_before += 1;
                }
            }
            let n = content.chars().count();
            carets[n] += n as f32 * ls + ws_before as f32 * ws;
            extra = n as f32 * ls + ws_before as f32 * ws;
        }
        let (ascent, descent) = font_metrics(fs, first);
        // Leading/trailing whitespace widths (with their spacing).
        let per_ws = font.letter_spacing + font.word_spacing;
        let n_lead = chunk.iter().take_while(|g| is_space(g)).count();
        let n_trail = chunk.iter().rev().take_while(|g| is_space(g)).count();
        let leading_ws: f32 = chunk
            .iter()
            .take_while(|g| is_space(g))
            .map(|g| g.w)
            .sum::<f32>()
            + n_lead as f32 * per_ws;
        let trailing_ws: f32 = chunk
            .iter()
            .rev()
            .take_while(|g| is_space(g))
            .map(|g| g.w)
            .sum::<f32>()
            + n_trail as f32 * per_ws;
        let baseline = (line_height - (ascent + descent)) / 2.0 + ascent;
        pieces.push(Piece {
            hard_break: false,
            boxes: Vec::new(),
            width: last.x + last.w - first.x + extra,
            trailing_ws,
            leading_ws,
            can_wrap: wrap,
            origin_x: first.x,
            run: Some(PieceRun {
                span,
                content,
                start,
                carets,
                size,
                ascent,
                descent,
                line_height,
                baseline,
                height: line_height,
                vshift,
                atom: None,
            }),
        });
        chunk.clear();
    };
    for g in glyphs {
        chunk.push(g);
        if wrap && is_space(g) {
            // A break opportunity follows CSS document whitespace.
            flush(fs, &mut chunk, &mut pieces);
        }
    }
    flush(fs, &mut chunk, &mut pieces);
    pieces
}

/// Resolve the shift for values computable from the item's own
/// metrics plus the line's base font. `Top`/`Bottom` stay unresolved
/// (they need the final line box). Returns `None` for those.
fn resolve_vshift(v: VShift, run: &PieceRun, base: (f32, f32, f32)) -> Option<f32> {
    let (base_size, base_asc, base_desc) = base;
    match v {
        VShift::Fixed(v) => Some(v),
        VShift::Sub => Some(-0.2 * run.size),
        VShift::Super => Some(0.33 * run.size),
        VShift::Middle => {
            // Midpoint of the item's extent at the base font's
            // x-height center (≈ 0.25em above the baseline).
            Some(0.25 * base_size - (run.ascent - run.descent) / 2.0)
        }
        VShift::TextTop => Some(base_asc - run.ascent),
        VShift::TextBottom => Some(run.descent - base_desc),
        VShift::Top | VShift::Bottom => None,
    }
}

/// Lay out an inline flow of text, glue, and atomic boxes into lines.
/// `width: None` lays out a single unwrapped line (max-content).
pub fn shape_flow(items: &[FlowItem], width: Option<f32>, align: TextAlign) -> ShapedText {
    shape_flow_with_strut(items, width, align, (16.0, 19.2))
}

/// Shape mixed inline content with the container's CSS strut.
pub fn shape_flow_with_strut(
    items: &[FlowItem],
    width: Option<f32>,
    align: TextAlign,
    strut: (f32, f32),
) -> ShapedText {
    shape_flow_with_line_widths(items, width, align, strut, &[])
}

/// Shape mixed inline content with a separate available interval for
/// each line. The pair is the line's left offset and available width,
/// used by float exclusions in the surrounding block formatting context.
pub fn shape_flow_with_line_widths(
    items: &[FlowItem],
    width: Option<f32>,
    align: TextAlign,
    strut: (f32, f32),
    line_widths: &[(f32, f32)],
) -> ShapedText {
    let mut h = DefaultHasher::new();
    1u8.hash(&mut h);
    for item in items {
        match item {
            FlowItem::Text {
                span,
                text,
                font,
                size,
                vshift,
                wrap,
            } => {
                0u8.hash(&mut h);
                span.hash(&mut h);
                text.hash(&mut h);
                hash_font(&mut h, font);
                size.to_bits().hash(&mut h);
                hash_vshift(&mut h, vshift);
                wrap.hash(&mut h);
            }
            FlowItem::Open(e) => {
                3u8.hash(&mut h);
                e.span.hash(&mut h);
                e.left.to_bits().hash(&mut h);
                e.right.to_bits().hash(&mut h);
                e.repeat.hash(&mut h);
            }
            FlowItem::Break => 5u8.hash(&mut h),
            FlowItem::Close => 4u8.hash(&mut h),
            FlowItem::Glue { width } => {
                1u8.hash(&mut h);
                width.to_bits().hash(&mut h);
            }
            FlowItem::Atom {
                width,
                height,
                baseline,
                margin_top,
                margin_bottom,
                atom,
                vshift,
            } => {
                2u8.hash(&mut h);
                width.to_bits().hash(&mut h);
                height.to_bits().hash(&mut h);
                baseline.to_bits().hash(&mut h);
                margin_top.to_bits().hash(&mut h);
                margin_bottom.to_bits().hash(&mut h);
                atom.hash(&mut h);
                hash_vshift(&mut h, vshift);
            }
        }
    }
    width.map(f32::to_bits).hash(&mut h);
    for (left, available) in line_widths {
        left.to_bits().hash(&mut h);
        available.to_bits().hash(&mut h);
    }
    (align as u8).hash(&mut h);
    strut.0.to_bits().hash(&mut h);
    strut.1.to_bits().hash(&mut h);
    let key = h.finish();
    if let Some(hit) = cache_get(key) {
        return hit;
    }
    let shaped = shape_flow_uncached(items, width, align, strut, line_widths);
    cache_put(key, &shaped);
    shaped
}

fn shape_flow_uncached(
    items: &[FlowItem],
    width: Option<f32>,
    align: TextAlign,
    strut: (f32, f32),
    line_widths: &[(f32, f32)],
) -> ShapedText {
    with_font_system(|fs| {
        let (strut_size, strut_line_height) = strut;
        let strut_leading = (strut_line_height - strut_size) * 0.5;
        let strut_ascent = (strut_size * 0.8 + strut_leading).max(0.0);
        let strut_descent = (strut_size * 0.2 + strut_leading).max(0.0);
        let mut open = Vec::new();
        // Flatten items into pieces.
        let mut pieces: Vec<Piece> = Vec::new();
        // The container is the vertical-align reference even on atom-only
        // lines, and its strut is the minimum line ascent and descent.
        let base = (strut_size, strut_ascent, strut_descent);
        for item in items {
            match item {
                FlowItem::Text {
                    span,
                    text,
                    font,
                    size,
                    vshift,
                    wrap,
                } => {
                    let mut offset = 0;
                    for part in text.split_inclusive('\n') {
                        let chunk = part.trim_end_matches('\n');
                        let mut words = text_pieces(fs, *span, chunk, font, *size, *vshift, *wrap);
                        if offset != 0 {
                            for run in words.iter_mut().filter_map(|p| p.run.as_mut()) {
                                run.start += offset;
                            }
                        }
                        pieces.extend(words);
                        if part.ends_with('\n') {
                            pieces.push(Piece {
                                hard_break: true,
                                ..Default::default()
                            });
                            offset += part.chars().count();
                        }
                    }
                }
                FlowItem::Break => pieces.push(Piece {
                    hard_break: true,
                    ..Default::default()
                }),
                FlowItem::Open(edges) => open.push((pieces.len(), *edges)),
                FlowItem::Close => {
                    let (start, edges) = open.pop().expect("paired inline boundaries");
                    if start == pieces.len() {
                        pieces.push(Piece::default());
                    }
                    let last = pieces.len() - start - 1;
                    for (i, p) in pieces[start..].iter_mut().enumerate() {
                        p.boxes.push(PieceBox {
                            edges,
                            first: i == 0,
                            last: i == last,
                        });
                    }
                }
                FlowItem::Glue { width } => {
                    pieces.push(Piece {
                        hard_break: false,
                        boxes: Vec::new(),
                        width: *width,
                        trailing_ws: 0.0,
                        leading_ws: 0.0,
                        can_wrap: false,
                        origin_x: 0.0,
                        run: None,
                    });
                }
                FlowItem::Atom {
                    width,
                    height,
                    baseline,
                    margin_top,
                    margin_bottom,
                    atom,
                    vshift,
                } => {
                    // Vertical margins belong to the atomic inline's
                    // margin box for line metrics; placement still uses
                    // the border-box baseline (`ascent`).
                    pieces.push(Piece {
                        hard_break: false,
                        boxes: Vec::new(),
                        width: *width,
                        trailing_ws: 0.0,
                        leading_ws: 0.0,
                        can_wrap: false,
                        origin_x: 0.0,
                        run: Some(PieceRun {
                            span: usize::MAX, // atoms don't map to text spans
                            content: String::new(),
                            start: 0,
                            carets: Vec::new(),
                            size: *height,
                            ascent: *baseline,
                            descent: *height - *baseline,
                            line_height: *height,
                            baseline: *margin_top + *baseline,
                            height: *margin_top + *height + *margin_bottom,
                            vshift: *vshift,
                            atom: Some(*atom),
                        }),
                    });
                }
            }
        }
        // Greedy line breaking at whitespace opportunities: a break
        // before a piece is allowed iff the previous piece ended in
        // whitespace or the piece itself starts with it.
        let fallback_avail = width.unwrap_or(f32::MAX);
        let line_avail = |index: usize| {
            line_widths
                .get(index)
                .map_or(fallback_avail, |(_, available)| *available)
        };
        let mut lines: Vec<Vec<Piece>> = Vec::new();
        let mut line: Vec<Piece> = Vec::new();
        let mut x = 0.0f32;
        let mut prev_trailing_ws = 0.0f32;
        let mut prev_atom = false;
        for piece in pieces {
            let is_atom = piece.run.as_ref().is_some_and(|r| r.atom.is_some());
            if piece.hard_break {
                line.push(piece);
                lines.push(std::mem::take(&mut line));
                x = 0.;
                prev_trailing_ws = 0.;
                prev_atom = false;
                continue;
            }
            // Soft wrap opportunities surround atomic inlines even
            // without whitespace (css-text-3).
            let break_allowed = (prev_trailing_ws > 0.0 && line.last().is_some_and(|p| p.can_wrap))
                || (piece.leading_ws > 0.0 && piece.can_wrap)
                || prev_atom
                || is_atom;
            // Skip pure-whitespace pieces at a line start (the
            // whitespace trims away; the break opportunity remains).
            let blank = piece
                .run
                .as_ref()
                .is_some_and(|r| r.atom.is_none() && r.content.chars().all(is_css_whitespace));
            if line.is_empty() && blank && piece.boxes.is_empty() {
                prev_trailing_ws = piece.trailing_ws.max(piece.width);
                prev_atom = false;
                continue;
            }
            // Reserve cloned end edges while probing each possible break.
            let fits = x + piece.advance(line.is_empty(), true) - piece.trailing_ws
                <= line_avail(lines.len()) + 0.01;
            if !line.is_empty() && !fits && break_allowed {
                lines.push(std::mem::take(&mut line));
                x = 0.0;
                if blank && piece.boxes.is_empty() {
                    prev_trailing_ws = piece.trailing_ws.max(piece.width);
                    prev_atom = false;
                    continue;
                }
            }
            prev_trailing_ws = piece.trailing_ws;
            prev_atom = is_atom;
            x += piece.advance(line.is_empty(), false);
            line.push(piece);
        }
        if !line.is_empty() {
            lines.push(line);
        }

        // Compose each line: baseline, height, alignment, runs.
        let mut shaped_lines = Vec::new();
        let mut line_top = 0.0f32;
        for line in lines {
            // First pass: baseline and depth from the items whose
            // shift resolves now; top/bottom-aligned items join after.
            let mut baseline_rel = strut_ascent;
            let mut below_rel = strut_descent;
            let mut resolved: Vec<Option<f32>> = Vec::with_capacity(line.len());
            for piece in &line {
                let v = piece
                    .run
                    .as_ref()
                    .and_then(|r| resolve_vshift(r.vshift, r, base));
                resolved.push(v);
                if let (Some(r), Some(v)) = (&piece.run, v) {
                    baseline_rel = baseline_rel.max(r.baseline + v);
                    below_rel = below_rel.max((r.height - r.baseline) - v);
                }
            }
            let mut line_height = baseline_rel + below_rel;
            // Top/bottom aligned boxes are positioned against the final
            // line box. Their own height can enlarge it, so solve the
            // extents before assigning shifts instead of treating them as
            // paint-only offsets after the line has been sized.
            let top_extent = line
                .iter()
                .zip(&resolved)
                .filter_map(|(piece, shift)| {
                    let run = piece.run.as_ref()?;
                    (run.vshift == VShift::Top)
                        .then_some(run.height)
                        .filter(|_| shift.is_none())
                })
                .fold(line_height, f32::max);
            let bottom_extent = line
                .iter()
                .zip(&resolved)
                .filter_map(|(piece, shift)| {
                    let run = piece.run.as_ref()?;
                    (run.vshift == VShift::Bottom)
                        .then_some(run.height)
                        .filter(|_| shift.is_none())
                })
                .fold(line_height, f32::max);
            line_height = line_height.max(top_extent).max(bottom_extent);
            for (piece, v) in line.iter().zip(resolved.iter_mut()) {
                if v.is_some() {
                    continue;
                }
                let Some(r) = &piece.run else { continue };
                let shift = match r.vshift {
                    VShift::Top => baseline_rel - r.baseline,
                    VShift::Bottom => baseline_rel - r.baseline + r.height - line_height,
                    _ => 0.0,
                };
                *v = Some(shift);
            }
            if line_height <= 0.0 {
                line_height = strut_line_height;
                baseline_rel = strut_ascent;
            }

            // Alignment offset (measured without the trailing
            // whitespace hang).
            let last = line.len() - 1;
            let used = line
                .iter()
                .enumerate()
                .map(|(i, p)| p.advance(i == 0, i == last))
                .sum::<f32>()
                - line[last].trailing_ws
                - line[0].leading_ws.min(line[0].width - line[0].trailing_ws);
            let (line_left, line_width) = line_widths
                .get(shaped_lines.len())
                .copied()
                .unwrap_or((0.0, width.unwrap_or(f32::MAX)));
            let align_offset = match (align, width, line_widths.get(shaped_lines.len())) {
                (TextAlign::Center, _, Some(_)) => ((line_width - used) / 2.0).max(0.0),
                (TextAlign::Right, _, Some(_)) => (line_width - used).max(0.0),
                (TextAlign::Center, Some(w), None) => ((w - used) / 2.0).max(0.0),
                (TextAlign::Right, Some(w), None) => (w - used).max(0.0),
                _ => 0.0,
            };

            let mut x = line_left + align_offset;
            let mut runs = Vec::new();
            let mut fragments = Vec::new();
            let mut active = Vec::new();
            for (i, (mut piece, v)) in line.into_iter().zip(resolved).enumerate() {
                for b in piece.boxes.iter().rev() {
                    if i == 0 || b.first {
                        let left = b.first || b.edges.repeat;
                        active.push(fragments.len());
                        fragments.push(InlineFragment {
                            span: b.edges.span,
                            x,
                            end: x,
                            left,
                            right: false,
                            shift: v.unwrap_or(0.),
                            ascent_fraction: piece
                                .run
                                .as_ref()
                                .filter(|r| r.atom.is_none())
                                .map_or(0.8, |r| r.ascent / (r.ascent + r.descent).max(0.01)),
                        });
                        if left {
                            x += b.edges.left;
                        }
                    }
                }
                let trim = if i == 0 { piece.leading_ws } else { 0. };
                let placed = x - trim;
                let hang = if i == last {
                    piece.trailing_ws.min(piece.width - trim)
                } else {
                    0.
                };
                x += piece.width - trim - hang;
                for b in &piece.boxes {
                    if i == last || b.last {
                        let f = &mut fragments[active.pop().expect("open fragment")];
                        f.right = b.last || b.edges.repeat;
                        if f.right {
                            x += b.edges.right;
                        }
                        f.end = x;
                    }
                }
                let Some(r) = piece.run.take() else { continue };
                let shift = |c: f32| c - piece.origin_x + placed;
                runs.push(ShapedRun {
                    x: placed,
                    width: piece.width - trim,
                    content: r.content,
                    span: r.span,
                    start: r.start,
                    carets: r.carets.iter().map(|&c| shift(c)).collect(),
                    ascent: r.ascent,
                    descent: r.descent,
                    vshift: v.unwrap_or(0.0),
                    atom: r.atom,
                });
            }
            shaped_lines.push(ShapedLine {
                fragments,
                advance: x,
                baseline: line_top + baseline_rel,
                height: line_height,
                runs,
            });
            line_top += line_height;
        }
        if shaped_lines.is_empty() {
            shaped_lines.push(ShapedLine {
                fragments: Vec::new(),
                advance: 0.,
                baseline: strut_ascent,
                height: strut_line_height,
                runs: Vec::new(),
            });
        }
        let height = shaped_lines.iter().map(|l| l.height).sum();
        ShapedText {
            height,
            lines: shaped_lines,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_long_text_into_lines() {
        let text = "word ".repeat(50);
        let shaped = shape_text(
            &text,
            16.0,
            Some(200.0),
            &FontSpec::default(),
            TextAlign::Left,
        );
        assert!(
            shaped.lines.len() > 3,
            "wrapped into lines: {}",
            shaped.lines.len()
        );
        assert!(shaped.height > 16.0 * 1.2);
        // Runs sit at increasing x within a line and lines stack.
        let first = &shaped.lines[0];
        assert!(!first.runs.is_empty());
        for (a, b) in first.runs.iter().zip(first.runs.iter().skip(1)) {
            assert!(b.x >= a.x, "runs ordered left to right");
        }
    }

    #[test]
    fn no_wrap_when_width_unbounded() {
        let shaped = shape_text(
            "hello world",
            16.0,
            None,
            &FontSpec::default(),
            TextAlign::Left,
        );
        assert_eq!(shaped.lines.len(), 1);
        let w: f32 = shaped.lines[0].runs.iter().map(|r| r.width).sum();
        assert!(w > 40.0, "measured width: {w}");
    }

    #[test]
    fn run_contents_reassemble_the_text() {
        let text = "The quick brown fox";
        let shaped = shape_text(text, 16.0, None, &FontSpec::default(), TextAlign::Left);
        let joined: String = shaped.lines[0]
            .runs
            .iter()
            .map(|r| r.content.as_str())
            .collect();
        assert_eq!(joined, text, "runs cover the text contiguously");
    }

    #[test]
    fn caret_positions_cover_every_char_boundary() {
        let text = "hello world";
        let shaped = shape_text(text, 16.0, None, &FontSpec::default(), TextAlign::Left);
        let run = &shaped.lines[0].runs[0];
        assert_eq!(run.carets.len(), text.chars().count() + 1);
        assert!(run.carets.windows(2).all(|w| w[1] >= w[0]), "monotonic");
        assert_eq!(run.carets[0], run.x, "first boundary at the run start");
        assert!(
            (run.carets[run.carets.len() - 1] - (run.x + run.width)).abs() < 0.5,
            "last boundary at the run end"
        );
        assert_eq!(run.start, 0);
        // 'w' starts at char 6; its caret x must be past the midpoint
        // of the run ("hello " is narrower than "hello world").
        assert!(run.carets[6] > run.x + run.width / 3.0);
    }

    #[test]
    fn rich_spans_share_a_line_and_keep_sources() {
        let spans = [
            RichSpan {
                text: "hello ",
                font: FontSpec::default(),
                size: 16.0,
            },
            RichSpan {
                text: "bold",
                font: FontSpec {
                    weight: 700,
                    ..FontSpec::default()
                },
                size: 16.0,
            },
            RichSpan {
                text: " again",
                font: FontSpec::default(),
                size: 16.0,
            },
        ];
        let shaped = shape_rich(&spans, None, TextAlign::Left);
        assert_eq!(shaped.lines.len(), 1);
        let joined: String = shaped.lines[0]
            .runs
            .iter()
            .map(|r| r.content.as_str())
            .collect();
        assert_eq!(joined, "hello bold again", "spans share one line");
        // Each run knows its span and span-local offset.
        for run in &shaped.lines[0].runs {
            assert_eq!(
                run.content,
                spans[run.span].text[run.start..run.start + run.content.len()]
            );
        }
        // The bold run is present and ordered after "hello ".
        let bold = shaped.lines[0].runs.iter().find(|r| r.span == 1).unwrap();
        assert_eq!(bold.content, "bold");
        let hello = shaped.lines[0].runs.iter().find(|r| r.span == 0).unwrap();
        assert!(bold.x >= hello.x + hello.width - 0.5);
    }

    #[test]
    fn rich_spans_wrap_as_one_stream() {
        let long = "word ".repeat(30);
        let spans = [
            RichSpan {
                text: &long,
                font: FontSpec::default(),
                size: 16.0,
            },
            RichSpan {
                text: "tail words here",
                font: FontSpec::default(),
                size: 16.0,
            },
        ];
        let shaped = shape_rich(&spans, Some(200.0), TextAlign::Left);
        assert!(shaped.lines.len() > 3, "wraps as one stream");
        // The tail span starts on the last line (it never reaches it
        // if the stream were shaped separately).
        let last = shaped.lines.last().unwrap();
        assert!(
            last.runs.iter().any(|r| r.span == 1),
            "tail on the last line"
        );
    }
}
