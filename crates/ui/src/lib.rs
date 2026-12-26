//! The userland API: what Rust components and scripts in an app see.
//!
//! Two objects, mirroring the platform:
//! - [`Document`] — one HTML document: the DOM, the style engine,
//!   layout, and the render `Scene`. Mutations mark the tree dirty;
//!   the next scene rebuild restyles, relayouts, and re-renders.
//! - [`Window`] (in `window.rs`) — owns the Document plus everything
//!   window-level: viewport, focus, event dispatch and propagation,
//!   the component and script registries.
//!
//! Embedders stay renderer-agnostic: they ask the Window for a
//! `Scene` and hand it to whatever `PaintBackend` they chose.

mod animate;
mod motion;
pub use motion::{Animation, Easing, Motion};
/// Experimental compatibility alias for the original translation preview.
pub type Visual<'a> = Motion<'a>;
mod focus;
mod parse;
mod retention;
mod table;
pub mod template;
pub mod window;

// Split-out submodules live in their own workspace crates; `ui` stays
// a facade re-exporting everything (no public API change).
pub use ui_clipboard as clipboard;
use ui_event as event;
use ui_form as form;
use ui_iframe as iframe;
use ui_svg as svg;

#[cfg(feature = "winit")]
pub use ui_winit as winit;

use std::collections::HashMap;

#[cfg(feature = "clipboard")]
pub use clipboard::os_clipboard;
pub use clipboard::{Clipboard, MemoryClipboard};
pub use focus::is_focusable;
pub use layout;
pub use paint;
pub use style_core as style;
pub use ui_event::*;
pub use ui_form::FormData;
pub use ui_iframe::{IframeLayout, IframeSurface};
pub use window::{
    Component, EventDispatch, ListenerId, ListenerOpts, Module, MutationObserverOpts, ObserverId,
    Script, TimerId, Window,
};

mod selection;
pub use dom;
pub use dom::NodeId;
use layout::LayoutBox;
use paint::{Scene, color_u8};
pub use selection::{Range, Selection};
use style_core::{StyleEngine, StyleMap, StyleState};

/// A position in text: a text node and a char offset within its
/// (whitespace-collapsed, rendered) content. The two endpoints of a
/// selection are (anchor, focus) TextPoints.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TextPoint {
    pub node: NodeId,
    pub offset: usize,
}

/// The selection highlight color (translucent blue, painted under
/// the glyphs).
const SELECTION: [f32; 4] = [0.20, 0.56, 1.0, 0.35];

/// Scrollbar thickness (overlay style — no gutter is reserved).
pub const SCROLLBAR_W: f32 = 8.0;
const SCROLLBAR_TRACK: [f32; 4] = [0.0, 0.0, 0.0, 0.06];
const SCROLLBAR_THUMB: [f32; 4] = [0.0, 0.0, 0.0, 0.30];

/// A scrollbar: track + thumb geometry and the offset range the thumb
/// maps over. Painted by the scene builder; produced for interaction
/// by [`Document::scrollbar_at`].
#[derive(Clone, Copy, Debug)]
pub struct Scrollbar {
    /// The scrolling container; `None` for the page (viewport).
    pub container: Option<NodeId>,
    pub vertical: bool,
    pub track: [f32; 4],
    pub thumb: [f32; 4],
    /// The maximum scroll offset (content extent − view size).
    pub max_offset: f32,
}

impl Scrollbar {
    /// Build one for an axis of a container (`view` = box size,
    /// `extent` = content size). `None` when the content fits.
    fn for_range(
        container: Option<NodeId>,
        vertical: bool,
        track: [f32; 4],
        view: f32,
        extent: f32,
        offset: f32,
    ) -> Option<Scrollbar> {
        if extent <= view || extent <= 0.0 {
            return None;
        }
        let max_offset = extent - view;
        let (tpos, tlen) = if vertical {
            (track[1], track[3])
        } else {
            (track[0], track[2])
        };
        let thumb_len = (tlen * view / extent).max(20.0).min(tlen);
        let travel = (tlen - thumb_len).max(0.0);
        let thumb_start = tpos
            + if max_offset > 0.0 {
                travel * (offset / max_offset)
            } else {
                0.0
            };
        let thumb = if vertical {
            [track[0], thumb_start, track[2], thumb_len]
        } else {
            [thumb_start, track[1], thumb_len, track[3]]
        };
        Some(Scrollbar {
            container,
            vertical,
            track,
            thumb,
            max_offset,
        })
    }

    /// The scrollbars of one container element (vertical, horizontal).
    fn for_container(
        lb: &LayoutBox,
        styles: &StyleMap,
        scroll: &layout::ScrollState,
    ) -> [Option<Scrollbar>; 2] {
        let Some(id) = lb.node else {
            return [None, None];
        };
        let Some(st) = styles.get(id) else {
            return [None, None];
        };
        let (ew, eh) = scroll.extents.get(&id).copied().unwrap_or((0.0, 0.0));
        let (ox, oy) = scroll.offsets.get(&id).copied().unwrap_or((0.0, 0.0));
        let v = st.overflow.y.clips().then(|| {
            Scrollbar::for_range(
                Some(id),
                true,
                [lb.x + lb.width - SCROLLBAR_W, lb.y, SCROLLBAR_W, lb.height],
                lb.height,
                eh,
                oy,
            )
        });
        let h = st.overflow.x.clips().then(|| {
            Scrollbar::for_range(
                Some(id),
                false,
                [lb.x, lb.y + lb.height - SCROLLBAR_W, lb.width, SCROLLBAR_W],
                lb.width,
                ew,
                ox,
            )
        });
        [v.flatten(), h.flatten()]
    }

    fn paint(&self, clip: Option<[f32; 4]>, xf: &style::Transform2D, scene: &mut Scene) {
        let mut track = paint::RectItem::filled(
            self.track[0],
            self.track[1],
            self.track[2],
            self.track[3],
            SCROLLBAR_TRACK,
        );
        track.radius = [SCROLLBAR_W / 2.0; 4];
        track.clip = clip;
        track.transform = *xf;
        scene.push_rect(track);
        let mut thumb = paint::RectItem::filled(
            self.thumb[0],
            self.thumb[1],
            self.thumb[2],
            self.thumb[3],
            SCROLLBAR_THUMB,
        );
        thumb.radius = [SCROLLBAR_W / 2.0; 4];
        thumb.clip = clip;
        thumb.transform = *xf;
        scene.push_rect(thumb);
    }
}

fn in_rect(point: (f32, f32), r: [f32; 4]) -> bool {
    point.0 >= r[0] && point.0 < r[0] + r[2] && point.1 >= r[1] && point.1 < r[1] + r[3]
}

fn scrollbar_hit(
    lb: &LayoutBox,
    styles: &StyleMap,
    scroll: &layout::ScrollState,
    point: (f32, f32),
) -> Option<Scrollbar> {
    // Children paint on top (later = topmost); check them first.
    for child in lb.children.iter().rev() {
        if let Some(sb) = scrollbar_hit(child, styles, scroll, point) {
            return Some(sb);
        }
    }
    for sb in Scrollbar::for_container(lb, styles, scroll)
        .into_iter()
        .flatten()
    {
        if in_rect(point, sb.track) {
            return Some(sb);
        }
    }
    None
}

/// One HTML document: DOM + style + layout + scene.
///
/// Components see a whole Document when they build their shadow
/// trees; scripts see it through the window (`window.document()`).
pub struct Document {
    doc: dom::Document,
    engine: Box<dyn StyleEngine>,
    styles: StyleMap,
    popups: Vec<Popup>,
    translations: HashMap<NodeId, (f32, f32)>,
    effects: HashMap<NodeId, motion::Effects>,
    drivers: Vec<motion::Driver>,
    layout_overrides: HashMap<NodeId, Sizing>,
    layout_dirty: bool,
    layout_update: Option<(NodeId, Vec<NodeId>)>,
    reused_sizing_count: u64,
    layout: Option<layout::PositionedLayout>,
    scroll_dirty: bool,
    scroll_target: Option<NodeId>,
    fraction_path: Option<(NodeId, Vec<usize>)>,
    root_flow_only: bool,
    position_update_count: u64,
    /// Set when only a restyle may be needed (state pseudos) — see
    /// [`Document::mark_restyle`].
    restyle_only: bool,
    /// Hover target represented by the current selector dependencies.
    styled_hover: Option<NodeId>,
    /// Full relayouts performed (diagnostics).
    relayout_count: u64,
    scene_build_count: u64,
    style_pass_count: u64,
    scene: Option<Scene>,
    retention: retention::Retention,
    /// Focus/hover as of the last restyle, fed to the style engine
    /// for `:focus` / `:hover`.
    style_state: StyleState,
    /// Embedder-provided image bytes for `<img src="key">`, with
    /// decoded intrinsic dimensions. No networking, by design.
    images: ImagesMap,
    /// Embedder-provided font bytes for `@font-face src: url("key")`
    /// (and direct registration), deduped by key.
    fonts: HashMap<String, std::sync::Arc<Vec<u8>>>,
    /// Scroll container offsets and content extents.
    scroll: layout::ScrollState,
    /// Engine-produced events (e.g. Scroll), drained by the Window's
    /// next pump.
    pending_events: Vec<Event>,
    /// Last-known slot assignments (slot -> assigned light children),
    /// diffed to emit SlotChange.
    slot_assignments: std::collections::HashMap<NodeId, Vec<NodeId>>,
    /// The current text selection (anchor, focus), painted as a
    /// highlight. Set by the Window's mouse flow for document text,
    /// or by widgets for their internal text. One selection per
    /// document, like the platform.
    selection: Option<(TextPoint, TextPoint)>,
    /// A painted text caret: position and color, set by the focused
    /// text widget. Painting the caret (instead of inserting a `|`
    /// into the field's text) keeps rendered offsets identical to
    /// value offsets — mouse hit-testing and clipboard extraction
    /// stay exact.
    caret: Option<(TextPoint, [f32; 4])>,
    /// Mutation records awaiting observer delivery (the Window
    /// delivers them at microtask checkpoints).
    mutation_log: Vec<MutationRecord>,
    /// `<canvas>` painters registered by the app.
    canvas_painters: CanvasPainters,
    /// External `<iframe>` surface callbacks, keyed by host node.
    iframe_surfaces: HashMap<NodeId, Box<dyn IframeSurface>>,
    /// The last layout reported for each known iframe (rendered or
    /// hidden). Also serves `Document::iframe_layout`.
    iframe_layouts: HashMap<NodeId, IframeLayout>,
    /// Rasterized `<svg>` bitmaps, keyed by node with the key that
    /// invalidates them: box size + a hash of the serialized XML.
    svg_cache: SvgCache,
    /// Transitions/animations state (per node).
    animator: animate::Animator,
    /// The document clock — the Window sets it before each scene build.
    now: std::time::Duration,
    /// Current viewport, including resizes pending layout for scroll clamping.
    last_viewport: (f32, f32),
}

impl Document {
    /// Parse an HTML document. Any `<style>` blocks found become the
    /// stylesheet of the Stylo-backed engine; `<script>` elements are
    /// ignored here (the `Window` collects them).
    pub fn from_html(html: &str) -> Self {
        Self::build(parse::parse_html(html), |css| {
            Box::new(style_stylo::StyloEngine::new(css))
        })
    }

    /// Like [`Document::from_html`], but with a caller-provided style
    /// engine (e.g. a Stylo-backed one). The document's `<style>`
    /// text is passed to the engine constructor.
    pub fn from_html_with_engine(
        html: &str,
        engine: impl FnOnce(&str) -> Box<dyn StyleEngine>,
    ) -> Self {
        Self::build(parse::parse_html(html), engine)
    }

    fn build(
        parsed: (dom::Document, String, Vec<String>),
        engine: impl FnOnce(&str) -> Box<dyn StyleEngine>,
    ) -> Self {
        let (doc, css, _scripts) = parsed;
        Document {
            doc,
            engine: engine(&css),
            styles: StyleMap::default(),
            popups: Vec::new(),
            translations: HashMap::new(),
            effects: HashMap::new(),
            drivers: Vec::new(),
            layout_overrides: HashMap::new(),
            layout_dirty: false,
            layout_update: None,
            reused_sizing_count: 0,
            scroll_dirty: false,
            scroll_target: None,
            fraction_path: None,
            root_flow_only: false,
            position_update_count: 0,
            layout: None,
            restyle_only: false,
            styled_hover: None,
            relayout_count: 0,
            scene_build_count: 0,
            style_pass_count: 0,
            scene: None,
            retention: Default::default(),
            style_state: StyleState::default(),
            images: std::collections::HashMap::new(),
            fonts: HashMap::new(),
            scroll: layout::ScrollState::default(),
            pending_events: Vec::new(),
            slot_assignments: std::collections::HashMap::new(),
            selection: None,
            caret: None,
            mutation_log: Vec::new(),
            canvas_painters: HashMap::new(),
            iframe_surfaces: HashMap::new(),
            iframe_layouts: HashMap::new(),
            animator: animate::Animator::default(),
            now: std::time::Duration::ZERO,
            svg_cache: HashMap::new(),
            last_viewport: (0.0, 0.0),
        }
    }

    /// Provide the bytes for `<img src="key">`. Decodes dimensions
    /// once, up front, for intrinsic sizing.
    pub fn provide_image(&mut self, key: impl Into<String>, bytes: Vec<u8>) {
        provide_image(&mut self.images, key, bytes);
        self.mark_dirty();
    }

    /// Provide font bytes for a `@font-face src: url("key")` source
    /// (TTF/OTF/woff parsed by fontdb). Registered with the layout
    /// shaper and shipped in every scene (the backend registers what
    /// it hasn't seen). Registration is idempotent by content hash.
    pub fn provide_font(&mut self, key: impl Into<String>, bytes: Vec<u8>) {
        self.fonts.insert(key.into(), std::sync::Arc::new(bytes));
        self.mark_dirty();
    }

    /// Register the 2D painter for a `<canvas>` element. It runs at
    /// every scene rebuild (scenes rebuild when dirty — mutate state
    /// and/or mark dirty through any `Document` mutation to repaint).
    pub fn set_canvas_painter(
        &mut self,
        node: NodeId,
        painter: impl FnMut(&mut Canvas2d) + 'static,
    ) {
        self.canvas_painters.insert(node, Box::new(painter));
        self.mark_dirty();
    }

    // ---- external `<iframe>` surfaces --------------------------------------

    /// Register the external renderer for an `<iframe>`'s content box.
    /// The engine lays out the iframe (a replaced element, 300×150 by
    /// default) and paints its background/border; the callback is told
    /// where the content box is on screen whenever it changes, so the
    /// host can render (and composite) the nested surface itself.
    ///
    /// The scene also carries a [`paint::SurfaceItem`] for the iframe,
    /// in paint order, for a compositing backend. Registering replaces
    /// any previous callback for the node (the old one is detached).
    pub fn set_iframe_surface(&mut self, node: NodeId, surface: impl IframeSurface) {
        if let Some(mut old) = self.iframe_surfaces.insert(node, Box::new(surface)) {
            old.detached();
        }
        self.mark_dirty();
    }

    /// Unregister an iframe surface. The callback's
    /// [`IframeSurface::detached`] runs immediately.
    pub fn remove_iframe_surface(&mut self, node: NodeId) {
        if let Some(mut surface) = self.iframe_surfaces.remove(&node) {
            surface.detached();
        }
        self.iframe_layouts.remove(&node);
        self.mark_dirty();
    }

    /// The last reported layout of an iframe (after the most recent
    /// scene build). Works for registered and unregistered iframes.
    pub fn iframe_layout(&self, node: NodeId) -> Option<IframeLayout> {
        self.iframe_layouts.get(&node).cloned()
    }

    /// Every known iframe layout, ordered by node handle.
    pub fn iframe_layouts(&self) -> Vec<IframeLayout> {
        let mut out: Vec<IframeLayout> = self.iframe_layouts.values().cloned().collect();
        out.sort_by_key(|layout| layout.node.0);
        out
    }

    /// The `<script src="…">` names, in document order.
    pub fn script_sources(html: &str) -> Vec<String> {
        parse::parse_html(html).2
    }

