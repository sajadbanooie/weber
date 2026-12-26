# Event System

## Overview

Weber's event system implements the **UI Events specification** plus relevant parts of Pointer Events, Mouse Events, Keyboard Events, Focus Events, and Drag & Drop. Events flow through the document tree with a **capture phase** (root → target), **target phase**, and **bubble phase** (target → root), with per-depth retargeting at shadow DOM boundaries.

The system is designed to be **spec-compatible** with web browser event behavior while running entirely in Rust. All ~51 event types have correct `bubbles()` and `composed()` defaults per the spec.

## Event Enum

### Location

`crates/ui-event/src/lib.rs` (lines 16-730 approximately)

### Event Families

| Family | Variants (selected) |
|---|---|
| **MouseEvent** | `Click`, `AuxClick`, `DblClick`, `MouseDown`, `MouseUp`, `MouseMove`, `MouseEnter`, `MouseLeave`, `MouseOver`, `MouseOut`, `ContextMenu` |
| **WheelEvent** | `Wheel` |
| **KeyboardEvent** | `KeyDown`, `KeyUp`, `KeyPress` (deprecated) |
| **FocusEvent** | `Focus`, `Blur`, `FocusIn`, `FocusOut` |
| **PointerEvent** | `PointerDown`, `PointerUp`, `PointerMove`, `PointerEnter`, `PointerLeave`, `PointerOver`, `PointerOut`, `PointerCancel`, `PointerCapture`, `PointerLostCapture` |
| **TouchEvent** | `TouchStart`, `TouchMove`, `TouchEnd`, `TouchCancel` |
| **InputEvent** | `BeforeInput`, `Input` |
| **CompositionEvent** | `CompositionStart`, `CompositionUpdate`, `CompositionEnd` |
| **ClipboardEvent** | `Cut`, `Copy`, `Paste` |
| **FormEvent** | `Submit`, `Reset` |
| **DragEvent** | `DragStart`, `Drag`, `DragEnd`, `DragEnter`, `DragOver`, `DragLeave`, `Drop` |
| **Shadow DOM** | `SlotChange` (targeted at slot, composed and bubbles in Weber) |
| **CSS Animations/Transitions** | `AnimationStart`, `AnimationEnd`, `AnimationIteration`, `TransitionStart`, `TransitionEnd`, `TransitionIteration`, `TransitionCancel` |
| **UIEvent** | `Resize`, `Scroll`, `Select` |
| **Custom** | `Custom { name, target, composed, detail }` |

### Key Event Properties (on `Event`)

```rust
pub fn bubbles(&self) -> bool { /* spec-correct per variant */ }
pub fn composed(&self) -> bool { /* true for composed events, false for non-composed */ }
pub fn target(&self) -> Option<NodeId> { /* the event's current target */ }
pub fn retargeted(&self, new_target: NodeId) -> Event { /* retarget to new node */ }
pub fn stop_propagation(&mut self) { /* stop capture/bubble after current depth */ }
pub fn stop_immediate_propagation(&mut self) { /* stop remaining listeners at current depth */ }
pub fn prevent_default(&mut self) { /* cancel default action if applicable */ }
pub fn default_prevented(&self) -> bool { /* whether prevent_default was called */ }
```

## Event Propagation Model

### Three Phases

```
1. CAPTURE PHASE: root → target
   - Dispatches from ancestor to target (but NOT including target itself)
   - Listeners registered with { capture: true } fire during this phase
   - Per-depth retargeting at shadow boundaries

2. TARGET PHASE: target
   - Dispatches to the target node itself
   - Both capture-registered and bubble-registered listeners fire
   - Retargeting based on event type and shadow boundaries

3. BUBBLE PHASE: target → root
   - Dispatches from target's ancestors back to document root
   - Default phase for most events
   - Retargeting at shadow boundaries
```

### Retargeting at Shadow Boundaries

