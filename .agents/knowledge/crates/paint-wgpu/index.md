# paint-wgpu — crate knowledge

wgpu implementation of `paint::PaintBackend`: rects/gradients/images/text
into a surface or an offscreen headless texture (`new_headless` +
`read_pixels`, used by tests).

## Color rendering

Scene colors and RGBA8 image samples already contain encoded sRGB values.
Use plain UNORM attachments for window, headless and backdrop passes so
the GPU preserves these values and blends in the same space throughout.
When a surface requires an sRGB format, declare the matching UNORM view in
`view_formats` and use it for rendering. An sRGB attachment would encode
the values again, turning gray 128 into approximately 188.
The GPU test `css_colors_survive_both_surface_encodings` checks opaque
colors and alpha blending on both texture formats.

Images and rasterized gradients share `rgba_texture`, which premultiplies
encoded RGB by alpha before linear sampling. This prevents transparent
texels from bleeding color into scaled edges. `fs_image` restores straight
RGB before CSS filters and applies rounded coverage only to alpha because
the pipeline uses `ALPHA_BLENDING`. Axis-aligned square image edges rely on quad coverage.

## Square corners

For rotated or skewed boxes, the vertex shader expands the quad by the
inverse-transformed half-pixel footprint while preserving the original
box size. This lets the fragment shader evaluate partial coverage on
both sides of sloping edges, including inner borders and image or gradient
edges. Glyphs keep their original quads. See
`rotated_box_antialiases_both_border_edges` in `tests/offscreen.rs`.

For axis-aligned unblurred square corners, `fs_rect` uses the rasterized quad for outer
coverage and a pixel-center test for the inner border. Applying the rounded
box fade to these edges lets the background show through. At corners,
neighboring fragments can even have identical distances, so guard against
zero-width `smoothstep` intervals in the remaining distance-based paths.
See `square_boxes_cover_every_pixel_including_corners` in `tests/offscreen.rs`.

## Gradient geometry

`ui::push_gradient_box` resolves CSS corner directions into angles once
layout supplies the box dimensions. In the paint scene, `Radial` means a
circle and `Ellipse` is the CSS default. Both reach the farthest corner.
The texture cache distinguishes the two shapes even when the center,
dimensions and color stops match. See `crates/paint-wgpu/tests/gradient.rs`.

Repeating gradients use a 4×4 sample grid per texel to smooth hard stops
and repeat seams. Average in premultiplied sRGB and return straight alpha
to `rgba_texture`. At 256 cached entries, `present` prunes unused keys
before preparing draws. Never clear the cache during preparation because
queued draws look up their textures again during replay.

## CSS filter application

- Per-instance data lives in `Instance`; the filter matrix + translation
  occupy the last five `vec4` vertex attributes (`filter_m0..m3`,
  `filter_t`, WGSL locations 15–19).
- `fs_rect`, `fs_text`, `fs_image` call `apply_filter_matrix` (a 4×4
  row-major dot + translation) on their color before compositing.
- **Layout gotcha:** `Instance` field order ⇄ `instance_attrs()` ⇄ WGSL
  `Instance` must match exactly (`vertex_attr_array!` assigns offsets
  sequentially). `clip` is CPU-side and is *not* a vertex attribute.
- 20 vertex attributes exceed wgpu's default `max_vertex_attributes`
  (16), so `device_and_queue` requests `adapter.limits()`.
- `filter: blur()` uses isolated layers and two Gaussian passes on premultiplied RGBA.
  Box shadows integrate a Gaussian over the rounded rectangle in local coordinates.

Full details: `../../css/css-filters.md`.
