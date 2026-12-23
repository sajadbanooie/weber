# ui — crate knowledge

## Role

The engine: `Document` (DOM + styles + layout + timers + components) and
`Window` (viewport, scene build, events, focus, selection, scrolling).
It drives the five-tier dirty model (`mark_dirty` → `mark_restyle` → `mark_layout` →
`mark_scroll` → `mark_repaint`; see `../../architecture/dirty-model.md`) and emits a
renderer-agnostic `paint::Scene` consumed by the backend.

## HTML canvas and layered backgrounds

`paint_canvas_background` picks the HTML root or, when it has no image
and is transparent, the body. The source skips local background painting.
`src/background.rs` resolves the same style lists for the viewport,
blocks and inline fragments. The scene quad is the rounded painting
area. Its `paint::Tile` stores the offset relative to that area, texture
size and repeat stride. A zero stride disables repetition on that axis.
The wgpu image shader samples tiles for both registered images and
cached gradients. The gradient texture key depends on tile size, stops,
shape, interpolation and repetition within the gradient.
See `tests/gradient.rs` and `paint-wgpu/tests/gradient.rs`.

## Document selection

`Window::get_selection()` and `Document::get_selection()` borrow the same
anchor and focus used by mouse input, highlights and clipboard extraction.
`Range` in `src/selection.rs` stores ordered snapshots in rendered character
coordinates. Validate against run carets because whitespace collapsing can
move a space across a span boundary. `layout::selection_hit` permits trailing
space inside an inline formatting context. Widget `hit_text_any` stays strict.
A run's line number is local to its formatting context.

Stationary drag scrolling uses one elapsed-time calculation shared by
`scene()` and `pump()`. Both frame scheduling and `next_deadline()` can wake
the embedder. Test both paths with `advance_time` in `tests/selection.rs`.

## Temporary sizing

`window.layout_override(node)` exposes `width_px`, `height_px`,
`flex_basis_px`, and unitless `flex_grow`. The inputs coexist until
`clear()` or a reflow while detached. Negative and non-finite inputs
are ignored. Layout swaps only the specified fields into sampled styles
for the duration of reflow, restoring them before paint and subsequent
animation sampling. Compare `Document::style_pass_count()` with
`relayout_count()` to distinguish full cascades from isolated reflows.

## Transient translations

`window.visual(node).translate(dx, dy)` replaces the displacement in parent
CSS pixels. Zero or `.clear()` removes it. The document stores only active
translations and drops disconnected entries during relayout. A changed
preview calls `mark_repaint`, leaving pending style and layout work intact.

`VisualStyles` pairs the sampled CSS with these overrides during paint and
hit testing. Both traversals use `box_transform` and the same stacking
rules. An overflow clip enters scene coordinates at its owner so moving
a child cannot move the parent's clip. Rotated clips retain the existing
axis-aligned approximation. See `tests/restyle.rs`, `tests/transforms.rs`
and `../paint-wgpu/tests/offscreen.rs`.

## Canvas and component painting

`src/canvas.rs` implements `Canvas2d` for both `Document::set_canvas_painter`
and `Component::paint`. Path points capture the current affine matrix when
added. The transform stack excludes the path. Strokes use the transform
at stroke time for the pen width and shape. Tiny-skia rasterizes fills
and stroke outlines within the canvas bounds into PNG scene images.
`Canvas2d::replay` resolves keyed images in drawing order and composes
local transforms around the box origin before CSS transforms. See
`crates/ui/tests/canvas.rs` for pixel and scene-order tests.

## CSS filters (scene building)

`build_layers` is where computed style becomes scene items. Filters are
pre-computed once per style, not per item:

- `filter_of(&ComputedStyle) -> ([[f32; 4]; 4], [f32; 4])` — thin wrapper
  over `paint::filter_matrix(&st.filter)` (4×4 color matrix +
  translation).
- `filter_blur(&ComputedStyle) -> f32` — sums `Filter::Blur` radii.

The matrix/translation are copied onto **every** emitted item type:
`RectItem`, `ImageItem`, `GradientItem`, `TextItem`, plus shadows,
text decorations, inline backgrounds, and component/canvas fragments.
Composited `Canvas2d` fragments get the filter applied to each emitted
rectangle, text run, and image during replay.

CSS `filter: blur(<px>)` v1 approximation:
- solid rects are expanded by `css_blur` on each side and get
  `RectItem::blur = css_blur`, so the SDF edge lands on the original box;
- child text/images/gradients are **not** blurred (same mechanism as
  `box-shadow`, not a Gaussian pass).

Filters apply **per scene item**, matching the existing per-item opacity
model, not to the composited element subtree.

## Gotchas

- `filter_matrix` is computed per style, but `filter_of` is called in a
  few list-building paths (`inline_bgs`, pseudo/decorations); keep the
  tuple shape if you refactor.
- `RectItem` is `Copy`; never add a `Vec<Filter>` to it — store the ready
  matrix (see `../paint/index.md`).
- When expanding a rect for blur, expand x/y/width/height together or the
  SDF band shifts relative to the box.

## Tests

- `crates/ui/tests/gradient.rs::filter_color_matrix_propagates_to_scene_rect`
  — rect carries non-identity matrix.
- `filter_propagates_to_gradient_item` — gradient item carries it.
- `filter_blur_expands_rect_and_sets_sdf_band` — geometry + `blur` field.

Full filter notes: `../../css/css-filters.md`.


## CSS animation playback

On a cascade, `Animator::animate` reads transition start values from the
document's displayed styles and caches the natural style for each node
with playback state. It reuses the cascade's map for the new display.
On clock-only frames, `Document::advance_animations` calls `Animator::tick`
to sample moving nodes from those bases. Only changes that fail
`layout_eq` require layout. Pending restyles and full invalidations take
precedence so the next cascade refreshes the bases before sampling.

The animator matches existing CSS animations by name from the end of the
list, retaining playback time across style changes and preserving the order
in which animations override properties. Paused animations use a fixed sample
time and shift their start time when resumed. Finished animations stay associated
with the declaration so they can apply forwards fill and do not replay on a
restyle. Paused and finished animations do not request frames.

Each property interpolates between its own keyframe stops. The earlier stop's
timing function applies to the segment, and a missing endpoint uses the
underlying computed value. The virtual-clock tests in `crates/ui/tests/animations.rs`
cover playback direction, fractional iterations, fill, pause/resume, and timing.
