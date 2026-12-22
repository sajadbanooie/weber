# paint-wgpu — crate knowledge

wgpu implementation of `paint::PaintBackend`: rects/gradients/images/text
into a surface or an offscreen headless texture (`new_headless` +
`read_pixels`, used by tests).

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
- `filter: blur()` is approximated by the SDF blur band on rects (the
  scene item is pre-expanded by `ui`).

Full details: `../../css/css-filters.md`.
