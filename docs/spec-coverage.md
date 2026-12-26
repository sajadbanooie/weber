# Spec coverage

Long-term goal: implement the web platform spec suite as completely as
practical. Everything **not** implemented is listed here, by area. The
statuses are:

- **Done** — implemented and tested.
- **Partial** — implemented with documented deviations.
- **Missing** — not implemented; no stub exists.

**Focused splits:** [`docs/spec-coverage-css.md`](spec-coverage-css.md)
(CSS + selectors), [`docs/spec-coverage-html.md`](spec-coverage-html.md)
(HTML parsing + rendering + elements/forms), and
[`docs/spec-coverage-js.md`](spec-coverage-js.md) (scripting; no
JavaScript engine — Rust equivalents).

Last updated: `@font-face` (descriptor-exact aliased faces through
layout and paint), text-field caret/whitespace fixes, flex-container
blockification, and the CSS coverage program — custom properties (`var()`),
font-family fallback stacks, `prefers-color-scheme` + media range
syntax, letter/word-spacing + justify, border styles + per-side
borders, inset box-shadows, ex/ch/lh/rlh units + calc min/max/clamp,
`@supports`, `::before`/`::after` generated content, floats, and
sticky positioning — on top of the weber rename, the global paint
order, the three-tier dirty model, `@media`, the text bundle, and
Inkwell persistence.

## DOM (WHATWG DOM Standard)

**Done:** document tree (elements, text), `id` index, attributes
(get/set), `classList` (`add`/`remove`/`toggle`/`contains`/`replace`,
kept in sync with the `class` attribute), the `dataset` API (camelCase
keys over `data-*` attributes), `cloneNode` (shallow/deep; shadow
roots never clone; the clone is detached until attached),
`querySelector`/`querySelectorAll` with the
selector subset below, parent/children traversal, depth-first walk.
`MutationObserver`: `observe_mutations(target, opts, cb)` with
childList/attributes/characterData/subtree/attributeFilter; records
deliver in batches at microtask checkpoints (observers notify before
queued microtasks, per HTML). v1 observes the light DOM only.
The mutation surface: `insertBefore`/`replaceChild`/`appendChild`,
`ChildNode.remove`/`before`/`after`/`replaceWith`,
`ParentNode.replaceChildren`, `Element.removeAttribute`, `Node.textContent` get/set (light tree;
shadow content excluded), `isConnected`. Detached subtrees leave the
id index (re-attaching re-registers); the window sweeps detached nodes
out of focus (falls back to the root with the usual blur/focus
sequence), selection, caret, hover/active, and the component registry
(removed hosts' instances are dropped; re-attaching upgrades them
fresh). Events still deliver to listeners on detached nodes along
their (detached) path, per spec.

**Missing:**
- `Node.isEqualNode`.
- Namespaces (`createElementNS`).
- TreeWalker/NodeIterator and live DOM ranges. See Rendering for
  rendered text ranges and the Selection API.
- `innerHTML` (parse is one-way into the DOM); MutationObserver
  `takeRecords`/`observe` on shadow trees; old-value tracking opt-ins
  (old values are always recorded).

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
`url()` content.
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

**Canvas and layered backgrounds.** The HTML root background covers the
viewport. A transparent, image-free root propagates the body's background
instead. The source box skips its own fill and images. Block and inline
boxes support comma-separated `background` layers, registered PNG keys
via `url()` (see `Document::provide_image`), and gradients. The first
layer is on top. Position, size (including cover and contain), repeat
(including round and space), origin, clip and attachment (scroll, local,
fixed) cycle independently. Origin and clip accept border, padding and
content boxes. Network fetching and text clipping are unsupported.

**Gradients.** Linear, radial and conic gradients support repeating forms,
double stops, percentages, pixel lengths for linear and radial stops,
and angles for conic stops. Missing stops are distributed between their
neighbors after sizing. Radial sizing uses the farthest corner. Centers
support percentages and keywords. Interpolation supports `in srgb` (default),
`in srgb-linear` and `in oklab`. Transitions and keyframes interpolate
background positions, matching gradient shapes and stop lists. Incompatible lists switch
discretely. The renderer caches gradient textures up to 512 pixels on
the longest side, so fine patterns on large surfaces can lose detail.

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

## HTML parsing

**Done:** full HTML5 parsing via html5ever, including error recovery,
implied tags, and entity references.

**Missing:** fragment parsing (`innerHTML`-style), `template` semantics
(parsed as an ordinary element), scripting hooks (none, by design).

## Rendering & layout

**Done:** block flow via Taffy (margins, padding, borders, percentages,
stretch for `width: auto`); single-line text runs shaped and rasterized
by cosmic-text; rounded corners and per-side border widths, colors
and patterns rendered over the background by the SDF rect shader; `<img>` as a replaced element with intrinsic sizing from
embedder-provided bytes (PNG), stretch-to-fit into its CSS box;
**rounded clipping:** `border-radius` masks replaced content to the
rounded border box (`paint::ImageItem.radius`, image pipeline SDF) and
masks an `<iframe>`'s external surface (`paint::SurfaceItem.radius`
for compositors); `background-image` gradients share the same rounded
mask; rect/glyph/image painting via wgpu (or any `PaintBackend`);
hit-testing against the layout tree.

