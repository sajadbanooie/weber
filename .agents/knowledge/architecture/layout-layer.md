# Layout Layer Architecture

## Role in the Framework

The **layout layer** is the geometry computation heart of Weber. It sits between the style system and the paint scene, transforming a DOM tree + computed styles into a `LayoutBox` tree that the paint backend can render.

### Position in the Three-Layer Architecture

```
+----------------------+     +----------------------+     +----------------------+
|  Style (style-core)  | --> |  Layout (layout crate)  | --> |  Paint (paint crate) |
|  computed styles     |     |  LayoutBox trees      |     |  Scene + PaintBackend |
+----------------------+     +----------------------+     +----------------------+
```

## Three-Tier Dirty Model Integration

The layout layer is the primary gatekeeper of the **three-tier dirty model** (see `dirty-model.md`):

| Tier | When Layout Involved | Cost |
|---|---|---|
| `mark_dirty` | Structural DOM changes, `display: none` toggles, position/float changes | Full relayout + restyle + scene rebuild (most expensive) |
| `mark_restyle` | Property-only changes (color, background, `:hover`/`:focus`, font metrics) | Recompute styles; if `layout_eq` geometry unchanged → **skip relayout**, just rebuild scene |
| `mark_repaint` | Selection, caret blink, scroll offset changes, `request_repaint()` | Scene rebuild only; **no layout or restyle** (least expensive) |

### Key Behavior

- `Document.layout: Option<LayoutBox>` is set to `None` on `mark_dirty()`, forcing a full relayout on the next scene build.
- `mark_restyle()` only invalidates the scene; the cached layout is reused if `ComputedStyle::layout_eq` says geometry didn't change.
- This is the primary mechanism that lets Weber stay interactive in debug builds — without it, every CSS property change would reflow the entire document.

## Layout Pipeline

The core entry point is `layout_tree()` (called from `Document::relayout()`), which runs this pipeline:

1. **`build_node()`** — Recursively walk the DOM, create taffy nodes, assign taffy styles. Handles block layout, flex, grid, inline-level elements, replaced elements, tables, and slots.

2. **`compute_with_measure()`** — For IFCs, taffy assigns a width; the measure callback reshapes the paragraph's text at that width using cosmic-text (enables text wrapping and alignment).

3. **`extract()`** — Convert taffy layout into `LayoutBox` trees (IFCs → line boxes, scroll containers → shift children, markers, hit-test data).

4. **`float_pass()`** restacks floats and reshapes adjacent lines.

5. **`apply_positioning()`** applies relative, fixed and sticky offsets before descending, then sorts children by z-index. Extraction already applies scroll offsets in viewport coordinates. Sticky insets resolve against the nearest scrollport (the padding box or viewport), while the parent content area limits travel. A scrolling parent includes its scrollable extent in that limit.

## Core Types

### `LayoutBox`

```rust
pub struct LayoutBox {
    pub node: Option<NodeId>,         // DOM node source (None for anonymous/ifc)
    pub ifc: Option<taffy::NodeId>,   // IFC key for inline formatting contexts
    pub x: f32,                       // x position in window coordinates
    pub y: f32,                       // y position in window coordinates
    pub width: f32,                   // content width
    pub height: f32,                  // content height
    pub background: Color,            // solid background color
    pub text: Option<TextRun>,        // shaped text run (if inline)
    pub children: Vec<LayoutBox>,     // child boxes (paint order)
}
```

### `TextRun`

```rust
pub struct TextRun {
    pub node: NodeId,                 // source text node
    pub content: String,              // rendered text
    pub color: Color,
    pub size: f32,                    // font size
    pub font: FontSpec,               // font family, weight, line_height, italic, etc.
    pub start: usize,                 // char offset within source node
    pub carets: Vec<f32>,             // x-positions of carets within the run
}
```

## Layout Features Supported

| Feature | Status |
|---|---|
| Block layout (default display) | ✅ Full support via taffy |
| Flexbox (flex-direction, wrap, justify/align) | ✅ Full support via taffy |
| CSS Grid (grid-template-columns/rows, auto-flow, gaps) | ✅ Full support via taffy |
| Floats (left/right, clearance) | ✅ Full support with line-shortening |
| `position: sticky` | ✅ Inset thresholds relative to scroll containers |
| `position: relative/absolute/fixed` | ✅ Relative: manual offset; Absolute/Fixed: removed from flow |
| Tables (`table`, `tr`, `td`, `th`) | ✅ Simple model; 2px grid gutters |
| Inline formatting context | ✅ Measure-time reshaping via cosmic-text; `white-space`, `vertical-align`, `text-align` |
| Replaced elements (`<img>`, `<canvas>`, `<svg>`, `<iframe>`) | ✅ As leaves with embedder-supplied intrinsics |

**Known limitations (by design):**
- Single writing mode (LTR only)
- No cross-item kerning in inline flow
- Inline elements' vertical padding/borders not painted

Inline blocks with visible overflow use the last eligible in-flow line box
as a baseline, descending through nested in-flow wrappers and skipping
positioned children such as select menus and arrows. Clipped or lineless
inline blocks use their bottom margin edge as the fallback baseline.

## Key Functions

| Function | Purpose |
|---|---|
| `layout_tree(doc, styles, viewport, intrinsics, scroll)` | Entry point: builds full LayoutBox tree from DOM + styles |
| `build_node(tree, doc, styles, node, avail, vp, intrinsics, scroll, ifcs, markers, floats)` | Recursive: creates taffy nodes for a DOM element and children |
| `build_list(...)` | Walks DOM children, groups inline-level into IFCs, handles floats/tables/slots |
| `collect_flow(doc, styles, node, vshift, avail, vp, intrinsics, scroll, atoms, out)` | Collect flow entries (text, glue, atoms) from DOM subtree |
| `shape_ifc(entries, align, doc, styles, width)` | Cosmic-text shaping at measure time |
| `extract(tree, doc, styles, ifcs, markers, scroll, taffy_node, origin_x, origin_y)` | Convert taffy → LayoutBox (IFCs, scroll, markers, hit-test data) |
| `float_pass(root, doc, styles, ifcs, floats)` | Post-layout: restack floats, clearance, line-shortening |
| `apply_positioning(...)` | Relative, fixed and sticky offsets and z-index sorting |
| `hit_text(lb, styles, point)` | Hit-test point into text for selection |

## Dependency Direction

The `layout` crate depends on:

- `dom` — DOM node tree and `NodeId`
- `style-core` — computed styles (`ComputedStyle`, `Display`, `Length`, etc.)
- `taffy` — block/flex/grid layout engine
- `cosmic-text` 0.12 — text shaping
- `fontdb` — font collection

No crate above `layout` depends on it incorrectly — `ui` uses `layout` as a public re-export, and `paint` consumes `LayoutBox` trees to build scenes. This respects the crate dependency rules.

## Related Knowledge

- [`dirty-model.md`] — Three-tier dirty model detailed overview
- [`crate-dependencies.md`] — Crate dependency direction rules and guardrails
- [`paint-backend-abstraction.md`] — How `mark_repaint` ties into scene rebuild without touching layout
- [`component-authoring.md`] — `Component::request_repaint()` uses `mark_repaint`
- [`crates/layout/index.md`] — Crate-specific knowledge for the `layout` crate
