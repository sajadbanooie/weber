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
mod focus;
mod parse;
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

pub use dom;
pub use dom::NodeId;
use layout::LayoutBox;
use paint::{Scene, color_u8};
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
        track.clip = xf_clip(clip, xf);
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
        thumb.clip = xf_clip(clip, xf);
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
    layout: Option<LayoutBox>,
    /// Set when only a restyle may be needed (state pseudos) — see
    /// [`Document::mark_restyle`].
    restyle_only: bool,
    /// Full relayouts performed (diagnostics).
    relayout_count: u64,
    scene: Option<Scene>,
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
    /// The viewport of the last relayout (page-scroll clamping).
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
            layout: None,
            restyle_only: false,
            relayout_count: 0,
            scene: None,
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
    }

    /// Provide font bytes for a `@font-face src: url("key")` source
    /// (TTF/OTF/woff parsed by fontdb). Registered with the layout
    /// shaper and shipped in every scene (the backend registers what
    /// it hasn't seen). Registration is idempotent by content hash.
    pub fn provide_font(&mut self, key: impl Into<String>, bytes: Vec<u8>) {
        self.fonts.insert(key.into(), std::sync::Arc::new(bytes));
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

    pub(crate) fn set_style_state(&mut self, state: StyleState) {
        self.style_state = state;
    }

    /// The document clock (the Window sets it before each scene build).
    pub(crate) fn set_now(&mut self, now: std::time::Duration) {
        self.now = now;
    }

    /// A transition or animation is mid-flight: the next frame differs.
    pub fn animating(&self) -> bool {
        self.animator.active()
    }

    pub(crate) fn mark_dirty(&mut self) {
        self.layout = None;
        self.scene = None;
    }

    /// Restyle without relayout (state-pseudo changes: `:hover`,
    /// `:active`, `:focus`): the next scene build recomputes styles
    /// and keeps the cached layout tree when only paint-level
    /// properties changed.
    pub(crate) fn mark_restyle(&mut self) {
        self.restyle_only = true;
        self.scene = None;
    }

    /// Scene-only repaint (selection, caret, component repaint
    /// requests): neither styles nor layout change.
    pub(crate) fn mark_repaint(&mut self) {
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

    pub fn set_attribute(&mut self, node: NodeId, name: &str, value: &str) {
        let old_value = self
            .doc
            .element(node)
            .and_then(|el| el.attr(name))
            .map(str::to_string);
        self.doc.set_attribute(node, name, value);
        self.record_mutation(
            node,
            MutationKind::Attributes {
                name: name.to_string(),
                old_value,
            },
        );
        self.mark_dirty();
    }

    /// `removeAttribute`: remove `name`, record a mutation, mark dirty.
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
        self.record_mutation(
            node,
            MutationKind::Attributes {
                name: name.to_string(),
                old_value,
            },
        );
        self.mark_dirty();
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
        let (ox, oy) = self.scroll.viewport_offset;
        let (ew, eh) = self.scroll.page_extent;
        let vp = self.last_viewport;
        let cx = (ox + dx).clamp(0.0, (ew - vp.0).max(0.0));
        let cy = (oy + dy).clamp(0.0, (eh - vp.1).max(0.0));
        if (cx, cy) != (ox, oy) {
            self.scroll.viewport_offset = (cx, cy);
            let root = self.doc.root();
            self.pending_events.push(Event::Scroll { target: root });
            self.mark_dirty();
        }
    }

    /// Set an absolute scroll offset on one axis of a container
    /// (`Some`) or the page (`None`). Clamps; emits Scroll on change.
    pub fn scroll_abs(&mut self, target: Option<NodeId>, vertical: bool, value: f32) {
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
        let container = self.scrollable_ancestor(focused);
        let own_h = container
            .and_then(|n| self.layout.as_ref().and_then(|lb| find_box(lb, n)))
            .map_or(viewport.1, |b| b.height);
        let by = |this: &mut Self, dx: f32, dy: f32| match container {
            Some(n) => this.scroll_by(n, dx, dy),
            None => this.scroll_page_by(dx, dy),
        };
        match key {
            "ArrowDown" => by(self, 0.0, 40.0),
            "ArrowUp" => by(self, 0.0, -40.0),
            "ArrowRight" => by(self, 40.0, 0.0),
            "ArrowLeft" => by(self, -40.0, 0.0),
            "PageDown" => by(self, 0.0, own_h * 0.9),
            "PageUp" => by(self, 0.0, -own_h * 0.9),
            "Home" => self.scroll_abs(container, true, 0.0),
            "End" => self.scroll_abs(container, true, f32::MAX),
            _ => return false,
        }
        true
    }

    /// Scroll a container by a delta, clamped to its content extent.
    /// Marks the document dirty. The container's own box size comes
    /// from the current layout (falls back to no upper clamp when
    /// not laid out yet).
    pub fn scroll_by(&mut self, node: NodeId, dx: f32, dy: f32) {
        let own = self
            .layout
            .as_ref()
            .and_then(|lb| find_box(lb, node))
            .map_or((0.0, 0.0), |b| (b.width, b.height));
        let (ox, oy) = self.scroll_offset(node);
        let (cx, cy) = self.scroll.clamp(node, ox + dx, oy + dy, own);
        if (cx, cy) != (ox, oy) {
            self.scroll.offsets.insert(node, (cx, cy));
            self.pending_events.push(Event::Scroll { target: node });
            self.mark_dirty();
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
                    .flat_parent(container)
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
        let layout = self.layout_tree(viewport).clone();
        fn find_run(lb: &LayoutBox, node: NodeId, offset: usize) -> Option<(usize, usize)> {
            if let Some(run) = &lb.text {
                let len = run.content.chars().count();
                if run.node == node && offset >= run.start && offset <= run.start + len {
                    let rel = (offset - run.start).min(len);
                    let chars: Vec<char> = run.content.chars().collect();
                    let is_word = |c: char| c.is_alphanumeric() || c == '_';
                    let in_word = rel < chars.len() && is_word(chars[rel])
                        || rel > 0 && rel == chars.len() && is_word(chars[rel - 1]);
                    let mut s = rel;
                    let mut e = rel;
                    if in_word {
                        while s > 0 && is_word(chars[s - 1]) {
                            s -= 1;
                        }
                        while e < chars.len() && is_word(chars[e]) {
                            e += 1;
                        }
                    } else {
                        while s > 0 && !is_word(chars[s - 1]) {
                            s -= 1;
                        }
                        while e < chars.len() && !is_word(chars[e]) {
                            e += 1;
                        }
                    }
                    if s == e {
                        return None;
                    }
                    return Some((run.start + s, run.start + e));
                }
            }
            lb.children.iter().find_map(|c| find_run(c, node, offset))
        }
        let (s, e) = find_run(&layout, point.node, point.offset)?;
        Some((
            TextPoint {
                node: point.node,
                offset: s,
            },
            TextPoint {
                node: point.node,
                offset: e,
            },
        ))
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
        let layout = self.layout_tree(viewport).clone();
        let (node, offset) = layout::hit_text(&layout, &self.styles, point)?;
        Some(TextPoint { node, offset })
    }

    /// Resolve a point (CSS pixels) to a text position for selection.
    /// Only light-DOM text participates: shadow trees (including
    /// widget internals) manage their own selections.
    pub fn hit_text(&mut self, point: (f32, f32), viewport: (f32, f32)) -> Option<TextPoint> {
        let p = self.hit_text_any(point, viewport)?;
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
        let layout = self.layout_tree(viewport).clone();
        let mut runs = Vec::new();
        extract_selected(&layout, &ranks, &s, &e, &mut runs);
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
        if a == b {
            return None;
        }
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
        Some((ranks, s, e))
    }

    /// The light-DOM children currently assigned to a slot.
    pub fn assigned_nodes(&self, slot: NodeId) -> Vec<NodeId> {
        self.doc.assigned_nodes(slot)
    }

    /// Diff slot assignments across the document and queue
    /// `SlotChange` for every slot whose assignment changed
    /// (including the first computation — per spec, the initial
    /// assignment fires too).
    pub(crate) fn check_slot_changes(&mut self) {
        let mut hosts = Vec::new();
        for root in self.doc.tree_roots() {
            let mut stack = vec![root];
            while let Some(n) = stack.pop() {
                if let dom::NodeKind::Element(el) = self.doc.kind(n) {
                    if el.shadow_root.is_some() {
                        hosts.push(n);
                    }
                }
                for &c in self.doc.children(n) {
                    stack.push(c);
                }
            }
        }
        for host in hosts {
            let Some(sr) = self.doc.shadow_root(host) else {
                continue;
            };
            // All slot elements in this shadow tree.
            let mut slots = Vec::new();
            let mut stack = vec![sr];
            while let Some(n) = stack.pop() {
                if let dom::NodeKind::Element(el) = self.doc.kind(n) {
                    if el.tag == "slot" {
                        slots.push(n);
                    }
                }
                for &c in self.doc.children(n) {
                    stack.push(c);
                }
            }
            for slot in slots {
                let now = self.doc.assigned_nodes(slot);
                let prev = self.slot_assignments.get(&slot).cloned();
                if prev.as_deref() != Some(now.as_slice()) {
                    self.slot_assignments.insert(slot, now);
                    self.pending_events.push(Event::SlotChange { target: slot });
                }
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
            cur = self.doc.flat_parent(n);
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
        let layout = self.layout_tree(viewport).clone();
        for vertical in [true, false] {
            if let Some(sb) = self.page_scrollbar(vertical, viewport) {
                if in_rect(point, sb.track) {
                    return Some(sb);
                }
            }
        }
        scrollbar_hit(&layout, &self.styles, &self.scroll, point)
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
        self.engine.set_media_size(viewport.0, viewport.1);
        let natural = self
            .engine
            .compute_styles_with(&self.doc, &self.style_state);

        let keyframes = self.engine.keyframes().clone();
        self.animator
            .animate(&self.doc, &natural, self.now, &keyframes, viewport)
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

    fn relayout(&mut self, viewport: (f32, f32)) {
        self.register_font_faces();
        // Housekeeping: drop svg caches of removed nodes.
        let doc = &self.doc;
        self.svg_cache.retain(|n, _| doc.is_connected(*n));
        self.styles = self.compute_styles(viewport);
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
        // Re-clamp scroll positions against the new viewport/content
        // extents and re-layout until stable. A scroll offset left
        // over from a smaller viewport would otherwise shift content
        // out of view (blank page) with no scrollbar to recover.
        let mut layout =
            layout::layout_tree(&self.doc, &self.styles, viewport, &intrinsics, &mut scroll);
        for _ in 0..3 {
            scroll.page_extent = page_extent_for(&layout, scroll.viewport_offset);
            let changed = clamp_scroll_state(&mut scroll, &layout, viewport);
            if !changed {
                break;
            }
            layout =
                layout::layout_tree(&self.doc, &self.styles, viewport, &intrinsics, &mut scroll);
        }
        scroll.page_extent = page_extent_for(&layout, scroll.viewport_offset);
        clamp_scroll_state(&mut scroll, &layout, viewport);
        self.scroll = scroll;
        self.layout = Some(layout);
        self.relayout_count += 1;
    }

    /// How many full layout passes this document has run
    /// (diagnostics: restyles that only touch paint-level properties
    /// reuse the cached layout and don't count).
    pub fn relayout_count(&self) -> u64 {
        self.relayout_count
    }

    fn relayout_if_needed(&mut self, viewport: (f32, f32)) {
        if self.layout.is_none() {
            self.relayout(viewport);
            self.restyle_only = false;
        } else if self.restyle_only {
            self.restyle_only = false;
            self.restyle(viewport);
        }
    }

    /// Restyle and keep the cached layout tree when the differences
    /// are paint-only (colors, shadows, opacity, transforms — see
    /// [`ComputedStyle::layout_eq`]); fall back to a full relayout
    /// when geometry actually moved.
    fn restyle(&mut self, viewport: (f32, f32)) {
        let styles = self.compute_styles(viewport);
        if paint_only_change(&self.styles, &styles) {
            self.styles = styles;
        } else {
            self.layout = None;
            self.relayout(viewport);
        }
    }

    /// The positioned box tree, computing it on first use.
    /// `viewport` is only consulted when a relayout is needed.
    pub fn layout_tree(&mut self, viewport: (f32, f32)) -> &LayoutBox {
        self.relayout_if_needed(viewport);
        self.layout.as_ref().unwrap()
    }

    /// Resolve a point (CSS pixels) to the deepest box's node:
    /// children first, text runs resolving to their parent element.
    /// Component retargeting happens in `Window`.
    pub fn hit_test(&mut self, point: (f32, f32), viewport: (f32, f32)) -> Option<NodeId> {
        let layout: LayoutBox = self.layout_tree(viewport).clone();
        let doc: &dom::Document = &self.doc;
        hit_node(&layout, &self.styles, point, doc)
    }

    /// Is the cached scene stale (a rebuild is due)?
    pub(crate) fn scene_is_stale(&self) -> bool {
        self.scene.is_none()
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
        if self.scene.is_none() {
            self.relayout_if_needed(viewport);
            let sel = self.ordered_selection();
            let mut caret = self.caret;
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
            let mut svg = SvgCx {
                cache: &mut self.svg_cache,
            };
            build_scene(
                self.layout.as_ref().unwrap(),
                &self.styles,
                &self.doc,
                &self.images,
                &self.scroll,
                None,
                sel.as_ref(),
                &mut caret,
                &mut painters,
                &fragments,
                &mut svg,
                &mut scene,
            );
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

/// Are two style maps equal except for paint-level properties?
/// (Same nodes, and `layout_eq` on every style.) A node appearing or
/// disappearing always counts as a layout change.
fn paint_only_change(old: &StyleMap, new: &StyleMap) -> bool {
    old.iter()
        .all(|(n, o)| new.get(n).is_some_and(|s| o.layout_eq(s)))
        && new
            .iter()
            .all(|(n, s)| old.get(n).is_some_and(|o| o.layout_eq(s)))
}

/// Paint a box's border as per-side segments: solid sides as one
/// rect each, dashed/dotted as centered dash patterns. `none` sides
/// are skipped. Flat corners only (the caller keeps rounded boxes on
/// the SDF path).
fn paint_side_borders(
    scene: &mut Scene,
    lb: &LayoutBox,
    style: &style::ComputedStyle,
    clip: Option<paint::Clip>,
    xf: style::Transform2D,
    opacity: f32,
) {
    let sides = [
        // (style, color, width, horizontal, x, y, len, thick)
        (
            style.border_style.top,
            style.border_color.top,
            style.border_width.top,
            true,
            lb.x,
            lb.y,
            lb.width,
            style.border_width.top,
        ),
        (
            style.border_style.right,
            style.border_color.right,
            style.border_width.right,
            false,
            lb.x + lb.width - style.border_width.right,
            lb.y,
            lb.height,
            style.border_width.right,
        ),
        (
            style.border_style.bottom,
            style.border_color.bottom,
            style.border_width.bottom,
            true,
            lb.x,
            lb.y + lb.height - style.border_width.bottom,
            lb.width,
            style.border_width.bottom,
        ),
        (
            style.border_style.left,
            style.border_color.left,
            style.border_width.left,
            false,
            lb.x,
            lb.y,
            lb.height,
            style.border_width.left,
        ),
    ];
    for (bs, color, w, horizontal, x, y, len, thick) in sides {
        if w <= 0.0 || color.a == 0 || matches!(bs, style::BorderStyle::None) {
            continue;
        }
        let color = fade(color_u8(color.r, color.g, color.b, color.a), opacity);
        let (dash, gap) = match bs {
            style::BorderStyle::Dashed => (3.0 * w, 2.0 * w),
            style::BorderStyle::Dotted => (w, w),
            _ => (0.0, 0.0),
        };
        let push = |scene: &mut Scene, pos: f32, seg: f32| {
            let mut r = if horizontal {
                paint::RectItem::filled(pos, y, seg, thick, color)
            } else {
                paint::RectItem::filled(x, pos, thick, seg, color)
            };
            r.clip = clip;
            r.transform = xf;
            scene.push_rect(r);
        };
        if dash == 0.0 {
            // Solid (or rendered-as-solid): one rect, full side.
            push(scene, if horizontal { x } else { y }, len);
            continue;
        }
        // Centered dash pattern: stretch the dashes to cover evenly.
        let n = ((len + gap) / (dash + gap)).round().max(1.0);
        let d = ((len + gap) / n - gap).max(0.5);
        let start = (len - (n * d + (n - 1.0) * gap)) / 2.0;
        for i in 0..n as usize {
            let pos = if horizontal { x } else { y } + start + i as f32 * (d + gap);
            push(scene, pos, d);
        }
    }
}

/// A box's paint layer within its context: `Neg(z)` paints below
/// in-flow content; `Pos(ord)` hoists to the context's top layer
/// (ord 0 = positioned z-auto, else z).
enum Layer {
    Neg(i32),
    Flow,
    Pos(i32),
}

fn paint_layer(lb: &LayoutBox, styles: &StyleMap) -> Layer {
    let Some(st) = lb.node.and_then(|n| styles.get(n)) else {
        return Layer::Flow;
    };
    // Transformed boxes stack like positioned z-auto ones (they are
    // stacking contexts per CSS Transforms §3).
    if !st.transform_ops.is_empty() {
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

/// Stacking-context boundary: positioned with an explicit z-index.
fn is_stacking_context(lb: &LayoutBox, styles: &StyleMap) -> bool {
    lb.node.and_then(|n| styles.get(n)).is_some_and(|st| {
        !st.transform_ops.is_empty()
            || (st.position != style::Position::Static && st.z_index.is_some())
    })
}

fn clips_overflow(lb: &LayoutBox, styles: &StyleMap) -> bool {
    lb.node
        .and_then(|n| styles.get(n))
        .is_some_and(|st| st.overflow.x.clips() || st.overflow.y.clips())
}

fn hit_node(
    lb: &LayoutBox,
    styles: &StyleMap,
    point: (f32, f32),
    doc: &dom::Document,
) -> Option<NodeId> {
    // Into the box's local space (its CSS transform, inverted).
    let point = unxf_point(lb, styles, point)?;
    // Stacking-context level: the hoisted positioned layer first
    // (topmost = highest z / latest deferred), then in-flow content.
    let mut deferred: Vec<(i32, &LayoutBox)> = Vec::new();
    collect_context_deferred(lb, styles, &mut deferred);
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
    styles: &StyleMap,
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
    styles: &StyleMap,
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
    styles: &StyleMap,
    point: (f32, f32),
    doc: &dom::Document,
) -> Option<NodeId> {
    // `point` is already in the box's local space (the caller mapped
    // it through the box's transform — each box maps exactly once).
    let contains = |b: &LayoutBox| {
        point.0 >= b.x && point.0 < b.x + b.width && point.1 >= b.y && point.1 < b.y + b.height
    };
    for child in lb.children.iter().rev() {
        if !matches!(paint_layer(child, styles), Layer::Flow) {
            continue;
        }
        // A clipping container's content is only hit inside its box
        // (scrolled-out or overflowing content is not hit-testable).
        if clips_overflow(child, styles) && !contains(child) {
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
        if clips_overflow(child, styles) && !contains(child) {
            continue;
        }
        let hit = if is_stacking_context(child, styles) || clips_overflow(child, styles) {
            hit_node(child, styles, point, doc)
        } else {
            hit_flow_mapped(child, styles, point, doc)
        };
        if hit.is_some() {
            return hit;
        }
    }
    if !contains(lb) {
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

/// A 2D drawing context for a `<canvas>` element — the platform's
/// CanvasRenderingContext2D in miniature: commands record into a scene
/// fragment, replayed at the canvas box on the next scene build
/// (clipped to it). Canvas coordinates are CSS pixels; the canvas is
/// NOT scaled when CSS stretches the box (a documented v1 gap).
pub struct Canvas2d {
    scene: Scene,
    images: Vec<(String, f32, f32, f32, f32)>,
}

impl Canvas2d {
    fn new() -> Self {
        Canvas2d {
            scene: Scene::new(),
            images: Vec::new(),
        }
    }

    /// `fillRect`.
    pub fn fill_rect(&mut self, x: f32, y: f32, width: f32, height: f32, color: [f32; 4]) {
        self.scene
            .push_rect(paint::RectItem::filled(x, y, width, height, color));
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
            transform: paint::TRANSFORM_IDENTITY,
            filter_matrix: paint::FILTER_MATRIX_IDENTITY,
            filter_translation: [0.0, 0.0, 0.0, 0.0],
        });
    }

    /// `drawImage` over an embedder-provided image key (see
    /// [`Document::provide_image`]).
    pub fn draw_image(&mut self, key: &str, x: f32, y: f32, width: f32, height: f32) {
        self.images.push((key.to_string(), x, y, width, height));
    }

    fn finish(self) -> (Scene, Vec<(String, f32, f32, f32, f32)>) {
        (self.scene, self.images)
    }

    /// The fragment contents without consuming the context (paint
    /// hooks' fragments are stored and replayed per frame).
    fn clone_parts(&self) -> (Scene, Vec<(String, f32, f32, f32, f32)>) {
        (self.scene.clone(), self.images.clone())
    }
}

/// Canvas painters, keyed by the canvas element.
pub(crate) type CanvasPainters = HashMap<NodeId, Box<dyn FnMut(&mut Canvas2d)>>;

/// Rasterized `<svg>` bitmaps, keyed by node; the tuple is the
/// invalidation key (box-size bits, hash of the serialized XML —
/// re-rasterize only when the svg's actual content or styling
/// changes) plus the cached result (`None` = nothing visible).
pub(crate) type SvgCache = HashMap<NodeId, (u32, u32, u64, Option<std::sync::Arc<Vec<u8>>>)>;

/// The svg rasterizer's inputs for one scene build.
pub(crate) struct SvgCx<'a> {
    pub cache: &'a mut SvgCache,
}

/// A box's local transform (with origin sandwich and percentage
/// translate resolved against the box), if it has one.
fn box_transform(lb: &LayoutBox, styles: &StyleMap) -> Option<style::Transform2D> {
    let st = lb.node.and_then(|n| styles.get(n))?;
    let m = st.transform_matrix(lb.width, lb.height)?;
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
    Some(style::transform_mul(style::transform_mul(to, m), back))
}

/// Map a point into a box's local space through its transform
/// (inverse of the box's local transform). `None` when the transform
/// is degenerate (det ≈ 0 — nothing inside can be hit).
fn unxf_point(lb: &LayoutBox, styles: &StyleMap, point: (f32, f32)) -> Option<(f32, f32)> {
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
    // Successive Gaussian convolutions add their variances.
    let mut sigma = 0.0_f32;
    for filter in filters {
        if let style::Filter::Blur(r) = filter {
            sigma = sigma.hypot(r.max(0.0));
        }
    }
    if sigma > 0.0 && opacity > 0.0 && mask.width > 0.0 && mask.height > 0.0 {
        mask.blur = sigma;
        mask.color = [0.0, 0.0, 0.0, opacity];
        scene.push_backdrop(mask);
    }
}

/// Sum of CSS `filter: blur(<px>)` radii in a style (0 = none). Rendered
/// as an SDF edge band on solid rects — a v1 approximation, not a true
/// gaussian blur of the element's composited content.
fn filter_blur(st: &style::ComputedStyle) -> f32 {
    st.filter
        .iter()
        .filter_map(|f| match *f {
            style::Filter::Blur(r) => Some(r.max(0.0)),
            _ => None,
        })
        .sum()
}

/// Emit a `background-image` gradient for one box, clipped to its
/// rounded border box and painted over the background color.
fn push_gradient_box(
    scene: &mut paint::Scene,
    lb: &LayoutBox,
    st: &style::ComputedStyle,
    clip: Option<[f32; 4]>,
    xf: style::Transform2D,
    opacity: f32,
) {
    let Some(g) = &st.background_image else {
        return;
    };
    let kind = match g.kind {
        style::GradientKind::Linear { angle_deg } => paint::GradientKind::Linear { angle_deg },
        style::GradientKind::Corner { right, bottom } => {
            // The gradient line is perpendicular to the other diagonal.
            let x = if right { lb.height } else { -lb.height };
            let up = if bottom { -lb.width } else { lb.width };
            paint::GradientKind::Linear {
                angle_deg: x.atan2(up).to_degrees().rem_euclid(360.0),
            }
        }
        style::GradientKind::Radial { center } => paint::GradientKind::Radial { center },
        style::GradientKind::Ellipse { center } => paint::GradientKind::Ellipse { center },
    };
    let stops = g
        .stops
        .iter()
        .map(|s| paint::GradientStop {
            offset: s.offset,
            color: fade(
                color_u8(s.color.r, s.color.g, s.color.b, s.color.a),
                opacity,
            ),
        })
        .collect();
    scene.push_gradient(paint::GradientItem {
        x: lb.x,
        y: lb.y,
        width: lb.width,
        height: lb.height,
        radius: st.border_radius.as_array(),
        kind,
        stops,
        clip: xf_clip(clip, &xf),
        transform: xf,
        opacity: 1.0,
        filter_matrix: paint::filter_matrix(&st.filter).0,
        filter_translation: paint::filter_matrix(&st.filter).1,
    });
}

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
        rect.clip = xf_clip(clip, xf);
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
    rect.clip = xf_clip(clip, xf);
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

/// Append a canvas/component fragment to the scene, preserving the
/// fragment's internal paint order (its rects and texts interleave).
fn append_fragment(scene: &mut Scene, frag: &Scene) {
    for (kind, idx) in &frag.order {
        match *kind {
            paint::ORDER_BACKDROP => scene.push_backdrop(frag.rects[*idx as usize]),
            paint::ORDER_RECT => scene.push_rect(frag.rects[*idx as usize].clone()),
            paint::ORDER_TEXT => scene.push_text(frag.texts[*idx as usize].clone()),
            _ => {}
        }
    }
}

pub(crate) fn build_scene(
    lb: &LayoutBox,
    styles: &StyleMap,
    doc: &dom::Document,
    images: &ImagesMap,
    scroll: &layout::ScrollState,
    clip: Option<[f32; 4]>,
    sel: Option<&SelectionPaint>,
    caret: &mut Option<(TextPoint, [f32; 4])>,
    painters: &mut CanvasPainters,
    fragments: &HashMap<NodeId, Canvas2d>,
    svg: &mut SvgCx,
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
        svg,
        scene,
    );
    drain_deferred(
        styles, doc, images, scroll, sel, caret, painters, fragments, svg, scene, deferred,
    );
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
    styles: &StyleMap,
    doc: &dom::Document,
    images: &ImagesMap,
    scroll: &layout::ScrollState,
    sel: Option<&SelectionPaint>,
    caret: &mut Option<(TextPoint, [f32; 4])>,
    painters: &mut CanvasPainters,
    fragments: &HashMap<NodeId, Canvas2d>,
    svg: &mut SvgCx,
    scene: &mut Scene,
    mut deferred: Vec<Deferred>,
) {
    while !deferred.is_empty() {
        deferred.sort_by_key(|d| d.0);
        let (_, lb, clip, xf, opacity) = deferred.remove(0);
        if is_stacking_context(lb, styles) || clips_overflow(lb, styles) {
            // A stacking context or a clipping container: its
            // positioned descendants order within it, not here.
            let mut inner = Vec::new();
            build_layers(
                lb, styles, doc, images, scroll, clip, sel, caret, &mut inner, painters, xf,
                opacity, fragments, svg, scene,
            );
            drain_deferred(
                styles, doc, images, scroll, sel, caret, painters, fragments, svg, scene, inner,
            );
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
                svg,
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
    styles: &StyleMap,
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
    svg: &mut SvgCx,
    scene: &mut Scene,
) {
    // This box's own transform composes onto the accumulated one.
    let xf = match box_transform(lb, styles) {
        Some(m) => style::transform_mul(xf, m),
        None => xf,
    };
    // Opacity multiplies down the tree (deviation from the spec's
    // group alpha: overlapping children blend per-item).
    let opacity = opacity
        * lb.node
            .and_then(|n| styles.get(n))
            .map_or(1.0, |st| st.opacity);
    // A clipping container establishes the clip for its DESCENDANTS
    // (the content box). Its own background/borders paint to the
    // border box and keep the incoming clip.
    let child_clip = clip.or_else(|| {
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
    });
    if let Some(node) = lb.node {
        if let Some(el) = doc.element(node) {
            let style = styles.get(node).cloned().unwrap_or_default();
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
                    rect.clip = xf_clip(clip, &xf);
                    rect.transform = paint::TRANSFORM_IDENTITY;
                    push_backdrop_blur(scene, rect, &bd.backdrop_filter, opacity * bd.opacity);
                    let (fm, ft) = paint::filter_matrix(&style.filter);
                    rect.filter_matrix = fm;
                    rect.filter_translation = ft;
                    scene.push_rect(rect);
                }
            }
            if !style.backdrop_filter.is_empty() {
                let mut mask = paint::RectItem::filled(lb.x, lb.y, lb.width, lb.height, [0.0; 4]);
                mask.radius = style.border_radius.as_array();
                mask.clip = xf_clip(clip, &xf);
                mask.transform = xf;
                push_backdrop_blur(scene, mask, &style.backdrop_filter, opacity);
            }
            if el.tag == "img" {
                if let Some((bytes, _)) = el.attr("src").and_then(|src| images.get(src)) {
                    scene.push_image(paint::ImageItem {
                        x: lb.x,
                        y: lb.y,
                        width: lb.width,
                        height: lb.height,
                        bytes: bytes.clone(),
                        radius: style.border_radius.as_array(),
                        clip: xf_clip(clip, &xf),
                        transform: xf,
                        opacity,
                        filter_matrix: paint::filter_matrix(&style.filter).0,
                        filter_translation: paint::filter_matrix(&style.filter).1,
                    });
                }
                return; // Replaced element: no background/text/children.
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
                let hit = svg
                    .cache
                    .get(&node)
                    .filter(|(w, h, xh, _)| (*w, *h, *xh) == key)
                    .map(|(.., bytes)| bytes.clone());
                let bytes = match hit {
                    Some(cached) => cached,
                    None => {
                        let rendered =
                            svg::rasterize_xml(&xml, lb.width, lb.height).map(std::sync::Arc::new);
                        svg.cache
                            .insert(node, (key.0, key.1, key.2, rendered.clone()));
                        rendered
                    }
                };
                if let Some(bytes) = bytes {
                    scene.push_image(paint::ImageItem {
                        x: lb.x,
                        y: lb.y,
                        width: lb.width,
                        height: lb.height,
                        bytes,
                        radius: style.border_radius.as_array(),
                        clip: xf_clip(clip, &xf),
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
                    let mut ctx = Canvas2d::new();
                    painter(&mut ctx);
                    let (mut frag, frag_images) = ctx.finish();
                    let b = style.border_width;
                    let own = [
                        lb.x + b.left,
                        lb.y + b.top,
                        (lb.width - b.left - b.right).max(0.0),
                        (lb.height - b.top - b.bottom).max(0.0),
                    ];
                    let cclip = xf_clip(intersect_clip(Some(own), clip), &xf);
                    for r in &mut frag.rects {
                        r.x += lb.x;
                        r.y += lb.y;
                        r.clip = cclip;
                        r.transform = xf;
                        r.color = fade(r.color, opacity);
                        r.filter_matrix = paint::filter_matrix(&style.filter).0;
                        r.filter_translation = paint::filter_matrix(&style.filter).1;
                        for bc in &mut r.border_color {
                            *bc = fade(*bc, opacity);
                        }
                    }
                    for t in &mut frag.texts {
                        t.x += lb.x;
                        t.y += lb.y;
                        t.clip = cclip;
                        t.transform = xf;
                        t.color = fade(t.color, opacity);
                        t.filter_matrix = paint::filter_matrix(&style.filter).0;
                        t.filter_translation = paint::filter_matrix(&style.filter).1;
                    }
                    append_fragment(scene, &frag);
                    for (key, ix, iy, iw, ih) in frag_images {
                        if let Some((bytes, _)) = images.get(&key) {
                            scene.push_image(paint::ImageItem {
                                x: lb.x + ix,
                                y: lb.y + iy,
                                width: iw,
                                height: ih,
                                bytes: bytes.clone(),
                                radius: [0.0; 4],
                                clip: cclip,
                                transform: xf,
                                opacity,
                                filter_matrix: paint::filter_matrix(&style.filter).0,
                                filter_translation: paint::filter_matrix(&style.filter).1,
                            });
                        }
                    }
                }
                return; // Replaced element: fallback content not rendered.
            }
            // box-shadow: soft rounded rects BEHIND the box (outer
            // only; inset is parsed but not rendered). First-listed
            // paints topmost → emit reversed.
            for sh in style.box_shadow.iter().rev() {
                if sh.inset {
                    continue;
                }
                let grow = sh.spread + sh.blur;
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
                shadow.radius = [
                    style.border_radius.top_left + sh.spread,
                    style.border_radius.top_right + sh.spread,
                    style.border_radius.bottom_right + sh.spread,
                    style.border_radius.bottom_left + sh.spread,
                ];
                shadow.blur = sh.blur;
                shadow.inset = false;
                shadow.clip = xf_clip(clip, &xf);
                shadow.transform = xf;
                let (fm, ft) = paint::filter_matrix(&style.filter);
                shadow.filter_matrix = fm;
                shadow.filter_translation = ft;
                scene.push_rect(shadow);
            }
            let _ = &clip;
            let has_fill = style.background.a > 0;
            // Per-side borders: dashed/dotted styles, `none` sides,
            // and uneven widths paint as side segments (flat corners
            // only — rounded boxes keep the SDF path).
            let styled = |s: style::BorderStyle| {
                matches!(
                    s,
                    style::BorderStyle::Dashed
                        | style::BorderStyle::Dotted
                        | style::BorderStyle::None
                )
            };
            let widths_even = style.border_width.top == style.border_width.right
                && style.border_width.right == style.border_width.bottom
                && style.border_width.bottom == style.border_width.left;
            let corners_square = style.border_radius.top_left == 0.0
                && style.border_radius.top_right == 0.0
                && style.border_radius.bottom_right == 0.0
                && style.border_radius.bottom_left == 0.0;
            let per_side = corners_square
                && (!widths_even
                    || styled(style.border_style.top)
                    || styled(style.border_style.right)
                    || styled(style.border_style.bottom)
                    || styled(style.border_style.left));
            // The SDF shader draws a uniform border; per-side widths
            // collapse to the maximum (docs/spec-coverage.md).
            let max_border = style
                .border_width
                .top
                .max(style.border_width.right)
                .max(style.border_width.bottom)
                .max(style.border_width.left);
            let any_border_color = style.border_color.top.a > 0
                || style.border_color.right.a > 0
                || style.border_color.bottom.a > 0
                || style.border_color.left.a > 0;
            let has_border = max_border > 0.0 && any_border_color;
            let has_gradient = style.background_image.is_some();
            let css_blur = filter_blur(&style);
            if per_side {
                if has_fill {
                    let mut r = paint::RectItem::filled(
                        lb.x - css_blur,
                        lb.y - css_blur,
                        lb.width + 2.0 * css_blur,
                        lb.height + 2.0 * css_blur,
                        fade(
                            color_u8(
                                style.background.r,
                                style.background.g,
                                style.background.b,
                                style.background.a,
                            ),
                            opacity,
                        ),
                    );
                    r.blur = css_blur;
                    let (fm, ft) = paint::filter_matrix(&style.filter);
                    r.filter_matrix = fm;
                    r.filter_translation = ft;
                    scene.push_rect(r);
                }
                // `background-image` gradient, painted under borders.
                if has_gradient {
                    push_gradient_box(scene, lb, &style, clip, xf, opacity);
                }
                paint_side_borders(scene, lb, &style, xf_clip(clip, &xf), xf, opacity);
            } else if has_fill || has_border || has_gradient {
                scene.push_rect(paint::RectItem {
                    x: lb.x - css_blur,
                    y: lb.y - css_blur,
                    width: lb.width + 2.0 * css_blur,
                    height: lb.height + 2.0 * css_blur,
                    radius: style.border_radius.as_array(),
                    color: fade(
                        color_u8(
                            style.background.r,
                            style.background.g,
                            style.background.b,
                            style.background.a,
                        ),
                        opacity,
                    ),
                    border_width: max_border,
                    clip: xf_clip(clip, &xf),
                    transform: xf,
                    blur: css_blur,
                    inset: false,
                    filter_matrix: paint::filter_matrix(&style.filter).0,
                    filter_translation: paint::filter_matrix(&style.filter).1,
                    border_color: [
                        fade(
                            color_u8(
                                style.border_color.top.r,
                                style.border_color.top.g,
                                style.border_color.top.b,
                                style.border_color.top.a,
                            ),
                            opacity,
                        ),
                        fade(
                            color_u8(
                                style.border_color.right.r,
                                style.border_color.right.g,
                                style.border_color.right.b,
                                style.border_color.right.a,
                            ),
                            opacity,
                        ),
                        fade(
                            color_u8(
                                style.border_color.bottom.r,
                                style.border_color.bottom.g,
                                style.border_color.bottom.b,
                                style.border_color.bottom.a,
                            ),
                            opacity,
                        ),
                        fade(
                            color_u8(
                                style.border_color.left.r,
                                style.border_color.left.g,
                                style.border_color.left.b,
                                style.border_color.left.a,
                            ),
                            opacity,
                        ),
                    ],
                });
                // `background-image` gradient, painted under borders.
                if has_gradient {
                    push_gradient_box(scene, lb, &style, clip, xf, opacity);
                    if has_border {
                        scene.push_rect(paint::RectItem {
                            x: lb.x - css_blur,
                            y: lb.y - css_blur,
                            width: lb.width + 2.0 * css_blur,
                            height: lb.height + 2.0 * css_blur,
                            radius: style.border_radius.as_array(),
                            color: [0.0, 0.0, 0.0, 0.0],
                            border_width: max_border,
                            clip: xf_clip(clip, &xf),
                            transform: xf,
                            blur: css_blur,
                            inset: false,
                            filter_matrix: paint::filter_matrix(&style.filter).0,
                            filter_translation: paint::filter_matrix(&style.filter).1,
                            border_color: [
                                fade(
                                    color_u8(
                                        style.border_color.top.r,
                                        style.border_color.top.g,
                                        style.border_color.top.b,
                                        style.border_color.top.a,
                                    ),
                                    opacity,
                                ),
                                fade(
                                    color_u8(
                                        style.border_color.right.r,
                                        style.border_color.right.g,
                                        style.border_color.right.b,
                                        style.border_color.right.a,
                                    ),
                                    opacity,
                                ),
                                fade(
                                    color_u8(
                                        style.border_color.bottom.r,
                                        style.border_color.bottom.g,
                                        style.border_color.bottom.b,
                                        style.border_color.bottom.a,
                                    ),
                                    opacity,
                                ),
                                fade(
                                    color_u8(
                                        style.border_color.left.r,
                                        style.border_color.left.g,
                                        style.border_color.left.b,
                                        style.border_color.left.a,
                                    ),
                                    opacity,
                                ),
                            ],
                        });
                    }
                }
            }
            // Inset box-shadows: over the background, under content.
            // Same band as outer shadows, flipped inside; spread is
            // not rendered for insets (v1).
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
                shadow.radius = style.border_radius.as_array();
                shadow.blur = sh.blur;
                shadow.inset = true;
                // Insets clip to the box's own border-box.
                let own = [lb.x, lb.y, lb.width, lb.height];
                shadow.clip = xf_clip(intersect_clip(Some(own), clip), &xf);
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
                let cclip = xf_clip(intersect_clip(Some(own), clip), &xf);
                scene.push_surface(paint::SurfaceItem {
                    id: iframe::surface_id(node),
                    border: paint::SurfaceRect {
                        x: lb.x,
                        y: lb.y,
                        width: lb.width,
                        height: lb.height,
                    },
                    content,
                    radius: style.border_radius.as_array(),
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
            let (mut fscene, fimages) = frag.clone_parts();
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
            let fclip = xf_clip(intersect_clip(Some(own), clip), &xf);
            let (fm, ft) = paint::filter_matrix(&style.filter);
            for r in &mut fscene.rects {
                r.x += ox;
                r.y += oy;
                r.clip = fclip;
                r.transform = style::transform_mul(xf, r.transform);
                r.color = fade(r.color, opacity);
                r.filter_matrix = fm;
                r.filter_translation = ft;
                for bc in &mut r.border_color {
                    *bc = fade(*bc, opacity);
                }
            }
            for t in &mut fscene.texts {
                t.x += ox;
                t.y += oy;
                t.clip = fclip;
                t.transform = style::transform_mul(xf, t.transform);
                t.color = fade(t.color, opacity);
                t.filter_matrix = fm;
                t.filter_translation = ft;
            }
            append_fragment(scene, &fscene);
            for (key, ix, iy, iw, ih) in fimages {
                if let Some((bytes, _)) = images.get(&key) {
                    scene.push_image(paint::ImageItem {
                        x: ox + ix,
                        y: oy + iy,
                        width: iw,
                        height: ih,
                        bytes: bytes.clone(),
                        radius: [0.0; 4],
                        clip: fclip,
                        transform: xf,
                        opacity,
                        filter_matrix: paint::filter_matrix(&style.filter).0,
                        filter_translation: paint::filter_matrix(&style.filter).1,
                    });
                }
            }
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
            Layer::Flow => {}
        }
    }
    negs.sort_by_key(|d| d.0);
    for (_, child) in negs {
        // Negative-z positioned boxes are stacking contexts.
        let mut inner = Vec::new();
        build_layers(
            child, styles, doc, images, scroll, child_clip, sel, caret, &mut inner, painters, xf,
            opacity, fragments, svg, scene,
        );
        drain_deferred(
            styles, doc, images, scroll, sel, caret, painters, fragments, svg, scene, inner,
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
                xf, opacity, fragments, svg, scene,
            );
            drain_deferred(
                styles, doc, images, scroll, sel, caret, painters, fragments, svg, scene, inner,
            );
        } else {
            build_layers(
                child, styles, doc, images, scroll, child_clip, sel, caret, deferred, painters, xf,
                opacity, fragments, svg, scene,
            );
        }
    }
    if let Some(run) = &lb.text {
        // Inline boxes: backgrounds of inline ancestor elements paint
        // behind their text fragments (outermost first). Padding,
        // borders, and vertical-align on inline elements are not
        // supported (docs/spec-coverage.md).
        let mut inline_bgs: Vec<(style::Color, ([[f32; 4]; 4], [f32; 4]))> = Vec::new();
        let mut anc = doc.parent(run.node);
        while let Some(n) = anc {
            match styles.get(n) {
                Some(st) if st.display == style::Display::Inline => {
                    if st.background.a > 0 {
                        inline_bgs.push((st.background, filter_of(st)));
                    }
                    anc = doc.parent(n);
                }
                _ => break, // stop at the block boundary
            }
        }
        for (bg, (fm, ft)) in inline_bgs.into_iter().rev() {
            let mut rect = paint::RectItem::filled(
                lb.x,
                lb.y,
                lb.width,
                lb.height,
                color_u8(bg.r, bg.g, bg.b, bg.a),
            );
            rect.clip = xf_clip(clip, &xf);
            rect.transform = xf;
            rect.color = fade(rect.color, opacity);
            rect.filter_matrix = fm;
            rect.filter_translation = ft;
            scene.push_rect(rect);
        }
        if let Some((ranks, s, e)) = sel {
            paint_selection(scene, lb, run, ranks, s, e, clip, &xf);
        }
        paint_caret(scene, lb, run, caret, clip, &xf);
        // text-shadow: offset copies behind the text (blur is parsed
        // but not rendered — crisp shadows).
        let text_parent = doc.parent(run.node).and_then(|p| styles.get(p));
        let text_shadow = text_parent
            .map(|st| st.text_shadow.clone())
            .unwrap_or_default();
        let (text_fm, text_ft) = text_parent
            .map(filter_of)
            .unwrap_or((paint::FILTER_MATRIX_IDENTITY, [0.0, 0.0, 0.0, 0.0]));
        for sh in &text_shadow {
            scene.push_text(paint::TextItem {
                x: lb.x + sh.dx,
                y: lb.y + sh.dy,
                content: run.content.clone(),
                color: fade(
                    color_u8(sh.color.r, sh.color.g, sh.color.b, sh.color.a),
                    opacity,
                ),
                size: run.size,
                clip: xf_clip(clip, &xf),
                font: run.font.clone(),
                transform: xf,
                filter_matrix: text_fm,
                filter_translation: text_ft,
            });
        }
        scene.push_text(paint::TextItem {
            x: lb.x,
            y: lb.y,
            content: run.content.clone(),
            color: fade(
                color_u8(run.color.r, run.color.g, run.color.b, run.color.a),
                opacity,
            ),
            size: run.size,
            clip: xf_clip(clip, &xf),
            font: run.font.clone(),
            transform: xf,
            filter_matrix: text_fm,
            filter_translation: text_ft,
        });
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
                line.clip = xf_clip(clip, &xf);
                line.transform = xf;
                let (fm, ft) = text_parent
                    .map(filter_of)
                    .unwrap_or((paint::FILTER_MATRIX_IDENTITY, [0.0, 0.0, 0.0, 0.0]));
                line.filter_matrix = fm;
                line.filter_translation = ft;
                scene.push_rect(line);
            }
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