**Done — scrolling:** `overflow` / `overflow-x` / `overflow-y`
(visible/hidden/auto/scroll); wheel events scroll the nearest clipping
ancestor, or the page (viewport) when nothing clips — the document
scrolls when it overflows the window (default action, clamped to the
content extent; `Scroll` on the root). Wheel deltas follow the OS:
touchpad pixel deltas are converted physical→CSS px by the mapper, and
a line-mode wheel notch scrolls 53px (the browser/desktop distance).
Scroll offsets shift content
subtrees in layout (recursively — box coordinates are absolute) in
layout; hit-testing (elements and into-text) is clipping-aware —
points outside a clipping container's box never hit its clipped
content; clipping reaches the backend as per-item clip rects rendered
with scissor (physical-pixel correct via the backend scale factor).
Keyboard scrolling: arrows/PageUp/PageDown scroll the focused
element's nearest scroller or the page, Home/End go to the edges
(components own their keys — text fields move the caret); clicking
inside a scroller focuses it, so keyboard scrolling just works. Scrollbars:
overlay track+thumb painted when content overflows (for containers and
the page), thumb sized/positioned from the scroll state, draggable
(grab or track-click page-jump), hit-tested via
`Document::scrollbar_at`; a scrollbar press moves neither focus nor
selection. Gaps: no gutter is reserved (overlay scrollbars overlap
content), `scroll` shows only when overflowing like `auto` (spec
always shows it), no smooth scrolling / scroll-snap /
`scrollIntoView` API.

**Done:** text wraps! Each text node is shaped with cosmic-text
against its container's content width (a top-down pass resolves the
margin/padding/border/width chain), producing line boxes with real run
positions; paint and hit-testing consume them unchanged. HTML
whitespace collapsing included.

**Done — inline flow:** consecutive inline-level siblings (text nodes,
pure-inline elements, `inline-block`s, and inline replaced elements)
form an inline formatting context. Pure-text flows shape as ONE
rich-text paragraph via cosmic-text (`shape_rich` — per-span fonts,
incl. per-span font size via `metrics_opt`), wrapped at the container's
content width. Runs map back to their source text nodes, so
hit-testing targets the inline element (links in paragraphs are
clickable), and selection/clipboard work across element boundaries.
**Runs sit on a shared baseline** — each run's box is its own leaded
box, so mixed font sizes and bold/regular metric differences align on
the baseline, not the top. **`vertical-align`** (baseline/sub/super/
text-top/text-bottom/middle/top/bottom/lengths incl. %) shifts runs and
atoms; `<sub>`/`<sup>` carry UA styles. Whitespace collapses across
span boundaries; `display:none` doesn't break the flow; a block-level
child breaks it (CSS anonymous-block behavior); `<br>` ends the line (a
zero-height flow break). The UA stylesheet marks HTML's
phrasing-content elements inline (`span`, `a`, `b`/`strong` with bold,
`i`/`em`, `code`, …) and `img` inline (replaced). Inline backgrounds and
borders paint once per element per visual line, including around nested
runs and atomic children. Vertical padding and borders extend beyond
the font box without increasing line height. Horizontal edges participate
in wrapping. The default `box-decoration-break: slice` keeps the start
and end edges on the first and last fragments. With `clone`, each line
reserves and paints both edges. Decorated flows, atomic boxes, glue and
vertical shifts use the greedy item-based breaker (`shape_flow`), which
wraps at whitespace and hangs trailing spaces. The flow breaker loses
cross-item kerning and never emergency-breaks an overlong word.
Inline blocks use their last eligible in-flow line's baseline, including
line boxes inside nested in-flow wrappers, falling back to the bottom
margin edge for clipped overflow or no line boxes. Auto-width
inline blocks shrink-to-fit via max-content with their text shaped at
the containing width. `sub`/`super`/`middle` shifts are
em-approximations.

**Done — text selection:** shaped runs carry per-char caret positions,
so hit-testing resolves a point to a (text node, char offset)
(`layout::hit_text`, clipping-aware). Mouse drag over light-DOM text
selects (press sets the anchor, move extends the focus, release ends;
shift+click extends; a press on non-text clears), one selection per
document; the highlight is painted as translucent rects under the
glyphs (`build_scene`), carrying the run's clip so selection never
paints outside a clipping container, and it works across element
boundaries. Dragging past a scroll region's edge auto-scrolls it (or
the page) and extends the selection at the revealed edge; selected
text scrolled out of view stays selected. `Select` events fire on
change. Shadow-tree text is excluded from the DOCUMENT mouse selection
(widgets manage their own — see widget set 3). A painted caret slot
(`Document::set_caret`) lets text widgets show a real caret bar.
Double-click selects a word within the hit run. Triple-click selects the
visual line, including adjacent styled runs. Trailing space within the
line box snaps to its last caret. Auto-scroll continues on redraws or
timer wake-ups while the pointer is stationary.

**Partial — Selection API.** `Window::get_selection` and
`Document::get_selection` expose a single directional selection with
collapse, extend, set-base-and-extent, and range operations.
`Document::create_range` orders two rendered text points. Ranges are
snapshots with editable endpoints and text extraction. Element offsets,
live adjustment after DOM mutations, and DOM content editing are missing.

**Done — fonts:** `font-family` (first family; generics resolve via
the shaper), `font-weight` (100–900, normal/bold/lighter/bolder),
`line-height` (px/%/em/unitless multiplier, inherited, resolved at
cascade), `text-align` (left/center/right — layout-time alignment via
the shaper). A `FontSpec` travels in every `TextItem` so paint's
rasterization reproduces layout's measurements exactly.

