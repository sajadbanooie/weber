//! Style resolution.
//!
//! Everything downstream (layout, ui) talks to the [`StyleEngine`]
//! trait only; the Stylo-backed engine (`style-stylo`) is the
//! implementation. This crate owns the shared vocabulary: computed
//! values, declaration parsing/application ([`decls`]), the UA
//! stylesheet, media queries, and the cascade helpers both the engine
//! and widgets build on.

pub mod calc;
pub mod decls;
pub mod media;
pub mod supports;
pub mod values;

pub use calc::parse_calc;
pub use media::{MediaCondition, MediaQuery, MediaQueryList, split_media_blocks};
pub use supports::{
    SUPPORTED_PROPERTIES, SupportsCondition, property_supported, split_supports_blocks,
};
pub use values::{
    AnimationDirection, AnimationSpec, BorderStyle, BoxShadow, ContentItem, ContentValue, Gradient,
    GradientKind, GradientStop, TextShadow, TimingFn, TransitionSpec,
};
pub use values::{
    CalcNode, Clear, Color, ComputedStyle, ContentDistribution, Corners, Display, Filter,
    FlexDirection, FlexWrap, Float, FontSpec, FontStyle, GridFlow, ItemAlign, Length,
    LinePlacement, Overflow, OverflowMode, Position, ROOT_FONT_SIZE, Sides, TRANSFORM_IDENTITY,
    TextAlign, TextDecoration, TrackSize, Transform2D, TransformOp, VerticalAlign, WhiteSpace,
    transform_compose, transform_invert, transform_mul, transform_point,
};

pub use decls::{apply_declarations, parse_declarations};

use dom::{Document, NodeId};
use std::collections::{HashMap, HashSet};

/// `::before`/`::after` styles for one host element.
#[derive(Clone, Debug, Default)]
pub struct PseudoStyles {
    pub before: Option<ComputedStyle>,
    pub after: Option<ComputedStyle>,
    /// `::backdrop` — the layer behind a modal `<dialog>`.
    pub backdrop: Option<ComputedStyle>,
}

/// One cascade result, including the hover states consulted while matching.
#[derive(Default)]
pub struct ElementStyle {
    pub style: ComputedStyle,
    pub pseudo: Option<PseudoStyles>,
    pub hover_reads: HashSet<NodeId>,
}

/// Resolved style for every element in a document.
/// Keyed by `NodeId` so lookups are O(1).
#[derive(Clone, Debug, Default)]
pub struct StyleMap {
    styles: Vec<Option<ComputedStyle>>,
    pseudo: HashMap<NodeId, PseudoStyles>,
    // Direct :hover rules need no per-element forward/reverse sets.
    self_hover: HashSet<NodeId>,
    hover_reads: HashMap<NodeId, HashSet<NodeId>>,
    hover_dependents: HashMap<NodeId, HashSet<NodeId>>,
}

impl StyleMap {
    pub fn hover_dependents(&self, node: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.self_hover.get(&node).copied().into_iter().chain(
            self.hover_dependents
                .get(&node)
                .into_iter()
                .flatten()
                .copied(),
        )
    }

    /// Replace the previous dependencies too, since selector matching can
    /// short-circuit differently after a state change.
    pub fn set_element(&mut self, node: NodeId, mut result: ElementStyle) {
        if result.hover_reads.remove(&node) {
            self.self_hover.insert(node);
        } else {
            self.self_hover.remove(&node);
        }
        if let Some(old) = self.hover_reads.remove(&node) {
            for source in old {
                if let Some(set) = self.hover_dependents.get_mut(&source) {
                    set.remove(&node);
                }
            }
        }
        if !result.hover_reads.is_empty() {
            for &source in &result.hover_reads {
                self.hover_dependents
                    .entry(source)
                    .or_default()
                    .insert(node);
            }
            self.hover_reads.insert(node, result.hover_reads);
        }
        if let Some(pseudo) = result.pseudo {
            self.pseudo.insert(node, pseudo);
        } else {
            self.pseudo.remove(&node);
        }
        *self.ensure(node) = result.style;
    }