    /// Resolve an id-reference attribute (`for`, `aria-labelledby`,
    /// `aria-describedby`, or a custom `ref`): the element in this
    /// document whose `id` matches the attribute's first token.
    pub fn idref(&self, node: NodeId, attr: &str) -> Option<NodeId> {
        let value = self.doc.element(node)?.attr(attr)?;
        let id = value.split_whitespace().next()?;
        self.doc.by_id(id)
    }

    /// Swap in a different style engine (e.g. a Stylo-backed one).
    /// The UA's dark-mode preference, surfaced to
    /// `(prefers-color-scheme: …)` media queries. Restyles.
    pub fn set_color_scheme(&mut self, dark: bool) {
        self.engine.set_color_scheme(dark);
        self.mark_restyle();
    }

    pub fn set_style_engine(&mut self, engine: Box<dyn StyleEngine>) {
        self.engine = engine;
        self.mark_dirty();
    }

    /// Register a component stylesheet scoped to a shadow root (see
    /// [`StyleEngine::set_scoped_styles`]).
    pub fn add_scoped_styles(&mut self, scope: NodeId, css: &str) {
        self.engine.set_scoped_styles(scope, css);
        self.mark_dirty();
    }

    pub(crate) fn set_hover(&mut self, target: Option<NodeId>) {
        self.style_state.hovered = target;
        self.mark_repaint();
    }

    pub(crate) fn set_style_state(&mut self, state: StyleState) {
        self.style_state = state;
    }

    /// Pending style or tree changes reconcile animations at the new time
    /// during the normal cascade. Otherwise only sample moving nodes.
    pub(crate) fn advance_animations(&mut self, now: std::time::Duration, viewport: (f32, f32)) {
        self.now = now;
        if self.layout.is_none()
            || self.restyle_only
            || self.styled_hover != self.style_state.hovered
            || !self.animator.active()
        {
            return;
        }
        if viewport != self.last_viewport {
            self.mark_dirty();
            return;
        }
        self.mark_repaint();
        if let Some(layout) = &mut self.layout {
            layout.discard_sizing_cache();
        }
        if self.animator.tick(&mut self.styles, now, viewport) {
            self.relayout_with_current_styles(viewport);
        }
    }

    /// A transition or animation is mid-flight: the next frame differs.
    pub fn animating(&self) -> bool {
        self.animator.active() || self.motion_active()
    }

    pub(crate) fn mark_dirty(&mut self) {
        self.layout = None;
        self.mark_repaint();
    }

    fn adopt_viewport(&mut self, viewport: (f32, f32)) {
        if self.last_viewport != viewport {
            self.last_viewport = viewport;
            if self.layout.is_some()
                && !self.restyle_only
                && self.styled_hover == self.style_state.hovered
                && !self.animator.has_samples()
                && self
                    .engine
                    .try_reuse_styles_for_viewport(viewport.0, viewport.1)
            {
                self.mark_layout();
            } else {
                self.mark_dirty();
            }
        }
    }

    // A delta needs current ranges, but does not need the previous delta's
    // positions. Leave those coalesced until a geometry or scene read.
    fn ensure_scroll_ranges(&mut self) {
        self.update_styles_and_layout(self.last_viewport);
    }

    fn mark_scroll(&mut self, target: Option<NodeId>) {
        // Mixed scroll roots (including the page) require a full position pass.
        self.scroll_target = if !self.scroll_dirty || self.scroll_target == target {
            target
        } else {
            None
        };
        // Scroll changes coordinates, never the order of deferred layers.
        self.scroll_dirty = true;
        self.invalidate_scene();
    }

    fn mark_layout(&mut self) {
        self.layout_update = None;
        self.layout_dirty = true;
        self.mark_repaint();
    }

    /// Restyle without relayout (state-pseudo changes: `:hover`,
    /// `:active`, `:focus`): the next scene build recomputes styles
    /// and keeps the cached layout tree when only paint-level
    /// properties changed.
    pub(crate) fn mark_restyle(&mut self) {
        self.restyle_only = true;
        self.mark_repaint();
    }

    /// Scene-only repaint (selection, caret, component repaint
    /// requests): neither styles nor layout change.
    pub(crate) fn mark_repaint(&mut self) {
        self.root_flow_only = false;
        self.invalidate_scene();
    }

    fn invalidate_scene(&mut self) {
        self.retention.panels.clear();
        self.retention.pending.clear();
        self.scene = None;
    }

    // ---- document mutation API -------------------------------------------

    pub fn root(&self) -> NodeId {
        self.doc.root()
    }

    pub fn dom(&self) -> &dom::Document {
        &self.doc
    }

    pub fn dom_mut(&mut self) -> &mut dom::Document {
        self.mark_dirty();
        &mut self.doc
    }

    /// Keep a popup anchored in its component's layout and shadow tree,
    /// but paint and hit-test it above the document without ancestor clips.
    pub fn set_popup(&mut self, host: NodeId, node: NodeId, open: bool) {
        self.popups.retain(|p| p.node != node);
        if open {
            self.popups.push(Popup {
                host,
                node,
                path: Vec::new(),
            });
        }
        self.mark_dirty();
    }

    pub fn by_id(&self, id: &str) -> Option<NodeId> {
        self.doc.by_id(id)
    }

    pub fn query_selector(&self, selector: &str) -> Option<NodeId> {
        self.doc.query_selector(selector)
    }

    pub fn query_selector_all(&self, selector: &str) -> Vec<NodeId> {
        self.doc.query_selector_all(selector)
    }

    pub fn set_text(&mut self, node: NodeId, text: impl Into<String>) {
        // Create a text child if the node is an element with none.
        if self.doc.is_element(node) {
            match self.doc.children(node).first().copied() {
                Some(child) if self.doc.text(child).is_some() => {
                    let old_value = self.doc.text(child).unwrap_or("").to_string();
                    self.doc.set_text(child, text);
                    self.record_mutation(child, MutationKind::CharacterData { old_value });
                }
                _ => {
                    let child = self.doc.create_text(text);
                    self.doc.append_child(node, child);
                    self.record_mutation(
                        node,
                        MutationKind::ChildList {
                            added: vec![child],
                            removed: Vec::new(),
                        },
                    );
                }
            }
        } else {
            let old_value = self.doc.text(node).unwrap_or("").to_string();
            self.doc.set_text(node, text);
            self.record_mutation(node, MutationKind::CharacterData { old_value });
        }
        self.mark_dirty();
    }

    /// `Element.shadowRoot`: `None` for `closed` shadow trees.
    pub fn element_shadow_root(&self, host: NodeId) -> Option<NodeId> {
        self.doc.element_shadow_root(host)
    }

    /// `attachShadow({ mode, delegatesFocus })`.
    pub fn attach_shadow(&mut self, host: NodeId) -> NodeId {
        self.doc.attach_shadow(host)
    }

    pub fn attach_shadow_with(
        &mut self,
        host: NodeId,
        closed: bool,
        delegates_focus: bool,
    ) -> NodeId {
        self.doc.attach_shadow_with(host, closed, delegates_focus)
    }

    /// Replace a component's fallback declarations without touching the
    /// author's style attribute. Stylesheet and inline declarations win.
    pub fn set_default_style(&mut self, node: NodeId, css: &str) {
        self.doc.set_default_style(node, css);
        self.mark_dirty();
    }

    pub fn set_attribute(&mut self, node: NodeId, name: &str, value: &str) {
        self.write_attribute(node, name, value, false);
    }

    /// Write a component data attribute with no built-in engine semantics.
    /// See [Window::set_component_attribute] for the notifying variant.
    pub fn set_component_attribute(&mut self, node: NodeId, name: &str, value: &str) {
        self.write_attribute(node, name, value, true);
    }

    fn write_attribute(&mut self, node: NodeId, name: &str, value: &str, component_data: bool) {
        let old_value = self
            .doc
            .element(node)
            .and_then(|el| el.attr(name))
            .map(str::to_string);
        self.doc.set_attribute(node, name, value);
        if component_data {
            self.invalidate_data_attribute(node, name, old_value.as_deref(), Some(value));
        } else {
            self.invalidate_attribute(node, name, old_value.as_deref(), Some(value));
        }
        self.record_mutation(
            node,
            MutationKind::Attributes {
                name: name.to_string(),
                old_value,
            },
        );
    }

    /// `removeAttribute`: remove `name` and record a mutation.
    /// No-op if the attribute isn't present.
    pub fn remove_attribute(&mut self, node: NodeId, name: &str) {
        let old_value = self
            .doc
            .element(node)
            .and_then(|el| el.attr(name))
            .map(str::to_string);
        let removed = self.doc.remove_attribute(node, name);
        if removed.is_none() && old_value.is_none() {
            return; // attribute wasn't present; no mutation
        }
        self.invalidate_attribute(node, name, old_value.as_deref(), None);
        self.record_mutation(
            node,
            MutationKind::Attributes {
                name: name.to_string(),
                old_value,
            },
        );
    }

    fn invalidate_attribute(
        &mut self,
        node: NodeId,
        name: &str,
        old: Option<&str>,
        new: Option<&str>,
    ) {
        // The range's value has no built-in layout or style effect. The
        // widget updates the fill and thumb independently via motion.
        if name != "value"
            || !self.doc.element(node).is_some_and(|el| {
                el.tag == "input"
                    && el
                        .attr("type")
                        .is_some_and(|ty| ty.eq_ignore_ascii_case("range"))
            })
        {
            self.mark_dirty();
            return;
        }
        self.invalidate_data_attribute(node, name, old, new);
    }

    fn invalidate_data_attribute(
        &mut self,
        node: NodeId,
        name: &str,
        old: Option<&str>,
        new: Option<&str>,
    ) {
        if old == new {
            return;
        }
        if self
            .engine
            .attribute_affects_selectors(name, old.is_some() != new.is_some())
        {
            self.mark_restyle();
        }
        // Layout resolves attr() to text, so a cascade can produce the
        // same computed styles even when the generated text has changed.
        if self.styles.pseudo(node).is_some_and(|pseudo| {
            [pseudo.before.as_ref(), pseudo.after.as_ref()]
                .into_iter()
                .flatten()
                .any(|style| match &style.content {
                    style::ContentValue::Items(items) => items
                        .iter()
                        .any(|item| matches!(item, style::ContentItem::Attr(attr) if attr == name)),
                    _ => false,
                })
        }) {
            self.mark_layout();
        }
    }

    pub fn add_class(&mut self, node: NodeId, class: &str) {
        let old_value = self
            .doc
            .element(node)
            .and_then(|el| el.attr("class"))
            .map(str::to_string);
        self.doc.add_class(node, class);
        self.record_mutation(
            node,
            MutationKind::Attributes {
                name: "class".to_string(),
                old_value,
            },
        );
        self.mark_dirty();
    }

    pub fn remove_class(&mut self, node: NodeId, class: &str) {
        let old_value = self
            .doc
            .element(node)
            .and_then(|el| el.attr("class"))
            .map(str::to_string);
        self.doc.remove_class(node, class);
        self.record_mutation(
            node,
            MutationKind::Attributes {
                name: "class".to_string(),
                old_value,
            },
        );
        self.mark_dirty();
    }

    pub fn create_element(&mut self, tag: &str) -> NodeId {
        let el = self.doc.create_element(tag);
        self.mark_dirty();
        el
    }

    pub fn append(&mut self, parent: NodeId, child: NodeId) {
        if let Some(old) = self.doc.parent(child) {
            self.doc.remove_child(child);
            self.record_mutation(
                old,
                MutationKind::ChildList {
                    added: Vec::new(),
                    removed: vec![child],
                },
            );
        }
        self.doc.append_child(parent, child);
        self.record_mutation(
            parent,
            MutationKind::ChildList {
                added: vec![child],
                removed: Vec::new(),
            },
        );
        self.mark_dirty();
    }

    // ---- the wider mutation surface (WHATWG DOM, in Rust shape) -------------
    //
    // All of these mark the document dirty (restyle/relayout on the
    // next scene). The Window sweeps detached nodes out of focus,
    // selection, and the component registry on the next pump.

    /// `Node.insertBefore` (`None` reference = append).
    pub fn insert_before(&mut self, parent: NodeId, new: NodeId, reference: Option<NodeId>) {
        if let Some(old) = self.doc.parent(new) {
            self.record_mutation(
                old,
                MutationKind::ChildList {
                    added: Vec::new(),
                    removed: vec![new],
                },
            );
        }
        self.doc.insert_before(parent, new, reference);
        self.record_mutation(
            parent,
            MutationKind::ChildList {
                added: vec![new],
                removed: Vec::new(),
            },
        );
        self.mark_dirty();
    }

    /// `Node.replaceChild` — returns the replaced (detached) node.
    pub fn replace_child(&mut self, parent: NodeId, new: NodeId, old: NodeId) -> NodeId {
        let old = self.doc.replace_child(parent, new, old);
        self.record_mutation(
            parent,
            MutationKind::ChildList {
                added: vec![new],
                removed: vec![old],
            },
        );
        self.mark_dirty();
        old
    }

    /// `ChildNode.remove()` — detach the node and its subtree.
    pub fn remove(&mut self, node: NodeId) {
        if let Some(parent) = self.doc.parent(node) {
            self.record_mutation(
                parent,
                MutationKind::ChildList {
                    added: Vec::new(),
                    removed: vec![node],
                },
            );
        }
        self.doc.remove(node);
        self.mark_dirty();
    }

    /// `ChildNode.before(...)` / `after(...)` / `replaceWith(...)`.
    pub fn before(&mut self, node: NodeId, nodes: &[NodeId]) {
        self.doc.before(node, nodes);
        if let Some(parent) = self.doc.parent(node) {
            self.record_mutation(
                parent,
                MutationKind::ChildList {
                    added: nodes.to_vec(),
                    removed: Vec::new(),
                },
            );
        }
        self.mark_dirty();
    }

    pub fn after(&mut self, node: NodeId, nodes: &[NodeId]) {
        self.doc.after(node, nodes);
        if let Some(parent) = self.doc.parent(node) {
            self.record_mutation(
                parent,
                MutationKind::ChildList {
                    added: nodes.to_vec(),
                    removed: Vec::new(),
                },
            );
        }
        self.mark_dirty();
    }

    pub fn replace_with(&mut self, node: NodeId, nodes: &[NodeId]) {
        self.doc.replace_with(node, nodes);
        if let Some(parent) = self.doc.parent(nodes.first().copied().unwrap_or(node)) {
            self.record_mutation(
                parent,
                MutationKind::ChildList {
                    added: nodes.to_vec(),
                    removed: vec![node],
                },
            );
        }
        self.mark_dirty();
    }

    /// `ParentNode.replaceChildren(...)`.
    pub fn replace_children(&mut self, parent: NodeId, nodes: &[NodeId]) {
        let removed = self.doc.children(parent).to_vec();
        self.doc.replace_children(parent, nodes);
        self.record_mutation(
            parent,
            MutationKind::ChildList {
                added: nodes.to_vec(),
                removed,
            },
        );
        self.mark_dirty();
    }

    /// `Node.textContent` (get): concatenated descendant text of the
    /// light tree. Read-only (no dirty marking).
    pub fn text_content(&self, node: NodeId) -> String {
        self.doc.text_content(node)
    }

    /// `Node.textContent = ...` (set): replace the element's children
    /// with a single text node ("" removes all children); on a text
    /// node, set its data.
    pub fn set_text_content(&mut self, node: NodeId, text: &str) {
        if self.doc.text(node).is_some() {
            let old_value = self.doc.text(node).unwrap_or("").to_string();
            self.doc.set_text_content(node, text);
            self.record_mutation(node, MutationKind::CharacterData { old_value });
        } else {
            let removed = self.doc.children(node).to_vec();
            self.doc.set_text_content(node, text);
            let added = self.doc.children(node).to_vec();
            self.record_mutation(node, MutationKind::ChildList { added, removed });
        }
        self.mark_dirty();
    }

    /// `Node.cloneNode` — a detached copy (`deep` clones the subtree;
    /// shadow roots are never cloned). Detached, so nothing repaints
    /// until it attaches.
    pub fn clone_node(&mut self, node: NodeId, deep: bool) -> NodeId {
        self.doc.clone_node(node, deep)
    }