**Done:** `white-space` (normal/nowrap/pre/pre-wrap/pre-line —
the CSS Text 4 `white-space-collapse`/`text-wrap-mode` longhands map
onto the same modes; `<pre>` gets `white-space: pre` from the UA
sheet; hard newlines break lines, tabs expand to 8 spaces);
`font-style: italic` (a real italic face when the shaper finds one,
else a synthetic oblique shear at paint time); `text-decoration`
(underline/overline/line-through, `text-decoration-color`, painted as
size-approximated rects — no font-metric offsets; inherited, a
deviation — per spec it propagates to inline descendants).

**Done:** font-family fallback stacks resolve the first installed
family per run (per-glyph fallback is a documented deviation;
generics map per css-fonts-4); `letter-spacing`/`word-spacing`
(routed through the flow breaker so wrapping accounts for the extra
advances); `text-align: justify` via cosmic's justified alignment
(non-final lines stretch; the flow breaker falls back to left).

**Missing:** blurred
`text-shadow` (crisp offset copies only), font-variant features,
variable fonts (registered faces are static).
- Replaced elements beyond `img`/`canvas`/`svg`/`iframe` (`video`):
  no intrinsic sizing; image decode cache is PNG-only via the `image`
  crate, no `object-fit`/`object-position`, no broken-image
  placeholder.
**Done — positioning:** `position: static/relative/absolute/fixed`
with `top/right/bottom/left` insets (px/%/em). Paint and hit-test
order follow CSS 2.1 App E (simplified): within a stacking context,
negative-z children (ascending), then in-flow block content, then
inline content (text), then positioned z-auto/z ≥ 0 boxes — the last
HOISTED out of in-flow subtrees to the context's top layer, so a
component's absolutely-positioned popup paints above (and clicks beat)
block content that follows its host. The scene carries a GLOBAL paint
order across rects/images/texts (`Scene::order`), and the backend
draws in that order — a z-indexed box's background covers text emitted
before it. Stacking-context boundaries: the root
and positioned elements with an explicit `z-index`; clipping
containers also barrier positioned content (a deviation that keeps
scrolled clips sound). Absolute/fixed geometry via Taffy (out of flow,
inset-sized); relative offsets applied post-layout; `fixed` resolves
against the viewport.

**Missing:** containing block is the parent box, not the nearest
positioned ancestor (matters with static intermediates); negative
z-index descendants of in-flow subtrees order locally, not against the
context (deep `z-index: -1`); fixed
inside a scrolled container scrolls with it.
**Done — sticky:** `position: sticky` supports all four physical sides
and the `inset` shorthand. Percentage insets use the nearest scrollport
or viewport. Each axis sticks independently within the containing block.
Sticky boxes form stacking contexts even with `z-index: auto`.

