# paint — crate knowledge

The renderer-agnostic scene vocabulary. See
`../../paint-backend-abstraction.md` for the `Scene`/`PaintBackend` design.

## CSS filters (scene representation)

- Each scene item (`RectItem`, `ImageItem`, `GradientItem`, `TextItem`)
  carries a **pre-computed** CSS filter color matrix + translation:
  `filter_matrix: [[f32; 4]; 4]`, `filter_translation: [f32; 4]`.
  Identity is `FILTER_MATRIX_IDENTITY` + zero translation.
- Why pre-computed: `RectItem` derives `Copy`, so it cannot hold a
  `Vec<style_core::Filter>`.
- `paint::filter_matrix(&[style_core::Filter])` folds a filter list into
  the matrix + translation (W3C Filter Effects coefficients). Filters
  compose left-to-right. `blur()`/`drop-shadow()`/`url()` contribute
  identity here (blur uses isolated scene groups; the others are unrendered v1 gaps).
- Backends apply the matrix per-fragment; `paint` itself never rasterizes.

Full details: `../../css/css-filters.md`.