    /// `classList.toggle` (with optional `force`) — returns whether
    /// the class is now present.
    pub fn toggle_class(&mut self, node: NodeId, class: &str, force: Option<bool>) -> bool {
        let old_value = self
            .doc
            .element(node)
            .and_then(|el| el.attr("class"))
            .map(str::to_string);
        let r = self.doc.toggle_class(node, class, force);
        self.record_mutation(
            node,
            MutationKind::Attributes {
                name: "class".to_string(),
                old_value,
            },
        );
        self.mark_dirty();
        r
    }

    /// `classList.contains`.
    pub fn has_class(&self, node: NodeId, class: &str) -> bool {
        self.doc.has_class(node, class)
    }

    /// `classList.replace` — false (no-op) when `old` is absent.
    pub fn replace_class(&mut self, node: NodeId, old: &str, new: &str) -> bool {
        let old_value = self
            .doc
            .element(node)
            .and_then(|el| el.attr("class"))
            .map(str::to_string);
        let r = self.doc.replace_class(node, old, new);
        if r {
            self.record_mutation(
                node,
                MutationKind::Attributes {
                    name: "class".to_string(),
                    old_value,
                },
            );
            self.mark_dirty();
        }
        r
    }

    /// `dataset[key]` get: the `data-*` attribute for a camelCase key
    /// (`dataset_get(node, "fooBar")` reads `data-foo-bar`).
    pub fn dataset_get(&self, node: NodeId, key: &str) -> Option<String> {
        self.doc
            .element(node)
            .and_then(|el| el.attr(&dataset_attr(key)).map(str::to_string))
    }

    /// `dataset[key] = value` set (camelCase key).
    pub fn dataset_set(&mut self, node: NodeId, key: &str, value: &str) {
        self.set_attribute(node, &dataset_attr(key), value);
    }

    /// Is the node attached to the document?
    pub fn is_connected(&self, node: NodeId) -> bool {
        self.doc.is_connected(node)
    }

    /// The current scroll offset of a container element.
    pub fn scroll_offset(&self, node: NodeId) -> (f32, f32) {
        self.scroll
            .offsets
            .get(&node)
            .copied()
            .unwrap_or((0.0, 0.0))
    }

    /// The current page (viewport) scroll offset.
    pub fn page_scroll(&self) -> (f32, f32) {
        self.scroll.viewport_offset
    }

    /// Scroll the page (the viewport over document overflow) by a
    /// delta, clamped to the content extent. Emits Scroll targeted
    /// at the document root.
    pub fn scroll_page_by(&mut self, dx: f32, dy: f32) {
        self.ensure_scroll_ranges();
        let (ox, oy) = self.scroll.viewport_offset;
        let (ew, eh) = self.scroll.page_extent;
        let vp = self.last_viewport;
        let cx = (ox + dx).clamp(0.0, (ew - vp.0).max(0.0));
        let cy = (oy + dy).clamp(0.0, (eh - vp.1).max(0.0));
        if (cx, cy) != (ox, oy) {
            self.scroll.viewport_offset = (cx, cy);
            let root = self.doc.root();
            self.pending_events.push(Event::Scroll { target: root });
            self.mark_scroll(None);
        }
    }

    /// Set an absolute scroll offset on one axis of a container
    /// (`Some`) or the page (`None`). Clamps; emits Scroll on change.
    pub fn scroll_abs(&mut self, target: Option<NodeId>, vertical: bool, value: f32) {
        self.ensure_scroll_ranges();
        match target {
            Some(node) => {
                let (ox, oy) = self.scroll_offset(node);
                let (dx, dy) = if vertical {
                    (0.0, value - oy)
                } else {
                    (value - ox, 0.0)
                };
                self.scroll_by(node, dx, dy);
            }
            None => {
                let (ox, oy) = self.scroll.viewport_offset;
                let (dx, dy) = if vertical {
                    (0.0, value - oy)
                } else {
                    (value - ox, 0.0)
                };
                self.scroll_page_by(dx, dy);
            }
        }
    }

    /// Keyboard scrolling: arrows and PageUp/PageDown scroll the
    /// nearest clipping ancestor of `focused` (or the page when none);
    /// Home/End scroll to the edges. Returns whether the key was a
    /// scroll key.
    pub fn scroll_key(&mut self, focused: NodeId, key: &str, viewport: (f32, f32)) -> bool {
        let (dx, dy) = match key {
            "ArrowDown" => (0., 40.),
            "ArrowUp" => (0., -40.),
            "ArrowRight" => (40., 0.),
            "ArrowLeft" => (-40., 0.),
            "PageDown" | "PageUp" | "Home" | "End" => (0., 0.),
            _ => return false,
        };
        self.adopt_viewport(viewport);
        self.ensure_scroll_ranges();
        let container = self.scrollable_ancestor(focused);
        if matches!(key, "Home" | "End") {
            self.scroll_abs(container, true, if key == "Home" { 0. } else { f32::MAX });
            return true;
        }
        let dy = if matches!(key, "PageUp" | "PageDown") {
            let height = container
                .and_then(|n| self.layout.as_ref().and_then(|lb| find_box(lb, n)))
                .map_or(viewport.1, |b| b.height);
            height * if key == "PageUp" { -0.9 } else { 0.9 }
        } else {
            dy
        };
        match container {
            Some(n) => self.scroll_by(n, dx, dy),
            None => self.scroll_page_by(dx, dy),
        }
        true
    }

    /// Scroll a container by a delta, clamped to its content extent.
    /// Refresh stale ranges before applying the delta.
    pub fn scroll_by(&mut self, node: NodeId, dx: f32, dy: f32) {
        self.cancel_scroll_motion(node);
        self.ensure_scroll_ranges();
        let (ox, oy) = self.scroll_offset(node);
        self.apply_scroll(node, ox + dx, oy + dy);
    }

    fn apply_scroll(&mut self, node: NodeId, x: f32, y: f32) {
        let own = self
            .layout
            .as_ref()
            .and_then(|lb| lb.scroll_box(node).or_else(|| find_box(lb, node)))
            .map_or((0.0, 0.0), |b| (b.width, b.height));
        let (ox, oy) = self.scroll_offset(node);
        let (cx, cy) = self.scroll.clamp(node, x, y, own);
        if (cx, cy) != (ox, oy) {
            self.scroll.offsets.insert(node, (cx, cy));
            self.pending_events.push(Event::Scroll { target: node });
            self.mark_scroll(Some(node));
        }
    }

    /// Scroll `node` into view (`Element.scrollIntoView()` with the
    /// default `block: "nearest"`, per CSSOM View §7.1): adjusts every
    /// clipping ancestor's scroll offset — innermost first — and then
    /// the page's, just enough to reveal the node's box. A box larger
    /// than its scroller aligns its start edge.
    pub fn scroll_into_view(&mut self, node: NodeId, viewport: (f32, f32)) {
        for _ in 0..8 {
            let layout = self.layout_tree(viewport).clone();
            let Some(tb) = find_box(&layout, node) else {
                return;
            };
            // The nearest scroll container whose view of the box is
            // incomplete, innermost first.
            let mut adjusted = false;
            let mut anc = self.scrollable_ancestor(node);
            while let Some(container) = anc {
                let Some(cb) = find_box(&layout, container) else {
                    break;
                };
                let (dx, dy) = reveal_delta(
                    (tb.x, tb.y, tb.width, tb.height),
                    (cb.x, cb.y, cb.width, cb.height),
                );
                if dx != 0.0 || dy != 0.0 {
                    self.scroll_by(container, dx, dy);
                    adjusted = true;
                    break; // layout moved: recompute before the outer one
                }
                anc = self
                    .doc
                    .composed_parent(container)
                    .and_then(|parent| self.scrollable_ancestor(parent));
            }
            if !adjusted {
                break;
            }
        }
        // The page itself, when the box is outside the viewport.
        let layout = self.layout_tree(viewport).clone();
        if let Some(tb) = find_box(&layout, node) {
            let (dx, dy) = reveal_delta(
                (tb.x, tb.y, tb.width, tb.height),
                (0.0, 0.0, viewport.0, viewport.1),
            );
            if dx != 0.0 || dy != 0.0 {
                self.scroll_page_by(dx, dy);
            }
        }
    }