**Done — floats:** `float: left/right` and `clear` (v1 model): floats
leave the flow, shrink-to-fit (a max-content probe clamped to the
available width), and stack at their container's content edge;
`clear: left/right/both` drops below earlier floats; line boxes whose
band overlaps a float reshape to the shortened width and shift off
the float. Deviations: floats place at the container's content top
(their exact static flow position is not preserved), only block-level
floats (inline floats ignored), no BFC boundary for shortening
(shortening applies throughout the container's subtree), clearance
ignores document order within the container.

(Note: Taffy implements CSS
margin collapsing, which
  applies to vertical margins — a correct-but-surprising behavior when
  reading box coordinates in tests.)
- Subpixel text positioning is Y-hinted only.
- Full accessibility semantics, platform text ranges, and editable accessibility actions.

## Elements & forms

**Done:** generic rendering of all parsed elements as block boxes;
`body`/`h1`/`p` UA styles; `<style>` extraction; `<script>` dropped.

**Partial — widget suite:** all five planned sets are shipped in the
`widgets` crate, grouped into modules by set (`button`, `choice`,
`text`, `nav`, `disclosure` — see the crate docs). Set 1 (basic
controls): `<button>` — focusable, Space/Enter keyboard activation
(synthesizes a real Click), slotted label with `value` fallback,
`disabled` handling, `:active` while pressed. Set 2 (choice controls):
`<input type=checkbox>` (toggle, Space, `checked` attribute, `Input`
events, switch appearance via the boolean `switch` attribute),
`<input type=radio>` (exclusive `name` groups), `<select>`
with `<option>` children (popup via absolute positioning,
click/keyboard selection, `value` + `Input` events). The style engine
matches state pseudo-classes — `:hover`/`:focus`/`:active`/`:disabled`/
`:enabled`/`:checked`.

**Widget styling.** Application rules override widget defaults property by
property. Use `::part()` for shadow controls. A select exposes `control`,
`value`, `popup`, `option` and `selected`. Text fields expose `field` and
`value`. Checkboxes and radios expose `control`, switches expose `track`
and `thumb`, and ranges also expose `fill`. Other parts include `field`
on file inputs, `field` and `legend` on fieldsets, `tablist` and `tab`
on tabs, and `divider`, `divider-line`, and `thumb` on splitters.

Set shared popup properties on `:root` so they reach both select menus
and the date, color and file dialogs mounted under the document body.
The dialogs also accept ordinary selectors such as `dialog[data-picker]`
and `dialog[data-picker] [data-action="apply"]`.

```css
:root {
  --popup-background: #172437;
  --popup-color: #ffffff;
  --popup-border-color: #526580;
  --popup-radius: 8px;
  --popup-shadow: 0 4px 12px #0003;
  --popup-item-background: #263850;
  --popup-selected-background: #195abb;
  --popup-selected-color: #ffffff;
}
select::part(option):hover { background: #355479; }
input::part(field) { border-radius: 6px; }
```

`<ui-splitter>` resizes two slotted panes with pointer dragging or
keyboard commands on a focusable separator. It supports both divider
orientations and exposes its value and limits to desktop accessibility.
Live dragging updates both panes in one typed sizing batch.
Add `resize-on-release` to preview the divider with a retained transform
and resize the panes on release.

Set 3 (text editing): `<input>` single-line and `<textarea>` multi-line
(Enter splits lines, Backspace/Delete merge at line edges, arrows cross
lines — ArrowUp/Down walk VISUAL (soft-wrapped) lines at the caret's
x) editing in shadow trees, `value`/`placeholder` attributes (the
textarea's initial value falls back to its text content, like
`defaultValue`), caret movement (arrows/Home/End) plus mouse clicks
position the caret (hit-testing into the field's text — trailing
spaces are significant: internal text renders with
`white-space: pre`/`pre-wrap` so the caret past a trailing space
advances by its width; a focused empty field renders a space so its
height never collapses), **text
selection** by keyboard (Shift+arrows/Home/End, Ctrl+A) AND mouse
drag; edits replace the selection, `Select` events fire on the
host, and the highlight is painted through the document selection
machinery (see Rendering). The caret is PAINTED (a bar glyph from the
document machinery), not a `|` character in the text — rendered
offsets equal value offsets, so mouse hit-testing and clipboard
extraction are exact — and it blinks on a 500ms interval while the
field is focused. `BeforeInput`/`Input` events on the host,
plus clipboard keys: Ctrl+C/X copy/delete the selection, Ctrl+V pastes
(newlines flattened in `<input>`, preserved in `<textarea>`).
`<input type=password>` shows one bullet per Unicode scalar, including
IME preedit. It allows paste and blocks copy and cut. Changing between
`text` and `password` preserves the value and selection.
Escape clears a `search` input. `tel` preserves phone punctuation.
`url` and `email` trim surrounding ASCII whitespace, including each
address in a `multiple` email list. `number` supports arrow stepping.
`range` uses a draggable slider with arrows, Home and End. It captures
left-button drags, clamps to live track bounds, and keeps hover on
the slider until release. Both use `min`, `max` and `step` for stepping.

**Partial — specialized inputs.** `date`, `month`, `week`, `time` and
`datetime-local` use editable ISO-style strings with syntax and calendar
checks. `date` opens Weber’s calendar with month and year navigation
and honors `min` and `max`. `color` accepts `#rrggbb` and opens Weber’s
swatch and RGB dialog. Click the field or press F4 or Alt+Down to open
either picker. Apply commits the value, and Escape or Cancel dismisses
the dialog.

The built-in `file` dialog browses local directories starting at the
app’s working directory and selects one file. It opens on click,
Enter, or Space. A composed `file-request` event lets apps cancel the
default dialog or provide a filename through `widgets::set_file_name`.
A successful built-in selection emits `file-selected` with the path as
its detail. String form data carries the basename, and file contents
remain the app’s responsibility. Multi-file selection and temporal
stepping are pending.

`<input type=submit|reset|button|image>` render as buttons (the
`value` attribute is the label); `type=hidden` is inert but still
submits its value. Desktop IME displays preedit and commits into the
selected range. Text-field drag auto-scroll at the edge remains a gap.

Set 4 (navigation): `<a href>` activation (click anywhere inside the
link's subtree, Enter when focused) emits a composed `navigate` custom
event with the href as `detail` — the app-router hook, since
networking/history are out of scope by design — and fragment hrefs
(`#id`) scroll the target's nearest scroll container to bring it into
view.

Set 5 (disclosure/overlays): `<fieldset>`/`<legend>` — the first
`<legend>` light child projects into a named slot positioned on the
fieldset's top border; remaining children into the content slot.
`<details>`/`<summary>` — click or
Space/Enter on the summary toggles the host's `open` attribute;
content is slotted and hidden while closed; a `toggle` custom event
fires (it bubbles, a deviation — the spec's does not). `<dialog>` —
`open` shows a fixed overlay with `top: 15%`, `left: 25%`, `width: 50%`,
automatic height and a white background. Override these defaults with
a stylesheet or inline CSS. Opening focuses the dialog
(`tabindex=-1`, outside the Tab order). Escape emits `cancel` then
closes with `close`. `iframe` is natively focusable and laid out as a
replaced element whose content box is an external surface (see
**Done — iframe** below).

**Done — svg:** `<svg>` is an inline replaced element (intrinsic
`width`/`height`, 300×150 default, CSS overrides, `viewBox` scaling)
whose shape children render via **resvg/tiny-skia** — the subtree is
serialized to XML, parsed by usvg, rasterized to a PNG at the box's
size, and painted as an image item (nothing visible → no image). The
bitmap is CACHED per svg node, keyed by box size and a hash of the
serialized XML (computed styles merged in): re-rasterization happens
only on resize or a REAL content/style change — hover churn,
scrolling, and unrelated restyles reuse the bitmap.
Paths, groups, transforms, gradients, `use`, masks, and paint servers
come from the library. **SVG CSS is wired**: the presentation
properties `fill`/`fill-opacity`/`fill-rule`/`stroke`/
`stroke-opacity`/`stroke-width` are first-class computed properties
(inherited per SVG) — page stylesheets and `<style>` blocks inside the
svg cascade into the subtree and beat XML presentation attributes per
the cascade (`color` also flows in for `currentColor`). SMIL/CSS
animations of SVG attributes are not wired (they'd animate through the
same path — a TODO).

**Done — lists, tables, canvas:** `<ul>`/`<ol>`/`<li>` — UA indentation
(padding-left 40px) and markers laid out per item: `•` for `<ul>`,
1-based `N.` for `<ol>` (counters reset per list, nesting works);
markers are unselectable pseudo-content painted left of the item
(no `list-style-type`, no `start`/`value` attributes). Tables: the
table model maps onto grid — `tr`s are rows, their `td`/`th` children
are cells, `thead`/`tbody`/`tfoot`/`tr` make no boxes, nested tables
own their rows. Columns size to content (`auto` tracks). Cells support
`colspan` and `rowspan`, including `rowspan="0"` through the end of the
row group. UA styles make `th` bold and centered. The default separate
model uses a fixed 2px gap. Inherited `border-collapse: collapse` resolves
table and cell borders per shared segment. Row, row-group and column
borders and configurable `border-spacing` remain unsupported.
`<canvas>`: a replaced element (inline per UA) sized by its
`width`/`height` attributes (300×150 default, CSS overrides); the app
registers a 2D painter (`Document::set_canvas_painter`) — a
`Canvas2d` with `fill_rect`, `stroke_rect`, `fill_text`, and `draw_image`.
Paths support `begin_path`, `move_to`, `line_to`, `rect`, `close_path`,
`arc`, `arc_to`, `ellipse`, `quadratic_curve_to`, and `bezier_curve_to`.
Use `fill(color)` for nonzero winding or `stroke(color, line_width)`.
Transforms include `translate`, `rotate` (radians), `scale`, `transform`,
`set_transform`, `get_transform`, `reset_transform`, `save`, and `restore`.
Commands replay in order, clipped to the canvas box. Paths rasterize at
CSS pixel resolution. Stretching the box does not scale canvas coordinates.
Fallback content never renders.

**Done — tag groups:** one component module over several associated
tags (`widgets::group` + `widgets::tabs`): `<ui-tabs>` with `<ui-tab>`
(containment: the tab holds title + content) or `<ui-tab for>` +
`<ui-panel id>` (the pair shape, header linked to its panel by id —
`Document::idref` resolves `for`-style references). The parent runs
the group: header row built from item labels, selection as the
`selected` attribute (the outward channel — modules can drive it),
header clicks select, a composed `change` event carries the index,
items added dynamically rebuild via `SlotChange`; item tags are
passive content. Association helpers (`widgets::group`):
containment-parent discovery and tagged-children item lists.

**Done — forms:** `<form>` is an ordinary block container; the engine
implements submission without networking or navigation. A click on a
submit button (`<button>` with no `type`/`type=submit`, `<input
type=submit|image>`) or Enter in a single-line text input fires a
bubbling, cancelable `Submit` event whose `SubmitData` carries the
constructed `FormData` (named, enabled controls in tree order;
checkboxes/radios only when checked; submit buttons excluded except
the submitter; `form="id"` controls included; a single-select with no
`selected` option submits its first). `Window::form_data(form)`
constructs the entry list directly (`new FormData(form)`), and
`Window::request_submit(form)` is `form.requestSubmit()`. Enter uses
the first enabled submit button as the submitter; a buttonless form
submits only when it has exactly one text entry. Reset buttons and
`Window::request_reset(form)` fire a cancelable `Reset` event, then
(unless prevented) restore the defaults widgets captured at mount
(`value`, `checked`, select index). Submit's default action is a no-op:
apps consume the event. Submit/Reset are **composed** here (a
deviation from the spec) so a component's `on:submit`/`on:reset`
handler and reset's default action work for forms inside shadow trees.
Known gaps: no constraint validation, no `formdata`/`invalid` events,
no binary file entries, no fieldset-disabled propagation.

**Done — iframe:** `<iframe>` is an inline replaced element (300×150
intrinsic default, `width`/`height` attributes, CSS overrides,
border/padding/margin; fallback content is raw text and never laid
out or painted). Its content box is an **external surface**: the app
registers an `IframeSurface` (`Document::set_iframe_surface` /
`Window::set_iframe_surface`) and renders the nested content with its
own renderer. The engine reports the surface's on-screen geometry
(`IframeLayout`: border box, content box, screen clip, transform,
opacity, visibility) whenever it changes after a scene build, reports
`visible = false` when the iframe is hidden (`display:none`), and
calls `IframeSurface::detached` when the iframe leaves the document
(or the registration is replaced).
`Window::iframe_layout`/`iframe_layouts` poll the current geometry and
`Window::iframe_at` hit-tests a point back to the owning iframe, so
pointer input can be routed into the surface. The scene carries a
`paint::SurfaceItem` (`ORDER_SURFACE`, stable `SurfaceId`) at the
iframe's content box in paint order; the engine paints the element's
background/border, and a compositing backend draws the host texture in
the hole (the stock `paint-wgpu` backend ignores surfaces, leaving it
transparent). No navigation, no nested document: `src`/`name` are
opaque metadata. Known gaps: no UA 2px inset border (matching the
engine's other replaced elements), no `allow`/`sandbox`
enforcement, no scripting/event bridge into the nested surface.

**Done:** `::backdrop` pseudo-element for modal `<dialog>`;
`Window::show_modal`/`close_modal` trap focus inside the innermost
modal, mark `modal`, block `focus`/`move_focus` outside, emit
emits `::backdrop`; `::backdrop` styles via
`dialog::backdrop`. `inert` attribute: `dom::is_inert`, blocks
focusability/sequential order/`Window::focus`. `Dialog::show_modal`/
`close`. **Missing:** `close(returnValue)`, media
elements.

## Events (UI Events, Pointer, Touch, Input, DnD, Clipboard)

**Done:** the full variant surface (~51 types across 11 families) as
typed payloads; spec-correct `bubbles()` per variant; winit→event
mapping in the demo embedder (mouse with press/release click
synthesis, wheel, keyboard with spec `key`/`code` names, resize).
`Select` events fire when the text selection changes (document drag
selection, widget keyboard selection). Cut/Copy/Paste flow through an
embedder-owned `Clipboard` trait (in-memory default; the `clipboard`
feature adapts the OS clipboard via arboard): Ctrl+C/X in text widgets
copy/delete their selection, Ctrl+V pastes (multi-line in `<textarea>`,
flattened in `<input>`), and at document level Ctrl+C/X copy the drag
selection while Ctrl+V delivers a `Paste` event to the focused element.
Events carry the text payload (`ClipboardData`); other MIME types are a
documented gap. `DblClick` is synthesized by the window (same target
within 4px and 500ms, `detail` 2) and delivered in UI-Events order
(after the second press); its default action is word selection, and
text widgets select the word around their caret.

**Missing:**
- `stopImmediatePropagation()`.
- Pointer capture (`setPointerCapture`), touch-action, hover
  enter/leave chain tracking (embedder fires move only).

## Task scheduling (HTML §8.1 event loop)

**Done:** the timer/task API in Rust shape, on `Window`:
`set_timeout`/`set_interval`/`clear_timer` (the shared
clearTimeout/clearInterval — a `TimerId` from either),
`request_animation_frame`, `queue_microtask`. `Window::pump` is the
event-loop turn: each queued event is a task, a microtask checkpoint
runs after every task (and before the next one — microtasks queued
outside a task drain first), then due timers fire in deadline order
(each a task, with its own microtask checkpoint), to a bounded fixed
point. Per the spec's timer-initialization steps, timeouts nested more
than five levels deep clamp to a 4ms minimum; intervals re-arm from
their scheduled deadline (no drift). RAF callbacks run before the
scene build with the frame timestamp; one registered from a RAF
callback runs the next frame. Tests drive a virtual clock
(`advance_time`); embedders get `next_deadline()` to sleep until the
next timer is due (the demo wires it to winit's
`ControlFlow::WaitUntil`/`StartCause::ResumeTimeReached`). Text-field
carets blink on a 500ms interval while focused.

**Missing:** task *sources* and their prioritization (one queue),
timer throttling for backgrounded/hidden pages,
`requestIdleCallback`, and coalescing of rapid-fire timers beyond the
deadline order. Callbacks are Rust closures, not JS — there is no
script stack, so "clean up after running script" is the microtask
checkpoint after each callback.

## Components, shadow DOM, and scripts (Web Components / HTML scripting)

**Done:**
- **Shadow DOM**: `attach_shadow` per host; internal trees invisible
  to `query_selector`/`by_id` and light-DOM hit-testing
  (tree-structure isolation); layout renders shadow content inside the
  host's content box; style cascade covers all trees with inheritance
  from the host across the boundary.
- **Components**: tag → instance registry; upgrade scan over all
  trees, to a fixed point (nested components upgrade); instance per
  element, created for parse-time and dynamically added elements;
  `observed_attributes` + `on_attribute_changed` (inward channel);
  custom events via `emit_custom` (outward channel). **Custom paint**:
  `Component::paint(&mut Canvas2d, w, h)` draws the host's content box
  with the 2D context (fill_rect/stroke_rect/fill_text/draw_image) —
  the fragment replaces the host's content rendering (light children
  become pure inputs, readable via `text_content`); components are
  notified of text changes via `on_text_changed` (driven by the
  mutation log) and repaint on demand via `Window::request_repaint`.
  `on_disconnected` fires on host removal.
- **Event propagation through shadow boundaries**: bubble phase over
  the flat tree, spec `composed()` defaults per event type, target
  retargeted at each boundary (innermost component sees the true
  target; outer levels see the entry node of their own tree — a
  nested host, or the assigned slot for slotted content). Slotted
  content propagates through its assigned slot (the flat-tree path:
  the host appears once, after the shadow tree, not on both sides);
  scripts
  and modules see only events that reach the light DOM.
- **Scripts**: `<script src="name">` activates Rust registered under
  that name, once, in document order; handlers via `window.on(...)`
  fire for light-DOM events.
- **Window/Document split**: scripts and components get the two
  globals; the window owns viewport, focus, event machinery, and
  registries.

**Done:** event listeners are per-node and opt-in (`add_event_listener`
/ `add_event_listener_opts` / `remove_event_listener`): a listener
fires only when the event's propagation path passes its node, with
spec-correct retargeting per shadow boundary. Full dispatch model:
capture phase (root → target) then bubble (target → root), each with
per-depth retargeting; a mutable `EventDispatch` per listener with
`stop_propagation()`, `stop_immediate_propagation()`, and
`prevent_default()`; `once` listeners. `MouseEnter`/`MouseLeave` and
`PointerEnter`/`PointerLeave` fire on the full entered/left chain
(`related_target` set). Pointer capture: `set_pointer_capture` /
`release_pointer_capture` / `has_pointer_capture`; while set, all
events for `pointer_id` retarget to the capture node; `PointerUp` /
`PointerCancel` auto-release; `PointerCapture` / `PointerLostCapture`
emitted.
Default actions (mousedown focus, Tab navigation, wheel scrolling) run
after delivery and are canceled by `prevent_default` — the spec order.
`Event::Resize` is the documented exception: viewport adoption is not a
default action (CSSOM View §13.1 — the change is the source of truth and
the event a non-cancelable notification), so it cannot be prevented.
Components receive their host's events via `Component::on_event`
(per-element by design, delivered before listeners).

**Done — scoped stylesheets and composition:** The [compiled cards
fixture](../examples/cards/tests/backends.rs) exercises Engine, Code and
Macro with the same component and page.

- Direct light children, including text, keep their DOM parent and identity.
  The first matching slot receives them in order. Other slots show fallback.
  Unmatched children stay out of layout. Assignment queries, Tab order and
  event paths follow changes. Populated slots signal an initial `slotchange`.
  Further notifications compare ordered IDs and coalesce within a pump.
- Style blocks retain source order across scripts. Ordinary selectors stay
  in their tree. Scoped rules can use `:host`, `:host(compound)`, host
  descendants, `::slotted(compound)` and slot qualifiers such as
  `slot[name="header"]::slotted(.title)`. Assigned children inherit through
  their slot. Outer rules can reach exposed parts across one boundary.
  Normal outer declarations win across scopes. Important declarations
  reverse that order. Inline declarations belong to the element's own scope.
- Compiled `prop` inputs accept strings, presence booleans and Rust integers.
  Initial attributes are read before mount. Window attribute changes update
  converted values and preserve local state. Removal restores defaults.
  See the [API tables and examples](../examples/cards/README.md).

**Missing (documented):**
- `passive` listener option; components cannot `preventDefault`
  (they receive `&Event`); at-target phase runs capture-then-bubble
  listeners rather than registration order. (`stopImmediatePropagation`
  implemented.)
- `:host-context()`, `exportparts` and the full `HTMLSlotElement` API.
- `attach_shadow_with(host, closed, delegatesFocus)` open/closed mode;
  `Element.shadowRoot` (`element_shadow_root`, `None` for `closed`);
  `delegatesFocus`; component `disconnected` lifecycle:
  `Component::on_disconnected`. **Per-component scoped scripts:**
  `Component::script`.
- `<script>` inline source (by design: Rust is registered and named,
  not compiled at runtime).

## Focus (HTML §6.5)

**Done:** focusability (`tabindex` with spec parsing rules: invalid →
−1, empty → 0; native focusable set; **scroll containers are
focusable**, as in modern browsers); sequential focus navigation
order (positive `tabindex` ascending, then rendered tree order through
shadow roots and slots; −1 skipped; scrollers included);
focus steps queue `focusout`/`blur`/`focusin`/`focus` with related
targets; `mousedown` default action focuses the hit element's nearest
focusable-or-scrollable ancestor, falling back to the document root
for non-focusable content (the browser "focus the body" behavior —
this is what arms keyboard page scrolling after a click anywhere);
`Tab`/`Shift+Tab` walks
the order with wraparound; document root is the default ("body").

**Missing:**
- Shadow-DOM focus scopes beyond `delegatesFocus`; `<iframe>`
  navigation scopes.
- `autofocus` processing on load; programmatic `HTMLElement.focus()`
  scroll-into-view; `:focus-visible` styling hooks (modules
  work around with inline styles, as the demo does).

## Navigation, storage, networking, scripting

**Missing by design:** no JS engine; no fetch/URL loading (documents
come from strings or embedder-provided HTML); no history/routing; no
storage/cookies; no workers. Modules are the scripting model. The
clipboard is embedder-owned too: the engine and widgets see a
`Clipboard` trait (`ui::clipboard`), with an in-memory default and an
arboard-backed OS adapter behind the `clipboard` feature.

## Component authoring: the compiler (`.component.html` / `.document.html`)

**Done:** the `compiler` crate (`weber-compile`) plus
`weber-macros` and `ui::template` implement Svelte-style authoring
over three interchangeable backends, chosen per compile:

- **engine**: emits code constructing a `ui::template::Template`
  (runtime interpretation — most readable generated code).
- **code**: emits direct DOM-building/mutating Rust (fastest runtime,
  least readable).
- **macro**: `weber_macros::component_impl!` — template inline in
  Rust, expanded at compile time (same output as `code`).

Component files: `<script>` with `name: Type = init;` state fields
and methods, plus a template. Field initializers may span multiple
lines (a `vec![...]` over several rows); the parser accumulates until
the brackets balance and the declaration terminates with `;` (brackets
inside string literals count — keep them balanced in initializers).
Tag names may contain `-` (the custom-element convention): the
registered tag keeps its spelling while generated modules/structs use
a sanitized identifier (`rust_ident`), in all three backends (the
macro backend carries the original through an optional `tag:` key).
**Static vs. reactive values are
explicitly distinct in the syntax** (reactive work re-runs per
render; static is evaluated once at build):

- `attr="value"` — static; `attr={expr}` — once-evaluated at build;
  `bind:attr={expr}` — reactive, re-applied every render.
- `{expr}` in text — once-evaluated at build; `{=expr}` — reactive.
- `class:name={expr}`, `{#if}`, `{#each}` — reactive by nature.
- `{#each expr as item (key)}` — keyed diffing; reuses/reorders DOM
  nodes by key instead of rebuilding. Handlers and bound attributes
  inside an each body are per-instance: a template node has one DOM
  node per iteration, and dispatch matches any of them.

Template expressions are Rust over `self.` (rewritten to the
generated state binding; inside each-blocks the item is bound as
`item: &str`). Documents: each `<script>` block becomes a registered
script. The demo compiles real components at build time.

**Missing (documented):** nested each scoping beyond one level;
`class:name={expr}` inside each bodies; expression rewriting is
textual (`self.` → `state.`), so shadowing tricks can confuse it;
the `code` backend renders each-blocks statically (engine backend
handles them).

## App boot: the build.rs platform (the `app` crate)

**Done:** apps drive `app::Builder` from `build.rs` to generate the
boot module (`$OUT_DIR/app.rs`, plus per-component files and optional
readable copies via `.visible_dir()`):

- `.page("ui/index.html")` — the first page, embedded with
  `include_str!`; the generated `window()` parses it with the default
  (Stylo-backed) engine.
- `.sources("ui/components")` — recursive scan for
  `.component.html`/`.document.html`, compiled with the chosen
  `.backend()`; each registers in `boot()`.
- `.assets("assets")` — each file becomes an `<img>` key by file
  stem, provided in `boot()`.
- `.entry("src/entry.rs")` — a Rust file with
  `pub fn main(window: &mut ui::Window)`, included as `mod entry` and
  run last in `boot()` (listeners, app logic).
- `.os_clipboard()` — plug in the OS clipboard at boot (needs the
  `clipboard` feature of `ui`).

The generated module (`include!(concat!(env!("OUT_DIR"), "/app.rs"))`)
provides `PAGE`, `boot(window)` (usable with an embedder-supplied
document/engine), and `window()`. The demo is built this way.

**Done — the platform shell:** with `.shell()` (and `.title("…")`), the
generated module also provides `run()`: `window()` plus `app::run` —
the winit/wgpu event loop in the `app` crate's `run` feature (OS input
mapping via `WinitMapper`, surface resize, repaint-on-demand, and
timer wake-ups: `ControlFlow::WaitUntil` the engine's `next_deadline`,
pump + redraw on `ResumeTimeReached`). `src/main.rs` is then just
`include!(...)` + `fn main() { run(); }` — a zero-boilerplate app is
build.rs + page.html + entry.rs. Embedders with their own loop skip
`.shell()` and keep using `window()`.

**Missing:** asset keys collide on equal stems (`a.png`/`a.jpg`);
assets are image-only; no dev-mode watching/regeneration beyond
cargo's `rerun-if-changed`; the shell is winit/wgpu-only (no way to
swap backends through the builder).

## Platform bindings

**Done:** the `winit` feature of `ui` provides `WinitMapper`: a
stateful winit→web-event mapping (cursor, modifiers, held buttons,
press target) producing framework events with spec `key`/`code` names
(`NamedKey` Debug names, space as `" "`), spec button bitmasks, click
synthesis (same-target press+release → `Click`, other buttons →
`AuxClick`), and physical→CSS pixel conversion. The demo embedder uses
it; every winit embedder gets the same spec-correct mapping.

**Missing:** other platform backends (X11/Wayland direct, Web);
touch-event mapping.

**Desktop IME:** the winit shell enables IME while a text input or
textarea is focused. Widgets draw preedit over the selected range
and keep the value unchanged until commit. Commit emits normal
editing notifications with `InsertCompositionText`.

**Desktop accessibility:** the winit shell publishes an AccessKit
tree with native control roles, labels, values, states, and focus.
The adapter accepts focus and activation requests for exposed
controls. Editable text ranges, complete ARIA semantics, and
transformed element bounds remain gaps.

## Testing infrastructure

**Done:** `WgpuBackend::new_headless` renders real `Window` scenes
offscreen with pixel readback (`read_pixels`) — end-to-end GPU tests
assert actual pixels (clipping, scrolling, colors) without a display.
`build.rs`-style generation is covered by the app builder's unit tests
plus the demo's boot test (the generated `app.rs` boots a real window
in `demo/tests/boot.rs`).