- **Composed events** (`composed(): true`): target is retargeted at each shadow boundary. The innermost component sees the true target; outer levels see the entry node of their own tree.
- **Non-composed events**: target stays within the light DOM; shadow tree content is excluded.
- **`MouseEnter`/`MouseLeave`**: fire on the full entered/left chain (not just direct parent/child). `related_target` is set to the node being entered/left.
- **`PointerEnter`/`PointerLeave`**: similar chain tracking with `related_target`.
- **Structural events** — Weber sends `SlotChange` to the slot. The event bubbles and crosses the shadow boundary.

### Live slot assignment

`dom::Document::assigned_slot(host, child)` and `assigned_nodes(slot)` use the first matching slot in shadow tree order. Named or unnamed duplicates show fallback. Layout and Tab navigation use `projected_children`, which returns fallback children only when assignment is empty. The DOM parent stays unchanged, preserving selector scope and listener identity.

`composed_parent` follows an assigned child through its slot. Event paths use this at each ancestor, so a click inside a projected subtree enters the correct slot even after reassignment. DOM membership and component ownership still follow the original tree.

`Window::pump` checks ordered lists of assigned IDs after structural or slot-name mutations. A populated slot receives an initial notification. Delivery is coalesced per slot per pump, and changing text inside an assigned element does not change its assignment. See `crates/ui/tests/slots.rs` for the runtime cases.

### Listener Registration

```rust
pub struct ListenerOpts {
    pub capture: bool,     // fire during capture phase (default: false)
    pub once: bool,      // remove after first fire (default: false)
    pub passive: bool,   // { defaultPrevented() } is always true (default: false)
}

pub fn add_event_listener(&mut self, node: NodeId, types: &[&str], opts: ListenerOpts, handler: impl FnMut(&mut Window, &Event) + 'static)

pub fn add_event_listener_opts(&mut self, node: NodeId, types: &[&str], opts: EventDispatch, handler: impl FnMut(&mut Window, &Event) + 'static)

pub fn remove_event_listener(&mut self, id: ListenerId) { /* remove a specific listener */ }
```

### `EventDispatch` struct

Holds the propagation control methods per listener:

```rust
pub struct EventDispatch {
    pub fn stop_propagation(&mut self) -> /* stop capture/bubble after this depth */;
    pub fn stop_immediate_propagation(&mut self) -> /* stop remaining listeners at this depth */;
    pub fn propagation_stopped(&self) -> bool;
    pub fn immediate_stopped(&self) -> bool;
    pub fn prevent_default(&mut self) -> /* cancel default action */;
    pub fn default_prevented(&self) -> bool;
    pub fn target(&self) -> Option<NodeId>; /* current event target */
    pub fn default_target(&self) -> Option<NodeId>; /* the event's original target */
}
```

## Default Actions

Certain events have **default actions** that run after event delivery. These can be canceled by calling `prevent_default()` during the event's propagation.

