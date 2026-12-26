//! Layout: turns the DOM + resolved styles into a tree of
//! absolutely-positioned [`LayoutBox`]es, using Taffy for block flow,
//! flexbox, and grid (margins, padding, borders, percentages) and
//! cosmic-text for inline text. Consecutive inline-level siblings
//! (text nodes, pure-inline elements, inline-blocks, and inline
//! replaced elements) form an inline formatting context shaped across
//! element boundaries, with runs mapping back to their source nodes.
//! Runs sit on a shared baseline; `vertical-align` shifts them.
//!
//! Current limitations, by design:
//! - flows with atomic boxes / inline glue / vertical shifts use the
//!   greedy item-based breaker (`shaper::shape_flow`): no cross-item
//!   kerning, no emergency breaking of overlong words
//! - auto-width inline-blocks use max-content
//!   sizing with text shaped at the containing width
//! - single writing mode, LTR

pub mod shaper;
pub mod table;

use std::collections::HashMap;
use std::rc::Rc;

use dom::{Document, NodeId};
use shaper::ShapedText;
use style_core::{
    Color, ComputedStyle, Display, FontSpec, Length, Position, Sides, StyleMap, TextAlign,
};
use taffy::{AvailableSpace, Dimension, Rect, Size, Style as TaffyStyle, TaffyTree};

/// Scroll state shared between the embedder (wheel events), layout
/// (offsets children, records content extents), and clamping.
#[derive(Default)]
pub struct ScrollState {
    /// Current scroll offsets per container element.
    pub offsets: HashMap<NodeId, (f32, f32)>,
    /// Content extents per container, (width, height) — written
    /// during extraction, read when clamping new offsets.
    pub extents: HashMap<NodeId, (f32, f32)>,
    /// Viewport (page) scroll offset: content shifts by its negative
    /// at the root origin. The page scrolls when the document
    /// overflows the viewport, like browsers.
    pub viewport_offset: (f32, f32),
    /// Content extent of the whole page (unshifted), written after
    /// each layout.
    pub page_extent: (f32, f32),
}

impl ScrollState {
    /// Clamp an offset for `node` against the recorded extent and the
    /// box's own size (fetched from `own_size`).
    pub fn clamp(&self, node: NodeId, x: f32, y: f32, own: (f32, f32)) -> (f32, f32) {
        let (ew, eh) = self.extents.get(&node).copied().unwrap_or((0.0, 0.0));
        let max_x = (ew - own.0).max(0.0);
        let max_y = (eh - own.1).max(0.0);
        (x.clamp(0.0, max_x), y.clamp(0.0, max_y))
    }
}

/// Intrinsic size lookup for replaced elements (images), supplied by
/// the embedder: `None` means "no intrinsic size known" (0×0).
pub type Intrinsics<'a> = dyn Fn(&Document, NodeId) -> Option<(f32, f32)> + 'a;

/// A positioned box ready for painting.
#[derive(Clone, Debug)]
pub struct LayoutBox {
    /// The element this box came from; `None` for anonymous boxes.
    pub node: Option<NodeId>,
    /// Set for anonymous inline-formatting-context boxes (the
    /// taffy leaf's id, keying the Ifc for float-driven reshapes).
    pub ifc: Option<taffy::NodeId>,
    /// Paint-only fragment of an inline element, separate from selectable runs.
    pub inline: Option<InlineBox>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub background: Color,
    pub text: Option<TextRun>,
    pub children: Vec<LayoutBox>,
}

#[derive(Clone, Debug)]
pub struct InlineBox {
    /// Position in the continuous background of a sliced inline.
    pub offset: f32,
    pub total_width: f32,
    pub node: NodeId,
    pub left: bool,
    pub right: bool,
}

#[derive(Clone, Debug)]
pub struct TextRun {
    /// Visual line number within the containing inline formatting context.
    pub line: usize,
    /// Source node (hit-testing resolves to the parent element).
    pub node: NodeId,
    /// This run's text (a slice of the source node when wrapped).
    pub content: String,
    pub color: Color,
    pub size: f32,
    /// Font parameters paint must reproduce exactly.
    pub font: FontSpec,
    /// Char offset of `content` within the node's (collapsed) text.
    pub start: usize,
    /// X of each char boundary relative to the run box's x
    /// (`carets.len() == content.chars().count() + 1`). Empty when
    /// the text was not shaped (no width available).
    pub carets: Vec<f32>,
}

/// No intrinsic sizes known — replaced elements get 0×0.
pub fn no_intrinsics(_: &Document, _: NodeId) -> Option<(f32, f32)> {
    None
}

/// The natural (max-content) width of a shaped paragraph.
fn flow_width(text: &ShapedText) -> f32 {
    text.lines
        .iter()
        .flat_map(|l| l.runs.iter().map(|r| r.x + r.width).chain([l.advance]))
        .fold(0.0f32, f32::max)
}

/// Compute the taffy layout, measuring IFC leaves: the leaf reshapes
/// its paragraph at the width taffy assigns (so text wraps and aligns
/// against a flex item's or grid cell's used width).
fn compute_with_measure(
    tree: &mut TaffyTree<Option<NodeId>>,
    doc: &Document,
    styles: &StyleMap,
    ifcs: &mut HashMap<taffy::NodeId, Ifc>,
    root: taffy::NodeId,
    available: Size<AvailableSpace>,
    intrinsics: &Intrinsics<'_>,
    scroll: &mut ScrollState,
) {
    tree.compute_layout_with_measure(
        root,
        available,
        |_known, available, node_id, _ctx, _style| {
            let Some(ifc) = ifcs.get_mut(&node_id) else {
                return Size::ZERO; // not an IFC leaf (definite sizes)
            };
            let definite = match available.width {
                AvailableSpace::Definite(w) => Some(w),
                _ => None,
            };
            prepare_ifc(ifc, doc, styles, definite, intrinsics, scroll);
            let w = match available.width {
                AvailableSpace::Definite(w) if ifc.wrap => Some(w),
                AvailableSpace::MinContent if ifc.wrap => Some(0.0),
                _ => None,
            };
            // Intrinsic probes measure the runs themselves, without
            // offsets introduced by center, right, or justify.
            let align = match available.width {
                AvailableSpace::Definite(_) => ifc.align,
                _ => TextAlign::Left,
            };
            let (text, nodes, pseudo) = shape_ifc(&ifc.entries, align, doc, styles, w);
            let width = match available.width {
                AvailableSpace::Definite(w) if ifc.wrap => w,
                // Round up so the assigned width holds the measured glyphs.
                _ => flow_width(&text).ceil(),
            };
            let size = Size {
                width,
                height: text.height,
            };
            ifc.text = Rc::new(text);
            ifc.nodes = nodes;
            ifc.pseudo = pseudo;
            size
        },
    )
    .expect("taffy layout failed");
}

/// Run layout and return the positioned box tree in window coordinates.
pub fn layout_tree(
    doc: &Document,
    styles: &StyleMap,
    viewport: (f32, f32),
    intrinsics: &Intrinsics<'_>,
    scroll: &mut ScrollState,
) -> LayoutBox {
    PositionedLayout::new(doc, styles, viewport, intrinsics, scroll).root
}

/// One tree plus its unscrolled, pre-positioning origins in paint order.
/// The tree is read-only outside layout so the preorder stays aligned.
pub struct PositionedLayout {
    scroll_roots: HashMap<NodeId, ScrollRoot>,
    root: LayoutBox,
    origins: Vec<(f32, f32)>,
    viewport: (f32, f32),
}

struct ScrollRoot {
    path: Vec<usize>,
    origin: usize,
    context: Option<PositionContext>,
}

impl std::ops::Deref for PositionedLayout {
    type Target = LayoutBox;
    fn deref(&self) -> &LayoutBox {
        &self.root
    }
}

impl PositionedLayout {
    pub fn new(
        doc: &Document,
        styles: &StyleMap,
        viewport: (f32, f32),
        intrinsics: &Intrinsics<'_>,
        scroll: &mut ScrollState,
    ) -> Self {
        scroll.extents.clear();
        let mut tree: TaffyTree<Option<NodeId>> = TaffyTree::new();
        let mut ifcs: HashMap<taffy::NodeId, Ifc> = HashMap::new();
        let mut markers: HashMap<NodeId, String> = HashMap::new();
        let mut floats = Vec::new();
        let taffy_root = build_node(
            &mut tree,
            doc,
            styles,
            doc.root(),
            viewport.0,
            viewport,
            intrinsics,
            scroll,
            &mut ifcs,
            &mut markers,
            &mut floats,
        );

        compute_with_measure(
            &mut tree,
            doc,
            styles,
            &mut ifcs,
            taffy_root,
            Size {
                width: AvailableSpace::Definite(viewport.0),
                height: AvailableSpace::Definite(viewport.1),
            },
            intrinsics,
            scroll,
        );

        let mut root = extract(
            &mut tree,
            doc,
            styles,
            &mut ifcs,
            &markers,
            scroll,
            intrinsics,
            taffy_root,
            ContainingBlock::viewport(viewport, (0., 0.)),
            0.,
            0.,
        );
        float_pass(&mut root, doc, styles, &mut ifcs, &floats);
        fn capture(
            lb: &mut LayoutBox,
            styles: &StyleMap,
            origins: &mut Vec<(f32, f32)>,
            scroll: &ScrollState,
            roots: &mut HashMap<NodeId, ScrollRoot>,
            path: &mut Vec<usize>,
        ) {
            if let Some(id) = lb.node.filter(|id| scroll.extents.contains_key(id)) {
                roots
                    .entry(id)
                    .and_modify(|r| r.origin = usize::MAX)
                    .or_insert_with(|| ScrollRoot {
                        path: path.clone(),
                        origin: origins.len(),
                        context: None,
                    });
            }
            origins.push((lb.x, lb.y));
            if lb.node.and_then(|n| styles.get(n)).is_some() {
                lb.children.sort_by_key(|c| {
                    c.node
                        .and_then(|n| styles.get(n))
                        .and_then(|st| st.z_index)
                        .unwrap_or(0)
                });
            }
            for (i, child) in lb.children.iter_mut().enumerate() {
                path.push(i);
                capture(child, styles, origins, scroll, roots, path);
                path.pop();
            }
        }
        let mut origins = Vec::new();
        let mut scroll_roots = HashMap::new();
        capture(
            &mut root,
            styles,
            &mut origins,
            scroll,
            &mut scroll_roots,
            &mut Vec::new(),
        );
        scroll_roots.retain(|_, r| r.origin != usize::MAX);
        let mut layout = Self {
            scroll_roots,
            root,
            origins,
            viewport,
        };
        layout.reposition(styles, scroll);
        layout
    }

    /// A unique scroll container can reuse its parent's positioning context.
    /// Full passes and outer scrolls refresh all nested contexts.
    pub fn reposition_container(&mut self, node: NodeId, styles: &StyleMap, scroll: &ScrollState) {
        let Some(root) = self.scroll_roots.get(&node) else {
            return self.reposition(styles, scroll);
        };
        let Some(context) = root.context else {
            return self.reposition(styles, scroll);
        };
        let mut lb = &mut self.root;
        for &i in &root.path {
            lb = &mut lb.children[i];
        }
        apply_positioning(
            lb,
            styles,
            scroll,
            self.viewport,
            context,
            &mut self.origins[root.origin..].iter(),
            &mut self.scroll_roots,
        );
    }

    pub fn scroll_box(&self, node: NodeId) -> Option<&LayoutBox> {
        let mut lb = &self.root;
        for &i in &self.scroll_roots.get(&node)?.path {
            lb = &lb.children[i];
        }
        Some(lb)
    }

    /// Recompute viewport coordinates without measuring, shaping or sorting.
    pub fn reposition(&mut self, styles: &StyleMap, scroll: &ScrollState) {
        let page = Sides {
            left: 0.,
            top: 0.,
            right: self.viewport.0,
            bottom: self.viewport.1,
        };
        let (x, y) = scroll.viewport_offset;
        let context = PositionContext {
            port: page,
            bounds: page,
            fixed: page,
            shift: (-x, -y),
            fixed_shift: (0., 0.),
        };
        apply_positioning(
            &mut self.root,
            styles,
            scroll,
            self.viewport,
            context,
            &mut self.origins.iter(),
            &mut self.scroll_roots,
        );
    }
}