## Architecture notes (the boundaries that keep this list honest)

- `StyleEngine` trait: the Stylo-backed engine (`style-stylo`) is the
  one engine; the trait keeps the boundary (a different engine could
  still plug in without touching layout/ui/demo).
- `PaintBackend` trait: wgpu today, vello tomorrow; `Scene` is the
  entire vocabulary — including a global paint order across
  rects/images/texts (`Scene::order`), which the backend draws as
  pipeline-batched runs (App E interleaving needs cross-type order:
  a z-indexed box's background covers text emitted before it).
- Performance: text shaping is cached in both the layout shaper and
  the backend (hover/scroll repaints reshape nothing); SVG bitmaps are
  keyed by a hash of their serialized input; and the document has
  five dirty tiers — `mark_dirty` (full relayout), `mark_restyle`
  (recompute styles; relayout only when `ComputedStyle::layout_eq`
  says geometry moved), `mark_layout` (reflow with current styles),
  `mark_scroll` (update positions from cached box origins without reflow),
  and `mark_repaint` (scene rebuild only, for
  selection/caret/component repaints). Active and focus changes use
  the restyle tier. Hover-only changes rematch dependent elements
  and propagate changed inherited values. Animation ticks interpolate from cached base styles
  without selector matching and run layout only when geometry changes.
- `Module` trait + `Ui::dispatch`/`drain_events`: all behavior above
  the box-rendering layer is user-land Rust, including widgets (which
  live in their own `widgets` crate, built on the public `ui` API).
