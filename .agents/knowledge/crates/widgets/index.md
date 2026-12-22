# Widgets

## Input theming

Single-line editable inputs inherit the [input theme variables](../../../../docs/spec-coverage-html.md#elements--forms)
from their host or an ancestor. `Input::render` selects the field border
and text color variables according to focus and placeholder state. The
scene builder reads the text span's computed `caret-color` so theme
changes apply while the caret is visible.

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

`controls.rs` implements range and file widgets. File activation emits
`file-request` for the embedder. Call `widgets::set_file_name` after a
selection and keep the file handle in the app. The string-based form
data carries only the basename. Form reset clears the selection.
