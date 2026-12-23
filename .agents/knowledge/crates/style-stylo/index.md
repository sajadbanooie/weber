# style-stylo — crate knowledge

## Role

The one `StyleEngine` implementation: Servo's Stylo selector matching and
cascade. `StyloEngine::new(css)` parses the stylesheet;
`compute_styles(&Document)` returns a `StyleMap` of `ComputedStyle` per
node, plus `StyleMap::pseudo` for `::before`/`::after`/`::backdrop`.
`style-core` owns the value vocabulary; this crate only runs the cascade.

## CSS filters through the cascade

- Stylo's stylesheet parser accepts `filter` / `backdrop-filter`
  declarations; they reach `style-core::apply_declarations` as
  name/value pairs and are stored on `ComputedStyle::filter` /
  `ComputedStyle::backdrop_filter`.
- We do **not** re-implement filter value typing in Stylo — the parse
  lives in `style-core::decls::parse_filters`. Keeping it there means the
  filter grammar is shared by the engine and any widget-side styles.
- `::backdrop` `backdrop-filter` reaches `PseudoStyles::backdrop`.

## Component styles

Stylo parses `:host`, `::slotted()` and `::part()` alongside ordinary
selectors. The element adapter exposes the DOM's assigned slot. Matching
sets the shadow host for the sheet being evaluated, and part rules are
drawn only from the immediate enclosing scope. DOM ancestry still defines
selector scope. Inheritance follows assigned slots, so a full style walk
visits each host's shadow tree before its light children.

The cascade compares importance and shadow context before specificity
and source order. Outer normal and inner important declarations win.
Inline style has priority within the element's own scope. Pending shorthand
longhands with variables serialize as empty strings in Stylo. Recover the
original shorthand once before resolving variables in the value layer.
See `crates/style-stylo/tests/custom_props.rs` and
`crates/ui/tests/scoped_styles.rs`.

## Relative selectors

Stylo's Servo parser preference for `:has()` is enabled before stylesheets
are parsed. The selector adapter uses the DOM element's address as its
opaque identity so relative selector anchors and per-pass caches see the
same identity across wrappers. Selector caches are shared within a single subject so cached relative
and nth-selector results cannot hide another subject's hover dependencies.

## Incremental hover matching

Each element records which nodes' `:hover` states its selectors consulted,
including failed matches and pseudo-element rules. `StyleMap` replaces
these dependencies on every update. The symmetric difference of the
old and new composed ancestor chains identifies the changed inputs.
`StyloEngine::hover_updates` processes their dependents parent-first,
propagating only changes to inherited values through light and shadow
children. The shared `inherited_fields!` list controls both inheritance
and propagation. Animated parents supply their unanimated base values.

## Gotchas

- Filter declarations are paint-only: a restyle that only changes
  `filter` must not force relayout (see `ComputedStyle::layout_eq`).
- Custom properties / shorthand expansion are handled by Stylo before
  `apply_declarations`; filter functions are a simple comma-less list, so
  no extra Stylo plumbing is needed.

## Tests

- `crates/style-stylo/tests/pseudo_styles.rs::
  color_matrix_filters_reach_style_core` — asserts `grayscale(50%)`,
  `hue-rotate(0.5turn)`, `brightness(1.2)` arrive as the expected
  `Vec<style_core::Filter>`.
- `dialog_backdrop_pseudo_computes` — `::backdrop` + `backdrop-filter`
  reach `PseudoStyles::backdrop`.

Full filter notes: `../../css/css-filters.md`.