    pub fn get(&self, node: NodeId) -> Option<&ComputedStyle> {
        self.styles.get(node.0 as usize).and_then(Option::as_ref)
    }

    /// Insert a computed style for `node` (engine implementations).
    pub fn ensure(&mut self, node: NodeId) -> &mut ComputedStyle {
        let idx = node.0 as usize;
        if self.styles.len() <= idx {
            self.styles.resize_with(idx + 1, || None);
        }
        self.styles[idx].get_or_insert_with(ComputedStyle::default)
    }

    /// The host's pseudo-element styles, if any were computed.
    pub fn pseudo(&self, node: NodeId) -> Option<&PseudoStyles> {
        self.pseudo.get(&node)
    }

    /// Insert pseudo-element styles for `node` (engine implementations).
    pub fn ensure_pseudo(&mut self, node: NodeId) -> &mut PseudoStyles {
        self.pseudo.entry(node).or_default()
    }

    /// Iterate (node, style) pairs.
    pub fn iter(&self) -> impl Iterator<Item = (NodeId, &ComputedStyle)> {
        self.styles
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.as_ref().map(|s| (NodeId(i as u32), s)))
    }
}

/// A parsed `@font-face` rule, in source order.
#[derive(Clone, Debug, PartialEq)]
pub struct FontFaceDecl {
    /// The `font-family` descriptor — the name this face registers.
    pub family: String,
    /// `src: url(...)` sources, in order (first hit wins).
    pub urls: Vec<String>,
    /// `src: local(...)` sources (installed-family fallbacks).
    pub local: Vec<String>,
    /// `font-weight` descriptor range (default 400).
    pub weight: Option<(u16, u16)>,
    /// `font-style` descriptor (oblique counts as italic).
    pub italic: Option<bool>,
}

/// The abstraction every consumer depends on. Implementations resolve
/// CSS (author stylesheets, user agent defaults, inline styles) into a
/// [`StyleMap`].
/// `@keyframes` rules: animation name → keyframe stops (offset 0..1,
/// declaration pairs).
pub type KeyframesMap = std::collections::HashMap<String, Vec<(f32, Vec<(String, String)>)>>;

pub trait StyleEngine {
    /// Whether a non-presentational attribute mutation can change selector
    /// matching. Engines without dependency information return true.
    fn attribute_affects_selectors(&self, _name: &str, _presence_changed: bool) -> bool {
        true
    }

    /// Optional incremental cascade for a hover-only change. The lookup
    /// supplies unanimated parent styles. None requests a full cascade.
    fn hover_updates<'a>(
        &self,
        _doc: &Document,
        _state: &StyleState,
        _old_hover: Option<NodeId>,
        _styles: &StyleMap,
        _base: &dyn Fn(NodeId) -> Option<&'a ComputedStyle>,
    ) -> Option<Vec<(NodeId, ElementStyle)>> {
        None
    }

    fn compute_styles(&self, doc: &Document) -> StyleMap {
        self.compute_styles_with(doc, &StyleState::default())
    }

    /// Register a component stylesheet scoped to one shadow root.
    /// Scoped rules match only nodes inside that shadow tree; the
    /// document stylesheet matches only the light DOM. Engines that
    /// don't support scoping may ignore this.
    fn set_scoped_styles(&mut self, _scope: dom::NodeId, _css: &str) {}

    /// The viewport size for `@media` evaluation. Called before each
    /// restyle; engines evaluate media-conditional rules against it.
    fn set_media_size(&mut self, _width: f32, _height: f32) {}

    /// Adopt a new media size only if the last cascade remains valid,
    /// including inactive rules and values resolved during computation.
    /// Returning false requests a full cascade with `set_media_size`.
    fn try_reuse_styles_for_viewport(&mut self, _width: f32, _height: f32) -> bool {
        false
    }

    /// The UA's dark-mode preference for
    /// `(prefers-color-scheme: dark)`; apps set it (OS themes are
    /// embedder concerns). Default: light.
    fn set_color_scheme(&mut self, _dark: bool) {}

    /// `@font-face` declarations from all parsed stylesheets
    /// (document + scoped), in source order.
    fn font_faces(&self) -> &[FontFaceDecl] {
        &[]
    }

    /// The stylesheet's `@keyframes`: name → keyframe stops as
    /// (offset 0..1, declarations). Engines without @keyframes return
    /// an empty map.
    fn keyframes(&self) -> &KeyframesMap {
        static EMPTY: std::sync::LazyLock<KeyframesMap> =
            std::sync::LazyLock::new(KeyframesMap::new);
        &EMPTY
    }

    /// Like [`StyleEngine::compute_styles`], but with dynamic state
    /// (focus/hover) available for state pseudo-classes. Engines that
    /// don't match state selectors can ignore it.
    fn compute_styles_with(&self, doc: &Document, state: &StyleState) -> StyleMap {
        let _ = (doc, state);
        unreachable!("compute_styles or compute_styles_with must be implemented")
    }
}