    /// Engine-produced events (Scroll, SlotChange), drained by the
    /// Window.
    pub(crate) fn drain_pending_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.pending_events)
    }

    // ---- selection ---------------------------------------------------------

    /// The current text selection, (anchor, focus).
    pub fn selection(&self) -> Option<(TextPoint, TextPoint)> {
        self.selection
    }

    /// Set (or clear) the text selection; marks the document dirty so
    /// the next scene paints the highlight.
    pub fn set_selection(&mut self, selection: Option<(TextPoint, TextPoint)>) {
        if self.selection != selection {
            self.selection = selection;
            self.mark_repaint();
        }
    }

    /// Expand a text point to the enclosing word — the double-click
    /// gesture. Word chars are alphanumeric plus `_`; on a non-word
    /// char, the symbol/whitespace run is selected instead (browser
    /// behavior). The range stays within the hit run — a word
    /// spanning a soft wrap clamps at the run edge (v1 gap).
    pub fn word_at(
        &mut self,
        viewport: (f32, f32),
        point: TextPoint,
    ) -> Option<(TextPoint, TextPoint)> {
        fn find(lb: &LayoutBox, point: TextPoint) -> Option<&layout::TextRun> {
            if let Some(run) = &lb.text
                && run.node == point.node
                && (run.start..run.start + run.carets.len()).contains(&point.offset)
            {
                return Some(run);
            }
            lb.children.iter().find_map(|c| find(c, point))
        }
        Self::run_word(find(self.layout_tree(viewport), point)?, point.offset)
    }

    fn run_word(run: &layout::TextRun, offset: usize) -> Option<(TextPoint, TextPoint)> {
        let chars: Vec<_> = run.content.chars().collect();
        let index = (offset - run.start).min(chars.len().checked_sub(1)?);
        let class = |c: char| (c.is_alphanumeric() || c == '_', c.is_whitespace());
        let category = class(chars[index]);
        let mut start = index;
        let mut end = index + 1;
        while start > 0 && class(chars[start - 1]) == category {
            start -= 1;
        }
        while end < chars.len() && class(chars[end]) == category {
            end += 1;
        }
        let point = |i| TextPoint {
            node: run.node,
            offset: run.start + i,
        };
        Some((point(start), point(end)))
    }

    /// The painted text caret, if any (see the field docs).
    pub fn caret(&self) -> Option<(TextPoint, [f32; 4])> {
        self.caret
    }

    /// Set (or clear) the painted text caret; marks the document
    /// dirty.
    pub fn set_caret(&mut self, caret: Option<(TextPoint, [f32; 4])>) {
        if self.caret != caret {
            self.caret = caret;
            self.mark_repaint();
        }
    }

    /// Resolve a point (CSS pixels) to a text position, for any text
    /// (light or shadow). Widgets use this for their internal text.
    pub fn hit_text_any(&mut self, point: (f32, f32), viewport: (f32, f32)) -> Option<TextPoint> {
        self.relayout_if_needed(viewport);
        let (node, offset) = layout::hit_text(self.layout.as_ref()?, &self.styles, point)?;
        Some(TextPoint { node, offset })
    }

    fn selection_hit(
        &mut self,
        point: (f32, f32),
        viewport: (f32, f32),
    ) -> Option<layout::TextHit<'_>> {
        if point.0 < 0. || point.1 < 0. || point.0 >= viewport.0 || point.1 >= viewport.1 {
            return None;
        }
        self.relayout_if_needed(viewport);
        layout::selection_hit(self.layout.as_ref()?, &self.styles, point)
    }

    fn click_unit(
        &mut self,
        line: bool,
        point: (f32, f32),
        viewport: (f32, f32),
    ) -> Option<(TextPoint, TextPoint)> {
        let hit = self.selection_hit(point, viewport)?;
        if !line {
            let word = Self::run_word(hit.run, hit.character)?;
            return style::scope_of(&self.doc, word.0.node)
                .is_none()
                .then_some(word);
        }
        let mut runs = hit
            .siblings
            .iter()
            .filter_map(|b| b.text.as_ref())
            .filter(|r| r.line == hit.run.line && !r.carets.is_empty());
        let first = runs.next()?;
        let last = runs.next_back().unwrap_or(first);
        let start = TextPoint {
            node: first.node,
            offset: first.start,
        };
        let end = TextPoint {
            node: last.node,
            offset: last.start + last.carets.len() - 1,
        };
        (style::scope_of(&self.doc, start.node).is_none()
            && style::scope_of(&self.doc, end.node).is_none())
        .then_some((start, end))
    }

    /// Resolve a point (CSS pixels) to a text position for selection.
    /// Only light-DOM text participates: shadow trees (including
    /// widget internals) manage their own selections.
    pub fn hit_text(&mut self, point: (f32, f32), viewport: (f32, f32)) -> Option<TextPoint> {
        let hit = self.selection_hit(point, viewport)?;
        let p = TextPoint {
            node: hit.run.node,
            offset: hit.offset,
        };
        if style::scope_of(&self.doc, p.node).is_some() {
            return None;
        }
        Some(p)
    }

    /// The selected text, extracted from the layout's (collapsed,
    /// rendered) runs: soft-wrapped runs of one text node join
    /// directly, different text nodes join with a newline (the block
    /// boundary approximation). `None` when there is no selection or
    /// it is collapsed. Note the text is the RENDERED text — a widget
    /// selection includes its caret `|` (widgets copy their own value
    /// instead; this is for document selections).
    pub fn selected_text(&mut self, viewport: (f32, f32)) -> Option<String> {
        let (ranks, s, e) = self.ordered_selection()?;
        self.range_text(viewport, (ranks, s, e))
    }

    fn range_text(
        &mut self,
        viewport: (f32, f32),
        (ranks, s, e): SelectionPaint,
    ) -> Option<String> {
        let layout = self.layout_tree(viewport);
        let mut runs = Vec::new();
        extract_selected(layout, &ranks, &s, &e, &mut runs);
        if runs.is_empty() {
            return None;
        }
        let mut out = String::new();
        let mut prev_rank = None;
        for (r, t) in runs {
            if prev_rank.is_some_and(|p| p != r) {
                out.push('\n');
            }
            out.push_str(&t);
            prev_rank = Some(r);
        }
        Some(out).filter(|t| !t.is_empty())
    }

    /// The selection ordered in document order, with per-node ranks
    /// for painting. `None` when there is no selection or it is
    /// collapsed (a caret — nothing to highlight).
    fn ordered_selection(&self) -> Option<SelectionPaint> {
        let (a, b) = self.selection?;
        (a != b).then(|| self.order_points(a, b))
    }

    fn order_points(&self, a: TextPoint, b: TextPoint) -> SelectionPaint {
        let mut ranks = std::collections::HashMap::new();
        let mut i = 0u32;
        for root in self.doc.tree_roots() {
            self.doc.walk_from(root, &mut |_, n| {
                ranks.insert(n, i);
                i += 1;
            });
        }
        let key = |p: &TextPoint| (ranks.get(&p.node).copied().unwrap_or(u32::MAX), p.offset);
        let (s, e) = if key(&a) <= key(&b) { (a, b) } else { (b, a) };
        (ranks, s, e)
    }

    /// The light-DOM children currently assigned to a slot.
    pub fn assigned_nodes(&self, slot: NodeId) -> Vec<NodeId> {
        self.doc.assigned_nodes(slot)
    }

    /// Store populated slots only. Absence and an empty assignment are
    /// equivalent, including on initial mount and after a slot is removed.
    pub(crate) fn check_slot_changes(&mut self, notified: &mut std::collections::HashSet<NodeId>) {
        if !self.doc.take_slots_dirty() {
            return;
        }
        let mut previous = std::mem::take(&mut self.slot_assignments);
        for root in self.doc.tree_roots().into_iter().skip(1) {
            self.doc.walk_from(root, &mut |doc, slot| {
                if !doc.element(slot).is_some_and(|el| el.tag == "slot") {
                    return;
                }
                let now = doc.assigned_nodes(slot);
                let old = previous.remove(&slot).unwrap_or_default();
                if old != now && notified.insert(slot) {
                    self.pending_events.push(Event::SlotChange { target: slot });
                }
                if !now.is_empty() {
                    self.slot_assignments.insert(slot, now);
                }
            });
        }
        for slot in previous.into_keys() {
            if notified.insert(slot) {
                self.pending_events.push(Event::SlotChange { target: slot });
            }
        }
    }

    /// The nearest ancestor of `node` (including it) that clips its
    /// overflow — the wheel-event scroll target.
    pub fn scrollable_ancestor(&self, node: NodeId) -> Option<NodeId> {
        let mut cur = Some(node);
        while let Some(n) = cur {
            if self
                .styles_at_last_relayout(n)
                .is_some_and(|s| s.overflow.x.clips() || s.overflow.y.clips())
            {
                return Some(n);
            }
            cur = self.doc.composed_parent(n);
        }
        None
    }

    /// The page's scrollbar for one axis (a viewport edge strip),
    /// when the page overflows.
    fn page_scrollbar(&self, vertical: bool, viewport: (f32, f32)) -> Option<Scrollbar> {
        let (ew, eh) = self.scroll.page_extent;
        let (ox, oy) = self.scroll.viewport_offset;
        if vertical {
            Scrollbar::for_range(
                None,
                true,
                [viewport.0 - SCROLLBAR_W, 0.0, SCROLLBAR_W, viewport.1],
                viewport.1,
                eh,
                oy,
            )
        } else {
            Scrollbar::for_range(
                None,
                false,
                [0.0, viewport.1 - SCROLLBAR_W, viewport.0, SCROLLBAR_W],
                viewport.0,
                ew,
                ox,
            )
        }
    }

    /// Hit-test scrollbars at a point: the page's viewport-edge
    /// strips first (they paint on top), then clipping containers,
    /// topmost (last-painted) first.
    pub fn scrollbar_at(&mut self, point: (f32, f32), viewport: (f32, f32)) -> Option<Scrollbar> {
        self.relayout_if_needed(viewport);
        for vertical in [true, false] {
            if let Some(sb) = self.page_scrollbar(vertical, viewport) {
                if in_rect(point, sb.track) {
                    return Some(sb);
                }
            }
        }
        scrollbar_hit(self.layout.as_ref()?, &self.styles, &self.scroll, point)
    }

    /// Does the element clip its overflow (making it a scroll
    /// container)? Reads the styles of the last relayout.
    pub fn is_scroll_container(&self, node: NodeId) -> bool {
        self.styles_at_last_relayout(node)
            .is_some_and(|s| s.overflow.x.clips() || s.overflow.y.clips())
    }

    fn styles_at_last_relayout(&self, node: NodeId) -> Option<&style::ComputedStyle> {
        self.styles.get(node)
    }

    /// Queue a mutation record for observer delivery. v1: only the
    /// light DOM is observable (shadow-internal churn — e.g. widget
    /// re-renders — is not reported).
    pub(crate) fn record_mutation(&mut self, target: NodeId, kind: MutationKind) {
        if style::scope_of(&self.doc, target).is_some() {
            return;
        }
        self.mutation_log.push(MutationRecord { target, kind });
    }

    /// Drain the pending mutation records (the Window delivers them).
    pub(crate) fn take_mutation_log(&mut self) -> Vec<MutationRecord> {
        std::mem::take(&mut self.mutation_log)
    }

    /// Are mutation records pending delivery?
    pub(crate) fn has_mutation_records(&self) -> bool {
        !self.mutation_log.is_empty()
    }

    // ---- render pipeline --------------------------------------------------

    /// Compute the animated styles for the current inputs (viewport,
    /// style state, clock).
    fn compute_styles(&mut self, viewport: (f32, f32)) -> StyleMap {
        self.style_pass_count += 1;
        self.engine.set_media_size(viewport.0, viewport.1);
        let natural = self
            .engine
            .compute_styles_with(&self.doc, &self.style_state);

        self.animator.animate(
            &self.styles,
            natural,
            self.now,
            self.engine.keyframes(),
            viewport,
        )
    }

    /// The `@font-face` descriptor alias for a face:
    /// `ff-{family}-w{weight}-i{italic}`.
    fn font_alias(face: &style::FontFaceDecl) -> String {
        format!(
            "ff-{}-w{}-i{}",
            face.family,
            face.weight.map(|(lo, _)| lo).unwrap_or(400),
            face.italic.unwrap_or(false) as u8,
        )
    }

    /// Push `@font-face` url sources into the layout shaper's fontdb
    /// (with descriptor aliases), idempotently. Called per relayout.
    fn register_font_faces(&mut self) {
        for face in self.engine.font_faces().to_vec() {
            let alias = Self::font_alias(&face);
            for url in &face.urls {
                if let Some(bytes) = self.fonts.get(url).cloned() {
                    layout::shaper::provide_font(&bytes, Some(&alias));
                }
            }
        }
    }

    fn relayout_with_current_styles(&mut self, viewport: (f32, f32)) {
        self.invalidate_scene();
        self.register_font_faces();
        // Discard per-node resources for detached subtrees.
        let doc = &self.doc;
        self.effects.retain(|n, _| visual_connected(doc, *n));
        self.translations.retain(|n, _| visual_connected(doc, *n));
        self.retention
            .reserved
            .retain(|n| visual_connected(doc, *n));
        self.layout_overrides
            .retain(|n, _| visual_connected(doc, *n));
        // Lend layout the effective sizes for all passes, including scroll
        // clamping. Swap only the affected fields, even for large documents.
        for (&node, sizing) in &mut self.layout_overrides {
            sizing.swap(&mut self.styles, node);
        }
        self.svg_cache.retain(|n, _| doc.is_connected(*n));
        let images = &self.images;
        let intrinsics = move |doc: &dom::Document, node: NodeId| {
            let el = doc.element(node)?;
            // <canvas>/<svg>/<iframe>: the width/height attributes
            // (300x150 default; svg falls back to the viewBox aspect
            // ratio). An iframe's content box is an external surface.
            if el.tag == "canvas" || el.tag == "svg" || el.tag == "iframe" {
                let w = el
                    .attr("width")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(300.0);
                let h = el
                    .attr("height")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(150.0);
                return Some((w, h));
            }
            el.attr("src")
                .and_then(|src| images.get(src))
                .map(|(_, dims)| *dims)
        };
        let mut scroll = std::mem::take(&mut self.scroll);
        self.last_viewport = viewport;
        let update = self.layout_update.take();
        let reused = update.as_ref().is_some_and(|(root, nodes)| {
            self.layout.as_mut().is_some_and(|layout| {
                layout.update_flex_sizes(doc, &self.styles, &intrinsics, &mut scroll, *root, nodes)
            })
        });
        let mut layout = if reused {
            self.reused_sizing_count += 1;
            self.layout.take().unwrap()
        } else {
            self.relayout_count += 1;
            layout::PositionedLayout::new_with_sizing_cache(
                doc,
                &self.styles,
                viewport,
                &intrinsics,
                &mut scroll,
                update.is_some(),
            )
        };
        scroll.page_extent = page_extent_for(&layout, scroll.viewport_offset);
        if clamp_scroll_state(&mut scroll, &layout, viewport) {
            layout.reposition(&self.styles, &scroll);
        }
        self.scroll_dirty = false;
        self.scroll = scroll;
        for (&node, sizing) in &mut self.layout_overrides {
            sizing.swap(&mut self.styles, node);
        }
        self.layout_dirty = false;
        self.fraction_path = None;
        self.root_flow_only = false;
        self.popups.retain_mut(|popup| {
            popup.path.clear();
            if !visual_connected(doc, popup.node) {
                return false;
            }
            // A connected popup may temporarily have no box (display: none).
            locate(&layout, popup.node, &mut popup.path);
            true
        });
        self.layout = Some(layout);
    }

    /// Full style computations, excluding incremental hover and animation updates.
    pub fn style_pass_count(&self) -> u64 {
        self.style_pass_count
    }

    /// How many full layout passes this document has run
    /// (diagnostics: restyles that only touch paint-level properties
    /// reuse the cached layout and don't count).
    pub fn relayout_count(&self) -> u64 {
        self.relayout_count
    }

    /// Resizing passes that reused the existing Taffy tree.
    pub fn reused_sizing_count(&self) -> u64 {
        self.reused_sizing_count
    }

    /// Scenes built for this document, excluding cached scene reads.
    pub fn scene_build_count(&self) -> u64 {
        self.scene_build_count
    }

    /// Paint items whose transforms were updated in place.
    pub fn scene_reused_item_count(&self) -> u64 {
        self.retention.assembled_items
    }

    /// Scroll-only position passes, excluding full layouts.
    pub fn position_update_count(&self) -> u64 {
        self.position_update_count
    }

    fn relayout_if_needed(&mut self, viewport: (f32, f32)) {
        self.adopt_viewport(viewport);
        self.update_styles_and_layout(viewport);
        if self.scroll_dirty {
            let layout = self.layout.as_mut().unwrap();
            if let Some(node) = self.scroll_target {
                layout.reposition_container(node, &self.styles, &self.scroll);
            } else {
                layout.reposition(&self.styles, &self.scroll);
            }
            self.scroll_dirty = false;
            self.position_update_count += 1;
        }
    }

    fn update_styles_and_layout(&mut self, viewport: (f32, f32)) {
        if self.layout.is_some() && !self.restyle_only {
            if self.styled_hover == self.style_state.hovered {
                if self.layout_dirty {
                    self.relayout_with_current_styles(viewport);
                }
                return;
            }
            if self.last_viewport == viewport
                && let Some(updates) = self.engine.hover_updates(
                    &self.doc,
                    &self.style_state,
                    self.styled_hover,
                    &self.styles,
                    &|node| self.animator.base(node).or_else(|| self.styles.get(node)),
                )
            {
                self.styled_hover = self.style_state.hovered;
                self.layout.as_mut().unwrap().discard_sizing_cache();
                if self.animator.apply_hover(
                    &mut self.styles,
                    updates,
                    self.now,
                    self.engine.keyframes(),
                    viewport,
                ) || self.layout_dirty
                {
                    self.relayout_with_current_styles(viewport);
                }
                return;
            }
        }

        self.styled_hover = self.style_state.hovered;
        // Use the same animated styles for the geometry check and layout.
        let styles = self.compute_styles(viewport);
        let needs_layout =
            self.layout_dirty || self.layout.is_none() || !paint_only_change(&self.styles, &styles);
        self.styles = styles;
        if let Some(layout) = &mut self.layout {
            layout.discard_sizing_cache();
        }
        self.restyle_only = false;
        if needs_layout {
            self.layout = None;
            self.relayout_with_current_styles(viewport);
        }
    }

    /// The positioned box tree, computing it on first use.
    pub fn layout_tree(&mut self, viewport: (f32, f32)) -> &LayoutBox {
        self.relayout_if_needed(viewport);
        self.layout.as_ref().unwrap()
    }

    /// Resolve a point (CSS pixels) to the deepest box's node:
    /// children first, text runs resolving to their parent element.
    /// Component retargeting happens in `Window`.
    pub fn hit_test(&mut self, point: (f32, f32), viewport: (f32, f32)) -> Option<NodeId> {
        self.relayout_if_needed(viewport);
        let layout = self.layout.as_ref()?;
        let styles = self.visual_styles();
        for popup in self.popups.iter().rev() {
            if let Some((_, lb, _, xf, _)) = popup.layer(layout, &styles, viewport)
                && let Some(inv) = style::transform_invert(xf)
                && let Some(hit) = hit_node(
                    lb,
                    &styles,
                    style::transform_point(inv, point.0, point.1),
                    &self.doc,
                )
            {
                return Some(hit);
            }
        }
        let mut flow_only = self.root_flow_only;
        let result = hit_context(layout, &styles, point, &self.doc, &mut flow_only);
        self.root_flow_only = flow_only;
        result
    }

    /// Map a viewport point to fractions of a box, including all ancestor
    /// transforms. Fractions outside the box support captured drag gestures.
    pub fn box_fraction(
        &mut self,
        node: NodeId,
        point: (f32, f32),
        viewport: (f32, f32),
    ) -> Option<(f32, f32)> {
        self.relayout_if_needed(viewport);
        let mut lb = &**self.layout.as_ref()?;
        if self
            .fraction_path
            .as_ref()
            .is_none_or(|(id, _)| *id != node)
        {
            let mut path = Vec::new();
            if !locate(lb, node, &mut path) {
                return None;
            }
            self.fraction_path = Some((node, path));
        }
        // Only child indices survive a scroll or transform. Read live geometry.
        let styles = self.visual_styles();
        let mut local = point;
        for &i in &self.fraction_path.as_ref()?.1 {
            local = unxf_point(lb, &styles, local)?;
            lb = &lb.children[i];
        }
        let (x, y) = unxf_point(lb, &styles, local)?;
        (lb.width > 0. && lb.height > 0.).then(|| ((x - lb.x) / lb.width, (y - lb.y) / lb.height))
    }

    fn visual_styles(&self) -> VisualStyles<'_> {
        VisualStyles {
            css: &self.styles,
            effects: &self.effects,
            translations: &self.translations,
            reserved: &self.retention.reserved,
            popups: &self.popups,
        }
    }

    /// Is the cached scene stale (a rebuild is due)?
    pub(crate) fn scene_is_stale(&self) -> bool {
        self.scene.is_none() || !self.retention.pending.is_empty()
    }

    /// The scene to paint this frame. Rebuilds style → layout → scene
    /// if anything is dirty.
    pub fn scene(&mut self, viewport: (f32, f32)) -> &Scene {
        self.scene_with_fragments(viewport, HashMap::new())
    }

    /// Like [`Document::scene`], but with component paint fragments
    /// (the Window collects them from `Component::paint` hooks).
    pub(crate) fn scene_with_fragments(
        &mut self,
        viewport: (f32, f32),
        fragments: HashMap<NodeId, Canvas2d>,
    ) -> &Scene {
        if !self.retention.pending.is_empty() {
            if self.last_viewport == viewport && fragments.is_empty() {
                let scene = self.scene.as_mut().unwrap();
                for node in self.retention.pending.drain() {
                    self.retention.assembled_items += self.retention.panels[&node].assemble(
                        scene,
                        self.effects.get(&node).copied().unwrap_or_default(),
                        self.translations.get(&node).copied().unwrap_or_default(),
                    );
                }
            } else {
                self.mark_repaint();
            }
        }
        if self.scene.is_none() || self.last_viewport != viewport {
            self.relayout_if_needed(viewport);
            let sel = self.ordered_selection();
            let mut caret = self.caret.map(|(point, fallback)| {
                let color = self
                    .doc
                    .parent(point.node)
                    .and_then(|parent| self.styles.get(parent))
                    .and_then(|style| style.caret_color)
                    .map_or(fallback, |color| {
                        color_u8(color.r, color.g, color.b, color.a)
                    });
                (point, color)
            });
            let mut scene = Scene::new();
            // Ship @font-face registrations to the backend.
            for face in self.engine.font_faces().to_vec() {
                let alias = Self::font_alias(&face);
                for url in &face.urls {
                    if let Some(bytes) = self.fonts.get(url).cloned() {
                        scene.fonts.push((alias.clone(), bytes));
                    }
                }
            }
            let mut painters = std::mem::take(&mut self.canvas_painters);
            let mut candidates = HashMap::new();
            if self.popups.is_empty()
                && painters.is_empty()
                && fragments.is_empty()
                && sel.is_none()
                && caret.is_none()
            {
                candidates.extend(
                    self.retention
                        .reserved
                        .iter()
                        .map(|&id| (id, retention::Candidate::default())),
                );
                // Preserve opportunistic reuse for single-node motion
                // alongside explicitly reserved targets.
                let mut translations = self
                    .translations
                    .keys()
                    .copied()
                    .filter(|id| !self.retention.reserved.contains(id));
                let single = if let Some(id) = translations.next() {
                    translations.next().is_none().then_some(id)
                } else {
                    let mut effects = self
                        .effects
                        .iter()
                        .filter(|(id, _)| !self.retention.reserved.contains(id));
                    effects
                        .next()
                        .filter(|(_, effect)| effect.transformed() && effects.next().is_none())
                        .map(|(&id, _)| id)
                };
                if let Some(id) = single {
                    candidates.insert(id, retention::Candidate::default());
                }
            }
            let mut cx = PaintCx {
                viewport,
                canvas_fill: paint_canvas_background(
                    &mut scene,
                    &self.doc,
                    &self.styles,
                    &background::Context {
                        images: &self.images,
                        scroll: &self.scroll,
                        viewport,
                    },
                ),
                candidates,
                cache: &mut self.svg_cache,
            };
            build_scene(
                self.layout.as_ref().unwrap(),
                &VisualStyles {
                    reserved: &self.retention.reserved,
                    css: &self.styles,
                    effects: &self.effects,
                    translations: &self.translations,
                    popups: &self.popups,
                },
                &self.doc,
                &self.images,
                &self.scroll,
                None,
                sel.as_ref(),
                &mut caret,
                &mut painters,
                &fragments,
                &mut cx,
                &mut scene,
            );
            self.retention.panels.clear();
            // Group effects and external surfaces can depend on other entries.
            if !cx.candidates.is_empty()
                && scene.order.iter().all(|&(kind, _)| {
                    matches!(
                        kind,
                        paint::ORDER_RECT
                            | paint::ORDER_TEXT
                            | paint::ORDER_IMAGE
                            | paint::ORDER_GRADIENT
                    )
                })
            {
                self.retention
                    .panels
                    .extend(cx.candidates.into_iter().filter_map(|(node, candidate)| {
                        // A fragmented box can paint in multiple contexts.
                        (candidate.occurrences == 1).then_some((node, candidate.panel?))
                    }));
            }
            self.canvas_painters = painters;
            // A caret whose text node produced no run (empty field)
            // or no box at all (an empty line): paint at the node's
            // box, else at its nearest ancestor's box left edge —
            // the empty line's span still has its min-height box.
            if let Some((cp, color)) = caret {
                let layout = self.layout.as_ref().unwrap();
                let mut cur = Some(cp.node);
                let mut target = None;
                while let Some(n) = cur {
                    if let Some(b) = find_box(layout, n) {
                        target = Some(b);
                        break;
                    }
                    cur = self.doc.parent(n);
                }
                if let Some(b) = target {
                    let mut rect = paint::RectItem::filled(b.x - 0.75, b.y, 1.5, b.height, color);
                    rect.clip = None;
                    rect.transform = paint::TRANSFORM_IDENTITY;
                    scene.push_rect(rect);
                }
            }
            // Page scrollbars paint last: above all content.
            for vertical in [true, false] {
                if let Some(sb) = self.page_scrollbar(vertical, viewport) {
                    sb.paint(None, &paint::TRANSFORM_IDENTITY, &mut scene);
                }
            }
            self.scene = Some(scene);
            self.scene_build_count += 1;
            self.sync_iframe_layouts();
        }
        self.scene.as_ref().unwrap()
    }

    /// Diff the iframe surfaces in the freshly-built scene against the
    /// last reported layouts and notify registered hosts. Iframes that
    /// are still in the document but no longer rendered
    /// (`display:none`) report `visible = false`; removed ones detach.
    fn sync_iframe_layouts(&mut self) {
        let surfaces = self
            .scene
            .as_ref()
            .map(|scene| scene.surfaces.clone())
            .unwrap_or_default();
        let mut current: HashMap<NodeId, IframeLayout> = HashMap::new();
        for item in &surfaces {
            let layout = iframe::layout_from_surface(&self.doc, item);
            current.insert(layout.node, layout);
        }

        // Previously seen iframes that are no longer in the scene.
        let mut known: Vec<NodeId> = current.keys().copied().collect();
        known.extend(self.iframe_layouts.keys().copied());
        known.extend(self.iframe_surfaces.keys().copied());
        known.sort_by_key(|node| node.0);
        known.dedup();
        for node in known {
            if current.contains_key(&node) {
                continue;
            }
            let still_iframe = self.doc.is_connected(node)
                && self.doc.element(node).is_some_and(|el| el.tag == "iframe");
            if still_iframe {
                let last = self.iframe_layouts.get(&node);
                current.insert(node, iframe::hidden_layout(&self.doc, node, last));
            } else if let Some(mut surface) = self.iframe_surfaces.remove(&node) {
                surface.detached();
            }
        }

        // Notify registered surfaces whose reported layout changed.
        let registered: Vec<NodeId> = self.iframe_surfaces.keys().copied().collect();
        for node in registered {
            let Some(layout) = current.get(&node) else {
                continue;
            };
            if self.iframe_layouts.get(&node) == Some(layout) {
                continue;
            }
            if let Some(surface) = self.iframe_surfaces.get_mut(&node) {
                surface.layout_changed(layout);
            }
        }
        self.iframe_layouts = current;
    }
}

