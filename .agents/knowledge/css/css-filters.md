# CSS Filters — parsing, scene building, and paint notes

## Scope

CSS `filter` and `backdrop-filter` apply per-pixel image operations to an
element's rendered output. Per the CSS Filter Effects Module Level 1,
the filter functions are:

`blur()`, `brightness()`, `contrast()`, `drop-shadow()`, `grayscale()`,
`hue-rotate()`, `invert()`, `opacity()`, `saturate()`, `sepia()`, `url()`.

## Where filters live in the pipeline

1. **Parsing** — `style-core/src/decls.rs::parse_filters` parses the
   `filter`/`backdrop-filter` declaration value into
   `Vec<style_core::Filter>`. It handles number/percentage arguments
   (`brightness`, `contrast`, `grayscale`, `invert`, `opacity`,
   `saturate`, `sepia`), angles (`hue-rotate`; `deg`/`rad`/`turn`),
   and lengths (`blur`; `px`/`em`). `drop-shadow()` and `url()` are
   recognised but only recorded (not rendered). Stylo's stylesheet
   parser already accepts filter declarations; they reach
   `apply_declarations` as name/value pairs.

2. **Computed style** — `ComputedStyle::filter` and
   `ComputedStyle::backdrop_filter` (paint-only, not inherited).
   Default: empty list = `none`.

3. **Scene building** — `ui/src/lib.rs::build_layers` converts
   `style.filter` into a **pre-computed 4×4 color matrix + translation**
   via `paint::filter_matrix(&filter)` and stores them on each emitted
   scene item (`RectItem`, `ImageItem`, `GradientItem`, `TextItem`).
   Color matrices apply per-item, matching the existing "per-item rather than
   group alpha" deviation for opacity.

   Why a matrix instead of `Vec<Filter>` on the item?
   - `RectItem` derives `Copy` (used pervasively in `ui`). A `Vec` is not
     `Copy`, so the whole filter list cannot be stored there.
   - Computing the matrix once in `ui` keeps the backend dumb: it just
     uploads the 20 floats it is given.

4. **Paint backend** — `paint-wgpu` packs the matrix + translation into
   the per-instance `Instance` struct (`filter_matrix`, `filter_translation`)
   and runs `apply_filter_matrix` in `fs_rect`/`fs_text`/`fs_image`.
   The matrix is applied to straight-alpha sRGB (the scene's existing
   color model), not premultiplied alpha as the spec prescribes — a
   documented approximation.

## Matrix composition

`paint::filter_matrix` multiplies the per-function matrices left-to-right
and accumulates the translation:

```
m = I; t = 0
for f in filters:
    (fm, ft) = filter_single(f)
    t = fm * t + ft
    m = fm * m
```

Coefficients are the W3C Filter Effects values for grayscale/sepia/
saturate/hue-rotate. `grayscale(n)` and `sepia(n)` interpolate from the
identity with `s = 1 - n` (CSS defines the matrix at the *full* amount,
then blends from identity by `n`). `opacity(n)` scales the alpha row; it
is **not** a translation (an earlier bug had it as an additive alpha
term). `blur`/`drop-shadow`/`url` contribute the identity matrix here.

## Blur

`Scene::begin_blur` and `end_blur` bracket an isolated subtree. Positioned
children drain inside the group. Inline text uses a group per fragment.
Repeated blur functions add variances. The wgpu backend reuses a transparent
viewport texture per nesting level and one shared scratch texture. It
bounds each pass by transformed quads plus a three-sigma halo and clips
the result on composite. Sampling beyond the viewport returns transparent
black. Blur groups disable incremental damage for the frame.

Both passes convolve premultiplied RGBA with normalized weights at each
physical texel through three sigma, capped at 4096 texels per side.
Text shadows use a group per shadow run. Box shadows integrate the Gaussian
directly over the rectangle using the normal CDF and 32 strips for curved
corners. Shadow sigma is half the CSS blur radius.

