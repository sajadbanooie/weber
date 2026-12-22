# ui — crate knowledge

## Role

The engine: `Document` (DOM + styles + layout + timers + components) and
`Window` (viewport, scene build, events, focus, selection, scrolling).
It drives the three-tier dirty model (`mark_dirty` → `mark_restyle` →
`mark_repaint`; see `../../architecture/dirty-model.md`) and emits a
renderer-agnostic `paint::Scene` consumed by the backend.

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
rect/text in `frag.rects` / `frag.texts`.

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