// ---- paint order (CSS 2.1 App E, simplified) -------------------------------
//
// Children paint in layers within a stacking context: negative
// z-index (ascending), then in-flow (document order), then positioned
// boxes with z-auto/z ≥ 0 — the last HOISTED out of in-flow subtrees
// to the context's top layer, so e.g. a component's popup paints
// above whatever block content follows its host. Stacking-context
// boundaries: the root, positioned elements with an explicit z-index,
// and (a deviation that keeps clipping sane) overflow-clipping
// containers — positioned content inside a scroller orders within it.
// Deep negative-z descendants of in-flow subtrees stay local.

// Generated text runs retain the pseudo-element's metrics and color.
fn generated_layout_eq(
    old: Option<&style::PseudoStyles>,
    new: Option<&style::PseudoStyles>,
) -> bool {
    let same = |a: Option<&style::ComputedStyle>, b: Option<&style::ComputedStyle>| match (a, b) {
        (Some(a), Some(b)) => a.layout_eq(b) && a.color == b.color,
        (None, None) => true,
        _ => false,
    };
    same(
        old.and_then(|p| p.before.as_ref()),
        new.and_then(|p| p.before.as_ref()),
    ) && same(
        old.and_then(|p| p.after.as_ref()),
        new.and_then(|p| p.after.as_ref()),
    )
}

/// Are two style maps equal except for paint-level properties?
/// (Same nodes, and `layout_eq` on every style.) A node appearing or
/// disappearing always counts as a layout change.
fn paint_only_change(old: &StyleMap, new: &StyleMap) -> bool {
    old.iter().all(|(n, o)| {
        new.get(n).is_some_and(|s| o.layout_eq(s))
            && generated_layout_eq(old.pseudo(n), new.pseudo(n))
    }) && new
        .iter()
        .all(|(n, s)| old.get(n).is_some_and(|o| o.layout_eq(s)))
}

fn border_pattern(side: style::BorderStyle) -> paint::BorderPattern {
    match side {
        style::BorderStyle::Dashed => paint::BorderPattern::Dashed,
        style::BorderStyle::Dotted => paint::BorderPattern::Dotted,
        style::BorderStyle::Double => paint::BorderPattern::Double,
        style::BorderStyle::Groove => paint::BorderPattern::Groove,
        style::BorderStyle::Ridge => paint::BorderPattern::Ridge,
        style::BorderStyle::Inset => paint::BorderPattern::Inset,
        style::BorderStyle::Outset => paint::BorderPattern::Outset,
        _ => paint::BorderPattern::Solid,
    }
}

fn paint_segments(
    scene: &mut Scene,
    sides: impl IntoIterator<
        Item = (
            style::BorderStyle,
            style::Color,
            f32,
            bool,
            f32,
            f32,
            f32,
            f32,
        ),
    >,
    clip: Option<paint::Clip>,
    xf: style::Transform2D,
    opacity: f32,
) {
    for (bs, color, w, horizontal, x, y, len, thick) in sides {
        if w <= 0.0
            || len <= 0.0
            || color.a == 0
            || matches!(bs, style::BorderStyle::None | style::BorderStyle::Hidden)
        {
            continue;
        }
        let color = fade(color_u8(color.r, color.g, color.b, color.a), opacity);
        let (width, height) = if horizontal {
            (len, thick)
        } else {
            (thick, len)
        };
        let mut r = paint::RectItem::filled(x, y, width, height, color);
        // Collapsed edges occupy a single strip. Use the same pattern
        // shader as ordinary boxes, with only the top or left side active.
        let pattern = match bs {
            style::BorderStyle::Inset => paint::BorderPattern::Groove,
            style::BorderStyle::Outset => paint::BorderPattern::Ridge,
            _ => border_pattern(bs),
        };
        if pattern != paint::BorderPattern::Solid {
            let side = if horizontal { 0 } else { 3 };
            let mut widths = [0.; 4];
            widths[side] = thick;
            r.border_widths = Some(widths);
            r.border_patterns[side] = pattern;
            r.border_color[side] = color;
            r.color = [0.; 4];
        }
        r.clip = clip;
        r.transform = xf;
        scene.push_rect(r);
    }
}

/// A box's paint layer within its context: `Neg(z)` paints below
/// in-flow content; `Pos(ord)` hoists to the context's top layer
/// (ord 0 = positioned z-auto, else z).
enum Layer {
    Popup,
    Neg(i32),
    Flow,
    Pos(i32),
}

// A rendered shadow descendant is connected through its host.
fn visual_connected(doc: &dom::Document, mut node: NodeId) -> bool {
    while let Some(parent) = doc.flat_parent(node) {
        node = parent;
    }
    node == doc.root()
}

#[derive(Default, PartialEq, Clone)]
struct Sizing {
    width: Option<style::Length>,
    height: Option<style::Length>,
    basis: Option<style::Length>,
    grow: Option<f32>,
}

impl Sizing {
    fn swap(&mut self, styles: &mut StyleMap, node: NodeId) {
        if styles.get(node).is_none() {
            return;
        }
        let style = styles.ensure(node);
        for (input, field) in [
            (&mut self.width, &mut style.width),
            (&mut self.height, &mut style.height),
            (&mut self.basis, &mut style.flex_basis),
        ] {
            if let Some(value) = input {
                std::mem::swap(value, field);
            }
        }
        if let Some(value) = &mut self.grow {
            std::mem::swap(value, &mut style.flex_grow);
        }
    }
}

/// A batch of temporary sizing writes. The batch is applied when the
/// closure passed to [Window::update_layout] returns.
#[derive(Default)]
pub struct LayoutUpdate {
    changes: HashMap<NodeId, Sizing>,
}

impl LayoutUpdate {
    /// Set width in CSS pixels, subject to normal layout constraints.
    pub fn set_width_px(&mut self, node: NodeId, px: f32) {
        if valid_size(px) {
            self.changes.entry(node).or_default().width = Some(style::Length::Px(px));
        }
    }

    /// Set height in CSS pixels.
    pub fn set_height_px(&mut self, node: NodeId, px: f32) {
        if valid_size(px) {
            self.changes.entry(node).or_default().height = Some(style::Length::Px(px));
        }
    }

    /// Set the flex base size in CSS pixels.
    pub fn set_flex_basis_px(&mut self, node: NodeId, px: f32) {
        if valid_size(px) {
            self.changes.entry(node).or_default().basis = Some(style::Length::Px(px));
        }
    }

    /// Set the unitless share of positive free space.
    pub fn set_flex_grow(&mut self, node: NodeId, factor: f32) {
        if valid_size(factor) {
            self.changes.entry(node).or_default().grow = Some(factor);
        }
    }

    fn apply(self, doc: &mut Document, root: NodeId) {
        let mut nodes = Vec::new();
        let mut flex_only = true;
        for (node, update) in self.changes {
            if !doc.doc.is_element(node) || !visual_connected(&doc.doc, node) {
                continue;
            }
            let sizing = doc.layout_overrides.entry(node).or_default();
            if update.width.is_some() && sizing.width != update.width {
                sizing.width = update.width;
                flex_only = false;
            }
            if update.height.is_some() && sizing.height != update.height {
                sizing.height = update.height;
                flex_only = false;
            }
            if update.basis.is_some() && sizing.basis != update.basis {
                sizing.basis = update.basis;
                nodes.push(node);
            }
            if update.grow.is_some() && sizing.grow != update.grow {
                sizing.grow = update.grow;
                if !nodes.contains(&node) {
                    nodes.push(node);
                }
            }
        }
        if flex_only && nodes.is_empty() {
            return;
        }
        if flex_only && !doc.layout_dirty {
            doc.layout_update = Some((root, nodes));
        } else if flex_only
            && let Some((pending_root, pending)) = &mut doc.layout_update
            && *pending_root == root
        {
            for node in nodes {
                if !pending.contains(&node) {
                    pending.push(node);
                }
            }
        } else {
            doc.layout_update = None;
        }
        doc.layout_dirty = true;
        doc.mark_repaint();
    }
}

fn valid_size(value: f32) -> bool {
    value.is_finite() && value >= 0.
}

/// Temporary sizing inputs. Negative or non-finite values are ignored.
pub struct LayoutOverride<'a> {
    document: &'a mut Document,
    node: NodeId,
}

impl LayoutOverride<'_> {
    fn set(self, value: f32, update: impl FnOnce(&mut Sizing)) {
        let doc = self.document;
        if !valid_size(value)
            || !doc.doc.is_element(self.node)
            || !visual_connected(&doc.doc, self.node)
        {
            return;
        }
        let sizing = doc.layout_overrides.entry(self.node).or_default();
        let old = sizing.clone();
        update(sizing);
        if *sizing != old {
            doc.mark_layout();
        }
    }

    /// Set width in CSS pixels, subject to normal box sizing and constraints.
    pub fn width_px(self, px: f32) {
        self.set(px, |s| s.width = Some(style::Length::Px(px)));
    }

    /// Set height in CSS pixels.
    pub fn height_px(self, px: f32) {
        self.set(px, |s| s.height = Some(style::Length::Px(px)));
    }

    /// Set the flex base size in CSS pixels.
    pub fn flex_basis_px(self, px: f32) {
        self.set(px, |s| s.basis = Some(style::Length::Px(px)));
    }

    /// Set the unitless share of positive free space.
    pub fn flex_grow(self, factor: f32) {
        self.set(factor, |s| s.grow = Some(factor));
    }

    /// Reveal the latest CSS sizes for this element.
    pub fn clear(self) {
        if self.document.layout_overrides.remove(&self.node).is_some() {
            self.document.mark_layout();
        }
    }
}

fn locate(lb: &LayoutBox, node: NodeId, path: &mut Vec<usize>) -> bool {
    if lb.node == Some(node) {
        return true;
    }
    for (i, child) in lb.children.iter().enumerate() {
        path.push(i);
        if locate(child, node, path) {
            return true;
        }
        path.pop();
    }
    false
}

struct Popup {
    host: NodeId,
    node: NodeId,
    path: Vec<usize>,
}

impl Popup {
    // Only the path is cached. Scrolling and motion can move the anchor
    // without layout, so both traversals resolve the same live geometry.
    fn layer<'a>(
        &self,
        mut lb: &'a LayoutBox,
        styles: &VisualStyles,
        viewport: (f32, f32),
    ) -> Option<Deferred<'a>> {
        let mut xf = paint::TRANSFORM_IDENTITY;
        let mut opacity = 1.;
        let mut anchor = None;
        for &index in &self.path {
            if let Some(m) = box_transform(lb, styles) {
                xf = style::transform_mul(xf, m);
            }
            opacity *= box_opacity(lb, styles);
            if lb.node == Some(self.host) {
                anchor = Some(style::transform_point(xf, lb.x, lb.y).1);
            }
            lb = &lb.children[index];
        }
        if lb.node != Some(self.node) {
            return None;
        }
        // Prefer the authored position. Flip a downward menu only if
        // the viewport runs out of space and there is room above.
        if xf[1] == 0. && xf[2] == 0. && xf[3] > 0. {
            let (_, top) = style::transform_point(xf, lb.x, lb.y);
            let height = xf[3] * lb.height;
            if let Some(y) = anchor
                && top >= y
                && top + height > viewport.1
                && y >= height
            {
                xf[5] += y - height - top;
            }
        }
        Some((0, lb, None, xf, opacity))
    }
}

// Borrow the sampled styles and sparse overrides together for both traversals.
struct VisualStyles<'a> {
    popups: &'a [Popup],
    css: &'a StyleMap,
    effects: &'a HashMap<NodeId, motion::Effects>,
    translations: &'a HashMap<NodeId, (f32, f32)>,
    reserved: &'a std::collections::HashSet<NodeId>,
}