| Event | Default Action | Canceled by |
|---|---|---|
| **MouseDown** (on focusable element) | Focus the hit element's nearest focusable-or-scrollable ancestor | `prevent_default()` |
| **Tab navigation** | Walk focus order through shadow roots and assigned slots, with wraparound | `prevent_default()` (keeps focus in order) |
| **Wheel** | Scroll the nearest clipping ancestor, or page when nothing clips | `prevent_default()` |
| **DblClick** | Synthesized after two presses within 4px and 500ms; default action is word selection on text widgets | `prevent_default()` |
| **Resize** | **NOT a default action** — viewport adoption is the source of truth; the event is a non-cancelable notification | N/A |
| **Submit** (form) | No navigation or network — default action is a no-op; apps consume the event | `prevent_default()` (though it's a no-op by design) |
| **Reset** (form) | Controls return to mount-time defaults unless prevented | `prevent_default()` |
| **Click** | Same-target press+release → `Click`; other buttons → `AuxClick` | `prevent_default()` |

**Spec order**: Default actions run **after** event delivery and are canceled by `prevent_default`. The documented exception is `Event::Resize`, which cannot be prevented (it's a notification, not a cancelable action).

### Example: MouseDown Default Action

```rust
// In the window event pump/delivery:
1. Dispatch MouseDown event
2. Run default action: focus the hit element's nearest focusable ancestor
3. If prevent_default() was called during step 1, skip step 2
4. Continue with bubble phase
```

## Component Event Reception

### `Component::on_event`

Components receive their host's events **per-element by design**, delivered **before** listeners are fired:

```rust
pub trait Component: 'static {
    fn on_event(&mut self, _window: &mut Window, _event: &Event) {}
    // ...
}
```

- The innermost component (closest to the true target) sees the event first
- Outer levels see the target retargeted to their inner host
- This is separate from the normal listener dispatch model
- Components can also listen via `window.add_event_listener()` on shadow nodes

### Event Flow with Components

```
[document root]
    │
    ├── [capture phase] → retargeted at each shadow boundary
    │
    ├── [target] = event's true target (may be inside a component's shadow tree)
    │
    │   └── [component::on_event] — innermost component sees true target
    │        │
    │        └── [bubble phase] → retargeted outward
    │
    └── [listeners] — fire for events whose propagation path passes their node
```

### Custom Events (`emit_custom`)

Custom events cross the component boundary:

```
1. Dispatched on the host element
2. The innermost component sees it first (via on_event)
3. It continues into the tree that contains the host (the component's outward channel)
4. Listeners on ancestors/descendants in the light DOM can also receive it
```

Custom events have `composed: true` by default, allowing them to cross shadow boundaries.

## Mouse capture for control drags

An enabled range requests left-button mouse capture on its host through
`Window::set_mouse_capture`. The desktop mapper uses
`Window::mouse_capture_target` to skip hit-testing captured cursor moves.
`Window` also resolves capture in event delivery order, before updating
hover and building the propagation path. This handles embedders that
queue the press, moves, and release together. The original coordinates
and button state reach the range, which maps each sample onto its live
track and clamps the value at the ends.

The captured host anchors the hover path. A left release goes to the
owner while capture is active. The shell hit-tests the release position
once and compares that physical target with the same button's press
target for click synthesis. After mouse-up delivery, `Window` releases
capture and uses the physical target to restore hover. Pointer
cancellation and platform focus loss cancel the drag. The range releases
capture on blur and when disabled, and `Window` drops capture for
disconnected targets.

Platform cancellation sends a mouse `PointerCancel` to the capture owner.
The splitter uses it to discard a retained divider preview when the
window loses platform focus.

## Desktop IME and accessibility

The winit mapper associates preedit with the focused target and
converts the native UTF-8 byte range into character offsets on
`CompositionData`. The built-in text widgets render the provisional
text and caret over the selected range. Only commit changes the host
value and emits an `InsertCompositionText` edit. Losing focus clears
the preview.

The desktop shell's AccessKit adapter translates visible DOM and
layout nodes into an accessibility tree. DOM node IDs are stable
accessibility IDs. Focus and click requests use Weber's existing
focus and event APIs. Platform dependencies stay in `app`'s `run`
feature.

## Known Gaps / Missing Features

| Feature | Status |
|---|---|
| `stopImmediatePropagation()` | Listed as **missing** in spec-coverage docs; may have partial impl in code — check `EventDispatch` |
| **Passive listener option** | Listed as **missing** — `passive: true` in `ListenerOpts` may not be fully enforced |
| **Pointer capture** (`setPointerCapture`, `releasePointerCapture`, `hasPointerCapture`) | Partially implemented: `Window::set_pointer_capture()`, `release_pointer_capture()`, `has_pointer_capture()` exist; auto-release on `PointerUp`/`PointerCapture`/`PointerLostCapture` events emitted |
| **Touch-action** | Not wired — embedder fires move only |
| **Hover enter/leave chain tracking** | `Window` synthesizes mouse and pointer boundary events when the hover path changes. |
| **`CompositionEvent` default actions** | May have gaps — check spec-coverage docs |
| **Drag Data MIME types** | Other MIME types beyond plain text are a documented gap |

## Event Construction

### Common Patterns

```rust
// Mouse click
window.dispatch(Event::Click(MouseData {
    target: Some(node),
    x: 100.0,
    y: 200.0,
    button: MouseButton::Left,
    buttons: 1,
    modifiers: Modifiers::NONE,
    detail: 1,
    related_target: None,
}));

// Focus
window.dispatch(Event::Focus(FocusData {
    target: node,
    related: None,
}));

// Custom component event
window.dispatch(Event::Custom {
    name: "my-action".to_string(),
    target: host_node,
    composed: true,
    detail: Some("some-data".to_string()),
});
```

### `Event::retargeted()`

```rust
fn retargeted(&self, new_target: NodeId) -> Event {
    // Creates a copy of this event with a new target node
    // Useful for routing events across shadow boundaries
}
```

## Headless Testing

Events can be dispatched and driven in headless mode:

```rust
// From the test infrastructure:
window.dispatch(Event::Click(data));
window.pump();       // process the event task
window.advance_time(Duration); // virtual clock
// assert DOM changed, or render scene and read pixels
```

The virtual clock (`advance_time`) drives timers deterministically, and `pump()` drains the event queue including microtasks after each task.

## Related Documents in This Knowledge Base

- `.agents/knowledge/architecture/crate-dependencies.md` — event system is in `ui-event`, consumed by `ui` and `widgets`
- `.agents/knowledge/architecture/paint-backend-abstraction.md` — `mark_repaint` tier ties into scene rebuild after events
- `.agents/knowledge/architecture/dirty-model.md` — event-driven state changes (hover, focus) take the restyle tier
- `docs/spec-coverage.md` — event-related gaps: no `stopImmediatePropagation()`, no pointer capture, passive listener option
- `docs/spec-coverage-js.md` — event system section (no JS engine, but Rust equivalents exist)
- `docs/spec-coverage-html.md` — event propagation, focus, forms sections

---

## Quick Agent Reference

### When Adding a New Event Type

1. **Add to `Event` enum** in `crates/ui-event/src/lib.rs` — follow the naming pattern and include all spec fields
2. **Set `bubbles()` and `composed()` defaults** — use the `impl Event` block matching the variant
3. **Decide default action** — if any; document whether `prevent_default()` cancels it
4. **Test propagation** — verify capture → target → bubble phases work, including shadow boundary retargeting
5. **Update spec-coverage docs** — mark the new event as Done/Partial/Missing per the project's coverage model

### When Debugging Event Flow

1. **Is the event not firing?** → Check `bubbles()` and `composed()` values; verify the event's propagation path passes the listener's node
2. **Is it not reaching a shadow DOM?** → Check if `composed()` is `true`; non-composed events don't cross shadow boundaries
3. **Are default actions running unexpectedly?** → Verify `prevent_default()` is being called (or not) at the right point in propagation
4. **Is retargeting wrong?** → Check `retargeted()` usage and shadow boundary handling in the dispatch code
5. **Is `stop_propagation()` not working?** → Verify it's being called on the `EventDispatch`, not just the `Event` itself

### When Implementing Component Events

1. **Use `on_event`** for per-element handling inside components
2. **Use `add_event_listener`** for external listeners on shadow or light DOM nodes
3. **Dispatch custom events** via `window.dispatch(Event::Custom { ... })` for component outward channel
4. **Remember the propagation order**: component `on_event` fires first, then listeners, then default actions
5. **Use `retargeted()`** when you need to route an event across a shadow boundary

### When Testing Events

1. **Use `window.dispatch(Event::...)`** followed by `window.pump()` to process the event
2. **Use `window.advance_time(Duration)`** for timer-driven events
3. **Assert DOM changes** via `window.document().by_id()`, `window.document().text()`, or scene pixel readback
4. **Test both capture and bubble phases** by registering listeners with `{ capture: true }` and `{ capture: false }`
5. **Test shadow boundary retargeting** by having events originate in a shadow tree and checking if light DOM listeners fire