## Backdrop-filter

`ui::build_layers` emits an `ORDER_BACKDROP` mask before the element's
own paint or a modal `::backdrop` tint. The mask indexes `Scene::rects`
and carries unexpanded bounds, corner radii, clip, transform, opacity in
color alpha, and Gaussian sigma in `blur`. Repeated blurs add variances.

On frames with a mask, wgpu paints into a sampleable texture. At each
mask it pauses ordinary drawing, blurs horizontally into scratch space,
then vertically back into the frame under the rounded mask. Later items
remain sharp. The final copy works with render-only window surfaces.
Both targets are reused until resize. Frames without masks draw directly.
Backdrops use the same kernel with clamp-to-edge sampling. See `crates/paint-wgpu/tests/backdrop.rs`.

## wgpu vertex-attribute budget (gotcha)

The per-instance filter data adds five `vec4` vertex attributes
(`filter_m0..m3`, `filter_t`), bringing the total to 20. wgpu's default
`max_vertex_attributes` is **16**, so `WgpuBackend::device_and_queue`
requests `adapter.limits()` instead of `DeviceDescriptor::default()`.
If a backend/adapter supports only 16 attributes, the filter attributes
must instead move to a uniform/storage buffer indexed per instance.

The Rust `Instance` struct field order must stay in lockstep with
`instance_attrs()` and the WGSL `Instance`: `wgpu::vertex_attr_array!`
assigns offsets sequentially, so inserting a field in the wrong place
silently feeds the shader garbage (this exact mistake made grayscale a
no-op during development). `clip`/`_clip_on`/`_pad2` are intentionally
*not* vertex attributes (scissor is CPU-side), but they still occupy
struct bytes after the attribute block.

## Tests / verification

- Parsing: `crates/style-core/tests/gradient.rs::filter_functions_parse`.
- Matrix math: `crates/paint/src/lib.rs` unit test
  `grayscale_matrix_not_identity`.
- End-to-end GPU: `crates/paint-wgpu/tests/offscreen.rs::
  grayscale_filter_desaturates_rect` (real headless backend; a red rect
  renders neutral gray).
- Scene propagation: `crates/ui/tests/gradient.rs::
  filter_color_matrix_propagates_to_scene_rect`,
  `filter_propagates_to_gradient_item`, and
  `filter_blur_groups_unexpanded_rect`.
- Demos:
  - `examples/demo/page.html` — the kitchen-sink "CSS filters" showcase
    (one gradient swatch per function, solid `blur()` swatches, filtered
    text and image); `examples/demo/tests/filters.rs` asserts those reach
    the scene with non-identity matrices / blur groups.
  - `examples/features/page.html` — a compact "CSS filters" chip strip
    in the recently-added-features page;
    `examples/features/tests/filters.rs` asserts chip backgrounds and
    labels carry filters and the blur chip emits a blur group.

## Crate dependency direction

`style-core` → `paint` → `paint-wgpu` → `ui`. The matrix math lives in
`paint` (which already depends on `style-core`), so `paint-wgpu` does not
need a direct `style-core` dependency. No new cross-crate edges.

## Spec coverage

`docs/spec-coverage-css.md` "Filters and effects":
- Parsing: `blur`, `brightness`, `contrast`, `grayscale`, `hue-rotate`,
  `invert`, `opacity`, `saturate`, `sepia` (Done)
- Rendering: per-pixel color-matrix filters in wgpu fragment shaders
  (Done for rect/image/text/gradient items)
- `blur()`: Gaussian blur of composited content
- `backdrop-filter` (Partial) renders blur only, without backdrop root isolation.
- `drop-shadow()`, `url()`: parsed but not rendered (Missing)

## Known gaps / future work

- `drop-shadow()` needs an offset silhouette pass.
- Mixed lists apply color matrices per item before the group blur.
- Filters on `<iframe>` surfaces are not applied by the embedder.