impl std::ops::Deref for VisualStyles<'_> {
    type Target = StyleMap;
    fn deref(&self) -> &StyleMap {
        self.css
    }
}

impl VisualStyles<'_> {
    fn motion_context(&self, lb: &LayoutBox) -> bool {
        lb.node.is_some_and(|n| {
            self.effects
                .get(&n)
                .is_some_and(|e| e.transformed() || e.opacity != 1.)
                || self.translations.contains_key(&n)
                || self.reserved.contains(&n)
        })
    }

    fn translation(&self, lb: &LayoutBox) -> Option<(f32, f32)> {
        self.translations.get(&lb.node?).copied()
    }
}

fn paint_layer(lb: &LayoutBox, styles: &VisualStyles) -> Layer {
    if styles
        .popups
        .iter()
        .any(|popup| lb.node == Some(popup.node))
    {
        return Layer::Popup;
    }
    let Some(st) = lb.node.and_then(|n| styles.get(n)) else {
        return Layer::Flow;
    };
    // Transformed boxes stack like positioned z-auto ones (they are
    // stacking contexts per CSS Transforms §3).
    if (st.has_transform() || styles.motion_context(lb) || filter_blur(&st.filter) > 0.)
        && st.z_index.unwrap_or(0) == 0
    {
        return Layer::Pos(0);
    }
    let positioned = st.position != style::Position::Static;
    if let Some(z) = st.z_index.filter(|z| *z < 0) {
        return Layer::Neg(z);
    }
    match (st.z_index, positioned) {
        (None, false) => Layer::Flow,
        (Some(0), false) => Layer::Flow,
        // z-index on a non-positioned box applies to flex/grid items.
        _ => Layer::Pos(st.z_index.unwrap_or(0)),
    }
}

/// Sticky boxes establish a stacking context even with z-index: auto.
fn is_stacking_context(lb: &LayoutBox, styles: &VisualStyles) -> bool {
    lb.node.and_then(|n| styles.get(n)).is_some_and(|st| {
        st.has_transform()
            || filter_blur(&st.filter) > 0.
            || styles.motion_context(lb)
            || st.position == style::Position::Sticky
            || (st.position != style::Position::Static && st.z_index.is_some())
    })
}

fn clips_overflow(lb: &LayoutBox, styles: &VisualStyles) -> bool {
    lb.node
        .and_then(|n| styles.get(n))
        .is_some_and(|st| st.overflow.x.clips() || st.overflow.y.clips())
}

fn contains_point(lb: &LayoutBox, point: (f32, f32)) -> bool {
    point.0 >= lb.x && point.0 < lb.x + lb.width && point.1 >= lb.y && point.1 < lb.y + lb.height
}

fn hit_node(
    lb: &LayoutBox,
    styles: &VisualStyles,
    point: (f32, f32),
    doc: &dom::Document,
) -> Option<NodeId> {
    hit_context(lb, styles, point, doc, &mut false)
}

fn hit_context(
    lb: &LayoutBox,
    styles: &VisualStyles,
    point: (f32, f32),
    doc: &dom::Document,
    flow_only: &mut bool,
) -> Option<NodeId> {
    // Into the box's local space (its CSS transform, inverted).
    let point = unxf_point(lb, styles, point)?;
    // Check clipping after inversion, including for deferred positioned boxes.
    if clips_overflow(lb, styles) && !contains_point(lb, point) {
        return None;
    }
    // Stacking-context level: the hoisted positioned layer first
    // (topmost = highest z / latest deferred), then in-flow content.
    let mut deferred: Vec<(i32, &LayoutBox)> = Vec::new();
    if !*flow_only {
        collect_context_deferred(lb, styles, &mut deferred);
        *flow_only = deferred.is_empty();
    }
    deferred.sort_by_key(|d| d.0); // stable: deferral order within a z
    for (_, b) in deferred.iter().rev() {
        let hit = if is_stacking_context(b, styles) || clips_overflow(b, styles) {
            hit_node(b, styles, point, doc)
        } else {
            hit_flow_mapped(b, styles, point, doc)
        };
        if hit.is_some() {
            return hit;
        }
    }
    hit_flow(lb, styles, point, doc)
}

/// Hit-test a box's in-flow content, mapping the point through the
/// box's own transform first (the box's local space).
fn hit_flow_mapped(
    lb: &LayoutBox,
    styles: &VisualStyles,
    point: (f32, f32),
    doc: &dom::Document,
) -> Option<NodeId> {
    let point = unxf_point(lb, styles, point)?;
    hit_flow(lb, styles, point, doc)
}

/// Collect the context's hoisted positioned boxes (z ≥ 0) in deferral
/// order — mirroring the paint drain: a deferred non-context box's own
/// positioned descendants join the same context right after it.
/// Stacking contexts (positioned + explicit z) and clipping containers
/// are barriers: their positioned content orders within them.
fn collect_context_deferred<'a>(
    lb: &'a LayoutBox,
    styles: &VisualStyles,
    out: &mut Vec<(i32, &'a LayoutBox)>,
) {
    for child in &lb.children {
        match paint_layer(child, styles) {
            Layer::Pos(ord) => {
                out.push((ord, child));
                if !is_stacking_context(child, styles) && !clips_overflow(child, styles) {
                    collect_context_deferred(child, styles, out);
                }
            }
            Layer::Flow if !clips_overflow(child, styles) => {
                collect_context_deferred(child, styles, out);
            }
            _ => {}
        }
    }
}

/// Hit-test the in-flow content of a box: children topmost-first
/// (in-flow in reverse document order, then negative-z descending),
/// then the box itself. Positioned children are skipped here — the
/// context level handles them.
fn hit_flow(
    lb: &LayoutBox,
    styles: &VisualStyles,
    point: (f32, f32),
    doc: &dom::Document,
) -> Option<NodeId> {
    // `point` is already in the box's local space (the caller mapped
    // it through the box's transform — each box maps exactly once).
    for child in lb.children.iter().rev() {
        if !matches!(paint_layer(child, styles), Layer::Flow) {
            continue;
        }
        // Clipping barriers scope their positioned content.
        let hit = if clips_overflow(child, styles) {
            hit_node(child, styles, point, doc)
        } else {
            hit_flow_mapped(child, styles, point, doc)
        };
        if hit.is_some() {
            return hit;
        }
    }
    // Negative z-index children paint below in-flow content; the
    // topmost of them is the one closest to zero.
    let mut negs: Vec<(i32, &LayoutBox)> = lb
        .children
        .iter()
        .filter_map(|c| match paint_layer(c, styles) {
            Layer::Neg(z) => Some((z, c)),
            _ => None,
        })
        .collect();
    negs.sort_by_key(|d| -d.0); // descending: -1 before -5
    for (_, child) in negs {
        let hit = if is_stacking_context(child, styles) || clips_overflow(child, styles) {
            hit_node(child, styles, point, doc)
        } else {
            hit_flow_mapped(child, styles, point, doc)
        };
        if hit.is_some() {
            return hit;
        }
    }
    if !contains_point(lb, point) {
        return None;
    }
    match lb.node {
        Some(n) if doc.is_element(n) => Some(n),
        Some(n) => doc.parent(n),
        None => None,
    }
}

pub(crate) type ImagesMap =
    std::collections::HashMap<String, (std::sync::Arc<Vec<u8>>, (f32, f32))>;