/// The float pass, after taffy positions everything: restack floats
/// per side at their container's content edge, apply clearance, and
/// shorten (reshape) line boxes beside them.
fn float_pass(
    root: &mut LayoutBox,
    doc: &Document,
    styles: &StyleMap,
    ifcs: &mut HashMap<taffy::NodeId, Ifc>,
    floats: &[FloatEntry],
) {
    // ---- (1) restack -----------------------------------------------------
    #[derive(Clone, Copy)]
    struct Placed {
        node: NodeId,
        container: NodeId,
        side: style_core::Float,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    }
    let mut placed: Vec<Placed> = Vec::new();
    for f in floats {
        let Some(cbox) = find_box(root, f.container).cloned() else {
            continue;
        };
        let cst = styles.get(f.container).cloned().unwrap_or_default();
        let content_left = cbox.x
            + cst.border_width.left
            + cst.padding.left.resolve(cbox.width, cst.font_size, 0.0);
        let content_right = cbox.x + cbox.width
            - cst.border_width.right
            - cst.padding.right.resolve(cbox.width, cst.font_size, 0.0);
        let content_top =
            cbox.y + cst.border_width.top + cst.padding.top.resolve(cbox.width, cst.font_size, 0.0);
        let Some(fbox) = find_box(root, f.node).cloned() else {
            continue;
        };
        let stack_y: f32 = placed
            .iter()
            .filter(|p| p.container == f.container && p.side == f.side)
            .map(|p| p.y + p.h)
            .fold(0.0, f32::max);
        let x = match f.side {
            style_core::Float::Left => content_left,
            style_core::Float::Right => content_right - fbox.width,
            style_core::Float::None => continue,
        };
        let y = content_top + stack_y;
        if let Some(b) = find_box_mut(root, f.node) {
            let (dx, dy) = (x - b.x, y - b.y);
            shift_box(b, dx, dy);
        }
        placed.push(Placed {
            node: f.node,
            container: f.container,
            side: f.side,
            x,
            y,
            w: fbox.width,
            h: fbox.height,
        });
    }

    // ---- (2) clearance ---------------------------------------------------
    fn is_ancestor(doc: &Document, anc: NodeId, mut node: NodeId) -> bool {
        while let Some(p) = doc.composed_parent(node) {
            if p == anc {
                return true;
            }
            node = p;
        }
        false
    }
    fn apply_clearance(lb: &mut LayoutBox, doc: &Document, styles: &StyleMap, placed: &[Placed]) {
        if let Some(n) = lb.node {
            let clear = styles.get(n).map(|s| s.clear).unwrap_or_default();
            if clear != style_core::Clear::None {
                let shift = placed
                    .iter()
                    .filter(|p| {
                        (clear == style_core::Clear::Both
                            || (clear == style_core::Clear::Left
                                && p.side == style_core::Float::Left)
                            || (clear == style_core::Clear::Right
                                && p.side == style_core::Float::Right))
                            && is_ancestor(doc, p.container, n)
                    })
                    .map(|p| p.y + p.h - lb.y)
                    .fold(0.0f32, f32::max);
                if shift > 0.0 {
                    shift_box(lb, 0.0, shift);
                }
            }
        }
        for c in &mut lb.children {
            apply_clearance(c, doc, styles, placed);
        }
    }
    apply_clearance(root, doc, styles, &placed);

    // ---- (3) line shortening ----------------------------------------------
    fn shorten_ifcs(
        lb: &mut LayoutBox,
        doc: &Document,
        styles: &StyleMap,
        ifcs: &mut HashMap<taffy::NodeId, Ifc>,
        placed: &[Placed],
    ) {
        // An atom's nested IFC ids belong to its private Taffy tree.
        let Some(ifc_id) = lb.ifc else {
            for c in &mut lb.children {
                shorten_ifcs(c, doc, styles, ifcs, placed);
            }
            return;
        };
        let (bx, by, bw, bh) = (lb.x, lb.y, lb.width, lb.height);
        let mut intr_l = 0.0f32;
        let mut intr_r = 0.0f32;
        // The IFC's containing element, from its first entry (a
        // cloned atom template's inner IFC may not be in the map).
        let Some(ifc_ref) = ifcs.get(&ifc_id) else {
            return;
        };
        let ifc_node = ifc_ref.entries.iter().find_map(|e| match e {
            FlowEntry::Text(n, ..) => Some(*n),
            FlowEntry::PseudoText { node, .. } => Some(*node),
            FlowEntry::Atom { node, .. } => Some(*node),
            FlowEntry::Glue { .. } | FlowEntry::Close | FlowEntry::Break => None,
            FlowEntry::Open(n, ..) => Some(*n),
        });
        let Some(ifc_node) = ifc_node else { return };
        let Some(ifc_el) = doc.parent(ifc_node) else {
            return;
        };
        for p in placed {
            // Band overlap between the float and this line flow.
            if by >= p.y + p.h || by + bh <= p.y {
                continue;
            }
            // A float never shortens its own content.
            if p.node == ifc_el || is_ancestor(doc, p.node, ifc_el) {
                continue;
            }
            if p.container != ifc_el && !is_ancestor(doc, p.container, ifc_el) {
                continue;
            }
            match p.side {
                style_core::Float::Left => {
                    intr_l = intr_l.max((p.x + p.w - bx).min(bw).max(0.0));
                }
                style_core::Float::Right => {
                    intr_r = intr_r.max((bx + bw - p.x).min(bw).max(0.0));
                }
                style_core::Float::None => {}
            }
        }
        if intr_l <= 0.0 && intr_r <= 0.0 {
            return;
        }
        let new_w = (bw - intr_l - intr_r).max(0.0);
        let ifc = ifcs.get_mut(&ifc_id).expect("ifc");
        let (text, nodes, pseudo) = shape_ifc(&ifc.entries, ifc.align, doc, styles, Some(new_w));
        ifc.text = std::rc::Rc::new(text);
        ifc.nodes = nodes;
        ifc.pseudo = pseudo;
        lb.x += intr_l;
        lb.width = new_w;
        lb.children = ifc_children(ifc, doc, styles, lb.x, lb.y);
    }
    shorten_ifcs(root, doc, styles, ifcs, &placed);
}

fn find_box<'a>(lb: &'a LayoutBox, node: NodeId) -> Option<&'a LayoutBox> {
    if lb.node == Some(node) {
        return Some(lb);
    }
    lb.children.iter().find_map(|c| find_box(c, node))
}

fn find_box_mut<'a>(lb: &'a mut LayoutBox, node: NodeId) -> Option<&'a mut LayoutBox> {
    if lb.node == Some(node) {
        return Some(lb);
    }
    for c in &mut lb.children {
        if let Some(b) = find_box_mut(c, node) {
            return Some(b);
        }
    }
    None
}

/// CSS Position §3.4. Insets constrain the border box, while the
/// containing block limits travel of the margin box. Never move a box
/// away from its normal position just to fit an overflowing margin.
fn sticky_delta(
    pos: f32,
    size: f32,
    port: (f32, f32),
    bounds: (f32, f32),
    inset: (Option<f32>, Option<f32>),
    margin: (f32, f32),
) -> f32 {
    let start = port.0 + inset.0.unwrap_or_default();
    // Reduce the end inset when the sticky view rectangle is too small.
    let end = (port.1 - inset.1.unwrap_or_default() - size).max(start);
    if inset.0.is_some() && pos < start {
        (start - pos).min(bounds.1 - margin.1 - size - pos).max(0.)
    } else if inset.1.is_some() && pos > end {
        (end - pos).max(bounds.0 + margin.0 - pos).min(0.)
    } else {
        0.
    }
}

#[derive(Clone, Copy)]
struct PositionContext {
    port: Sides<f32>,
    bounds: Sides<f32>,
    fixed: Sides<f32>,
    shift: (f32, f32),
    // Static position on auto-inset axes, relative to the fixed containing block.
    fixed_shift: (f32, f32),
}

/// Resolve parents first, passing their displacement down exactly once.
fn apply_positioning(
    lb: &mut LayoutBox,
    styles: &StyleMap,
    scroll: &ScrollState,
    viewport: (f32, f32),
    mut ctx: PositionContext,
    origins: &mut std::slice::Iter<'_, (f32, f32)>,
    roots: &mut HashMap<NodeId, ScrollRoot>,
) {
    let incoming = ctx;
    let &(x, y) = origins.next().expect("origin for each layout box");
    lb.x = x + ctx.shift.0;
    lb.y = y + ctx.shift.1;
    let Some(style) = lb.node.and_then(|n| styles.get(n)) else {
        for child in &mut lb.children {
            apply_positioning(child, styles, scroll, viewport, ctx, origins, roots);
        }
        return;
    };
    let PositionContext {
        mut port,
        mut bounds,
        ..
    } = ctx;
    match style.position {
        Position::Sticky => {
            let font = style.font_size;
            let margin =
                |v: &Length| v.resolve_viewport(bounds.right - bounds.left, font, 0., viewport);
            let inset = |v: &Length, span| {
                (!v.is_auto()).then(|| v.resolve_viewport(span, font, 0., viewport))
            };
            let w = port.right - port.left;
            let h = port.bottom - port.top;
            let m = &style.margin;
            let i = &style.inset;
            let dx = sticky_delta(
                lb.x,
                lb.width,
                (port.left, port.right),
                (bounds.left, bounds.right),
                (inset(&i.left, w), inset(&i.right, w)),
                (margin(&m.left), margin(&m.right)),
            );
            let dy = sticky_delta(
                lb.y,
                lb.height,
                (port.top, port.bottom),
                (bounds.top, bounds.bottom),
                (inset(&i.top, h), inset(&i.bottom, h)),
                (margin(&m.top), margin(&m.bottom)),
            );
            lb.x += dx;
            lb.y += dy;
        }
        Position::Relative => {
            let font = style.font_size;
            let dx = match (style.inset.left.is_auto(), style.inset.right.is_auto()) {
                (false, _) => style.inset.left.resolve(lb.width, font, 0.0),
                (true, false) => -style.inset.right.resolve(lb.width, font, 0.0),
                (true, true) => 0.0,
            };
            let dy = match (style.inset.top.is_auto(), style.inset.bottom.is_auto()) {
                (false, _) => style.inset.top.resolve(lb.height, font, 0.0),
                (true, false) => -style.inset.bottom.resolve(lb.height, font, 0.0),
                (true, true) => 0.0,
            };
            lb.x += dx;
            lb.y += dy;
        }
        Position::Fixed => {
            bounds = ctx.fixed;
            port = bounds;
            let axis = |start: &Length, end: &Length, low, high, size, fallback| {
                if !start.is_auto() {
                    low + start.resolve(high - low, style.font_size, 0.)
                } else if !end.is_auto() {
                    high - end.resolve(high - low, style.font_size, 0.) - size
                } else {
                    fallback
                }
            };
            let i = &style.inset;
            lb.x = axis(
                &i.left,
                &i.right,
                bounds.left,
                bounds.right,
                lb.width,
                x + ctx.fixed_shift.0,
            );
            lb.y = axis(
                &i.top,
                &i.bottom,
                bounds.top,
                bounds.bottom,
                lb.height,
                y + ctx.fixed_shift.1,
            );
        }
        _ => {}
    }
    if !lb.children.is_empty() {
        let b = style.border_width;
        let padding_box = Sides {
            left: lb.x + b.left,
            top: lb.y + b.top,
            right: lb.x + lb.width - b.right,
            bottom: lb.y + lb.height - b.bottom,
        };
        let pad = |v: &Length| {
            v.resolve_viewport(bounds.right - bounds.left, style.font_size, 0., viewport)
        };
        let p = &style.padding;
        bounds = Sides {
            left: padding_box.left + pad(&p.left),
            top: padding_box.top + pad(&p.top),
            right: padding_box.right - pad(&p.right),
            bottom: padding_box.bottom - pad(&p.bottom),
        };
        ctx.shift = (lb.x - x, lb.y - y);
        if style.has_transform() {
            ctx.fixed = padding_box;
            ctx.fixed_shift = ctx.shift;
        }
        if style.overflow.x.clips() || style.overflow.y.clips() {
            // The visible padding box stays put. The content containing
            // direct sticky children travels with the scrollable overflow.
            port = padding_box;
            if let Some(id) = lb.node {
                if let Some(root) = roots.get_mut(&id) {
                    root.context = Some(incoming);
                }
                let (x, y) = scroll.offsets.get(&id).copied().unwrap_or_default();
                let (w, h) = scroll.extents.get(&id).copied().unwrap_or_default();
                ctx.shift.0 -= x;
                ctx.shift.1 -= y;
                if style.has_transform() {
                    ctx.fixed.left -= x;
                    ctx.fixed.right -= x;
                    ctx.fixed.top -= y;
                    ctx.fixed.bottom -= y;
                    ctx.fixed_shift = ctx.shift;
                }
                bounds.left -= x;
                bounds.top -= y;
                bounds.right = bounds.right.max(lb.x + w) - x;
                bounds.bottom = bounds.bottom.max(lb.y + h) - y;
            }
        }
        ctx.port = port;
        ctx.bounds = bounds;
        for child in &mut lb.children {
            apply_positioning(child, styles, scroll, viewport, ctx, origins, roots);
        }
    }
}

