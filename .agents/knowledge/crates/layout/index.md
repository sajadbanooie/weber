# Layout Crate

## Purpose

The `layout` crate is the geometry computation heart of the Weber UI framework. It turns a DOM tree combined with resolved computed styles into a tree of [`LayoutBox`]es — positioned boxes with geometry, text, and paint data that the paint backend can render.

This is the middle layer between the style system (`style-core` + `style-stylo`) and the paint scene (`paint` crate). Without it, the framework would have no way to know where things are on screen, how text wraps, or how to paint the scene.

## Key Responsibilities

1. **Block, flex, and grid layout** via [taffy](https://github.com/taffytaffy/taffy) — a Rust port of the Servo layout engine
2. **Inline text shaping** via [cosmic-text] — shapes paragraphs at measure time, enabling text wrapping and alignment within assigned widths
3. **Produce `LayoutBox` trees** with positions, sizes, backgrounds, text runs, and hit-test data
4. **Integrate with the five-tier dirty model** — only relayout when geometry actually changes

## Layout Pipeline

The core entry point is [`layout_tree()`](https://github.com/weber-ui/weber/blob/main/crates/layout/src/lib.rs/layout_tree), which runs the following pipeline:

1. **`build_node()`** — Recursively walk the DOM, create taffy nodes for each element, assign taffy styles from computed styles. Handles:
   - Block layout (default `display: block`)
   - Flex items (`display: flex`)
   - Grid items (`display: grid`)
   - Inline-level elements
   - Replaced elements (`<img>`, `<canvas>`, `<svg>`, `<iframe>`)
   - Tables
   - Slots (`<slot>` projection)

2. **`compute_with_measure()`** — For inline formatting contexts, taffy assigns a width (from flex/grid constraints), and the measure callback reshapes the paragraph's text at that width using cosmic-text.

3. **`extract()`** — Convert taffy layout into `LayoutBox` trees:
   - IFCs expand into line boxes with positioned runs
   - Inline-blocks retain their measured Taffy trees until `extract` knows the outer containing block. Only its geometry crosses tree boundaries because node IDs are local. `place_atom` moves static axes with the line and leaves externally anchored inset axes in place. Relative offsets apply once in the document positioning pass.
   - `extract` tracks the nearest positioned or transformed padding box, starting with the viewport. When static wrappers intervene, it reruns Taffy on the absolute subtree with a temporary parent of that size. The resulting `LayoutBox` stays under its original parent and keeps its static position on axes with both insets auto.
   - Scroll containers record content extents in unscrolled coordinates
   - List markers (`::before`/`::after`) are prepended
   - Backgrounds and text runs are attached

4. **`float_pass()`** restacks floats and reshapes adjacent lines.

5. **`PositionedLayout`** sorts siblings by z-index once and records one unscrolled (x, y) pair per box in preorder. Its read-only tree keeps those origins aligned. `reposition()` walks the tree from those origins, passing page and container displacement down to children and resolving relative, fixed and sticky positions before descending. Transformed ancestors establish fixed containing blocks. Sticky insets resolve against the nearest scrollport (the padding box or viewport), while the parent content area limits travel. A scrolling parent includes its scrollable extent in that limit.

## Core Types

### `LayoutBox`

The fundamental unit of the layout layer:

```rust
pub struct LayoutBox {
    pub node: Option<NodeId>,         // DOM node source (None for anonymous/ifc boxes)
    pub inline: Option<InlineBox>,    // paint-only inline fragment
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

Runs of shaped text with hit-testing data:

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

### `Ifc` (Inline Formatting Context)

Holds shaped paragraph data keyed to a taffy leaf.

## Layout Features Supported

| Feature | Implementation |
|---|---|
| Block layout | Taffy default display; margins, padding, borders |
| Flexbox | Full flex via taffy (flex-direction, wrap, justify/align, grow/shrink/basis) |
| Grid | CSS Grid via taffy (grid-template-columns/rows, auto-flow, gaps) |
| Floats | Left/right floats with clearance, line-shortening |
| Sticky positioning | `position: sticky` relative to scroll containers |
| Relative/Absolute/Fixed | Absolute/fixed removed from flow; relative offset applied manually |
| Tables | `table::Table` assigns grid slots for `colspan` and row-group-limited `rowspan`. Separate borders use 2px gutters. Collapsed borders split at cell corners and reserve half the winning width on each side. UI uses the same model to paint shared edges after cell backgrounds. |
| IFC | `white-space` handling, `vertical-align`, `text-align`, measure-time reshaping |
| Replaced elements | `<img>`, `<canvas>`, `<svg>`, `<iframe>` as leaves with intrinsics |

Image sizing has two paths. Inline images use `atom_layout` before shaping.
Block, flex and grid images use `set_intrinsic_size` and Taffy. Both paths
preserve the decoded ratio when one dimension is automatic. A percentage
height needs a definite containing height. Test both paths in
`crates/ui/tests/pipeline.rs`.


Flex and grid sort the generated Taffy child boxes by `order` after
anonymous text items have been formed. Ties use their original order,
and DOM traversal and keyboard focus continue to use DOM order.
Grid track sizing maps intrinsic keywords and `fit-content()` to
Taffy; the inline formatting context measures min-content without
breaking words into individual glyphs.

**Inline decorations.** `collect_flow` pairs open and close entries around
decorated spans. `shape_flow` attaches edges to their content and reserves
repeated edges for `box-decoration-break: clone` during line fitting.
`ifc_children` emits anonymous paint-only fragments before the runs of
each line, outermost first. Vertical padding and borders extend the
painted font box without changing baseline or line height. Sliced
fragments carry their horizontal offset and total width for gradients.
See `crates/ui/tests/inline.rs` for scene and wrapping assertions.

Atomic inline boxes (`inline-block` and replaced elements) enter the flow
as pending atoms and are laid out during the IFC measure callback from
`prepare_ifc` at the containing-block width. Percentages resolve against
that width; on an indefinite containing block they behave as auto for
intrinsic sizing. Inline decoration edges and glue lengths are
re-resolved against the final containing width. Auto-width inline-block
roots run a second layout at their used width so nested percentages
resolve, and their horizontal margins stay in the enclosing IFC rather
than shrinking the inner available width. `ComputedStyle::intrinsic_width`
supplies a UA preferred width independent of CSS `width` (text inputs use
`15em`), so `width: 100%` still measures as a flex label's intrinsic
content. Shaper line metrics include atom vertical margins, use the last
in-flow line as the baseline, and allow soft wraps before and after an
atom without whitespace. See `crates/ui/tests/flexgrid.rs` and
`crates/ui/tests/inline.rs`.

Taffy 0.10.1 preserves flex gaps when main-axis auto margins consume
free space. See the regression in `crates/ui/tests/flexgrid.rs`.

`InlineBlock::last_baseline` finds the last in-flow line in the measured
subtree. The shaper includes that baseline in its cache key and uses it
for ascent, descent and placement. Clipped or lineless inline blocks and
replaced elements use their bottom edge.

When a host has a definite height, its synthetic shadow wrapper fills
the host so percentage heights resolve inside the component. Auto-height
hosts retain intrinsic sizing. The splitter tests exercise both axes.

**Known limitations (by design):** LTR only, no cross-item kerning.

## Dependency Direction

The `layout` crate depends on:

- `dom` — DOM node tree and `NodeId`
- `style-core` — computed styles (`ComputedStyle`, `Display`, `Length`, etc.)
- `taffy` — block/flex/grid layout engine
- `cosmic-text` 0.12 — text shaping
- `fontdb` — font collection

No crate above `layout` depends on it incorrectly — `ui` uses `layout` as a public re-export, and `paint` consumes `LayoutBox` trees to build scenes. This respects the crate dependency rules.

## Interaction with the Dirty Model

The layout layer is gated by the **five-tier dirty model** (see [`dirty-model.md`][]):

| Tier | Trigger | What Happens |
|---|---|---|
| `mark_dirty` | Structural DOM mutations, `display: none` toggles, position/float changes | Full relayout + restyle + scene rebuild |
| `mark_restyle` | Property-only changes (color, background, `:hover`/`:focus`, font metrics) | Recompute styles; if `layout_eq` geometry unchanged → skip relayout, just rebuild scene |
| `mark_layout` | Temporary sizing | Reflow with current styles |
| `mark_scroll` | Scroll offset changes | Reposition from cached origins |
| `mark_repaint` | Selection, caret blink, `request_repaint()` | Scene rebuild only; no layout or restyle |

`Document.layout: Option<PositionedLayout>` is set to `None` on `mark_dirty()`, forcing a full relayout on the next scene build. `mark_restyle()` only invalidates the scene; the cached layout is reused if `layout_eq` says geometry didn't change.

## Key Functions

| Function | Purpose |
|---|---|
| `layout_tree(doc, styles, viewport, intrinsics, scroll)` | Entry point: builds full LayoutBox tree from DOM + styles |
| `build_node(...)` | Recursive: creates taffy nodes for a DOM element and children |
| `build_list(...)` | Walks DOM children, groups inline-level into IFCs, handles floats/tables/slots |
| `collect_flow(...)` | Collect flow entries (text, glue, atoms) from DOM subtree |
| `shape_ifc(...)` | Cosmic-text shaping at measure time |
| `extract(...)` | Convert taffy → LayoutBox (IFCs, scroll, markers, hit-test) |
| `float_pass(...)` | Post-layout: restack floats, clearance, line-shortening |
| `apply_positioning(...)` | Relative, fixed and sticky offsets and z-index sorting |
| `hit_text(...)` | Hit-test point into text for selection |

## Related Knowledge

- [`dirty-model.md`] — Three-tier dirty model overview
- [`paint-backend-abstraction.md`] — How `mark_repaint` ties into scene rebuild
- [`component-authoring.md`] — `Component::request_repaint()` uses `mark_repaint`
- [`crate-dependencies.md`] — Why the dirty model fits in the `ui` crate's performance budget