/// Dynamic document state selectors can match against (`:focus`,
/// `:hover`, …).
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct StyleState {
    /// The currently focused element, if any.
    pub focused: Option<NodeId>,
    /// The element under the cursor, if any.
    pub hovered: Option<NodeId>,
    /// The element under a held mouse button (`:active`), if any.
    pub active: Option<NodeId>,
}

/// The shadow root containing `node`, if any — the node's style
/// scope. Document (unscoped) rules only match scope-less nodes;
/// a component's rules only match nodes in its own shadow trees.
pub fn scope_of(doc: &dom::Document, mut node: dom::NodeId) -> Option<dom::NodeId> {
    while let Some(p) = doc.flat_parent(node) {
        if matches!(doc.kind(node), dom::NodeKind::ShadowRoot) {
            return Some(node);
        }
        node = p;
    }
    None
}

/// Assigned nodes inherit from their slot while selector scope follows
/// the DOM. Children of shadow roots inherit from the host.
pub fn inheritance_parent(doc: &dom::Document, node: dom::NodeId) -> Option<dom::NodeId> {
    let p = doc.composed_parent(node)?;
    if matches!(doc.kind(p), dom::NodeKind::ShadowRoot) {
        doc.flat_parent(p)
    } else {
        Some(p)
    }
}