/// The `data-*` attribute name for a camelCase dataset key.
fn dataset_attr(key: &str) -> String {
    let mut out = String::from("data-");
    for c in key.chars() {
        if c.is_uppercase() {
            out.push('-');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

mod canvas;
pub use canvas::Canvas2d;

/// Canvas painters, keyed by the canvas element.
pub(crate) type CanvasPainters = HashMap<NodeId, Box<dyn FnMut(&mut Canvas2d)>>;

/// Rasterized `<svg>` bitmaps, keyed by node; the tuple is the
/// invalidation key (box-size bits, hash of the serialized XML —
/// re-rasterize only when the svg's actual content or styling
/// changes) plus the cached result (`None` = nothing visible).
pub(crate) type SvgCache = HashMap<NodeId, (u32, u32, u64, Option<std::sync::Arc<Vec<u8>>>)>;

/// Mutable state shared by all layers in one scene build.
struct PaintCx<'a> {
    viewport: (f32, f32),
    canvas_fill: Option<NodeId>,
    candidates: HashMap<NodeId, retention::Candidate>,
    cache: &'a mut SvgCache,
}

fn box_opacity(lb: &LayoutBox, styles: &VisualStyles) -> f32 {
    lb.node
        .and_then(|n| styles.get(n))
        .map_or(1.0, |st| st.opacity)
        * lb.node
            .and_then(|n| styles.effects.get(&n))
            .map_or(1., |e| e.opacity)
}

/// A box's local transform (with origin sandwich and percentage
/// translate resolved against the box), if it has one.
fn box_transform(lb: &LayoutBox, styles: &VisualStyles) -> Option<style::Transform2D> {
    let st = lb.node.and_then(|n| styles.get(n))?;
    let displacement = styles.translation(lb);
    let css = st.transform_matrix(lb.width, lb.height).map(|m| {
        let ox = lb.x
            + st.transform_origin
                .0
                .resolve(lb.width, st.font_size, lb.width * 0.5);
        let oy = lb.y
            + st.transform_origin
                .1
                .resolve(lb.height, st.font_size, lb.height * 0.5);
        let to = [1.0, 0.0, 0.0, 1.0, ox, oy];
        let back = [1.0, 0.0, 0.0, 1.0, -ox, -oy];
        style::transform_mul(style::transform_mul(to, m), back)
    });
    let effect = styles.effects.get(&lb.node?);
    if css.is_none() && displacement.is_none() && effect.is_none_or(|e| !e.transformed()) {
        return None;
    }
    let mut result = css.unwrap_or([1., 0., 0., 1., 0., 0.]);
    if let Some(e) = effect {
        result = style::transform_mul(e.box_matrix(lb.x, lb.width), result);
    }
    if let Some((dx, dy)) = displacement {
        result[4] += dx;
        result[5] += dy;
    }
    Some(result)
}

/// Map a point into a box's local space through its transform
/// (inverse of the box's local transform). `None` when the transform
/// is degenerate (det ≈ 0 — nothing inside can be hit).
fn unxf_point(lb: &LayoutBox, styles: &VisualStyles, point: (f32, f32)) -> Option<(f32, f32)> {
    let Some(m) = box_transform(lb, styles) else {
        return Some(point); // no transform: the point passes through
    };
    let inv = style::transform_invert(m)?;
    Some(style::transform_point(inv, point.0, point.1))
}

/// Transform a clip rect. Axis-aligned transforms map rects to rects;
/// under rotation/skew the untransformed clip is kept (documented
/// deviation — a rotated clip would not be a rect).
fn xf_clip(clip: Option<[f32; 4]>, xf: &style::Transform2D) -> Option<[f32; 4]> {
    clip.map(|c| {
        if xf[1].abs() < 1e-6 && xf[2].abs() < 1e-6 {
            let (x0, y0) = style::transform_point(*xf, c[0], c[1]);
            let (x1, y1) = style::transform_point(*xf, c[0] + c[2], c[1] + c[3]);
            [x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs()]
        } else {
            c
        }
    })
}

/// Multiply a color's alpha by the accumulated opacity.
fn fade(c: [f32; 4], opacity: f32) -> [f32; 4] {
    [c[0], c[1], c[2], c[3] * opacity]
}

/// Pre-computed CSS filter matrix for a style (identity when `filter: none`).
fn filter_of(st: &style::ComputedStyle) -> ([[f32; 4]; 4], [f32; 4]) {
    paint::filter_matrix(&st.filter)
}

fn push_backdrop_blur(
    scene: &mut Scene,
    mut mask: paint::RectItem,
    filters: &[style::Filter],
    opacity: f32,
) {
    let sigma = filter_blur(filters);
    if sigma > 0.0 && opacity > 0.0 && mask.width > 0.0 && mask.height > 0.0 {
        mask.blur = sigma;
        mask.color = [0.0, 0.0, 0.0, opacity];
        scene.push_backdrop(mask);
    }
}

/// Successive Gaussian convolutions add their variances.
fn filter_blur(filters: &[style::Filter]) -> f32 {
    filters.iter().fold(0.0_f32, |sigma, f| match *f {
        style::Filter::Blur(r) => sigma.hypot(r.max(0.0)),
        _ => sigma,
    })
}

fn box_radii(
    style: &style::ComputedStyle,
    width: f32,
    height: f32,
) -> ([f32; 4], Option<[f32; 4]>) {
    let resolve = |px: style::Corners, fraction: style::Corners, size: f32| {
        std::array::from_fn(|i| px.as_array()[i] + fraction.as_array()[i] * size)
    };
    let x = resolve(style.border_radius, style.radius_fraction[0], width);
    let y = resolve(style.border_radius_y, style.radius_fraction[1], height);
    (x, (x != y).then_some(y))
}

mod background;

/// Intersect two clip rects (our clip model is a single rect).
fn intersect_clip(a: Option<[f32; 4]>, b: Option<[f32; 4]>) -> Option<[f32; 4]> {
    match (a, b) {
        (Some(a), Some(b)) => {
            let x0 = a[0].max(b[0]);
            let y0 = a[1].max(b[1]);
            let x1 = (a[0] + a[2]).min(b[0] + b[2]);
            let y1 = (a[1] + a[3]).min(b[1] + b[3]);
            Some([x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)])
        }
        (a, None) => a,
        (None, b) => b,
    }
}

/// A mutation record (MutationObserver, in Rust shape).
#[derive(Clone, Debug, PartialEq)]
pub enum MutationKind {
    /// Children added/removed under the target.
    ChildList {
        added: Vec<NodeId>,
        removed: Vec<NodeId>,
    },
    /// An attribute changed on the target.
    Attributes {
        name: String,
        old_value: Option<String>,
    },
    /// A text node's data changed.
    CharacterData { old_value: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct MutationRecord {
    pub target: NodeId,
    pub kind: MutationKind,
}

/// Selection state prepared for painting: document-order rank per
/// node, plus the ordered (start, end) endpoints.
pub(crate) type SelectionPaint = (std::collections::HashMap<NodeId, u32>, TextPoint, TextPoint);

/// Paint the highlight segment of one text run covered by the ordered
/// selection [s, e), pushed before the run's glyphs. The highlight
/// carries the run's clip — selection never paints outside the
/// clipping container.
fn paint_selection(
    scene: &mut Scene,
    lb: &LayoutBox,
    run: &layout::TextRun,
    ranks: &std::collections::HashMap<NodeId, u32>,
    s: &TextPoint,
    e: &TextPoint,
    clip: Option<[f32; 4]>,
    xf: &style::Transform2D,
) {
    if run.carets.is_empty() {
        return;
    }
    let Some(&r) = ranks.get(&run.node) else {
        return;
    };
    let len = run.content.chars().count();
    let rank = |p: &TextPoint| (ranks.get(&p.node).copied().unwrap_or(u32::MAX), p.offset);
    // The run's (rank, offset) interval ∩ the selection interval.
    let lo = (r, run.start).max(rank(s));
    let hi = (r, run.start + len).min(rank(e));
    if lo >= hi {
        return;
    }
    let x0 = lb.x + run.carets[lo.1 - run.start];
    let x1 = lb.x + run.carets[hi.1 - run.start];
    if x1 > x0 {
        let mut rect = paint::RectItem::filled(x0, lb.y, x1 - x0, lb.height, SELECTION);
        rect.clip = clip;
        rect.transform = *xf;
        scene.push_rect(rect);
    }
}

/// Paint the caret within one text run (once — the shared slot is
/// taken when painted). A 1.5px bar centered on the char boundary.
fn paint_caret(
    scene: &mut Scene,
    lb: &LayoutBox,
    run: &layout::TextRun,
    caret: &mut Option<(TextPoint, [f32; 4])>,
    clip: Option<[f32; 4]>,
    xf: &style::Transform2D,
) {
    let Some((cp, color)) = *caret else { return };
    if run.node != cp.node || run.carets.is_empty() {
        return;
    }
    let len = run.content.chars().count();
    if cp.offset < run.start || cp.offset > run.start + len {
        return;
    }
    let x = lb.x + run.carets[cp.offset - run.start];
    let mut rect = paint::RectItem::filled(x - 0.75, lb.y, 1.5, lb.height, color);
    rect.clip = clip;
    rect.transform = *xf;
    scene.push_rect(rect);
    *caret = None;
}

/// Provide the bytes for `<img src="key">`. Decodes dimensions once,
/// up front, for intrinsic sizing. Unrecognized `src` values render
/// as a 0×0 box (a broken-image placeholder UI is a widget concern).
pub fn provide_image(images: &mut ImagesMap, key: impl Into<String>, bytes: Vec<u8>) {
    let dims = image::load_from_memory(&bytes)
        .map(|img| (img.width() as f32, img.height() as f32))
        .unwrap_or((0.0, 0.0));
    images.insert(key.into(), (std::sync::Arc::new(bytes), dims));
}

fn build_scene(
    lb: &LayoutBox,
    styles: &VisualStyles,
    doc: &dom::Document,
    images: &ImagesMap,
    scroll: &layout::ScrollState,
    clip: Option<[f32; 4]>,
    sel: Option<&SelectionPaint>,
    caret: &mut Option<(TextPoint, [f32; 4])>,
    painters: &mut CanvasPainters,
    fragments: &HashMap<NodeId, Canvas2d>,
    cx: &mut PaintCx,
    scene: &mut Scene,
) {
    let mut deferred: Vec<Deferred> = Vec::new();
    build_layers(
        lb,
        styles,
        doc,
        images,
        scroll,
        clip,
        sel,
        caret,
        &mut deferred,
        painters,
        paint::TRANSFORM_IDENTITY,
        1.0,
        fragments,
        cx,
        scene,
    );
    drain_deferred(
        styles, doc, images, scroll, sel, caret, painters, fragments, cx, scene, deferred,
    );
    for popup in styles.popups {
        if let Some(layer) = popup.layer(lb, styles, cx.viewport) {
            drain_deferred(
                styles,
                doc,
                images,
                scroll,
                sel,
                caret,
                painters,
                fragments,
                cx,
                scene,
                vec![layer],
            );
        }
    }
}

/// A hoisted positioned box awaiting its context's top layer: its
/// z-order, the box, the clip in effect where it was deferred, and
/// the accumulated transform there.
type Deferred<'a> = (
    i32,
    &'a LayoutBox,
    Option<[f32; 4]>,
    style::Transform2D,
    f32,
);

/// Paint a context's hoisted top layer: sorted by z (stable — document
/// order within equal z). Positioned-with-z boxes are their own
/// stacking contexts (fresh layer list); anything else keeps appending
/// to this context's list.
#[allow(clippy::too_many_arguments)]
fn drain_deferred(
    styles: &VisualStyles,
    doc: &dom::Document,
    images: &ImagesMap,
    scroll: &layout::ScrollState,
    sel: Option<&SelectionPaint>,
    caret: &mut Option<(TextPoint, [f32; 4])>,
    painters: &mut CanvasPainters,
    fragments: &HashMap<NodeId, Canvas2d>,
    cx: &mut PaintCx,
    scene: &mut Scene,
    mut deferred: Vec<Deferred>,
) {
    while !deferred.is_empty() {
        deferred.sort_by_key(|d| d.0);
        let (_, lb, clip, xf, opacity) = deferred.remove(0);
        if is_stacking_context(lb, styles) || clips_overflow(lb, styles) {
            let panel = lb.node.and_then(|node| {
                if clip.is_some() || !cx.candidates.contains_key(&node) {
                    return None;
                }
                Some((node, retention::Panel::begin(lb, styles, xf, scene)?))
            });
            // Paint the whole context, including its positioned descendants,
            // before closing the ranges in their existing scene order.
            let mut inner = Vec::new();
            build_layers(
                lb, styles, doc, images, scroll, clip, sel, caret, &mut inner, painters, xf,
                opacity, fragments, cx, scene,
            );
            drain_deferred(
                styles, doc, images, scroll, sel, caret, painters, fragments, cx, scene, inner,
            );
            if let Some((node, panel)) = panel {
                let local = box_transform(lb, styles).unwrap_or(paint::TRANSFORM_IDENTITY);
                cx.candidates.get_mut(&node).unwrap().panel = panel.finish(scene, local);
            }
        } else {
            build_layers(
                lb,
                styles,
                doc,
                images,
                scroll,
                clip,
                sel,
                caret,
                &mut deferred,
                painters,
                xf,
                opacity,
                fragments,
                cx,
                scene,
            );
        }
    }
}

/// Paint one box and its in-flow descendants. Children paint in
/// layers: negative z-index (ascending), in-flow (document order),
/// positioned z ≥ 0 (hoisted to the context's `deferred` list).
/// Clipping containers are order barriers: their positioned content
/// gets a fresh layer list (and the content clip applies either way).
#[allow(clippy::too_many_arguments)]
fn build_layers<'a>(
    lb: &'a LayoutBox,
    styles: &VisualStyles,
    doc: &dom::Document,
    images: &ImagesMap,
    scroll: &layout::ScrollState,
    clip: Option<[f32; 4]>,
    sel: Option<&SelectionPaint>,
    caret: &mut Option<(TextPoint, [f32; 4])>,
    deferred: &mut Vec<Deferred<'a>>,
    painters: &mut CanvasPainters,
    xf: style::Transform2D,
    opacity: f32,
    fragments: &HashMap<NodeId, Canvas2d>,
    cx: &mut PaintCx,
    scene: &mut Scene,
) {
    let sigma = lb
        .node
        .and_then(|n| styles.get(n))
        .map_or(0., |st| filter_blur(&st.filter));
    if sigma > 0. {
        // Keep positioned descendants and early-returning replaced content
        // inside the same group. Apply ancestor clipping after convolution.
        scene.begin_blur(sigma, clip);
        let mut inner = Vec::new();
        paint_box(
            lb, styles, doc, images, scroll, None, sel, caret, &mut inner, painters, xf, opacity,
            fragments, cx, scene,
        );
        drain_deferred(
            styles, doc, images, scroll, sel, caret, painters, fragments, cx, scene, inner,
        );
        scene.end_blur();
    } else {
        paint_box(
            lb, styles, doc, images, scroll, clip, sel, caret, deferred, painters, xf, opacity,
            fragments, cx, scene,
        );
    }
}

/// Propagate the root or body background once, below the document.
fn paint_canvas_background(
    scene: &mut Scene,
    doc: &dom::Document,
    styles: &StyleMap,
    cx: &background::Context,
) -> Option<NodeId> {
    let child = |parent, tag: &str| {
        doc.children(parent)
            .iter()
            .copied()
            .find(|&id| doc.element(id).is_some_and(|el| el.tag == tag))
    };
    let html = child(doc.root(), "html")?;
    let root = styles.get(html)?;
    if root.display == style::Display::None {
        return None;
    }
    let source = if root.has_inline_fill() {
        html
    } else {
        child(html, "body")?
    };
    let st = styles.get(source)?;
    if st.display == style::Display::None || !st.has_inline_fill() {
        return None;
    }
    let lb = LayoutBox {
        node: Some(source),
        ifc: None,
        inline: None,
        x: 0.,
        y: 0.,
        width: cx.viewport.0,
        height: cx.viewport.1,
        background: st.background,
        text: None,
        children: vec![],
    };
    cx.paint(scene, &lb, st, None, paint::TRANSFORM_IDENTITY, 1., true);
    Some(source)
}

fn paint_background_border(
    bg: &background::Context,
    scene: &mut Scene,
    lb: &LayoutBox,
    style: &style::ComputedStyle,
    clip: Option<[f32; 4]>,
    xf: style::Transform2D,
    opacity: f32,
) {
    let (radius, radius_y) = box_radii(style, lb.width, lb.height);
    let has_fill = style.background.a > 0;
    let w = style.border_width;
    let widths = [w.top, w.right, w.bottom, w.left];
    let colors = style.border_color;
    let colors = [colors.top, colors.right, colors.bottom, colors.left];
    let has_border = widths.iter().zip(colors).any(|(&w, c)| w > 0.0 && c.a > 0);
    let separate = style.has_image()
        || style
            .backgrounds
            .clips
            .first()
            .is_some_and(|b| *b != style::values::BackgroundBox::Border);
    if separate {
        bg.paint(scene, lb, style, clip, xf, opacity, false);
    }
    if separate && !has_border {
        return;
    }
    if has_fill || has_border {
        let bg = style.background;
        let mut rect = paint::RectItem::filled(
            lb.x,
            lb.y,
            lb.width,
            lb.height,
            fade(color_u8(bg.r, bg.g, bg.b, bg.a), opacity),
        );
        rect.radius = radius;
        rect.radius_y = radius_y;
        rect.clip = clip;
        rect.transform = xf;
        rect.border_color = colors.map(|c| fade(color_u8(c.r, c.g, c.b, c.a), opacity));
        (rect.filter_matrix, rect.filter_translation) = paint::filter_matrix(&style.filter);
        if separate {
            rect.color = [0.; 4];
        }
        if has_border {
            if widths == [w.top; 4] {
                rect.border_width = w.top;
            } else {
                rect.border_widths = Some(widths);
            }
            let bs = style.border_style;
            rect.border_patterns = [bs.top, bs.right, bs.bottom, bs.left].map(border_pattern);
        }
        scene.push_rect(rect);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_box<'a>(
    lb: &'a LayoutBox,
    styles: &VisualStyles,
    doc: &dom::Document,
    images: &ImagesMap,
    scroll: &layout::ScrollState,
    clip: Option<[f32; 4]>,
    sel: Option<&SelectionPaint>,
    caret: &mut Option<(TextPoint, [f32; 4])>,
    deferred: &mut Vec<Deferred<'a>>,
    painters: &mut CanvasPainters,
    xf: style::Transform2D,
    opacity: f32,
    fragments: &HashMap<NodeId, Canvas2d>,
    cx: &mut PaintCx,
    scene: &mut Scene,
) {
    let node = lb.inline.as_ref().map(|fragment| fragment.node).or(lb.node);
    if let Some(candidate) = node.and_then(|node| cx.candidates.get_mut(&node)) {
        candidate.occurrences += 1;
    }
    if let Some(fragment) = &lb.inline {
        let Some(mut st) = styles.get(fragment.node).cloned() else {
            return;
        };
        // A sliced edge has neither a side border nor rounded corners.
        if !fragment.left {
            st.border_width.left = 0.;
        }
        if !fragment.right {
            st.border_width.right = 0.;
        }
        for corners in [&mut st.border_radius, &mut st.border_radius_y]
            .into_iter()
            .chain(st.radius_fraction.iter_mut())
        {
            if !fragment.left {
                corners.top_left = 0.;
                corners.bottom_left = 0.;
            }
            if !fragment.right {
                corners.top_right = 0.;
                corners.bottom_right = 0.;
            }
        }
        let sigma = filter_blur(&st.filter);
        if sigma > 0. {
            scene.begin_blur(sigma, clip);
        }
        paint_background_border(
            &background::Context {
                images,
                scroll,
                viewport: cx.viewport,
            },
            scene,
            lb,
            &st,
            if sigma > 0. { None } else { clip },
            xf,
            opacity * st.opacity,
        );
        if sigma > 0. {
            scene.end_blur();
        }
        return;
    }
    // This box's own transform composes onto the accumulated one.
    let xf = match box_transform(lb, styles) {
        Some(m) => style::transform_mul(xf, m),
        None => xf,
    };
    // Opacity multiplies down the tree (deviation from the spec's
    // group alpha: overlapping children blend per-item).
    let opacity = opacity * box_opacity(lb, styles);
    // A clipping container establishes the clip for its DESCENDANTS
    // (the content box). Its own background/borders paint to the
    // border box and keep the incoming clip.
    // Inherited clips are already in scene coordinates. Only map the new clip.
    let own_clip = (|| {
        let id = lb.node?;
        let st = styles.get(id)?;
        if !(st.overflow.x.clips() || st.overflow.y.clips()) {
            return None;
        }
        let b = st.border_width;
        Some([
            lb.x + b.left,
            lb.y + b.top,
            (lb.width - b.left - b.right).max(0.0),
            (lb.height - b.top - b.bottom).max(0.0),
        ])
    })();
    let child_clip = intersect_clip(clip, xf_clip(own_clip, &xf));
    let mut collapsed_table = false;
    if let Some(node) = lb.node {
        if let Some(el) = doc.element(node) {
            let mut style = styles.get(node).cloned().unwrap_or_default();
            if cx.canvas_fill == Some(node) {
                // The canvas already painted this color, including its alpha.
                style.background.a = 0;
                style.background_image = None;
                style.backgrounds.images.clear();
            }
            collapsed_table = el.tag == "table" && style.border_collapse && !lb.children.is_empty();
            if collapsed_table
                || ((el.tag == "td" || el.tag == "th") && table::collapsed(doc, styles, node))
            {
                style.border_width = style::Sides::new(0.0);
                style.border_radius = style::Corners::default();
                style.border_radius_y = style::Corners::default();
                style.radius_fraction = Default::default();
            }
            // `::backdrop` for a modal `<dialog>`: full-viewport layer
            // behind the dialog, painted under its background.
            if el.tag == "dialog" && el.attr("open").is_some() && el.attr("modal").is_some() {
                if let Some(bd) = styles.pseudo(node).and_then(|p| p.backdrop.as_ref()) {
                    let mut rect = paint::RectItem::filled(
                        0.0,
                        0.0,
                        1e4,
                        1e4,
                        fade(
                            color_u8(
                                bd.background.r,
                                bd.background.g,
                                bd.background.b,
                                bd.background.a,
                            ),
                            opacity,
                        ),
                    );
                    rect.clip = clip;
                    rect.transform = paint::TRANSFORM_IDENTITY;
                    push_backdrop_blur(scene, rect, &bd.backdrop_filter, opacity * bd.opacity);
                    let (fm, ft) = paint::filter_matrix(&style.filter);
                    rect.filter_matrix = fm;
                    rect.filter_translation = ft;
                    scene.push_rect(rect);
                }
            }
            let (radius, radius_y) = box_radii(&style, lb.width, lb.height);
            if !style.backdrop_filter.is_empty() {
                let mut mask = paint::RectItem::filled(lb.x, lb.y, lb.width, lb.height, [0.0; 4]);
                mask.radius = radius;
                mask.radius_y = radius_y;
                mask.clip = clip;
                mask.transform = xf;
                push_backdrop_blur(scene, mask, &style.backdrop_filter, opacity);
            }
            if matches!(el.tag.as_str(), "img" | "svg" | "canvas") && style.has_inline_fill() {
                background::Context {
                    images,
                    scroll,
                    viewport: cx.viewport,
                }
                .paint(scene, lb, &style, clip, xf, opacity, false);
            }
            if el.tag == "img" {
                if let Some((bytes, _)) = el.attr("src").and_then(|src| images.get(src)) {
                    // Inline replaced leaves retain their outer box for
                    // line metrics and expose the image's content box as
                    // a paint-only child.
                    let image_box = lb.children.first().unwrap_or(lb);
                    scene.push_image(paint::ImageItem {
                        tile: None,
                        x: image_box.x,
                        y: image_box.y,
                        width: image_box.width,
                        height: image_box.height,
                        bytes: bytes.clone(),
                        radius,
                        radius_y,
                        clip,
                        transform: xf,
                        opacity,
                        filter_matrix: paint::filter_matrix(&style.filter).0,
                        filter_translation: paint::filter_matrix(&style.filter).1,
                    });
                }
                return; // Replaced element: no text or children.
            }
            if el.tag == "svg" {
                // Replaced element: the shape children rasterize into
                // an image at the box size — cached by a hash of the
                // serialized XML, so re-rasterization happens only on
                // resize or a REAL content/style change: hover churn,
                // scrolling, and unrelated restyles reuse the bitmap.
                let xml = svg::serialize_svg(doc, styles, node);
                let xml_hash = {
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    std::hash::Hash::hash(&xml, &mut h);
                    std::hash::Hasher::finish(&h)
                };
                let key = (lb.width.to_bits(), lb.height.to_bits(), xml_hash);
                let hit = cx
                    .cache
                    .get(&node)
                    .filter(|(w, h, xh, _)| (*w, *h, *xh) == key)
                    .map(|(.., bytes)| bytes.clone());
                let bytes = match hit {
                    Some(cached) => cached,
                    None => {
                        let rendered =
                            svg::rasterize_xml(&xml, lb.width, lb.height).map(std::sync::Arc::new);
                        cx.cache
                            .insert(node, (key.0, key.1, key.2, rendered.clone()));
                        rendered
                    }
                };
                if let Some(bytes) = bytes {
                    scene.push_image(paint::ImageItem {
                        tile: None,
                        x: lb.x,
                        y: lb.y,
                        width: lb.width,
                        height: lb.height,
                        bytes,
                        radius,
                        radius_y,
                        clip,
                        transform: xf,
                        opacity,
                        filter_matrix: paint::filter_matrix(&style.filter).0,
                        filter_translation: paint::filter_matrix(&style.filter).1,
                    });
                }
                return; // Replaced element: children are drawn, not laid out.
            }
            if el.tag == "canvas" {
                // Replaced element: the registered painter's fragment,
                // offset to the box and clipped to its content box.
                if let Some(painter) = painters.get_mut(&node) {
                    let b = style.border_width;
                    let own = [
                        lb.x + b.left,
                        lb.y + b.top,
                        (lb.width - b.left - b.right).max(0.0),
                        (lb.height - b.top - b.bottom).max(0.0),
                    ];
                    let cclip = intersect_clip(xf_clip(Some(own), &xf), clip);
                    let mut ctx = Canvas2d::new(own[2], own[3]);
                    painter(&mut ctx);
                    ctx.replay(scene, images, own, cclip, xf, opacity, &style.filter);
                }
                return; // Replaced element: fallback content not rendered.
            }
            // Outer shadows paint behind the box, first-listed on top.
            for sh in style.box_shadow.iter().rev() {
                if sh.inset {
                    continue;
                }
                // CSS shadow radius is twice sigma. Reserve three sigma.
                let grow = sh.spread + 1.5 * sh.blur;
                let mut shadow = paint::RectItem::filled(
                    lb.x + sh.dx - grow,
                    lb.y + sh.dy - grow,
                    lb.width + 2.0 * grow,
                    lb.height + 2.0 * grow,
                    fade(
                        color_u8(sh.color.r, sh.color.g, sh.color.b, sh.color.a),
                        opacity,
                    ),
                );
                shadow.radius = radius.map(|r| r + sh.spread);
                shadow.radius_y = radius_y.map(|ys| ys.map(|r| r + sh.spread));
                shadow.blur = sh.blur;
                shadow.inset = false;
                shadow.clip = clip;
                shadow.transform = xf;
                let (fm, ft) = paint::filter_matrix(&style.filter);
                shadow.filter_matrix = fm;
                shadow.filter_translation = ft;
                scene.push_rect(shadow);
            }
            let _ = &clip;
            paint_background_border(
                &background::Context {
                    images,
                    scroll,
                    viewport: cx.viewport,
                },
                scene,
                lb,
                &style,
                clip,
                xf,
                opacity,
            );
            // Inset box-shadows: over the background, under content.
            // Spread is not rendered for insets.
            for sh in &style.box_shadow {
                if !sh.inset {
                    continue;
                }
                let mut shadow = paint::RectItem::filled(
                    lb.x + sh.dx,
                    lb.y + sh.dy,
                    lb.width,
                    lb.height,
                    fade(
                        color_u8(sh.color.r, sh.color.g, sh.color.b, sh.color.a),
                        opacity,
                    ),
                );
                shadow.radius = radius;
                shadow.radius_y = radius_y;
                shadow.blur = sh.blur;
                shadow.inset = true;
                // Insets clip to the box's own border-box.
                let own = [lb.x, lb.y, lb.width, lb.height];
                shadow.clip = intersect_clip(xf_clip(Some(own), &xf), clip);
                shadow.transform = xf;
                let (fm, ft) = paint::filter_matrix(&style.filter);
                shadow.filter_matrix = fm;
                shadow.filter_translation = ft;
                scene.push_rect(shadow);
            }
            // <iframe>: the background/border above stay; the content
            // box is an external surface. Emit a placeholder in paint
            // order for the embedder's compositor. Its fallback
            // children are never laid out or painted.
            if el.tag == "iframe" {
                let b = style.border_width;
                let px = |l: &style::Length| {
                    l.resolve_viewport(lb.width, style.font_size, 0.0, (0.0, 0.0))
                };
                let (pl, pr) = (px(&style.padding.left), px(&style.padding.right));
                let (pt, pb) = (px(&style.padding.top), px(&style.padding.bottom));
                let content = paint::SurfaceRect {
                    x: lb.x + b.left + pl,
                    y: lb.y + b.top + pt,
                    width: (lb.width - b.left - b.right - pl - pr).max(0.0),
                    height: (lb.height - b.top - b.bottom - pt - pb).max(0.0),
                };
                let own = [content.x, content.y, content.width, content.height];
                let cclip = intersect_clip(xf_clip(Some(own), &xf), clip);
                scene.push_surface(paint::SurfaceItem {
                    id: iframe::surface_id(node),
                    border: paint::SurfaceRect {
                        x: lb.x,
                        y: lb.y,
                        width: lb.width,
                        height: lb.height,
                    },
                    content,
                    radius,
                    radius_y,
                    clip: cclip,
                    transform: xf,
                    opacity,
                });
                return;
            }
        }
    }
    // Component paint hooks: the fragment replaces the box's content
    // (its children don't paint — they're inputs). The fragment is in
    // the host's content-box coordinates, clipped to it.
    if let Some(node) = lb.node {
        if let Some(frag) = fragments.get(&node) {
            let style = styles.get(node).cloned().unwrap_or_default();
            let ox = lb.x
                + style.border_width.left
                + style
                    .padding
                    .left
                    .resolve_viewport(lb.width, style.font_size, 0.0, (0.0, 0.0));
            let oy = lb.y
                + style.border_width.top
                + style
                    .padding
                    .top
                    .resolve_viewport(lb.width, style.font_size, 0.0, (0.0, 0.0));
            let own = [
                ox,
                oy,
                (lb.width - style.border_width.left - style.border_width.right).max(0.0),
                (lb.height - style.border_width.top - style.border_width.bottom).max(0.0),
            ];
            let fclip = intersect_clip(xf_clip(Some(own), &xf), clip);
            frag.replay(scene, images, own, fclip, xf, opacity, &style.filter);
            return; // custom content replaces children and text
        }
    }

    // Children in layered paint order: negative z-index first
    // (ascending), then in-flow in document order; positioned z ≥ 0
    // boxes defer to the context's top layer.
    let mut negs: Vec<(i32, &LayoutBox)> = Vec::new();
    for child in &lb.children {
        match paint_layer(child, styles) {
            Layer::Neg(z) => negs.push((z, child)),
            Layer::Pos(ord) => deferred.push((ord, child, child_clip, xf, opacity)),
            Layer::Flow | Layer::Popup => {}
        }
    }
    negs.sort_by_key(|d| d.0);
    for (_, child) in negs {
        // Negative-z positioned boxes are stacking contexts.
        let mut inner = Vec::new();
        build_layers(
            child, styles, doc, images, scroll, child_clip, sel, caret, &mut inner, painters, xf,
            opacity, fragments, cx, scene,
        );
        drain_deferred(
            styles, doc, images, scroll, sel, caret, painters, fragments, cx, scene, inner,
        );
    }
    for child in &lb.children {
        if !matches!(paint_layer(child, styles), Layer::Flow) {
            continue;
        }
        if clips_overflow(child, styles) {
            // Clip barrier: the child's positioned content orders
            // within it (and the content clip applies either way).
            let mut inner = Vec::new();
            build_layers(
                child, styles, doc, images, scroll, child_clip, sel, caret, &mut inner, painters,
                xf, opacity, fragments, cx, scene,
            );
            drain_deferred(
                styles, doc, images, scroll, sel, caret, painters, fragments, cx, scene, inner,
            );
        } else {
            build_layers(
                child, styles, doc, images, scroll, child_clip, sel, caret, deferred, painters, xf,
                opacity, fragments, cx, scene,
            );
        }
    }
    if collapsed_table {
        table::paint(scene, lb, doc, styles, clip, xf, opacity);
    }
    if let Some(run) = &lb.text {
        let mut inline_sigma = 0.0_f32;
        let mut anc = doc.parent(run.node);
        while let Some(n) = anc {
            match styles.get(n) {
                Some(st) if st.display == style::Display::Inline => {
                    inline_sigma = inline_sigma.hypot(filter_blur(&st.filter));
                    anc = doc.parent(n);
                }
                _ => break, // stop at the block boundary
            }
        }
        // Inline backgrounds have already painted beneath these runs.
        let clip = if inline_sigma > 0. {
            scene.begin_blur(inline_sigma, clip);
            None
        } else {
            clip
        };
        if let Some((ranks, s, e)) = sel {
            paint_selection(scene, lb, run, ranks, s, e, clip, &xf);
        }
        paint_caret(scene, lb, run, caret, clip, &xf);
        // Each shadow blurs independently behind the sharp glyphs.
        let text_parent = doc.parent(run.node).and_then(|p| styles.get(p));
        let text_shadow = text_parent
            .map(|st| st.text_shadow.clone())
            .unwrap_or_default();
        let (text_fm, text_ft) = text_parent
            .map(filter_of)
            .unwrap_or((paint::FILTER_MATRIX_IDENTITY, [0.0, 0.0, 0.0, 0.0]));
        for sh in text_shadow.iter().rev() {
            let color = fade(
                color_u8(sh.color.r, sh.color.g, sh.color.b, sh.color.a),
                opacity,
            );
            if color[3] <= 0.0 {
                continue;
            }
            if sh.blur > 0. {
                scene.begin_blur(sh.blur * 0.5, clip);
            }
            scene.push_text(paint::TextItem {
                x: lb.x + sh.dx,
                y: lb.y + sh.dy,
                content: run.content.clone(),
                color,
                size: run.size,
                clip: if sh.blur > 0. { None } else { clip },
                font: run.font.clone(),
                transform: xf,
                filter_matrix: text_fm,
                filter_translation: text_ft,
            });
            if sh.blur > 0. {
                scene.end_blur();
            }
        }
        let color = fade(
            color_u8(run.color.r, run.color.g, run.color.b, run.color.a),
            opacity,
        );
        if color[3] > 0.0 {
            scene.push_text(paint::TextItem {
                x: lb.x,
                y: lb.y,
                content: run.content.clone(),
                color,
                size: run.size,
                clip,
                font: run.font.clone(),
                transform: xf,
                filter_matrix: text_fm,
                filter_translation: text_ft,
            });
        }
        // text-decoration: thin rects over/through/under the run.
        // Offsets are size approximations (no font metrics in the
        // scene vocabulary); the color defaults to currentColor.
        let deco = doc
            .parent(run.node)
            .and_then(|p| styles.get(p))
            .map(|st| st.text_decoration)
            .unwrap_or_default();
        if deco.underline || deco.overline || deco.line_through {
            let width = run.carets.last().copied().unwrap_or(0.0);
            let c = deco.color.unwrap_or(run.color);
            let color = fade(color_u8(c.r, c.g, c.b, c.a), opacity);
            let thickness = (run.size / 16.0).max(1.0);
            for (present, y) in [
                (deco.overline, lb.y + run.size * 0.05),
                (deco.line_through, lb.y + run.size * 0.58),
                (deco.underline, lb.y + run.size * 0.92),
            ] {
                if !present {
                    continue;
                }
                let mut line = paint::RectItem::filled(lb.x, y, width, thickness, color);
                line.clip = clip;
                line.transform = xf;
                let (fm, ft) = text_parent
                    .map(filter_of)
                    .unwrap_or((paint::FILTER_MATRIX_IDENTITY, [0.0, 0.0, 0.0, 0.0]));
                line.filter_matrix = fm;
                line.filter_translation = ft;
                scene.push_rect(line);
            }
        }
        if inline_sigma > 0. {
            scene.end_blur();
        }
    }
    // Scrollbars paint over the (clipped) content, at the
    // container's own edges, keeping the ANCESTOR's clip.
    for sb in Scrollbar::for_container(lb, styles, scroll)
        .into_iter()
        .flatten()
    {
        sb.paint(clip, &xf, scene);
    }
}

fn find_box<'a>(lb: &'a LayoutBox, node: NodeId) -> Option<&'a LayoutBox> {
    if lb.node == Some(node) {
        return Some(lb);
    }
    lb.children.iter().find_map(|c| find_box(c, node))
}

