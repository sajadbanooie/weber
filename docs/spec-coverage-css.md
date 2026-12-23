# CSS spec coverage

Long-term goal: implement the web platform spec suite as completely as
practical. Everything **not** implemented is listed here. The statuses
are **Done**, **Partial**, and **Missing** (not implemented; no stub).

This is a focused split of `docs/spec-coverage.md`; see
`docs/spec-coverage-css.md`, `docs/spec-coverage-html.md`, and
`docs/spec-coverage-js.md`.

## Selectors (cssselectors-4)

**Done (via Stylo, `style-stylo`):** type, id, class, attribute
selectors (all operators, `=`, `~=`, `|=`, `^=`, `$=`, `*=`); compound
selectors; descendant, child (`>`), next-sibling (`+`),
subsequent-sibling (`~`) combinators; selector lists (`,`); specificity
per cssselectors-4; pseudo-classes `:hover`, `:focus`, `:focus-within`,
`:link`/`:any-link`, `:enabled` (state fed by the engine's `StyleState`);
`:hover` and `:active` match the designated element AND its composed-tree
ancestors, per Selectors 4 §11.1–11.2;
structural pseudo-classes that need no state (`:root`, `:empty`,
`:first-child`, `:nth-child()`, … — via stylo's selector engine);
`!important`; `:has()` with descendant, child, and sibling relative
selectors. Selector results are recomputed when styles are recalculated
after DOM or state changes.

**Partial:** pseudo-elements — `::before`/`::after` match and
generate inline content (`content` strings and `attr(name)`), styled
by their own rules (they inherit from the host); the pseudo's text
joins the host's inline flow with spec collapsing. Gaps: no
`::first-line`/`::first-letter`/`::marker`/`::selection`, no
block-level pseudo boxes, pseudo content inside INLINE hosts isn't
injected, `var()` in pseudo rules, animated pseudo rules, counters,
`url()` content. `::backdrop`, `::slotted`, `::part`, `:host` status
is listed in [shadow DOM coverage](spec-coverage.md#components-shadow-dom-and-scripts-web-components--html-scripting).
**Missing:** `:visited` (no
history); `:lang()`
(always false), form-state pseudo-classes (`:valid`, … —
`:checked` works); case-insensitive matching quirks; `:scope` matching
(scope element unset).

## CSS (css-cascade, css2 box model, css-color, others)

**Done:** parsing, cascade, specificity, shorthand expansion, and
error recovery via Stylo's stylesheet parser; cascade origin order
UA < author < inline; `display` (block/inline/inline-block/none/flex/grid);
`width`, `height`, `min-width`, `max-width`, `min-height`, `max-height`;
per-side `margin`, `padding`, `border-width`, `border-color`, `border-style`
(1–4 value shorthands and longhands); per-corner `border-radius`
(circular and elliptical corners, including slash syntax and percentages);
`background(-color)`, `color`, `font-size` (px, %, em, rem,
keywords, and calc); `calc()` with `+ - * /`, parentheses, and
px/%/em/rem leaves; inheritance for `color` and `font-size`; named
colors, `#rgb`/`#rrggbb`, `rgb()`/`rgba()`; `display: none` removes
the box and subtree.

**Inline box decorations:** `box-decoration-break: slice` (default)
continues a gradient across line fragments and omits borders and rounded
corners at the break. `clone` repeats the background, padding, borders
and corners on each fragment. This covers horizontal inline line breaks.

**Partial — canvas backgrounds.** Solid HTML root colors cover the viewport.
A transparent root without an image propagates the body's solid color.
Gradients still paint within their element boxes.

**Done — `background-image` gradients:** `linear-gradient(<angle>|
to <side-or-corner>, <color-stop>…)` and `radial-gradient([circle|
ellipse] [at <position>], <color-stop>…)` (also via the `background`
shorthand). Color stops accept any parsed color + `%` offset; missing
offsets distribute evenly; `0deg`=up / `90deg`=right (CSS angle units
`deg`/`rad`/`grad`/`turn`); radial centers take `%` or side keywords
with farthest-corner sizing. The default radial shape is an ellipse.
Corner keywords resolve against the box dimensions after layout, while
explicit angles stay fixed. Painted as `paint::GradientItem`
(`ORDER_GRADIENT`, `Scene::gradients`) over `background-color`, under
border/content, clipped to the rounded border box; `background-image:
none` clears. Rendered by `paint-wgpu` (CPU-rasterized cached
texture through the image pipeline; linear gradients honor box
aspect; ~premultiplied interpolation). Gaps: no `url()` image
backgrounds, no `background-position`/`-size`/`-repeat`/`-origin`/
`-clip`, no `background-attachment`, no multi-layer `background`
lists, no gradient `px` stop positions or `double-position` stops, no
`repeating-*-gradient`, no `conic-gradient`, no `color-interpolation`
control, no gradient on inline-element backgrounds, no gradient
animation.

**Done — flexbox & grid:** `display: flex`/`grid` (and the `inline-*`
forms) run through Taffy. Flex: `flex-direction`, `flex-wrap`,
`justify-content`, `align-items`/`align-self`/`align-content`, `gap`/
`row-gap`/`column-gap`, `flex-grow`/`flex-shrink`/`flex-basis` and the
`flex` shorthand. Flex and grid items support `order` for layout and
painting. Grid: `grid-template-columns`/`grid-template-rows` (px, %,
em/rem, `fr`, `auto`, `min-content`, `max-content`, `fit-content()`,
`minmax()`, counted `repeat()`), grid item alignment via
`justify-items`/`justify-self` and `place-items`/`place-self`,
`grid-auto-rows`/`grid-auto-columns`, `grid-auto-flow` (incl. dense),
`gap`, `grid-column`/`grid-row` and the `-start`/`-end` longhands
(line indexes incl. negative, `span N`). **Children are blockified
per css-flexbox-1 §4**: inline-level children of a flex/grid
container become flex/grid items (spans get `flex-grow` etc.), and
contiguous text wraps into one anonymous item instead of joining an
inline flow; whitespace-only runs between items are removed.
Text in flex and grid items wraps at the assigned width. Named lines
and areas, subgrid, and auto-fill/auto-fit `repeat()` are unsupported.

**Done — transforms:** `transform` (translate/scale/rotate/skew/
matrix, deg/rad/turn, px and % — % translations resolve against the
box) and `transform-origin` (keywords/px/%). Transforms are visual
only (layout unaffected, per spec): each scene item carries its
accumulated affine matrix, applied by the backend's vertex stage;
transformed boxes are stacking contexts painting in the positioned
z-auto layer (CSS Transforms §3); hit-testing maps points through the
inverse transform. Deviations: clips don't follow rotated content
(axis-aligned transforms map clips exactly; under rotation the
untransformed clip stays), scrollbar hit-testing ignores transforms,
and percentage translate mixed with scale/rotate composes loosely.

**Done — transitions & animations (css-transitions/css-animations):**
`transition` (shorthand + longhands; property lists with `all` and
shorthand expansion) and `animation` (shorthand + longhands:
name/duration/delay/timing-function/iteration-count incl. `infinite`/
all four directions and fill modes, and `animation-play-state`);
`@keyframes` rules (from/to/%). Keyframe timing functions apply to
the following segment for each property, with implicit endpoints
using the underlying style. Timing: linear/ease/ease-in/ease-out/
ease-in-out/cubic-bezier. The
document keeps per-node animation state; restyles reconcile natural
vs displayed values — a transition starts from the currently displayed
value (smooth retargeting), a finished one-shot does not replay while
its spec persists. Animatable properties v1: `opacity` (also NEW as a
property — multiplies item alphas down the tree, per-item rather than
group alpha), `font-size`, `line-height`, the box lengths (px/em/rem/
viewport units; % snaps), margins/paddings, border widths/radii,
colors, and `transform` (function-matched op lists interpolate per
function — rotation spins; mismatched lists fall back to a matrix
lerp). Animations keep the document dirty per frame and the shell
redraws continuously while any run (`Window::wants_frame`).

**Shadows:** Outer and inset box shadows integrate a Gaussian over the
box, using numerical integration at rounded corners. Inset spread is
unsupported. Text shadows blur each offset glyph run independently.
Both use half the CSS shadow blur radius as sigma.

**Missing:**
- See the [value-layer inventory](spec-coverage-css.md#unsupported-stylo-longhands)
  for all 158 unhandled longhands in this Stylo build.
  Transitions and animations still have a limited
  set of animatable properties and timing functions. `will-change`
  is unsupported.
- Borders support independent side widths, colors and styles on square,
  circular and elliptical corners. Dots are round. Double borders below
  3 CSS px render solid. Groove, ridge, inset and outset use light and
  dark shades of each side’s color.
- Units: px/%/em/rem plus viewport units `vw`/`vh`/`vmin`/`vmax`
  (layout-resolved, resize-reactive); font-relative `ex`/`ch`
  (0.5em approximations, per css-values-4's fallback clause),
  `lh`/`rlh` (1.2em/1.2rem approximations); absolute units (pt/cm/in/…)
  convert to px via Stylo's typed values; container units and
  `cap`/`ic` are parsed but ignored.
- `calc()`: percent terms evaluate against the correct base for
  font-size (parent font) and anywhere the caller knows the base; in
  box geometry they evaluate with a zero percent base (absolute terms
  are exact, `calc(100% - 20px)` on width does not) — full percent
  resolution needs containing-block sizes, i.e. our own layout pass
  or Taffy calc support. `min()`/`max()`/`clamp()` are supported,
  nested freely.
- `rem` resolves against the constant root size (16px), not a styled
  `<html>`.
- `@layer` ordering, `@import` (rejected at parse).

**Done — `@font-face`:** rules parse (family, `src` url/local,
weight range, style) and sources resolve to embedder-provided bytes
(`Document::provide_font(key, bytes)` — no networking, by design).
Registration is idempotent and descriptor-exact: each face registers
under an alias `ff-{family}-w{weight}-i{italic}` in both the layout
shaper's and the backend's fontdb (the real family stays too), so
weight/italic select the right face. Registration rides every scene
to the backend. Deviations: weight/style descriptors select via the
alias while the font files' own metadata drives shaping details;
`format()`/`tech()` hints and `unicode-range` are parsed but unused;
`local()` resolves as an installed-family fallback.
- **`@media`:** evaluated per restyle against the live viewport
  (resize-reactive). Supported grammar: media types (`all`/`screen`
  match, `print`/unknown never do), `not`/`only` prefixes,
  comma-separated query lists (OR), and the features
  `(min-|max-)width`, `(min-|max-)height`, exact `width`/`height`,
  `orientation` — lengths in px/em/rem/vw/vh/vmin/vmax, joined by
  `and`. `@keyframes` inside `@media` are gated the same way. Not
  supported: the level-4 range syntax (`(width >= 600px)`), `or`
  within a query (use a comma list), `prefers-color-scheme` and other
  non-viewport features (blocks with them are dropped), and scoped
  `@media` gets the same viewport (no container queries).
- Stylo's `ComputedValues` (the full computed-value path with its rule
  tree and `Device`): the engine consumes Stylo's *typed specified
  declarations* matched by its selector engine, then computes the
  shared `ComputedStyle` itself. The full `TElement`/`Stylist`
  integration is the path to inheritance-complete, animation-aware,
  media-query-correct styling.

## Filters and effects

- `filter` (Done for color-matrix functions): `style-core` parses `none`, `blur()`, `brightness()`, `contrast()`, `grayscale()`, `hue-rotate()`, `invert()`, `opacity()`, `saturate()`, `sepia()` (number/percentage/angle units, `em` length resolution), and `drop-shadow()`/`url()` (parsed, not rendered). `ui` pre-computes a 4×4 color matrix + translation per item (kept on `paint::{Rect,Image,Gradient,Text}Item`; `RectItem` stays `Copy`), and `paint-wgpu` applies it per-fragment in `fs_rect`/`fs_text`/`fs_image`. Color matrices are applied per scene item (matching the existing per-item opacity model), not to the composited element group.
- `filter: blur()` uses separable Gaussian convolution on the composited subtree, including positioned children, gradients, images and text. Inline text is filtered per fragment. Mixed filter lists apply per-item color matrices before the combined blur.
- `backdrop-filter` (Partial) supports `blur()` on elements and modal `::backdrop`. The wgpu backend blurs previously painted content in two passes, respecting rounded bounds and clipping. Other backdrop functions and isolated backdrop roots remain unsupported.
- `filter` + `backdrop-filter` are name-level supported for `@supports`.
- No `mix-blend-mode`, `isolation`, `mask`, `clip-path`.

## CSS value handling

Weber maps logical sizes, margins, padding, inset, borders, corner radii
and overflow to the physical axes of its horizontal left-to-right layout.
Logical and physical declarations compete in cascade order. Inline
declarations also accept the two-edge logical shorthands, `flex-flow`,
numeric or span-based `grid-area` and simple `place-content` pairs.

- Taffy receives explicit `box-sizing` (Weber retains its border-box
  default) and positive numeric `aspect-ratio` values. The combined
  `auto <ratio>` form is unsupported.
- Individual 2D `translate`, `rotate` and `scale` compose in that order
  before `transform`, including for hit testing. Viewport translations,
  3D components and independent animation of these longhands are missing.
- Stylo expands `vertical-align` into longhands. Weber applies
  `alignment-baseline` and `baseline-shift` using its existing inline
  alignment modes. A nonzero shift takes precedence when both are set.
  `baseline-source` remains unsupported.
- SVG geometry (`x`, `y`, `cx`, `cy`, `r`, `rx`, `ry`) and stroke
  dash arrays, offsets, caps, joins and miter limits pass through as
  presentation attributes. The SVG renderer determines value support.

### Unsupported Stylo longhands

Of Stylo 0.23's 320 compiled longhands, 158 have no Weber value handler.
The list includes internal and preference-gated names. Shorthands expand
to longhands in stylesheets. A handler indicates at least partial support,
with value and rendering limitations described above. Custom properties
are handled separately.

Call `StyloEngine::unsupported_properties(&doc)` for a sorted, deduplicated
report on a document and its stylesheets. It includes inactive rules and
implicit shorthand resets. It cannot report stylesheet syntax rejected
before the cascade or unsupported values of recognized properties.
The `property_coverage` integration test checks the inventory against Stylo.

<!-- unsupported-longhands -->
```text
-moz-default-appearance -moz-inert -moz-min-font-size-ratio -servo-top-layer
-webkit-text-fill-color -webkit-text-security -x-lang -x-text-scale
animation-composition animation-range-end animation-range-start
animation-timeline appearance backface-visibility background-attachment
background-blend-mode background-clip background-origin background-position-x
background-position-y background-repeat background-size baseline-source
border-image-outset border-image-repeat border-image-slice border-image-source
border-image-width border-spacing caption-side
clip clip-path color-scheme column-count column-span column-width
contain container-name container-type corner-bottom-left-shape
corner-bottom-right-shape corner-end-end-shape corner-end-start-shape
corner-start-end-shape corner-start-start-shape corner-top-left-shape
corner-top-right-shape counter-increment counter-reset cursor d direction
dominant-baseline empty-cells flex-line-count font-feature-settings
font-kerning font-language-override font-optical-sizing font-size-adjust
font-synthesis-position font-synthesis-small-caps font-synthesis-style
font-synthesis-weight font-variant-alternates font-variant-caps
font-variant-east-asian font-variant-emoji font-variant-ligatures
font-variant-numeric font-variant-position font-variation-settings font-width
forced-color-adjust grid-template-areas hyphenate-character hyphens
image-rendering initial-letter interactivity isolation line-break line-clamp
list-style-image list-style-position list-style-type mask-clip mask-composite
mask-image mask-mode mask-origin mask-position-x mask-position-y mask-repeat
mask-size mask-type math-depth math-style mix-blend-mode object-fit
object-position offset-path outline-color outline-offset outline-style
outline-width overflow-clip-margin overflow-wrap overscroll-behavior-block
overscroll-behavior-inline overscroll-behavior-x overscroll-behavior-y
perspective perspective-origin pointer-events position-area
position-try-fallbacks quotes ruby-align ruby-position scroll-behavior
scrollbar-color scrollbar-width tab-size table-layout text-align-last
text-autospace text-box-edge text-box-trim text-combine-upright
text-decoration-inset text-decoration-style text-decoration-thickness
text-emphasis-color text-emphasis-position text-emphasis-style text-indent
text-justify text-orientation text-overflow text-rendering text-transform
text-underline-offset text-underline-position text-wrap-style touch-action
transform-style transition-behavior unicode-bidi user-select
view-transition-class view-transition-name visibility will-change word-break
writing-mode zoom
```