/// User-agent defaults, shared by any engine, applied as
/// declarations: UA rules BEAT inherited values (they are real
/// declarations in the cascade, while inheritance is the default
/// when nothing matches). Engines apply inheritance first, then this.
pub fn apply_ua_style(style: &mut ComputedStyle, doc: &Document, node: NodeId) {
    if let Some(el) = doc.element(node) {
        match el.tag.as_str() {
            "head" | "title" | "style" | "script" | "meta" | "link" | "base" => {
                style.display = Display::None;
            }
            "body" => {
                style.margin = Sides::new(Length::px(8.0));
            }
            "h1" => {
                style.font_size = 24.0;
                style.margin = Sides::new(Length::px(12.0));
            }
            "p" => {
                style.margin = Sides::new(Length::px(8.0));
            }
            "pre" => {
                style.white_space = crate::WhiteSpace::Pre;
            }
            // Lists: the marker (• / N.) is laid out by the layout
            // engine; the UA sheet provides the indentation.
            "ul" | "ol" => {
                style.margin = Sides {
                    top: Length::px(8.0),
                    right: Length::ZERO,
                    bottom: Length::px(8.0),
                    left: Length::ZERO,
                };
                style.padding = Sides {
                    top: Length::ZERO,
                    right: Length::ZERO,
                    bottom: Length::ZERO,
                    left: Length::px(40.0),
                };
            }
            // Tables: the layout engine maps the table model onto
            // grid; the UA sheet provides cell padding.
            "td" => {
                style.padding = Sides::new(Length::px(1.0));
            }
            "th" => {
                style.padding = Sides::new(Length::px(1.0));
                style.font_weight = 700;
                style.text_align = crate::TextAlign::Center;
            }
            // Dialog geometry and paint are defaults. Author rules and
            // inline styles can override each property independently.
            "dialog" => {
                style.position = Position::Fixed;
                style.inset.top = Length::Percent(15.0);
                style.inset.left = Length::Percent(25.0);
                style.width = Length::Percent(50.0);
                style.background = Color::rgb(255, 255, 255);
                style.border_width = Sides::new(1.0);
                style.border_color = Sides::new(Color::rgb(136, 136, 136));
                style.border_radius = Corners::new(6.0);
                style.border_radius_y = style.border_radius;
                style.padding = Sides::new(Length::px(16.0));
                style.z_index = Some(1000);
            }
            "button" => {
                style.padding = Sides {
                    top: Length::px(3.0),
                    right: Length::px(12.0),
                    bottom: Length::px(3.0),
                    left: Length::px(12.0),
                };
                style.border_width = Sides::new(1.0);
                style.border_color = Sides::new(Color::rgb(136, 136, 136));
                style.border_radius = Corners::new(4.0);
                style.border_radius_y = style.border_radius;
                style.background = Color::rgb(240, 240, 240);
                let disabled = el.attr("disabled").is_some_and(|v| v != "false");
                if disabled {
                    style.color = Color::rgb(153, 153, 153);
                    style.background = Color::rgb(224, 224, 224);
                }
            }
            // HTML's phrasing-content elements are inline by default,
            // so they join the surrounding paragraph's inline flow.
            // (`br` is a flow break.)
            "sub" => {
                style.display = Display::Inline;
                style.vertical_align = crate::VerticalAlign::Sub;
            }
            "sup" => {
                style.display = Display::Inline;
                style.vertical_align = crate::VerticalAlign::Super;
            }
            // Replaced and inline per HTML: flows as an atom.
            "img" => {
                style.display = Display::Inline;
                // Presentational hints precede author declarations.
                let dimension = |name| {
                    let value = el.attr(name)?.trim();
                    let number = value
                        .strip_suffix('%')
                        .unwrap_or(value)
                        .parse::<f32>()
                        .ok()?;
                    (number.is_finite() && number >= 0.0).then(|| {
                        if value.ends_with('%') {
                            Length::Percent(number)
                        } else {
                            Length::Px(number)
                        }
                    })
                };
                if let Some(width) = dimension("width") {
                    style.width = width;
                }
                if let Some(height) = dimension("height") {
                    style.height = height;
                }
            }
            "canvas" | "svg" | "iframe" => {
                style.display = Display::Inline;
                // Center button icons on the label's x-height instead of
                // resting the bottom of the SVG on the text baseline.
                if el.tag == "svg"
                    && doc
                        .parent(node)
                        .and_then(|p| doc.element(p))
                        .is_some_and(|p| p.tag == "button")
                {
                    style.alignment_baseline = VerticalAlign::Middle;
                    style.vertical_align = VerticalAlign::Middle;
                }
            }
            // Form controls are inline-blocks in the HTML UA sheet, so
            // they join a surrounding label's or paragraph's line as an
            // atomic box unless author CSS or flex/grid blockification
            // overrides their display.
            "input" => {
                style.display = Display::InlineBlock;
                // Text-entry controls carry a UA preferred width
                // (HTML's default `size=20`), independent of CSS
                // `width`. Choice/button-like controls size from their
                // own shadow content instead.
                let ty = el.attr("type").unwrap_or("").to_ascii_lowercase();
                if !matches!(
                    ty.as_str(),
                    "checkbox"
                        | "radio"
                        | "range"
                        | "file"
                        | "color"
                        | "hidden"
                        | "submit"
                        | "reset"
                        | "button"
                        | "image"
                ) {
                    style.intrinsic_width = Some(Length::Em(15.0));
                }
            }
            "b" | "strong" => {
                style.display = Display::Inline;
                style.font_weight = 700;
            }
            "a" | "abbr" | "bdi" | "bdo" | "cite" | "code" | "data" | "dfn" | "em" | "i"
            | "kbd" | "label" | "mark" | "q" | "s" | "samp" | "small" | "span" | "time" | "u"
            | "var" => {
                style.display = Display::Inline;
            }
            _ => {}
        }
    }
}

/// User-agent defaults as a standalone style (legacy wrapper — see
/// [`apply_ua_style`]).
pub fn ua_style(doc: &Document, node: NodeId) -> ComputedStyle {
    let mut style = ComputedStyle::default();
    apply_ua_style(&mut style, doc, node);
    style
}