/// The line/run children of an IFC box, positioned from the shaped
/// text at the box's (x, y). Shared by `extract` and the float
/// pass's reshape.
fn ifc_children(ifc: &Ifc, doc: &Document, styles: &StyleMap, x: f32, y: f32) -> Vec<LayoutBox> {
    let text = ifc.text.clone();
    let mut children = Vec::new();
    let mut sliced_widths = HashMap::<NodeId, f32>::new();
    for (line_index, line) in text.lines.iter().enumerate() {
        // Decorations do not affect baseline or line height. Emit outer
        // boxes first and keep all runs in their original selection order.
        for f in &line.fragments {
            let node = ifc.nodes[f.span];
            let Some(st) = styles.get(node) else { continue };
            let px = |l: &Length| l.resolve_viewport(ifc.avail, st.font_size, 0., ifc.viewport);
            let left = if f.left { px(&st.margin.left) } else { 0. };
            let right = if f.right { px(&st.margin.right) } else { 0. };
            let top = px(&st.padding.top) + st.border_width.top;
            let bottom = px(&st.padding.bottom) + st.border_width.bottom;
            let ascent = st.font_size * f.ascent_fraction;
            let width = (f.end - f.x - left - right).max(0.);
            let mut offset = 0.;
            if !f.left || !f.right {
                let total = sliced_widths.entry(node).or_default();
                offset = *total;
                *total += width;
            }
            children.push(LayoutBox {
                node: None,
                ifc: None,
                inline: Some(InlineBox {
                    node,
                    left: f.left,
                    right: f.right,
                    offset,
                    total_width: width,
                }),
                x: x + f.x + left,
                y: y + line.baseline - f.shift - ascent - top,
                width,
                height: st.font_size + top + bottom,
                background: Color::TRANSPARENT,
                text: None,
                children: Vec::new(),
            });
        }
        for run in &line.runs {
            // Atomic inline boxes: place the pre-laid-out template
            // using the same ascent as the line breaker.
            if let Some(ai) = run.atom {
                let InlineAtom::Ready(template) = &ifc.atoms[ai] else {
                    unreachable!("inline-blocks are extracted before line placement");
                };
                let mut b = template.clone();
                let dy = y + line.baseline - run.vshift - run.ascent;
                place_atom(&mut b, styles, x + run.x, dy);
                children.push(b);
                continue;
            }
            let node = ifc.nodes[run.span];
            let (color, size, font) = if let Some(ps) = &ifc.pseudo[run.span] {
                // Pseudo-element content carries its own style.
                (ps.color, ps.size, ps.font.clone())
            } else {
                doc.parent(node).and_then(|p| styles.get(p)).map_or(
                    (Color::BLACK, 16.0, FontSpec::default()),
                    |s| {
                        (
                            s.color,
                            s.font_size,
                            FontSpec {
                                family: s.font_family.clone(),
                                weight: s.font_weight,
                                line_height: s.line_height,
                                italic: s.font_style == style_core::FontStyle::Italic,
                                letter_spacing: s.letter_spacing.unwrap_or(0.0),
                                word_spacing: s.word_spacing.unwrap_or(0.0),
                            },
                        )
                    },
                )
            };
            let lh = font.line_height.unwrap_or(size * 1.2);
            // The run's leaded box: baseline offset within it.
            let baseline_in_run = (lh - (run.ascent + run.descent)) / 2.0 + run.ascent;
            let run_top = line.baseline - run.vshift - baseline_in_run;
            children.push(LayoutBox {
                node: Some(node),
                ifc: None,
                inline: None,
                x: x + run.x,
                y: y + run_top,
                width: run.width,
                height: lh,
                background: Color::TRANSPARENT,
                text: Some(TextRun {
                    line: line_index,
                    node,
                    content: run.content.clone(),
                    color,
                    size,
                    font,
                    start: run.start,
                    // Relative to the run box's own x.
                    carets: run.carets.iter().map(|c| c - run.x).collect(),
                }),
                children: Vec::new(),
            });
        }
    }
    if !sliced_widths.is_empty() {
        for fragment in children.iter_mut().filter_map(|c| c.inline.as_mut()) {
            if let Some(&width) = sliced_widths.get(&fragment.node) {
                fragment.total_width = width;
            }
        }
    }
    children
}

fn shift_box(lb: &mut LayoutBox, dx: f32, dy: f32) {
    lb.x += dx;
    lb.y += dy;
    for child in &mut lb.children {
        shift_box(child, dx, dy);
    }
}

fn establishes_containing_block(style: &ComputedStyle) -> bool {
    style.position != Position::Static || style.has_transform()
}

/// Line placement moves in-flow content. An absolute descendant anchored
/// outside this atom already has its inset coordinates in the outer space.
/// Only its static axes follow the line. At a local containing block all
/// descendants move together, including when floats reshape the line.
fn place_atom(lb: &mut LayoutBox, styles: &StyleMap, mut dx: f32, mut dy: f32) {
    if let Some(st) = lb.node.and_then(|id| styles.get(id)) {
        if st.position == Position::Absolute {
            if !st.inset.left.is_auto() || !st.inset.right.is_auto() {
                dx = 0.0;
            }
            if !st.inset.top.is_auto() || !st.inset.bottom.is_auto() {
                dy = 0.0;
            }
        }
        if establishes_containing_block(st) {
            shift_box(lb, dx, dy);
            return;
        }
    }
    lb.x += dx;
    lb.y += dy;
    for child in &mut lb.children {
        place_atom(child, styles, dx, dy);
    }
}

enum InlineAtom {
    Pending,
    Ready(LayoutBox),
    Measured(Box<InlineBlock>),
}

struct InlineBlock {
    tree: TaffyTree<Option<NodeId>>,
    root: taffy::NodeId,
    ifcs: HashMap<taffy::NodeId, Ifc>,
    markers: HashMap<NodeId, String>,
}

impl InlineBlock {
    /// Baseline relative to the top of this box. Out-of-flow children
    /// (such as a select arrow or open popup) never supply a line box.
    fn last_baseline(&self, node: taffy::NodeId) -> Option<f32> {
        if let Some(ifc) = self.ifcs.get(&node) {
            return ifc.text.lines.last().map(|line| line.baseline);
        }
        self.tree
            .children(node)
            .ok()?
            .into_iter()
            .rev()
            .find_map(|child| {
                let style = self.tree.style(child).ok()?;
                if style.position == taffy::Position::Absolute
                    || style.display == taffy::Display::None
                {
                    return None;
                }
                Some(self.tree.layout(child).ok()?.location.y + self.last_baseline(child)?)
            })
    }
}

/// An inline formatting context. The paragraph is (re)shaped at
/// measure time — Taffy assigns the width (flex items, grid cells) —
/// so the Ifc keeps the source entries and reshapes on demand.
struct Ifc {
    avail: f32,
    viewport: (f32, f32),
    /// Containing width the atoms were last laid out against
    /// (`Some(None)` = intrinsic). Re-layout only when it changes.
    atoms_laid: Option<Option<f32>>,
    /// The current shaping and its span→node map.
    text: Rc<ShapedText>,
    nodes: Vec<NodeId>,
    atoms: Vec<InlineAtom>,
    /// The flow source (owned), for reshaping at measure time.
    entries: Vec<FlowEntry>,
    align: TextAlign,
    /// False for `white-space: nowrap` / `pre`: shape at max-content
    /// whatever width taffy assigns (overflow instead of wrapping).
    wrap: bool,
    /// Pseudo-element style overrides, parallel to `nodes`.
    pseudo: Vec<Option<PseudoStyle>>,
}

/// A floated box registered during the build; restacked and
/// shortened-around by the post-layout float pass.
#[derive(Clone, Debug)]
struct FloatEntry {
    node: NodeId,
    side: style_core::Float,
    /// The containing element (the float's parent; containing block
    /// per the engine's documented deviation).
    container: NodeId,
}

/// The rightmost content edge of a laid-out subtree (for floats'
/// shrink-to-fit probe): text runs and intrinsic leaves count;
/// container boxes (which stretch to the available width) don't.
fn content_right(lb: &LayoutBox) -> f32 {
    if lb.text.is_some() {
        return lb.x + lb.width;
    }
    if lb.children.is_empty() {
        return lb.x + lb.width; // replaced/intrinsic leaf
    }
    lb.children
        .iter()
        .map(content_right)
        .fold(f32::NEG_INFINITY, f32::max)
}

