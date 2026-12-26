# Widgets

## Styling widgets

Use `Document::set_default_style` for component-owned declarations, including
those refreshed on state changes. They live separately from DOM attributes.
Stylo collects custom properties before applying defaults, so resolving a
fallback cannot overwrite an application declaration. Preserve intentional
visibility state for closed disclosures and inactive tab panels.

Use `dom::Document::set_control_box(host, target)` to route author backgrounds,
borders, padding and box shadows to one visible shadow element. Stylo resolves
variables on the host and carries the declarations down the target's ancestor
path so incremental hover updates reach it. It applies them after widget
defaults and before explicit part rules. Keep sizing and margins on the host.
Checkboxes update the target when the switch appearance changes.

Expose shadow controls with `part`. Stylo matches `::part()` against the
host's outer stylesheet. Select rows expose `option` and the current row also
exposes `selected`. Picker dialogs are ordinary light DOM under the body.
Use `:root` for shared `--popup-*` properties because a dialog does not
inherit from its triggering input. See `docs/spec-coverage-html.md` for CSS.

## Select controls

The popup opens below the host and closes on blur. Register it with
`ui::Document::set_popup` on open and unregister it on close. Layout and
part styling stay in the shadow tree. UI paints registered popups last and
hit-tests them first, retaining ancestor transforms and opacity while
bypassing ancestor overflow clips. For axis-aligned menus, if the viewport
has too little space below and enough above, the shared paint and hit-test
transform places the menu above the host. Option labels come
from `label` or the option text, with the value as a fallback for empty
text. The host's `value`, user-generated `Input` event data and form
submission use the option's `value` attribute or its text. Setting the
host value to a matching option through `Window::set_attribute` updates
the selection and label.

The select accepts `--select-background`, `--select-color`,
`--select-border`, `--select-padding` and `--select-selected-background`.
Shared popup theme properties take precedence inside the popup.

## Switch appearance

Use `<input type="checkbox" switch>` with a label for an on/off switch.
The boolean `switch` attribute selects a track and thumb and exposes
the Switch role in the desktop accessibility tree. Click, Space,
`checked`, `Input` events, and form reset share the checkbox implementation.

## Splitter

`register_all` registers `<ui-splitter>`. Put the two panes in the
`primary` and `secondary` slots and name the primary pane for the divider.

```html
<ui-splitter value="35" min="15" max="85"
             aria-label="Folders" aria-controls="folders">
  <nav id="folders" slot="primary">Folders</nav>
  <main slot="secondary">Contents</main>
</ui-splitter>
```

By default the vertical divider sits between side-by-side panes.
Mouse capture keeps drag events on the divider as the pointer crosses the panes.
The separator exposes `divider`, `divider-line`, and `thumb` parts.
During live dragging, `Window::update_layout` applies both flex growth
factors together. Fractional sizing follows the pointer between integer
value changes. Mutation observers, accessibility and input events still
observe the integer value. Selector and generated text dependencies
control attribute invalidation. Release and cancellation preserve the
latest live sizing and restore proportional CSS defaults before removing
the overrides.

Add the boolean `resize-on-release` attribute to move only the divider
during a drag. It reserves a paint range with `Motion::retain_transform`
and translates the divider at subpixel precision. Release commits the
rounded percentage with one value change and `Input` event when the
value changed. Cancellation restores the committed position. Try it with
`cargo run -p features --bin divider`.

Use `orientation="horizontal"` and give the splitter a CSS height
to stack the panes. `value`, `min`, and `max` are integer percentages
of the space available to the two panes, with defaults of 50, 0,
and 100. `aria-labelledby` can reference a visible pane label.

Drag the divider or focus it with Tab. The arrow keys along its movement
axis change the value by five points. Home and End go to the configured
limits. Enter moves to the minimum and restores the previous position.
User adjustments update the host's `value` and emit an `Input` event
with kind `resize`. The shadow divider exposes its orientation and
range through the separator role.

## Input theming

Single-line editable inputs inherit the [input theme variables](../../../../docs/spec-coverage-html.md#elements--forms)
from their host or an ancestor. `Input::render` selects the field border
and text color variables according to focus and placeholder state. The
scene builder reads the text span's computed `caret-color` so theme
changes apply while the caret is visible. An empty blurred input with no
placeholder or hint keeps the value span empty in the DOM but gives it
`display: inline-block; height: 1.2em` as an inline-block strut, preserving
the line box and host height instead of collapsing to zero. See
`crates/widgets/tests/input.rs::blurred_empty_input_keeps_line_height_without_placeholder`.

## Password inputs

In `crates/widgets/src/text.rs`, `Input::render` masks the display after
applying IME preedit. One bullet per Rust `char` keeps shadow text offsets
aligned with caret and selection offsets. The host `value` remains available
to application code and forms. `Input::on_key` blocks copy and cut because
these shortcuts read the host value directly.

## Typed inputs

`register_input` selects the widget at mount. Text-like fields share
`Input` and use `input_types.rs` for value normalization. During editing,
`Input::draft` preserves incomplete input such as a partial date while
the host attribute holds the sanitized value used by forms. Blur drops
the draft. Number and range share `Scale` for stepping.

`controls.rs` implements range and file widgets. Weber prefers built-in
dialogs for date, color, and file inputs. `picker.rs` reuses one modal
per window. The dialog keeps a provisional selection until confirmation,
then restores focus to the originating input. Activation is an engine
default action so app listeners can cancel it. A file input first emits
`file-request`; a confirmed selection from the built-in browser emits
`file-selected` with the selected path. Form data includes only the
basename, and reset clears it.
