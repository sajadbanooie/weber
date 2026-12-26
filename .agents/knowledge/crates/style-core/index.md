# style-core — crate knowledge

## Role

The shared computed-style vocabulary and declaration parser. Everything
downstream (layout, ui) talks to the `StyleEngine` trait only; the
Stylo-backed implementation lives in `style-stylo`. This crate owns
`ComputedStyle`, the value enums (colors, lengths, gradients, transforms,
filters, …), declaration parsing/application (`decls`), the UA stylesheet,
media queries, and `@supports` handling.

Key public surface (`src/lib.rs`):
- `ComputedStyle`, `Color`, `Length`, `Transform2D`, `Gradient`, `Filter`, …
- `decls::parse_declarations` / `decls::apply_declarations`
- `supports::{SUPPORTED_PROPERTIES, property_supported}`
- `layout_eq` on `ComputedStyle` — compares geometry-affecting fields only
  (paint-only changes can reuse the cached layout; see
  `../../architecture/dirty-model.md`).

## Choice labels and colors

Checkbox and radio inputs default to inline-block so a label can align its
text and control as one line. Author display rules still win. `Color::parse`
supports two-color `color-mix(in srgb, …)` with percentage weights and
premultiplied alpha, including tints mixed with transparent.

## Form controls and line-height

`apply_ua_style` gives every `<input>` `display: inline-block` unless
author CSS overrides it. Text-entry types carry `intrinsic_width: 15em`
(excluding checkbox, radio, range, file, color, hidden, submit, reset,
button and image); this preferred width is separate from `width`, so a
`width: 100%` input still contributes content-sized width during
intrinsic measurement. `line-height: normal`, `initial` and `unset`
clear an inherited fixed line-height so leading derives from the
element's font size (1.2×); `inherit` preserves the inherited value.
See `crates/ui/tests/pipeline.rs::line_height_normal_follows_the_elements_font_size`.

## Button icons

`apply_ua_style` gives direct `button > svg` children `vertical-align: middle`
so inline icons align with the label’s x-height. Author CSS can override
this default. Flex buttons use flex alignment for their items.

## Dialog styling

`apply_ua_style` supplies the default fixed position, size, background,
border, padding and stacking order for `<dialog>`. Author CSS overrides
these defaults. After the cascade, Stylo hides dialogs with missing
`open` or `open="false"` even when an author sets `display: flex`.
The widget handles focus and events without rewriting inline styles.

## CSS filters

- `Filter` enum (`values.rs`) covers the full Filter Effects Level 1 set:
  `Blur`, `Brightness`, `Contrast`, `Grayscale`, `HueRotate`, `Invert`,
  `Opacity`, `Saturate`, `Sepia`, `DropShadow`, `Url`.
- `ComputedStyle::filter: Vec<Filter>` and
  `ComputedStyle::backdrop_filter: Vec<Filter>` (paint-only, **not**
  inherited; empty = `none`). `PseudoStyles::backdrop` carries
  `::backdrop` `backdrop-filter`.
- `decls::parse_filters(value, font_size)` parses:
  - numbers/percentages: `brightness`, `contrast`, `grayscale`, `invert`,
    `opacity`, `saturate`, `sepia`
  - angles: `hue-rotate` (`deg` / `rad` / `turn`)
  - lengths: `blur` (`px`, `em` resolved against `font_size`)
  - `drop-shadow(...)` and `url(...)` are recognised and recorded, but
    not rendered (`ui`/`paint` treat them as identity).
- `apply_declarations` routes `"filter"` / `"backdrop-filter"` to
  `parse_filters`. `"filter"` and `"backdrop-filter"` are name-level
  accepted by `@supports`.

## Gotchas

- `RectItem` is `Copy`, so the scene cannot hold `Vec<Filter>`. `ui`
  pre-computes a matrix with `paint::filter_matrix`; `style-core` only
  owns parsing + the enum (see `../paint/index.md`).
- `layout_eq` deliberately excludes paint-only fields, including
  `filter`; a filter-only restyle must not trigger relayout.

## Tests

- `crates/style-core/tests/gradient.rs::filter_functions_parse` — parsing
  of all filter functions and units.
- `crates/style-stylo/tests/pseudo_styles.rs::
  color_matrix_filters_reach_style_core` — cascade → `ComputedStyle`.

Full filter notes: `../../css/css-filters.md`.

## Property coverage

Keep `supports::SUPPORTED_PROPERTIES` aligned with `decls::apply_declarations`.
The [CSS inventory](../../../../docs/spec-coverage-css.md#unsupported-stylo-longhands)
is checked against compiled Stylo longhands by the `style-stylo` test
`property_coverage`. Use `StyloEngine::unsupported_properties(&doc)` for
a per-document audit. Logical properties assume horizontal LTR in both
Stylo typed extraction and the shared inline declaration path. Use
`ComputedStyle::has_transform()` for stacking and containing blocks so
individual transforms count even when the transform list is empty.
