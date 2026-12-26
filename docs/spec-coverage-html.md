# HTML spec coverage

Long-term goal: implement the web platform spec suite as completely as
practical. Everything **not** implemented is listed here. The statuses
are **Done**, **Partial**, and **Missing** (not implemented; no stub).

This is a focused split of `docs/spec-coverage.md`; see
`docs/spec-coverage-css.md`, `docs/spec-coverage-html.md`, and
`docs/spec-coverage-js.md`.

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
embedder-provided bytes (PNG), width/height attribute hints and CSS
percentage sizing. A single specified dimension preserves the natural
ratio. Two definite dimensions stretch the image to its CSS box.
The UA defaults hide `head` and `title` while retaining their DOM nodes.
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
sheet; hard newlines break lines, tabs expand to 8 spaces; wrapping
policy follows each text run so nested `nowrap` spans stay unbroken;
only CSS document whitespace collapses and nonbreaking spaces are kept);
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
scrolled clips sound). Absolute boxes resolve insets and percentage
sizes against the nearest positioned or transformed ancestor's padding
box, including through nested static inline-blocks. Without such an
ancestor they use the initial viewport. Relative offsets apply after
layout. Fixed boxes resolve their insets against the viewport.

**Missing:** Negative z-index descendants of in-flow subtrees order locally, not against the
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
with `<option>` children (popup anchored by absolute positioning, painted
and hit-tested above ancestor clips, opening above when the viewport
lacks room below and the menu fits above,
click/keyboard selection, `value` + `Input` events). The style engine
matches state pseudo-classes — `:hover`/`:focus`/`:active`/`:disabled`/
`:enabled`/`:checked`.

**Widget styling.** Application rules override widget defaults property by
property. On inputs, textareas and selects, background, border, radius,
padding and box shadow style the visible field, choice indicator or slider
track. Sizing, margins and positioning apply to the host. Use `::part()`
to override the visible box or style individual pieces such as the slider
thumb. A select exposes `control`,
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

Single-line text inputs and editable typed inputs accept these inherited CSS
custom properties on the host or an ancestor.

| Property | Controls | Default |
|---|---|---|
| `--input-background` | Field background color | `white` |
| `--input-border-color` | Unfocused field border | `#888` |
| `--input-focus-border-color` | Focused field border | `#06c` |
| `--input-text-color` | Entered text color | Inherited |
| `--input-placeholder-color` | Placeholder and typed input hint color | `#999` |
| `--input-caret-color` | Insertion caret color | Dark gray |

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