/// The generated text of a pseudo-element style, if any
/// (`content: <items>`; `attr()` resolves against the host).
fn generated_content(style: &ComputedStyle, doc: &Document, host: NodeId) -> Option<String> {
    let style_core::ContentValue::Items(items) = &style.content else {
        return None;
    };
    let mut out = String::new();
    for item in items {
        match item {
            style_core::ContentItem::Str(t) => out.push_str(t),
            style_core::ContentItem::Attr(name) => {
                if let Some(v) = doc.element(host).and_then(|el| el.attr(name)) {
                    out.push_str(v);
                }
            }
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The pseudo-element's pre-resolved text style.
fn pseudo_style_of(style: &ComputedStyle) -> PseudoStyle {
    PseudoStyle {
        size: style.font_size,
        font: FontSpec {
            family: style.font_family.clone(),
            weight: style.font_weight,
            line_height: style.line_height,
            italic: style.font_style == style_core::FontStyle::Italic,
            letter_spacing: style.letter_spacing.unwrap_or(0.0),
            word_spacing: style.word_spacing.unwrap_or(0.0),
        },
        color: style.color,
    }
}

/// The `::before`/`::after` entries a host generates (empty for
/// non-pseudo hosts).
fn pseudo_entries(
    doc: &Document,
    styles: &StyleMap,
    host: NodeId,
    after: bool,
) -> Option<FlowEntry> {
    let pseudo = styles.pseudo(host)?;
    let style = if after {
        pseudo.after.as_ref()
    } else {
        pseudo.before.as_ref()
    }?;
    let text = generated_content(style, doc, host)?;
    Some(FlowEntry::PseudoText {
        node: host,
        text,
        vshift: shaper::VShift::Fixed(0.0),
        resolved: pseudo_style_of(style),
    })
}

/// Build taffy children for a list of DOM child nodes.
#[allow(clippy::too_many_arguments)]
fn build_list(
    tree: &mut TaffyTree<Option<NodeId>>,
    doc: &Document,
    styles: &StyleMap,
    parent_style: Option<&ComputedStyle>,
    // The element these children belong to (drives ::before/::after
    // injection); None for synthesized child lists.
    host: Option<NodeId>,
    kids: &[NodeId],
    content: f32,
    vp: (f32, f32),
    intrinsics: &Intrinsics<'_>,
    scroll: &mut ScrollState,
    ifcs: &mut HashMap<taffy::NodeId, Ifc>,
    markers: &mut HashMap<NodeId, String>,
    floats: &mut Vec<FloatEntry>,
) -> Vec<taffy::NodeId> {
    let pruned = |node: NodeId| {
        doc.is_element(node) && styles.get(node).is_some_and(|s| s.display == Display::None)
    };
    let mut out = Vec::new();
    // Pseudo-element content joins the nearest inline flow:
    // `::before` opens it, `::after` closes the last one.
    let prefix = host.and_then(|h| pseudo_entries(doc, styles, h, false));
    let suffix = host.and_then(|h| pseudo_entries(doc, styles, h, true));
    let mut pending_ifc: Option<(Vec<FlowEntry>, Vec<InlineAtom>)> =
        prefix.map(|p| (vec![p], Vec::new()));
    // css-flexbox-1 §4: every child of a flex or grid container is
    // a flex/grid ITEM (blockified) — contiguous text wraps into one
    // anonymous item instead of joining an inline flow.
    let blockified =
        parent_style.is_some_and(|s| matches!(s.display, Display::Flex | Display::Grid));
    let mut i = 0;
    while i < kids.len() {
        let child = kids[i];
        // display:none generates no box and does NOT break the flow.
        if pruned(child) {
            i += 1;
            continue;
        }
        if blockified {
            let is_text = matches!(doc.kind(child), dom::NodeKind::Text(_));
            if !is_text {
                // A real item: the pseudo-prefix flushes first.
                if let Some((entries, atoms)) = pending_ifc.take() {
                    let entries = collapse_flow(entries, doc, styles);
                    out.push(ifc_leaf(
                        tree,
                        doc,
                        styles,
                        parent_style,
                        entries,
                        atoms,
                        content,
                        vp,
                        intrinsics,
                        scroll,
                        ifcs,
                    ));
                }
                out.push(build_node(
                    tree, doc, styles, child, content, vp, intrinsics, scroll, ifcs, markers,
                    floats,
                ));
                i += 1;
                continue;
            }
            // Contiguous text: one anonymous flex item (an IFC of
            // its own, so text shapes/carets work).
            let (mut entries, mut atoms) = pending_ifc.take().unwrap_or_default();
            while i < kids.len()
                && !pruned(kids[i])
                && matches!(doc.kind(kids[i]), dom::NodeKind::Text(_))
            {
                collect_flow(
                    doc,
                    styles,
                    kids[i],
                    shaper::VShift::Fixed(0.0),
                    content,
                    vp,
                    &mut atoms,
                    &mut entries,
                );
                i += 1;
            }
            let entries = collapse_flow(entries, doc, styles);
            // Whitespace-only runs between items are removed
            // entirely (they make no anonymous item).
            let all_ws = entries.iter().all(|e| match e {
                FlowEntry::Text(_, t, _) => t.trim().is_empty(),
                FlowEntry::PseudoText { text, .. } => text.trim().is_empty(),
                _ => false,
            });
            if !all_ws {
                out.push(ifc_leaf(
                    tree,
                    doc,
                    styles,
                    parent_style,
                    entries,
                    atoms,
                    content,
                    vp,
                    intrinsics,
                    scroll,
                    ifcs,
                ));
            }
            continue;
        }
        if is_inline_level(doc, styles, child) {
            // The maximal run of inline-level siblings forms one
            // paragraph (an inline formatting context).
            let (mut entries, mut atoms) = pending_ifc.take().unwrap_or_default();
            while i < kids.len() && !pruned(kids[i]) && is_inline_level(doc, styles, kids[i]) {
                collect_flow(
                    doc,
                    styles,
                    kids[i],
                    shaper::VShift::Fixed(0.0),
                    content,
                    vp,
                    &mut atoms,
                    &mut entries,
                );
                i += 1;
            }
            pending_ifc = Some((entries, atoms));
            continue;
        }
        // Block-level child: flush the pending inline flow first.
        if let Some((entries, atoms)) = pending_ifc.take() {
            let entries = collapse_flow(entries, doc, styles);
            out.push(ifc_leaf(
                tree,
                doc,
                styles,
                parent_style,
                entries,
                atoms,
                content,
                vp,
                intrinsics,
                scroll,
                ifcs,
            ));
        }
        let float = styles.get(child).map(|s| s.float).unwrap_or_default();
        if float != style_core::Float::None {
            // Out of flow: absolute against the container's content
            // corner; the post pass stacks it and shortens text
            // around it. Width: shrink-to-fit via a max-content
            // probe (CSS width wins when specified).
            let container = host.unwrap_or_else(|| doc.root());
            let css_w = styles.get(child).map(|s| s.width.clone());
            let taffy_child = build_node(
                tree, doc, styles, child, content, vp, intrinsics, scroll, ifcs, markers, floats,
            );
            let w = match css_w {
                Some(l) if !l.is_auto() => l.resolve_viewport(
                    content,
                    styles.get(child).map_or(16.0, |s| s.font_size),
                    content,
                    vp,
                ),
                _ => {
                    // Probe at max-content in a scratch tree.
                    let mut scratch: TaffyTree<Option<NodeId>> = TaffyTree::new();
                    let mut ifcs2: HashMap<taffy::NodeId, Ifc> = HashMap::new();
                    let mut floats2 = Vec::new();
                    let probe_root = build_node(
                        &mut scratch,
                        doc,
                        styles,
                        child,
                        16384.0,
                        vp,
                        intrinsics,
                        scroll,
                        &mut ifcs2,
                        markers,
                        &mut floats2,
                    );
                    compute_with_measure(
                        &mut scratch,
                        doc,
                        styles,
                        &mut ifcs2,
                        probe_root,
                        Size {
                            width: AvailableSpace::Definite(16384.0),
                            height: AvailableSpace::MaxContent,
                        },
                        intrinsics,
                        scroll,
                    );
                    let probe = extract(
                        &mut scratch,
                        doc,
                        styles,
                        &mut ifcs2,
                        markers,
                        scroll,
                        intrinsics,
                        probe_root,
                        ContainingBlock::viewport(vp, (0.0, 0.0)),
                        0.0,
                        0.0,
                    );
                    // Shrink-to-fit includes the box's own padding
                    // and borders around its content edge.
                    let fs = styles.get(child).cloned().unwrap_or_default();
                    let frame = fs.padding.left.resolve(content, fs.font_size, 0.0)
                        + fs.padding.right.resolve(content, fs.font_size, 0.0)
                        + fs.border_width.left
                        + fs.border_width.right;
                    (content_right(&probe) + frame).min(content)
                }
            };
            let mut st = tree.style(taffy_child).expect("style").clone();
            st.position = taffy::Position::Absolute;
            st.size.width = Dimension::length(w);
            let zero = taffy::LengthPercentageAuto::length(0.0);
            st.inset = match float {
                style_core::Float::Left => taffy::Rect {
                    left: zero,
                    right: taffy::LengthPercentageAuto::auto(),
                    top: zero,
                    bottom: taffy::LengthPercentageAuto::auto(),
                },
                style_core::Float::Right => taffy::Rect {
                    left: taffy::LengthPercentageAuto::auto(),
                    right: zero,
                    top: zero,
                    bottom: taffy::LengthPercentageAuto::auto(),
                },
                style_core::Float::None => unreachable!(),
            };
            tree.set_style(taffy_child, st).expect("set float style");
            floats.push(FloatEntry {
                node: child,
                side: float,
                container,
            });
            out.push(taffy_child);
            i += 1;
            continue;
        }
        out.push(build_node(
            tree, doc, styles, child, content, vp, intrinsics, scroll, ifcs, markers, floats,
        ));
        i += 1;
    }
    // The closing flow gets `::after` content appended.
    let (mut entries, atoms) = pending_ifc.take().unwrap_or_default();
    if let Some(s) = suffix {
        entries.push(s);
    }
    if !entries.is_empty() || !atoms.is_empty() {
        let entries = collapse_flow(entries, doc, styles);
        out.push(ifc_leaf(
            tree,
            doc,
            styles,
            parent_style,
            entries,
            atoms,
            content,
            vp,
            intrinsics,
            scroll,
            ifcs,
        ));
    }
    if blockified {
        // Sort boxes after collecting anonymous text items so that
        // text grouping and ties still follow DOM order.
        out.sort_by_key(|&child| {
            tree.get_node_context(child)
                .and_then(|node| *node)
                .and_then(|node| styles.get(node))
                .filter(|style| !matches!(style.position, Position::Absolute | Position::Fixed))
                .map_or(0, |style| style.order)
        });
    }
    out
}

/// Can this node join an inline flow? Text nodes; `display: inline`
/// elements whose descendants are all inline-level; `inline-block`
/// elements and inline replaced elements (atomic — they join as
/// single objects and are not descended).
fn is_inline_level(doc: &Document, styles: &StyleMap, node: NodeId) -> bool {
    match doc.kind(node) {
        dom::NodeKind::Text(_) => true,
        dom::NodeKind::Element(_) => {
            let Some(st) = styles.get(node) else {
                return false;
            };
            // Out-of-flow elements need their own Taffy box, even spans.
            if matches!(st.position, Position::Absolute | Position::Fixed) {
                return false;
            }
            match st.display {
                Display::InlineBlock => true,
                Display::Inline if is_replaced(doc, node) => true,
                Display::Inline if doc.shadow_root(node).is_some() => false,
                Display::Inline => doc.projected_children(node).iter().all(|&c| {
                    is_inline_level(doc, styles, c)
                        || doc.element(c).is_some_and(|el| el.tag == "br")
                }),
                _ => false,
            }
        }
        dom::NodeKind::Document | dom::NodeKind::ShadowRoot => false,
    }
}

/// A pre-resolved text style (pseudo-element content carries its
/// own — the pseudo style, not the host's).
#[derive(Clone)]
struct PseudoStyle {
    size: f32,
    font: FontSpec,
    color: Color,
}

/// One entry of an inline flow before shaping.
#[derive(Clone)]
enum FlowEntry {
    /// A text node's raw (pre-collapse) text and its vertical shift.
    Text(NodeId, String, shaper::VShift),
    /// Generated pseudo-element content (::before/::after): text plus
    /// its pseudo-resolved style. The node is the HOST (hit-testing
    /// and clicks resolve to it).
    PseudoText {
        node: NodeId,
        text: String,
        vshift: shaper::VShift,
        resolved: PseudoStyle,
    },
    /// Horizontal margin of an atomic inline (resolved width plus
    /// the authored length, re-resolved at measure time).
    Glue {
        width: f32,
        length: Length,
        font_size: f32,
    },
    Break,
    Open(NodeId, f32, f32),
    Close,
    /// An atomic inline box (inline-block or replaced element).
    Atom {
        node: NodeId,
        width: f32,
        height: f32,
        baseline: f32,
        margin_top: f32,
        margin_bottom: f32,
        vshift: shaper::VShift,
    },
}

/// Resolve a `vertical-align` style to the shaper's shift kind.
/// Lengths resolve against the element's own line-height (the CSS
/// percentage base).
fn vshift_of(s: &ComputedStyle, vp: (f32, f32)) -> shaper::VShift {
    use style_core::VerticalAlign as V;
    match &s.vertical_align {
        V::Baseline => shaper::VShift::Fixed(0.0),
        V::Sub => shaper::VShift::Sub,
        V::Super => shaper::VShift::Super,
        V::TextTop => shaper::VShift::TextTop,
        V::TextBottom => shaper::VShift::TextBottom,
        V::Middle => shaper::VShift::Middle,
        V::Top => shaper::VShift::Top,
        V::Bottom => shaper::VShift::Bottom,
        V::Length(l) => {
            let lh = s.line_height.unwrap_or(s.font_size * 1.2);
            shaper::VShift::Fixed(l.resolve_viewport(lh, s.font_size, 0.0, vp))
        }
    }
}

/// Flatten an inline-level subtree into flow entries, threading the
/// current vertical shift. Atoms are sized here (their layout is
/// computed once, up front). Paired boundaries delimit decorated inlines.
#[allow(clippy::too_many_arguments)]
fn collect_flow(
    doc: &Document,
    styles: &StyleMap,
    node: NodeId,
    vshift: shaper::VShift,
    avail: f32,
    vp: (f32, f32),
    atoms: &mut Vec<InlineAtom>,
    out: &mut Vec<FlowEntry>,
) {
    match doc.kind(node) {
        dom::NodeKind::Text(t) => out.push(FlowEntry::Text(node, t.clone(), vshift)),
        dom::NodeKind::Element(_) => {
            let Some(st) = styles.get(node) else { return };
            if st.display == Display::None {
                return;
            }
            let vshift = if st.vertical_align == style_core::VerticalAlign::Baseline {
                vshift
            } else {
                vshift_of(st, vp)
            };
            if doc.element(node).is_some_and(|el| el.tag == "br") {
                out.push(FlowEntry::Break);
                return;
            }
            // Atomic inline boxes: inline-block and replaced elements.
            // Their size depends on the final containing-block width,
            // so `prepare_ifc` lays them out during measurement.
            if st.display == Display::InlineBlock || is_replaced(doc, node) {
                let m = |l: &Length| l.resolve_viewport(avail, st.font_size, 0.0, vp);
                let ml = m(&st.margin.left);
                let mr = m(&st.margin.right);
                let nonzero = |l: &Length, resolved: f32| {
                    !matches!(l, Length::Auto) && resolved != 0.0
                };
                if nonzero(&st.margin.left, ml) {
                    out.push(FlowEntry::Glue {
                        width: ml,
                        length: st.margin.left.clone(),
                        font_size: st.font_size,
                    });
                }
                atoms.push(InlineAtom::Pending);
                out.push(FlowEntry::Atom {
                    node,
                    width: 0.0,
                    height: 0.0,
                    baseline: 0.0,
                    margin_top: 0.0,
                    margin_bottom: 0.0,
                    vshift,
                });
                if nonzero(&st.margin.right, mr) {
                    out.push(FlowEntry::Glue {
                        width: mr,
                        length: st.margin.right.clone(),
                        font_size: st.font_size,
                    });
                }
                return;
            }
            // Attach horizontal advances to the content inside each edge.
            let m = |l: &Length, b: f32| l.resolve_viewport(avail, st.font_size, 0.0, vp) + b;
            let left = m(&st.padding.left, st.border_width.left) + m(&st.margin.left, 0.0);
            let right = m(&st.padding.right, st.border_width.right) + m(&st.margin.right, 0.0);
            let decorated = st.has_inline_fill()
                || left != 0.
                || right != 0.
                || st.border_width != style_core::Sides::new(0.)
                || m(&st.padding.top, 0.) != 0.
                || m(&st.padding.bottom, 0.) != 0.;
            if decorated {
                out.push(FlowEntry::Open(node, left, right));
            }
            for &c in doc.projected_children(node).iter() {
                collect_flow(doc, styles, c, vshift, avail, vp, atoms, out);
            }
            if decorated {
                out.push(FlowEntry::Close);
            }
        }
        _ => {}
    }
}

fn atom_axis(
    l: &Length,
    base: Option<f32>,
    font_size: f32,
    auto: f32,
    vp: (f32, f32),
) -> f32 {
    match l {
        Length::Auto => auto,
        // A percentage with no definite containing block is cyclic
        // (intrinsic sizing): behave as auto.
        Length::Percent(_) if base.is_none() => auto,
        _ => l.resolve_viewport(base.unwrap_or(0.0), font_size, auto, vp),
    }
}

/// Lay out atoms and re-resolve inline decoration lengths for the
/// current containing width. `None` means intrinsic (max-content).
fn layout_flow_atoms(
    doc: &Document,
    styles: &StyleMap,
    entries: &mut [FlowEntry],
    atoms: &mut [InlineAtom],
    avail: Option<f32>,
    vp: (f32, f32),
    intrinsics: &Intrinsics<'_>,
    scroll: &mut ScrollState,
) {
    let base = avail.unwrap_or(0.0);
    let mut atom_idx = 0usize;
    for entry in entries {
        match entry {
            FlowEntry::Glue {
                width,
                length,
                font_size,
            } => {
                *width = length.resolve_viewport(base, *font_size, 0.0, vp);
            }
            FlowEntry::Open(node, left, right) => {
                let Some(st) = styles.get(*node) else { continue };
                let m = |l: &Length, b: f32| {
                    l.resolve_viewport(base, st.font_size, 0.0, vp) + b
                };
                *left = m(&st.padding.left, st.border_width.left) + m(&st.margin.left, 0.0);
                *right =
                    m(&st.padding.right, st.border_width.right) + m(&st.margin.right, 0.0);
            }
            FlowEntry::Atom {
                node,
                width,
                height,
                baseline,
                margin_top,
                margin_bottom,
                ..
            } => {
                let st = styles.get(*node).cloned().unwrap_or_default();
                *margin_top = st
                    .margin
                    .top
                    .resolve_viewport(base, st.font_size, 0.0, vp);
                *margin_bottom = st
                    .margin
                    .bottom
                    .resolve_viewport(base, st.font_size, 0.0, vp);
                let (w, h, template) =
                    atom_layout(doc, styles, *node, avail, vp, intrinsics, scroll);
                *width = w;
                *height = h;
                *baseline = match &template {
                    InlineAtom::Measured(block)
                        if !st.overflow.x.clips() && !st.overflow.y.clips() =>
                    {
                        block.last_baseline(block.root).unwrap_or(h)
                    }
                    _ => h,
                };
                if atom_idx < atoms.len() {
                    atoms[atom_idx] = template;
                }
                atom_idx += 1;
            }
            _ => {}
        }
    }
}

fn prepare_ifc(
    ifc: &mut Ifc,
    doc: &Document,
    styles: &StyleMap,
    avail: Option<f32>,
    intrinsics: &Intrinsics<'_>,
    scroll: &mut ScrollState,
) {
    if ifc.atoms_laid == Some(avail) {
        return;
    }
    let vp = ifc.viewport;
    let Ifc {
        avail: ifc_avail,
        entries,
        atoms,
        atoms_laid,
        ..
    } = ifc;
    layout_flow_atoms(doc, styles, entries, atoms, avail, vp, intrinsics, scroll);
    if let Some(w) = avail {
        *ifc_avail = w;
    }
    *atoms_laid = Some(avail);
}

/// Measure the atom for line shaping. Inline-blocks keep their measured
/// tree until extraction supplies the enclosing containing block.
fn atom_layout(
    doc: &Document,
    styles: &StyleMap,
    node: NodeId,
    containing_width: Option<f32>,
    vp: (f32, f32),
    intrinsics: &Intrinsics<'_>,
    scroll: &mut ScrollState,
) -> (f32, f32, InlineAtom) {
    let default = ComputedStyle::default();
    let st = styles.get(node).unwrap_or(&default);
    let width_base = containing_width;
    let height_base = containing_height(doc, styles, node, containing_width.unwrap_or(0.0), vp);
    if is_replaced(doc, node) {
        let intrinsic = intrinsics(doc, node).unwrap_or((0.0, 0.0));
        let (w, h) = if doc.element(node).is_some_and(|el| el.tag == "img") {
            let auto_height = matches!(st.height, Length::Auto)
                || (matches!(st.height, Length::Percent(_)) && height_base.is_none());
            let mut w = atom_axis(
                &st.width,
                width_base,
                st.font_size,
                intrinsic.0,
                vp,
            );
            let mut h = atom_axis(
                &st.height,
                height_base,
                st.font_size,
                intrinsic.1,
                vp,
            );
            if auto_height {
                h = intrinsic.1;
            }
            if intrinsic.0 > 0.0 && intrinsic.1 > 0.0 {
                let ratio = intrinsic.0 / intrinsic.1;
                let auto_width = matches!(st.width, Length::Auto)
                    || (matches!(st.width, Length::Percent(_)) && width_base.is_none());
                if auto_height {
                    h = w / ratio;
                } else if auto_width {
                    w = h * ratio;
                }
            }
            (w, h)
        } else {
            (
                atom_axis(&st.width, width_base, st.font_size, intrinsic.0, vp),
                atom_axis(&st.height, height_base, st.font_size, intrinsic.1, vp),
            )
        };
        let template = LayoutBox {
            node: Some(node),
            ifc: None,
            inline: None,
            x: 0.0,
            y: 0.0,
            width: w,
            height: h,
            background: Color::TRANSPARENT,
            text: None,
            children: Vec::new(),
        };
        return (w, h, InlineAtom::Ready(template));
    }
    // inline-block: lay out the subtree in its own tree. Auto width
    // shrink-to-fits via max-content. Percentage widths are cyclic
    // during intrinsic sizing (treated as auto) and resolve against
    // the final containing-block width during layout.
    let mut tree: TaffyTree<Option<NodeId>> = TaffyTree::new();
    let mut ifcs: HashMap<taffy::NodeId, Ifc> = HashMap::new();
    let mut markers: HashMap<NodeId, String> = HashMap::new();
    let mut floats = Vec::new();
    let build_avail = containing_width.unwrap_or(0.0);
    let root = build_node(
        &mut tree,
        doc,
        styles,
        node,
        build_avail,
        vp,
        intrinsics,
        scroll,
        &mut ifcs,
        &mut markers,
        &mut floats,
    );
    let auto_width = matches!(st.width, Length::Auto)
        || (containing_width.is_none() && matches!(st.width, Length::Percent(_)));
    // The enclosing IFC contributes the atom's margins as glue, so the
    // root's own margins must not shrink its internal available width
    // when a definite width is passed back in (auto-width roots fill
    // the available space minus margins in Taffy).
    {
        let mut rs = tree.style(root).expect("root style").clone();
        rs.margin.left = taffy::LengthPercentageAuto::length(0.0);
        rs.margin.right = taffy::LengthPercentageAuto::length(0.0);
        if auto_width {
            if let Some(pref) = st.intrinsic_width.as_ref() {
                let pw = pref.resolve_viewport(0.0, st.font_size, 0.0, vp);
                if pw > 0.0 {
                    rs.size.width = Dimension::length(pw);
                }
            }
        }
        tree.set_style(root, rs).expect("atom root style");
    }
    let w_avail = if auto_width {
        AvailableSpace::MaxContent
    } else if let Some(w) = containing_width {
        AvailableSpace::Definite(w)
    } else {
        AvailableSpace::MaxContent
    };
    let h_avail = match &st.height {
        Length::Auto => AvailableSpace::MaxContent,
        Length::Percent(_) if height_base.is_none() => AvailableSpace::MaxContent,
        l => AvailableSpace::Definite(l.resolve_viewport(
            height_base.unwrap_or(0.0),
            st.font_size,
            0.0,
            vp,
        )),
    };
    compute_with_measure(
        &mut tree,
        doc,
        styles,
        &mut ifcs,
        root,
        Size {
            width: w_avail,
            height: h_avail,
        },
        intrinsics,
        scroll,
    );
    let mut size = tree.layout(root).expect("inline-block layout").size;
    if size.width > 0.0 && (auto_width || containing_width.is_none()) {
        // Resolve nested percentages against the used auto width.
        compute_with_measure(
            &mut tree,
            doc,
            styles,
            &mut ifcs,
            root,
            Size {
                width: AvailableSpace::Definite(size.width),
                height: h_avail,
            },
            intrinsics,
            scroll,
        );
        size = tree.layout(root).expect("inline-block layout").size;
    }
    (
        size.width,
        size.height,
        InlineAtom::Measured(Box::new(InlineBlock {
            tree,
            root,
            ifcs,
            markers,
        })),
    )
}

/// Collapse whitespace across a flow entry stream: runs of whitespace
/// become one space, the stream's leading/trailing space drops, and
/// state carries over text-entry boundaries. Atoms are content (a
/// pending space before one survives, attached to the preceding text);
/// glue is transparent to whitespace. `white-space` is honored per
/// text entry (the parent's mode): `pre`/`pre-wrap` preserve,
/// `pre-line` preserves only newlines.
fn collapse_flow(entries: Vec<FlowEntry>, doc: &Document, styles: &StyleMap) -> Vec<FlowEntry> {
    let mode_of = |node: NodeId| {
        doc.parent(node)
            .and_then(|p| styles.get(p))
            .map(|s| s.white_space)
            .unwrap_or_default()
    };
    let mut out: Vec<FlowEntry> = Vec::new();
    let mut pending_space = false;
    let mut emitted_any = false;
    for e in entries {
        match e {
            FlowEntry::PseudoText {
                node,
                text,
                vshift,
                resolved,
            } if matches!(
                mode_of(node),
                style_core::WhiteSpace::Pre | style_core::WhiteSpace::PreWrap
            ) =>
            {
                out.push(FlowEntry::PseudoText {
                    node,
                    text,
                    vshift,
                    resolved,
                });
                emitted_any = true;
            }
            FlowEntry::PseudoText {
                node,
                text,
                vshift,
                resolved,
            } if mode_of(node) == style_core::WhiteSpace::PreLine => {
                let text = collapse_preline(&text);
                if !text.is_empty() {
                    out.push(FlowEntry::PseudoText {
                        node,
                        text,
                        vshift,
                        resolved,
                    });
                    emitted_any = true;
                }
            }
            FlowEntry::PseudoText {
                node,
                text: raw,
                vshift,
                resolved,
            } => {
                // Same collapse as ordinary text, inside the shared
                // pending-space state machine (so a trailing pseudo
                // space separates it from what follows).
                let mut buf = String::new();
                for c in raw.chars() {
                    if c.is_whitespace() {
                        pending_space = emitted_any || !buf.is_empty();
                    } else {
                        if pending_space {
                            buf.push(' ');
                            pending_space = false;
                        }
                        buf.push(c);
                        emitted_any = true;
                    }
                }
                if !buf.is_empty() {
                    out.push(FlowEntry::PseudoText {
                        node,
                        text: buf,
                        vshift,
                        resolved,
                    });
                } else if pending_space {
                    out.push(FlowEntry::PseudoText {
                        node,
                        text: " ".to_string(),
                        vshift,
                        resolved,
                    });
                    pending_space = false;
                }
            }
            FlowEntry::Text(node, raw, vshift)
                if matches!(
                    mode_of(node),
                    style_core::WhiteSpace::Pre | style_core::WhiteSpace::PreWrap
                ) =>
            {
                // Preserve everything; expand tabs (tab-size 8,
                // css-text-3 §4.1) so the shaper never sees them.
                let buf: String = raw
                    .chars()
                    .flat_map(|c| {
                        if c == '\t' {
                            "        ".chars().collect::<Vec<_>>()
                        } else {
                            vec![c]
                        }
                    })
                    .collect();
                if !buf.is_empty() {
                    out.push(FlowEntry::Text(node, buf, vshift));
                }
                emitted_any = true;
            }
            FlowEntry::Text(node, raw, vshift)
                if mode_of(node) == style_core::WhiteSpace::PreLine =>
            {
                let buf = collapse_preline(&raw);
                if !buf.is_empty() {
                    out.push(FlowEntry::Text(node, buf, vshift));
                    emitted_any = true;
                }
            }
            FlowEntry::Text(node, raw, vshift) => {
                let mut buf = String::new();
                for c in raw.chars() {
                    if c.is_whitespace() {
                        pending_space = emitted_any || !buf.is_empty();
                    } else {
                        if pending_space {
                            buf.push(' ');
                            pending_space = false;
                        }
                        buf.push(c);
                        emitted_any = true;
                    }
                }
                if !buf.is_empty() {
                    out.push(FlowEntry::Text(node, buf, vshift));
                } else if pending_space {
                    // A whitespace-only text node between atoms keeps
                    // its (single, collapsed) space.
                    out.push(FlowEntry::Text(node, " ".to_string(), vshift));
                    pending_space = false;
                }
            }
            FlowEntry::Break => {
                pending_space = false;
                emitted_any = false;
                out.push(FlowEntry::Break);
            }
            other => {
                if pending_space {
                    if let Some(FlowEntry::Text(_, t, _)) = out.last_mut() {
                        t.push(' ');
                    }
                    pending_space = false;
                }
                emitted_any = true;
                out.push(other);
            }
        }
    }
    out
}

/// `pre-line` collapsing: spaces/tabs collapse per segment, newlines
/// are preserved hard breaks; spaces adjacent to newlines drop.
fn collapse_preline(raw: &str) -> String {
    let mut out = String::new();
    let mut pending = false;
    for c in raw.chars() {
        match c {
            '\n' => {
                out.push('\n');
                pending = false;
            }
            c if c.is_whitespace() => {
                pending = !out.is_empty() && !out.ends_with('\n');
            }
            c => {
                if pending {
                    out.push(' ');
                }
                pending = false;
                out.push(c);
            }
        }
    }
    out
}

/// Shape (or reshape) an IFC at the given width (`None` =
/// max-content, one line). Returns the text and the span→node map.
fn shape_ifc(
    entries: &[FlowEntry],
    align: TextAlign,
    doc: &Document,
    styles: &StyleMap,
    width: Option<f32>,
) -> (ShapedText, Vec<NodeId>, Vec<Option<PseudoStyle>>) {
    let span_style = |node: NodeId| -> (f32, FontSpec) {
        doc.parent(node)
            .and_then(|p| styles.get(p))
            .map_or((16.0, FontSpec::default()), |s| {
                (
                    s.font_size,
                    FontSpec {
                        family: s.font_family.clone(),
                        weight: s.font_weight,
                        line_height: s.line_height,
                        italic: s.font_style == style_core::FontStyle::Italic,
                        letter_spacing: s.letter_spacing.unwrap_or(0.0),
                        word_spacing: s.word_spacing.unwrap_or(0.0),
                    },
                )
            })
    };
    let needs_flow = entries.iter().any(|e| match e {
        FlowEntry::Text(node, .., v) => {
            *v != shaper::VShift::Fixed(0.0)
                || doc
                    .parent(*node)
                    .and_then(|p| styles.get(p))
                    .is_some_and(|s| s.letter_spacing.is_some() || s.word_spacing.is_some())
        }
        FlowEntry::PseudoText {
            resolved, vshift, ..
        } => {
            *vshift != shaper::VShift::Fixed(0.0)
                || resolved.font.letter_spacing != 0.0
                || resolved.font.word_spacing != 0.0
        }
        _ => true,
    });
    let mut nodes: Vec<NodeId> = Vec::new();
    let mut pseudo: Vec<Option<PseudoStyle>> = Vec::new();
    if needs_flow {
        let mut items = Vec::new();
        let mut atom_idx = 0;
        for e in entries {
            match e {
                FlowEntry::Text(node, text, vshift) => {
                    let (size, font) = span_style(*node);
                    nodes.push(*node);
                    pseudo.push(None);
                    items.push(shaper::FlowItem::Text {
                        span: nodes.len() - 1,
                        text,
                        font,
                        size,
                        vshift: *vshift,
                    });
                }
                FlowEntry::PseudoText {
                    node,
                    text,
                    vshift,
                    resolved,
                } => {
                    nodes.push(*node);
                    pseudo.push(Some(resolved.clone()));
                    items.push(shaper::FlowItem::Text {
                        span: nodes.len() - 1,
                        text,
                        font: resolved.font.clone(),
                        size: resolved.size,
                        vshift: *vshift,
                    });
                }
                FlowEntry::Open(node, left, right) => {
                    let span = nodes.len();
                    nodes.push(*node);
                    pseudo.push(None);
                    items.push(shaper::FlowItem::Open(shaper::InlineEdges {
                        span,
                        left: *left,
                        right: *right,
                        repeat: styles.get(*node).is_some_and(|s| s.clone_decoration),
                    }));
                }
                FlowEntry::Break => items.push(shaper::FlowItem::Break),
                FlowEntry::Close => items.push(shaper::FlowItem::Close),
                FlowEntry::Glue { width, .. } => {
                    items.push(shaper::FlowItem::Glue { width: *width })
                }
                FlowEntry::Atom {
                    node,
                    width,
                    height,
                    baseline,
                    margin_top,
                    margin_bottom,
                    vshift,
                } => {
                    nodes.push(*node);
                    pseudo.push(None);
                    items.push(shaper::FlowItem::Atom {
                        width: *width,
                        height: *height,
                        baseline: *baseline,
                        margin_top: *margin_top,
                        margin_bottom: *margin_bottom,
                        atom: atom_idx,
                        vshift: *vshift,
                    });
                    atom_idx += 1;
                }
            }
        }
        (shaper::shape_flow(&items, width, align), nodes, pseudo)
    } else {
        let rich: Vec<shaper::RichSpan> = entries
            .iter()
            .map(|e| match e {
                FlowEntry::Text(node, text, _) => {
                    let (size, font) = span_style(*node);
                    nodes.push(*node);
                    pseudo.push(None);
                    shaper::RichSpan {
                        text: text.as_str(),
                        font,
                        size,
                    }
                }
                FlowEntry::PseudoText {
                    node,
                    text,
                    resolved,
                    ..
                } => {
                    nodes.push(*node);
                    pseudo.push(Some(resolved.clone()));
                    shaper::RichSpan {
                        text: text.as_str(),
                        font: resolved.font.clone(),
                        size: resolved.size,
                    }
                }
                _ => unreachable!(),
            })
            .collect();
        (shaper::shape_rich(&rich, width, align), nodes, pseudo)
    }
}

/// An inline formatting context: one paragraph from a maximal run of
/// inline-level siblings. The leaf is MEASURED by taffy (flex items,
/// grid cells get their used width at layout time) — shaping happens
/// in the measure callback, so text wraps and aligns against the
/// width the box actually gets. The taffy leaf's id keys into `ifcs`.
#[allow(clippy::too_many_arguments)]
fn ifc_leaf(
    tree: &mut TaffyTree<Option<NodeId>>,
    doc: &Document,
    styles: &StyleMap,
    parent_style: Option<&ComputedStyle>,
    mut entries: Vec<FlowEntry>,
    mut atoms: Vec<InlineAtom>,
    avail: f32,
    vp: (f32, f32),
    intrinsics: &Intrinsics<'_>,
    scroll: &mut ScrollState,
    ifcs: &mut HashMap<taffy::NodeId, Ifc>,
) -> taffy::NodeId {
    let has_content = entries.iter().any(|e| match e {
        FlowEntry::Text(_, t, _) => !t.is_empty(),
        FlowEntry::PseudoText { text, .. } => !text.is_empty(),
        FlowEntry::Atom { .. } => true,
        FlowEntry::Glue { .. } | FlowEntry::Close => false,
        FlowEntry::Open(..) | FlowEntry::Break => true,
    });
    if !has_content {
        // Nothing but whitespace (e.g. between block elements):
        // generate no box at all.
        return tree
            .new_leaf_with_context(TaffyStyle::default(), None)
            .expect("empty ifc leaf");
    }
    let align = parent_style.map_or(TextAlign::Left, |s| s.text_align);
    let wrap = parent_style.is_none_or(|s| {
        !matches!(
            s.white_space,
            style_core::WhiteSpace::NoWrap | style_core::WhiteSpace::Pre
        )
    });
    // Initial shaping at max-content; the measure callback reshapes
    // at the assigned width (never for nowrap/pre).
    layout_flow_atoms(
        doc, styles, &mut entries, &mut atoms, None, vp, intrinsics, scroll,
    );
    let (text, nodes, pseudo) = shape_ifc(&entries, align, doc, styles, None);
    let taffy_node = tree
        .new_leaf_with_context(TaffyStyle::default(), None)
        .expect("ifc leaf");
    ifcs.insert(
        taffy_node,
        Ifc {
            avail,
            viewport: vp,
            atoms_laid: Some(None),
            text: Rc::new(text),
            nodes,
            atoms,
            entries,
            align,
            wrap,
            pseudo,
        },
    );
    taffy_node
}

/// `avail` is the content width of this node's containing block.
#[allow(clippy::too_many_arguments)]
fn build_node(
    tree: &mut TaffyTree<Option<NodeId>>,
    doc: &Document,
    styles: &StyleMap,
    node: NodeId,
    avail: f32,
    vp: (f32, f32),
    intrinsics: &Intrinsics<'_>,
    scroll: &mut ScrollState,
    ifcs: &mut HashMap<taffy::NodeId, Ifc>,
    markers: &mut HashMap<NodeId, String>,
    floats: &mut Vec<FloatEntry>,
) -> taffy::NodeId {
    let style = styles.get(node);
    let display_none = style.is_some_and(|s| s.display == Display::None);
    let content = style.map_or(avail, |s| content_width(s, avail, vp));

    // Replaced elements with no children are leaves sized by
    // intrinsic dimensions (overridden by CSS width/height).
    if !display_none && is_replaced(doc, node) {
        let image = doc.element(node).is_some_and(|el| el.tag == "img");
        let mut leaf = taffy_style(style, vp);
        leaf.display = taffy::Display::Block;
        if image
            && leaf.position != taffy::Position::Absolute
            && style.is_some_and(|s| matches!(s.height, Length::Percent(_)))
            && containing_height(doc, styles, node, avail, vp).is_none()
        {
            leaf.size.height = Dimension::auto();
        }
        set_intrinsic_size(
            &mut leaf,
            intrinsics(doc, node).unwrap_or((0.0, 0.0)),
            image,
        );
        if leaf.aspect_ratio.is_some() {
            // Default stretch would overwrite the transferred cross size.
            let parent = doc.composed_parent(node).and_then(|p| styles.get(p));
            if parent.is_none_or(|s| s.align_items.is_none()) {
                leaf.align_self.get_or_insert(taffy::AlignSelf::Start);
            }
            if parent.is_none_or(|s| s.justify_items.is_none()) {
                leaf.justify_self.get_or_insert(taffy::JustifySelf::Start);
            }
        }
        let taffy_node = tree.new_leaf(leaf).expect("replaced leaf");
        tree.set_node_context(taffy_node, Some(Some(node)))
            .expect("context");
        return taffy_node;
    }

    // Lists: direct `li` children of ul/ol get markers (• for ul,
    // 1-based "N." for ol), painted at extraction.
    if !display_none {
        if let Some(el) = doc.element(node) {
            if el.tag == "ul" || el.tag == "ol" {
                let mut n = 0;
                for &c in doc.children(node) {
                    let is_li = doc.element(c).is_some_and(|e| e.tag == "li")
                        && !styles.get(c).is_some_and(|s| s.display == Display::None);
                    if is_li {
                        n += 1;
                        markers.insert(
                            c,
                            if el.tag == "ol" {
                                format!("{n}.")
                            } else {
                                "•".to_string()
                            },
                        );
                    }
                }
            }
        }
    }

    let mut children = Vec::new();
    if !display_none {
        let shadow = doc.element(node).and_then(|el| el.shadow_root);
        if let Some(sr) = shadow {
            // A host renders ONLY its shadow tree (plus slotted
            // projections inside it) — its light children are raw
            // material for slots, never rendered inline.
            children.push(build_node(
                tree, doc, styles, sr, content, vp, intrinsics, scroll, ifcs, markers, floats,
            ));
        } else if doc.element(node).is_some_and(|el| el.tag == "table") {
            // The table model over grid: `tr`s are the rows, their
            // `td`/`th` children the cells (thead/tbody/tfoot/tr make
            // no boxes of their own). Nested tables own their rows.
            return build_table(
                tree, doc, styles, node, style, content, vp, intrinsics, scroll, ifcs, markers,
                floats,
            );
        } else {
            children.extend(build_list(
                tree,
                doc,
                styles,
                style,
                Some(node),
                &doc.projected_children(node),
                content,
                vp,
                intrinsics,
                scroll,
                ifcs,
                markers,
                floats,
            ));
        }
    }

    let mut box_style = taffy_style(style, vp);
    // The synthetic shadow wrapper must pass a definite host height
    // through to percentage-sized descendants. Auto hosts stay intrinsic.
    if matches!(doc.kind(node), dom::NodeKind::ShadowRoot)
        && containing_height(doc, styles, node, avail, vp).is_some()
    {
        box_style.size.height = Dimension::percent(1.);
    }
    // Center the anonymous line box inside a tall control. Keep the
    // normal block width for text-align and leave authored flex/grid alone.
    let flex_item = doc
        .composed_parent(node)
        .and_then(|p| styles.get(p))
        .is_some_and(|s| s.display == Display::Flex);
    if children.len() == 1
        && ifcs.contains_key(&children[0])
        && box_style.display == taffy::Display::Block
        && doc
            .element(node)
            .is_some_and(|el| el.tag == "button" || (flex_item && el.tag == "label"))
    {
        box_style.display = taffy::Display::Flex;
        box_style.flex_direction = taffy::FlexDirection::Column;
        box_style.justify_content = Some(taffy::JustifyContent::Center);
    }
    let taffy_node = tree.new_with_children(box_style, &children).expect("node");
    tree.set_node_context(taffy_node, Some(Some(node)))
        .expect("context");
    taffy_node
}

/// Elements treated as replaced (leaf, intrinsic-sized) boxes.
/// `<img>` with no children, `<canvas>` (its fallback content is
/// never rendered), `<svg>` (its shape children are drawn by the
/// renderer, not laid out as CSS boxes), and `<iframe>` (its fallback
/// content is never rendered; the content box is an external surface).
fn is_replaced(doc: &Document, node: NodeId) -> bool {
    doc.element(node).is_some_and(|el| {
        el.tag == "canvas"
            || el.tag == "svg"
            || el.tag == "iframe"
            || (el.tag == "img" && doc.children(node).is_empty())
    })
}

/// Build a `<table>`: the table model mapped onto taffy grid. `tr`s
/// are rows, their `td`/`th` children are cells; `thead`/`tbody`/
/// `tfoot`/`tr` make no boxes. Separate borders use a 2px gutter.
#[allow(clippy::too_many_arguments)]
fn build_table(
    tree: &mut TaffyTree<Option<NodeId>>,
    doc: &Document,
    styles: &StyleMap,
    node: NodeId,
    style: Option<&ComputedStyle>,
    content: f32,
    vp: (f32, f32),
    intrinsics: &Intrinsics<'_>,
    scroll: &mut ScrollState,
    ifcs: &mut HashMap<taffy::NodeId, Ifc>,
    markers: &mut HashMap<NodeId, String>,
    floats: &mut Vec<FloatEntry>,
) -> taffy::NodeId {
    let table = table::Table::new(doc, styles, node);
    let collapse = style.is_some_and(|s| s.border_collapse) && table.columns > 0;
    let mut tstyle = taffy_style(style, vp);
    tstyle.display = taffy::Display::Grid;
    tstyle.grid_template_columns = vec![
        taffy::GridTemplateComponent::Single(non_repeated_track(
            &style_core::TrackSize::Auto,
            16.0,
            vp,
        ));
        table.columns
    ];
    if collapse {
        tstyle.border = border_rect(table.inset);
        tstyle.padding = Rect::zero();
    }
    let gap = if collapse { 0.0 } else { 2.0 };
    tstyle.gap = Size {
        width: taffy::LengthPercentage::length(gap),
        height: taffy::LengthPercentage::length(gap),
    };
    let mut children = Vec::new();
    for cell in table.cells {
        let tn = build_node(
            tree, doc, styles, cell.node, content, vp, intrinsics, scroll, ifcs, markers, floats,
        );
        let mut ts = tree.style(tn).cloned().expect("cell style");
        // A cell fills its slots even when the table distributes extra space.
        // Explicit cell dimensions constrain the track's minimum size.
        for (size, minimum) in [
            (&mut ts.size.width, &mut ts.min_size.width),
            (&mut ts.size.height, &mut ts.min_size.height),
        ] {
            if !size.is_auto() && (size.tag() != minimum.tag() || size.value() > minimum.value()) {
                *minimum = *size;
            }
            *size = Dimension::auto();
        }
        ts.grid_row = taffy::Line {
            start: grid_placement(style_core::LinePlacement::Line((cell.row + 1) as i16)),
            end: taffy::GridPlacement::Span(cell.rows as u16),
        };
        ts.grid_column = taffy::Line {
            start: grid_placement(style_core::LinePlacement::Line((cell.col + 1) as i16)),
            end: taffy::GridPlacement::Span(cell.cols as u16),
        };
        if collapse {
            ts.border = border_rect(cell.inset);
        }
        tree.set_style(tn, ts).expect("cell placement");
        children.push(tn);
    }
    let taffy_node = tree.new_with_children(tstyle, &children).expect("table");
    tree.set_node_context(taffy_node, Some(Some(node)))
        .expect("context");
    taffy_node
}

/// Content-box width of a block element whose containing block has
/// content width `avail`: stretch (auto) fills the container minus
/// margins; explicit sizes resolve against `avail`; padding and
/// border shrink the content area.
fn content_width(s: &ComputedStyle, avail: f32, vp: (f32, f32)) -> f32 {
    let font = s.font_size;
    let m = |l: &Length| l.resolve_viewport(avail, font, 0.0, vp);
    let outer = match s.width {
        Length::Auto => (avail - m(&s.margin.left) - m(&s.margin.right)).max(0.0),
        ref w => w.resolve_viewport(avail, font, avail, vp),
    };
    if s.content_box && s.width != Length::Auto {
        return outer.max(0.0);
    }
    (outer
        - s.padding.left.resolve_viewport(avail, font, 0.0, vp)
        - s.padding.right.resolve_viewport(avail, font, 0.0, vp)
        - s.border_width.left
        - s.border_width.right)
        .max(0.0)
}

/// Percentage heights need a definite containing block. Inline ancestors
/// do not establish one, and an auto-height block breaks the chain.
fn containing_height(
    doc: &Document,
    styles: &StyleMap,
    node: NodeId,
    avail: f32,
    vp: (f32, f32),
) -> Option<f32> {
    let mut parent = doc.composed_parent(node)?;
    while parent != doc.root() {
        let s = styles.get(parent)?;
        if s.display != Display::Inline {
            let base = match s.height {
                Length::Auto => return None,
                Length::Percent(_) | Length::Calc(_) => {
                    containing_height(doc, styles, parent, avail, vp)?
                }
                _ => 0.0,
            };
            if s.content_box {
                return Some(s.height.resolve_viewport(base, s.font_size, 0.0, vp));
            }
            let padding = |l: &Length| l.resolve_viewport(avail, s.font_size, 0.0, vp);
            return Some(
                (s.height.resolve_viewport(base, s.font_size, 0.0, vp)
                    - padding(&s.padding.top)
                    - padding(&s.padding.bottom)
                    - s.border_width.top
                    - s.border_width.bottom)
                    .max(0.0),
            );
        }
        parent = doc.composed_parent(parent)?;
    }
    Some(vp.1)
}

/// Keep a single auto axis unresolved so Taffy can transfer the
/// resolved percentage through the image's natural aspect ratio.
fn set_intrinsic_size(leaf: &mut TaffyStyle, intrinsic: (f32, f32), image: bool) {
    let auto_w = leaf.size.width == Dimension::auto();
    let auto_h = leaf.size.height == Dimension::auto();
    if leaf.aspect_ratio.is_some() && (auto_w || auto_h) {
        if auto_w && auto_h && intrinsic.0 > 0.0 {
            leaf.size.width = Dimension::length(intrinsic.0);
        }
        return;
    }
    if image && intrinsic.0 > 0.0 && intrinsic.1 > 0.0 && auto_w != auto_h {
        leaf.aspect_ratio = Some(intrinsic.0 / intrinsic.1);
    } else {
        if auto_w {
            leaf.size.width = Dimension::length(intrinsic.0);
        }
        if auto_h {
            leaf.size.height = Dimension::length(intrinsic.1);
        }
    }
}

fn margin_rect(s: &ComputedStyle, vp: (f32, f32)) -> Rect<taffy::LengthPercentageAuto> {
    let m = |l| lp_auto(l, s, vp);
    Rect {
        left: m(&s.margin.left),
        right: m(&s.margin.right),
        top: m(&s.margin.top),
        bottom: m(&s.margin.bottom),
    }
}

fn padding_rect(s: &ComputedStyle, vp: (f32, f32)) -> Rect<taffy::LengthPercentage> {
    let p = |l| lp(l, s, vp);
    Rect {
        left: p(&s.padding.left),
        right: p(&s.padding.right),
        top: p(&s.padding.top),
        bottom: p(&s.padding.bottom),
    }
}

fn border_rect(width: Sides<f32>) -> Rect<taffy::LengthPercentage> {
    let b = |v: f32| taffy::LengthPercentage::length(v);
    Rect {
        left: b(width.left),
        right: b(width.right),
        top: b(width.top),
        bottom: b(width.bottom),
    }
}

/// Keep percentages unresolved until Taffy knows the containing size.
fn lp(l: &Length, s: &ComputedStyle, vp: (f32, f32)) -> taffy::LengthPercentage {
    match l {
        Length::Percent(p) => taffy::LengthPercentage::percent(p / 100.0),
        _ => taffy::LengthPercentage::length(l.resolve_viewport(0., s.font_size, 0., vp)),
    }
}

fn lp_auto(l: &Length, s: &ComputedStyle, vp: (f32, f32)) -> taffy::LengthPercentageAuto {
    match l {
        Length::Auto => taffy::LengthPercentageAuto::auto(),
        _ => lp(l, s, vp).into(),
    }
}

/// A non-repeated grid track (MinMax of min/max sizing functions).
fn non_repeated_track(
    t: &style_core::TrackSize,
    font: f32,
    vp: (f32, f32),
) -> taffy::TrackSizingFunction {
    use style_core::TrackSize as T;
    use taffy::{MaxTrackSizingFunction as Max, MinMax, MinTrackSizingFunction as Min};
    let s = ComputedStyle {
        font_size: font,
        ..ComputedStyle::default()
    };
    match t {
        T::Auto => MinMax {
            min: Min::auto(),
            max: Max::auto(),
        },
        T::Fixed(l) => {
            let v = lp(l, &s, vp);
            MinMax {
                min: Min::from(v),
                max: Max::from(v),
            }
        }
        T::MinContent => MinMax {
            min: Min::min_content(),
            max: Max::min_content(),
        },
        T::MaxContent => MinMax {
            min: Min::max_content(),
            max: Max::max_content(),
        },
        T::FitContent(limit) => MinMax {
            min: Min::auto(),
            max: taffy::style_helpers::fit_content(lp(limit, &s, vp)),
        },
        // `Nfr` is minmax(auto, Nfr).
        T::Fr(f) => MinMax {
            min: Min::auto(),
            max: Max::fr(*f),
        },
        T::MinMax(min, max) => {
            let min = match **min {
                T::Fixed(ref l) => Min::from(lp(l, &s, vp)),
                T::MinContent => Min::min_content(),
                T::MaxContent => Min::max_content(),
                _ => Min::auto(),
            };
            let max = match **max {
                T::Fixed(ref l) => Max::from(lp(l, &s, vp)),
                T::Fr(f) => Max::fr(f),
                T::MinContent => Max::min_content(),
                T::MaxContent => Max::max_content(),
                _ => Max::auto(),
            };
            MinMax { min, max }
        }
        // A repetition is only valid inside a template list; callers
        // use non_repeated_track for auto rows/columns.
        T::Repeat(..) => MinMax {
            min: Min::auto(),
            max: Max::auto(),
        },
    }
}

/// A grid track (template lists allow `repeat()`).
fn track_sizing(
    t: &style_core::TrackSize,
    font: f32,
    vp: (f32, f32),
) -> taffy::GridTemplateComponent<String> {
    use style_core::TrackSize as T;
    match t {
        T::Repeat(n, tracks) => taffy::style_helpers::repeat(
            *n,
            tracks
                .iter()
                .map(|t| non_repeated_track(t, font, vp))
                .collect(),
        ),
        other => taffy::GridTemplateComponent::Single(non_repeated_track(other, font, vp)),
    }
}

fn grid_placement(p: style_core::LinePlacement) -> taffy::GridPlacement {
    match p {
        style_core::LinePlacement::Auto => taffy::GridPlacement::Auto,
        style_core::LinePlacement::Line(n) => taffy::GridPlacement::Line(n.into()),
        style_core::LinePlacement::Span(n) => taffy::GridPlacement::Span(n),
    }
}

fn min_max(w: &Length, h: &Length, zero: Dimension, vp: (f32, f32)) -> Size<Dimension> {
    let d = |l: &Length| match l {
        Length::Auto => zero,
        Length::Percent(p) => Dimension::percent(p / 100.0),
        _ => Dimension::length(l.resolve_viewport(0., 16., 0., vp)),
    };
    Size {
        width: d(w),
        height: d(h),
    }
}

fn item_alignment(align: style_core::ItemAlign) -> taffy::AlignItems {
    match align {
        style_core::ItemAlign::Stretch => taffy::AlignItems::Stretch,
        style_core::ItemAlign::Start => taffy::AlignItems::FlexStart,
        style_core::ItemAlign::Center => taffy::AlignItems::Center,
        style_core::ItemAlign::End => taffy::AlignItems::FlexEnd,
        style_core::ItemAlign::Baseline => taffy::AlignItems::Baseline,
    }
}

fn taffy_style(style: Option<&ComputedStyle>, vp: (f32, f32)) -> TaffyStyle {
    let default = ComputedStyle::default();
    let s = style.unwrap_or(&default);
    let inset = |l: &Length| lp_auto(l, s, vp);
    let length = |l: &Length| Dimension::from(inset(l));
    TaffyStyle {
        box_sizing: if s.content_box {
            taffy::BoxSizing::ContentBox
        } else {
            taffy::BoxSizing::BorderBox
        },
        aspect_ratio: s.aspect_ratio,
        display: match s.display {
            Display::Flex => taffy::Display::Flex,
            Display::Grid => taffy::Display::Grid,
            _ => taffy::Display::Block,
        },
        // ---- flexbox ----
        flex_direction: match s.flex_direction {
            style_core::FlexDirection::Row => taffy::FlexDirection::Row,
            style_core::FlexDirection::RowReverse => taffy::FlexDirection::RowReverse,
            style_core::FlexDirection::Column => taffy::FlexDirection::Column,
            style_core::FlexDirection::ColumnReverse => taffy::FlexDirection::ColumnReverse,
        },
        flex_wrap: match s.flex_wrap {
            style_core::FlexWrap::NoWrap => taffy::FlexWrap::NoWrap,
            style_core::FlexWrap::Wrap => taffy::FlexWrap::Wrap,
            style_core::FlexWrap::WrapReverse => taffy::FlexWrap::WrapReverse,
        },
        justify_content: s.justify_content.map(|j| match j {
            style_core::ContentDistribution::Start => taffy::JustifyContent::FlexStart,
            style_core::ContentDistribution::Center => taffy::JustifyContent::Center,
            style_core::ContentDistribution::End => taffy::JustifyContent::FlexEnd,
            style_core::ContentDistribution::SpaceBetween => taffy::JustifyContent::SpaceBetween,
            style_core::ContentDistribution::SpaceAround => taffy::JustifyContent::SpaceAround,
            style_core::ContentDistribution::SpaceEvenly => taffy::JustifyContent::SpaceEvenly,
        }),
        align_items: s.align_items.map(item_alignment),
        align_self: s.align_self.map(item_alignment),
        justify_items: s.justify_items.map(item_alignment),
        justify_self: s.justify_self.map(item_alignment),
        align_content: s.align_content.map(|a| match a {
            style_core::ItemAlign::Stretch => taffy::AlignContent::Stretch,
            style_core::ItemAlign::Start => taffy::AlignContent::FlexStart,
            style_core::ItemAlign::Center => taffy::AlignContent::Center,
            style_core::ItemAlign::End => taffy::AlignContent::FlexEnd,
            style_core::ItemAlign::Baseline => taffy::AlignContent::Stretch,
        }),
        gap: Size {
            width: lp(&s.gap.1, s, vp),
            height: lp(&s.gap.0, s, vp),
        },
        flex_grow: s.flex_grow,
        flex_shrink: s.flex_shrink,
        flex_basis: length(&s.flex_basis),
        // ---- grid ----
        grid_template_columns: s
            .grid_template_columns
            .iter()
            .map(|t| track_sizing(t, s.font_size, vp))
            .collect(),
        grid_template_rows: s
            .grid_template_rows
            .iter()
            .map(|t| track_sizing(t, s.font_size, vp))
            .collect(),
        grid_auto_columns: s
            .grid_auto_columns
            .iter()
            .map(|t| non_repeated_track(t, s.font_size, vp))
            .collect(),
        grid_auto_rows: s
            .grid_auto_rows
            .iter()
            .map(|t| non_repeated_track(t, s.font_size, vp))
            .collect(),
        grid_auto_flow: match s.grid_auto_flow {
            style_core::GridFlow::Row => taffy::GridAutoFlow::Row,
            style_core::GridFlow::Column => taffy::GridAutoFlow::Column,
            style_core::GridFlow::RowDense => taffy::GridAutoFlow::RowDense,
            style_core::GridFlow::ColumnDense => taffy::GridAutoFlow::ColumnDense,
        },
        grid_column: taffy::Line {
            start: grid_placement(s.grid_column.0),
            end: grid_placement(s.grid_column.1),
        },
        grid_row: taffy::Line {
            start: grid_placement(s.grid_row.0),
            end: grid_placement(s.grid_row.1),
        },
        position: match s.position {
            Position::Absolute | Position::Fixed => taffy::Position::Absolute,
            // Taffy's `Relative` is in-flow; CSS `relative` offsets
            // are applied manually in `apply_positioning` (Taffy would
            // apply `inset` itself, double-shifting), so insets only
            // go to Taffy for out-of-flow boxes.
            _ => taffy::Position::Relative,
        },
        inset: if matches!(s.position, Position::Absolute | Position::Fixed) {
            Rect {
                left: inset(&s.inset.left),
                right: inset(&s.inset.right),
                top: inset(&s.inset.top),
                bottom: inset(&s.inset.bottom),
            }
        } else {
            Rect {
                left: taffy::LengthPercentageAuto::auto(),
                right: taffy::LengthPercentageAuto::auto(),
                top: taffy::LengthPercentageAuto::auto(),
                bottom: taffy::LengthPercentageAuto::auto(),
            }
        },
        size: Size {
            width: if matches!(s.width, Length::Auto) {
                s.intrinsic_width.as_ref().map_or_else(
                    || length(&s.width),
                    |w| Dimension::length(w.resolve_viewport(0.0, s.font_size, 0.0, vp)),
                )
            } else {
                length(&s.width)
            },
            height: length(&s.height),
        },
        min_size: min_max(&s.min_width, &s.min_height, Dimension::length(0.0), vp),
        max_size: min_max(&s.max_width, &s.max_height, Dimension::auto(), vp),
        margin: margin_rect(s, vp),
        padding: padding_rect(s, vp),
        border: border_rect(s.border_width),
        ..Default::default()
    }
}

#[derive(Clone, Copy)]
struct ContainingBlock {
    node: Option<taffy::NodeId>,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl ContainingBlock {
    fn viewport((width, height): (f32, f32), scroll: (f32, f32)) -> Self {
        Self {
            node: None,
            x: -scroll.0,
            y: -scroll.1,
            width,
            height,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn extract(
    tree: &mut TaffyTree<Option<NodeId>>,
    doc: &Document,
    styles: &StyleMap,
    ifcs: &mut HashMap<taffy::NodeId, Ifc>,
    markers: &HashMap<NodeId, String>,
    scroll: &mut ScrollState,
    intrinsics: &Intrinsics<'_>,
    taffy_node: taffy::NodeId,
    cb: ContainingBlock,
    origin_x: f32,
    origin_y: f32,
) -> LayoutBox {
    let dom_node = *tree.get_node_context(taffy_node).expect("context");
    let style = dom_node.and_then(|id| styles.get(id));
    let mut layout = *tree.layout(taffy_node).expect("layout");
    let mut x = origin_x + layout.location.x;
    let mut y = origin_y + layout.location.y;

    // Taffy uses the immediate parent for absolute layout. Once the real
    // padding box is known, lay out skipped-parent subtrees against a
    // proxy of that size. Keep the original tree order in LayoutBox and
    // the original static position on axes with both insets auto.
    if let Some(st) = style.filter(|s| s.position == Position::Absolute)
        && let Some(parent) = tree.parent(taffy_node)
        && Some(parent) != cb.node
    {
        tree.remove_child(parent, taffy_node)
            .expect("absolute child");
        let proxy = tree
            .new_with_children(
                TaffyStyle {
                    display: taffy::Display::Block,
                    size: Size {
                        width: Dimension::length(cb.width),
                        height: Dimension::length(cb.height),
                    },
                    ..Default::default()
                },
                &[taffy_node],
            )
            .expect("containing block");
        compute_with_measure(
            tree,
            doc,
            styles,
            ifcs,
            proxy,
            Size {
                width: AvailableSpace::Definite(cb.width),
                height: AvailableSpace::Definite(cb.height),
            },
            intrinsics,
            scroll,
        );
        layout = *tree.layout(taffy_node).expect("absolute layout");
        if !st.inset.left.is_auto() || !st.inset.right.is_auto() {
            x = cb.x + layout.location.x;
        }
        if !st.inset.top.is_auto() || !st.inset.bottom.is_auto() {
            y = cb.y + layout.location.y;
        }
    }
    let cb = if style.is_some_and(establishes_containing_block) {
        ContainingBlock {
            node: Some(taffy_node),
            x: x + layout.border.left,
            y: y + layout.border.top,
            width: (layout.size.width - layout.border.left - layout.border.right).max(0.0),
            height: (layout.size.height - layout.border.top - layout.border.bottom).max(0.0),
        }
    } else {
        cb
    };

    // An inline formatting context expands into line boxes with
    // positioned runs; each run resolves to ITS source text node
    // (run.span → span node), so hit-testing, selection, and paint
    // see per-element text. Runs are positioned at their own leaded
    // box (line baseline − shift − ascent/leading), so mixed font
    // sizes and vertical-aligned spans sit on the shared baseline —
    // and paint's re-shape of each run lands on it exactly.
    if let Some(ifc) = ifcs.get_mut(&taffy_node) {
        for atom in &mut ifc.atoms {
            if let InlineAtom::Measured(block) = atom {
                // Node ids are local to each tree. An external containing
                // block can never be the immediate Taffy parent here.
                *atom = InlineAtom::Ready(extract(
                    &mut block.tree,
                    doc,
                    styles,
                    &mut block.ifcs,
                    &block.markers,
                    scroll,
                    intrinsics,
                    block.root,
                    ContainingBlock { node: None, ..cb },
                    0.0,
                    0.0,
                ));
            }
        }
        let children = ifc_children(ifc, doc, styles, x, y);
        // The IFC box itself is anonymous (it may have keyed off an
        // atom's element node — it must not take that element's
        // rendering, e.g. an img's image paint).
        return LayoutBox {
            node: None,
            ifc: Some(taffy_node),
            inline: None,
            x,
            y,
            width: layout.size.width,
            height: layout.size.height,
            background: Color::TRANSPARENT,
            text: None,
            children,
        };
    }

    let (background, text) = match dom_node {
        Some(id) if doc.is_element(id) => (
            styles.get(id).map_or(Color::TRANSPARENT, |s| s.background),
            None,
        ),
        Some(id) if matches!(doc.kind(id), dom::NodeKind::ShadowRoot) => (Color::TRANSPARENT, None),
        Some(id) => {
            // Unshaped text (no width available): single run styling,
            // no caret positions (no selection hit-testing into it).
            let parent_style = doc
                .parent(id)
                .and_then(|p| styles.get(p))
                .cloned()
                .unwrap_or_default();
            (
                Color::TRANSPARENT,
                doc.text(id).map(|content| TextRun {
                    line: 0,
                    node: id,
                    content: content.to_string(),
                    color: parent_style.color,
                    size: parent_style.font_size,
                    font: FontSpec {
                        family: parent_style.font_family.clone(),
                        weight: parent_style.font_weight,
                        line_height: parent_style.line_height,
                        italic: parent_style.font_style == style_core::FontStyle::Italic,
                        letter_spacing: parent_style.letter_spacing.unwrap_or(0.0),
                        word_spacing: parent_style.word_spacing.unwrap_or(0.0),
                    },
                    start: 0,
                    carets: Vec::new(),
                }),
            )
        }
        None => (Color::TRANSPARENT, None),
    };

    let mut children: Vec<LayoutBox> = tree
        .children(taffy_node)
        .map(|ids| {
            ids.iter()
                .map(|&c| extract(tree, doc, styles, ifcs, markers, scroll, intrinsics, c, cb, x, y))
                .collect()
        })
        .unwrap_or_default();

    // List markers: an `li` box gets a marker box to its left
    // (unselectable pseudo-content: no caret positions).
    if let Some(id) = dom_node {
        if let Some(marker) = markers.get(&id) {
            let st = styles.get(id).cloned().unwrap_or_default();
            let font = FontSpec {
                family: st.font_family.clone(),
                weight: st.font_weight,
                line_height: st.line_height,
                italic: st.font_style == style_core::FontStyle::Italic,
                letter_spacing: st.letter_spacing.unwrap_or(0.0),
                word_spacing: st.word_spacing.unwrap_or(0.0),
            };
            let lh = st.line_height.unwrap_or(st.font_size * 1.2);
            let shaped = shaper::shape_text(marker, st.font_size, None, &font, TextAlign::Left);
            let w: f32 = shaped
                .lines
                .iter()
                .flat_map(|l| l.runs.iter())
                .map(|r| r.width)
                .sum::<f32>();
            children.insert(
                0,
                LayoutBox {
                    node: Some(id),
                    ifc: None,
                    inline: None,
                    x: x - w - 4.0,
                    y,
                    width: w,
                    height: lh,
                    background: Color::TRANSPARENT,
                    text: Some(TextRun {
                        line: 0,
                        node: id,
                        content: marker.clone(),
                        color: st.color,
                        size: st.font_size,
                        font,
                        start: 0,
                        carets: Vec::new(), // not selectable/hit-testable
                    }),
                    children: Vec::new(),
                },
            );
        }
    }

    // Measure overflow in unscrolled coordinates.
    if let Some(id) = dom_node.filter(|&id| doc.is_element(id)) {
        let clips = styles
            .get(id)
            .is_some_and(|st| st.overflow.x.clips() || st.overflow.y.clips());
        if clips {
            let extent_w = children
                .iter()
                .map(|c| (c.x - x) + c.width)
                .fold(0.0, f32::max);
            let extent_h = children
                .iter()
                .map(|c| (c.y - y) + c.height)
                .fold(0.0, f32::max);
            scroll.extents.insert(id, (extent_w, extent_h));
        }
    }

    LayoutBox {
        node: dom_node,
        ifc: None,
        inline: None,
        x,
        y,
        width: layout.size.width,
        height: layout.size.height,
        background,
        text,
        children,
    }
}

/// Resolve a point to a (text node, char offset) — hit-testing INTO
/// text, for selection. Returns the nearest char boundary in the
/// topmost text run box containing the point. Clipping containers are
/// respected: points outside their box never hit their (clipped-away)
/// content.
pub fn hit_text(lb: &LayoutBox, styles: &StyleMap, point: (f32, f32)) -> Option<(NodeId, usize)> {
    text_hit(lb, styles, point, &[], false).map(|h| (h.run.node, h.offset))
}

/// The actual run disambiguates a caret shared by two wrapped lines.
pub struct TextHit<'a> {
    pub run: &'a TextRun,
    pub offset: usize,
    /// Character under the pointer, independent of the nearest caret.
    pub character: usize,
    pub siblings: &'a [LayoutBox],
}

/// Document selection also accepts the trailing space of a visual line.
pub fn selection_hit<'a>(
    lb: &'a LayoutBox,
    styles: &StyleMap,
    point: (f32, f32),
) -> Option<TextHit<'a>> {
    text_hit(lb, styles, point, &[], true)
}

fn text_hit<'a>(
    lb: &'a LayoutBox,
    styles: &StyleMap,
    point: (f32, f32),
    siblings: &'a [LayoutBox],
    snap: bool,
) -> Option<TextHit<'a>> {
    let mut point = point;
    // Into the box's local space (its CSS transform, inverted).
    if let Some(st) = lb.node.and_then(|n| styles.get(n)) {
        if let Some(m) = st.transform_matrix(lb.width, lb.height) {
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
            let m = style_core::transform_mul(style_core::transform_mul(to, m), back);
            point = style_core::transform_invert(m)
                .map(|inv| style_core::transform_point(inv, point.0, point.1))
                .unwrap_or((f32::NAN, f32::NAN)); // degenerate: hits nothing
        }
    }
    // Children first (later = on top), matching paint order.
    for child in lb.children.iter().rev() {
        // A clipping container's content is only hit inside its box.
        if let Some(n) = child.node {
            if let Some(st) = styles.get(n) {
                let clips = st.overflow.x.clips() || st.overflow.y.clips();
                let inside = point.0 >= child.x
                    && point.0 < child.x + child.width
                    && point.1 >= child.y
                    && point.1 < child.y + child.height;
                if clips && !inside {
                    continue;
                }
            }
        }
        if let Some(hit) = text_hit(child, styles, point, &lb.children, snap) {
            return Some(hit);
        }
    }
    if snap && lb.ifc.is_some() && point.0 >= lb.x && point.0 < lb.x + lb.width {
        let line = lb.children.iter().rev().find_map(|b| {
            let r = b.text.as_ref()?;
            (point.1 >= b.y && point.1 < b.y + b.height && !r.carets.is_empty()).then_some(r.line)
        })?;
        let last = lb
            .children
            .iter()
            .filter(|b| {
                b.text
                    .as_ref()
                    .is_some_and(|r| r.line == line && !r.carets.is_empty())
            })
            .max_by(|a, b| (a.x + a.width).total_cmp(&(b.x + b.width)))?;
        if point.0 >= last.x + last.width {
            let run = last.text.as_ref()?;
            return Some(TextHit {
                run,
                offset: run.start + run.carets.len() - 1,
                character: run.start + run.carets.len().saturating_sub(2),
                siblings: &lb.children,
            });
        }
    }
    let run = lb.text.as_ref()?;
    if run.carets.is_empty() {
        return None;
    }
    let inside = point.0 >= lb.x
        && point.0 < lb.x + lb.width
        && point.1 >= lb.y
        && point.1 < lb.y + lb.height;
    if !inside {
        return None;
    }
    let offset = run_offset_at_x(lb, point.0);
    let character = if offset > run.start && run_caret_x(lb, offset) > point.0 {
        offset - 1
    } else {
        offset
    };
    Some(TextHit {
        run,
        offset,
        character,
        siblings,
    })
}

// ---- visual-line helpers (caret navigation, selection geometry) --------------

/// Group a text node's run boxes into visual (wrapped) lines, in
/// top-down order. Children of a text node's box are one box per run.
pub fn visual_lines(text_box: &LayoutBox) -> Vec<Vec<&LayoutBox>> {
    let mut lines: Vec<Vec<&LayoutBox>> = Vec::new();
    for child in &text_box.children {
        if child.text.is_none() {
            continue;
        }
        match lines.last_mut() {
            Some(line) if (line[0].y - child.y).abs() < 0.5 => line.push(child),
            _ => lines.push(vec![child]),
        }
    }
    lines
}

/// The char range a run box covers, in the node's text coordinates.
pub fn run_range(run_box: &LayoutBox) -> (usize, usize) {
    let run = run_box.text.as_ref().unwrap();
    (run.start, run.start + run.content.chars().count())
}

/// The absolute caret x for a char offset (node text coordinates)
/// within a run box.
pub fn run_caret_x(run_box: &LayoutBox, offset: usize) -> f32 {
    let run = run_box.text.as_ref().unwrap();
    let i = offset.saturating_sub(run.start).min(run.carets.len() - 1);
    run_box.x + run.carets[i]
}

/// The char offset (node text coordinates) nearest to an absolute x
/// within a run box.
pub fn run_offset_at_x(run_box: &LayoutBox, x: f32) -> usize {
    let run = run_box.text.as_ref().unwrap();
    let rel = x - run_box.x;
    let mut best = 0;
    let mut best_dist = f32::MAX;
    for (i, &cx) in run.carets.iter().enumerate() {
        let d = (cx - rel).abs();
        if d < best_dist {
            best_dist = d;
            best = i;
        }
    }
    run.start + best
}
