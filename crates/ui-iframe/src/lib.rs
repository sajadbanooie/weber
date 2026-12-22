//! External-rendered `<iframe>` surfaces.
//!
//! The engine lays out `<iframe>` as a replaced element (300×150 by
//! default) and paints its background and border. The content box is a
//! *surface*: the app registers an [`IframeSurface`] and renders the
//! nested content with its own renderer. The engine reports the
//! surface's on-screen geometry whenever it changes, and emits a
//! [`paint::SurfaceItem`] in the scene so a compositing backend can
//! place the external texture in paint order.
//!
//! There is no navigation and no nested document: the iframe's
//! `src`/`name` attributes are opaque metadata for the host.

use dom::{Document, NodeId};
use paint::{SurfaceId, SurfaceItem, SurfaceRect};

use style_core;

/// The geometry of an `<iframe>`'s external surface, in CSS pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct IframeLayout {
    /// The iframe element.
    pub node: NodeId,
    /// Stable surface identity (the same value appears in the scene).
    pub surface: SurfaceId,
    /// The `src` attribute, if any (opaque metadata: the engine never
    /// navigates).
    pub src: Option<String>,
    /// The `name` attribute, if any.
    pub name: Option<String>,
    /// The element's border box (outer rect, includes border/padding).
    pub border: SurfaceRect,
    /// The content box: where the external renderer's viewport lives.
    pub content: SurfaceRect,
    /// `border-radius` masking for the content box: [tl, tr, br, bl]
    /// in CSS px (zero = square).
    pub radius: [f32; 4],
    /// Optional vertical corner radii for elliptical masks.
    pub radius_y: Option<[f32; 4]>,
    /// Screen-space clip (ancestor overflow and the content box),
    /// already mapped through `transform`. `None` means unclipped.
    pub clip: Option<[f32; 4]>,
    /// Accumulated CSS transform (identity if none).
    pub transform: style_core::Transform2D,
    /// Accumulated opacity.
    pub opacity: f32,
    /// False when the iframe is present but not rendered
    /// (`display:none` or zero-sized). The geometry then reflects the
    /// last known layout. A detached iframe is not reported here; its
    /// surface gets [`IframeSurface::detached`] instead.
    pub visible: bool,
}

/// A host callback for an `<iframe>`'s external surface.
///
/// Register with [`Document::set_iframe_surface`](ui::Document::set_iframe_surface)
/// (or [`Window::set_iframe_surface`](ui::Window::set_iframe_surface)).
/// The engine calls [`IframeSurface::layout_changed`] after a scene
/// build whenever the surface's geometry or visibility changes, and
/// [`IframeSurface::detached`] once when the iframe is removed from the
/// document or the registration is replaced.
pub trait IframeSurface: 'static {
    /// The iframe's on-screen box changed (position, size, clip,
    /// transform, opacity, or visibility).
    fn layout_changed(&mut self, layout: &IframeLayout);

    /// The iframe was removed from the document (or the surface was
    /// unregistered). The instance is dropped after this call.
    fn detached(&mut self) {}
}

/// The scene placeholder's stable id for a node. Node handles are
/// arena indices and are never reused, so this is stable for the
/// document's lifetime.
pub fn surface_id(node: NodeId) -> SurfaceId {
    SurfaceId(node.0 as u64)
}

/// Recover the node from a surface id (the inverse of [`surface_id`]).
pub fn surface_node(id: SurfaceId) -> NodeId {
    NodeId(id.0 as u32)
}

fn src(doc: &Document, node: NodeId) -> Option<String> {
    doc.element(node)
        .and_then(|el| el.attr("src"))
        .map(str::to_string)
}

fn name(doc: &Document, node: NodeId) -> Option<String> {
    doc.element(node)
        .and_then(|el| el.attr("name"))
        .map(str::to_string)
}

/// Build the layout notification from a scene surface item.
pub fn layout_from_surface(doc: &Document, item: &SurfaceItem) -> IframeLayout {
    let node = surface_node(item.id);
    IframeLayout {
        node,
        surface: item.id,
        src: src(doc, node),
        name: name(doc, node),
        border: item.border,
        content: item.content,
        radius: item.radius,
        radius_y: item.radius_y,
        clip: item.clip,
        transform: item.transform,
        opacity: item.opacity,
        visible: item.content.width > 0.0 && item.content.height > 0.0,
    }
}

/// The layout reported for a registered iframe that is not currently
/// rendered (`display:none` / hidden). Keeps the last known geometry
/// when available.
pub fn hidden_layout(doc: &Document, node: NodeId, last: Option<&IframeLayout>) -> IframeLayout {
    let mut layout = last.cloned().unwrap_or_else(|| IframeLayout {
        node,
        surface: surface_id(node),
        src: src(doc, node),
        name: name(doc, node),
        border: SurfaceRect::default(),
        content: SurfaceRect::default(),
        radius: [0.0; 4],
        radius_y: None,
        clip: None,
        transform: style_core::TRANSFORM_IDENTITY,
        opacity: 1.0,
        visible: false,
    });
    // Keep the last geometry, but reflect current metadata (a hidden
    // iframe can still have its `src`/`name` changed).
    layout.src = src(doc, node);
    layout.name = name(doc, node);
    layout.visible = false;
    layout.clip = None;
    layout
}
