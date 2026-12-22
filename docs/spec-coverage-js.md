# JavaScript / scripting spec coverage

**This engine does not implement JavaScript.** There is no JS parser,
JS runtime, `window.eval`, inline JS event handlers, `fetch`, or DOM
JavaScript API binding. What exists is the web *shape*, exposed to
**Rust** callers:

- `<script>` in compiled `.component.html` / `.document.html` is **Rust**
  source in this project (see `docs/spec-coverage.md` Component
  authoring), not JavaScript. Document `<script src=...>` sources are
  collected as `scripts_pending` and delivered to `register_script`
  names; `Component::script` registers a component-local script.
- `Window`, `Document`, `Event`, `MutationObserver`, custom events,
  focus, selection, form APIs, `emit_custom`, `add_event_listener`, and
  `remove_event_listener` are Rust methods, not JS globals.
- `on:event={handler}` in templates names a generated Rust method;
  custom events are `Event::Custom`.

## Done (Rust equivalents)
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
text widgets select the word around their caret. A third press selects
the visual line in document text. Rust callers can read and modify the
document selection through `get_selection()` and `Document::create_range`.

**Missing:**
- `stopImmediatePropagation()`.
- Pointer capture (`setPointerCapture`), touch-action, hover
  enter/leave chain tracking (embedder fires move only).

Desktop IME maps native preedit and commit to composition events.
The built-in text widgets apply commit as an `InsertCompositionText` edit.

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
## Navigation, storage, networking, scripting

**Missing by design:** no JS engine; no fetch/URL loading (documents
come from strings or embedder-provided HTML); no history/routing; no
storage/cookies; no workers. Modules are the scripting model. The
clipboard is embedder-owned too: the engine and widgets see a
`Clipboard` trait (`ui::clipboard`), with an in-memory default and an
arboard-backed OS adapter behind the `clipboard` feature.