/// The scroll delta that reveals `target` inside `container`,
/// nearest-edge (CSSOM View's `block/inline: "nearest"`): zero when
/// the box is already fully visible; a box larger than the container
/// aligns its start edge.
fn reveal_delta(target: (f32, f32, f32, f32), container: (f32, f32, f32, f32)) -> (f32, f32) {
    fn axis(t: (f32, f32), c: (f32, f32)) -> f32 {
        let (t_start, t_len) = t;
        let (c_start, c_len) = c;
        if t_len > c_len {
            return t_start - c_start; // larger than the view: start-align
        }
        if t_start < c_start {
            t_start - c_start
        } else if t_start + t_len > c_start + c_len {
            (t_start + t_len) - (c_start + c_len)
        } else {
            0.0
        }
    }
    (
        axis((target.0, target.2), (container.0, container.2)),
        axis((target.1, target.3), (container.1, container.3)),
    )
}

/// Collect the selected text per run: (node rank, substring) pairs in
/// tree order (which matches rank order).
fn extract_selected(
    lb: &LayoutBox,
    ranks: &std::collections::HashMap<NodeId, u32>,
    s: &TextPoint,
    e: &TextPoint,
    out: &mut Vec<(u32, String)>,
) {
    if let Some(run) = &lb.text {
        if let Some(&r) = ranks.get(&run.node) {
            let len = run.content.chars().count();
            let key = |p: &TextPoint| (ranks.get(&p.node).copied().unwrap_or(u32::MAX), p.offset);
            let lo = (r, run.start).max(key(s));
            let hi = (r, run.start + len).min(key(e));
            if lo < hi {
                let chars: Vec<char> = run.content.chars().collect();
                out.push((
                    r,
                    chars[(lo.1 - run.start)..(hi.1 - run.start)]
                        .iter()
                        .collect(),
                ));
            }
        }
    }
    for child in &lb.children {
        extract_selected(child, ranks, s, e, out);
    }
}

/// Page content extent in unshifted content space: children are
/// shifted by the viewport scroll offset; adding it back recovers
/// content-space extents.
fn page_extent_for(layout: &LayoutBox, offset: (f32, f32)) -> (f32, f32) {
    let (ox, oy) = offset;
    let mut extent = (0.0f32, 0.0f32);
    for c in &layout.children {
        extent.0 = extent.0.max(c.x + ox + c.width);
        extent.1 = extent.1.max(c.y + oy + c.height);
    }
    extent
}

/// Clamp page + container scroll offsets to current extents; returns
/// whether anything changed (so layout can be re-applied).
fn clamp_scroll_state(
    scroll: &mut layout::ScrollState,
    layout: &LayoutBox,
    viewport: (f32, f32),
) -> bool {
    let mut changed = false;

    // Page scroll.
    let (ox, oy) = scroll.viewport_offset;
    let max_x = (scroll.page_extent.0 - viewport.0).max(0.0);
    let max_y = (scroll.page_extent.1 - viewport.1).max(0.0);
    let nx = ox.clamp(0.0, max_x);
    let ny = oy.clamp(0.0, max_y);
    if (nx, ny) != (ox, oy) {
        scroll.viewport_offset = (nx, ny);
        changed = true;
    }

    // Per-container scroll.
    let offsets: Vec<(NodeId, (f32, f32))> = scroll.offsets.iter().map(|(k, v)| (*k, *v)).collect();
    for (node, (x, y)) in offsets {
        let own = find_box(layout, node)
            .map(|b| (b.width, b.height))
            .unwrap_or((0.0, 0.0));
        let (cx, cy) = scroll.clamp(node, x, y, own);
        if (cx, cy) != (x, y) {
            scroll.offsets.insert(node, (cx, cy));
            changed = true;
        }
    }

    changed
}
