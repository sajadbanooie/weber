# Testing Infrastructure

## Overview

Weber's testing strategy combines **unit-level DOM/event tests** (virtual clock, headless pixel assertions) with **end-to-end app tests** (boot, persistence, user interactions). The framework is designed to be entirely self-contained — no external browsers, no JS engine, no network — all tests run against the real Rust-rendered scene.

Tests are distributed across workspace crates and the two example apps (demo, notes). The key testing primitives live in `crates/ui/tests/`, `crates/paint-wgpu/tests/`, and the example test directories.

## Test Primitives

### 1. `Window::from_html()` — Unit-Level Tests

**Location**: `crates/ui/src/window.rs`

**Pattern**: Construct a window from a snippet of HTML, then drive events and assert on the DOM or scene.

```rust
fn log_window() -> (Window, Rc<RefCell<Vec<String>>>) {
    let window = Window::from_html("<p>timers</p>");
    (window, Rc::new(RefCell::new(Vec::new())))
}
```

**Common patterns in `crates/ui/tests/`**:

| Test file | What it tests |
|---|---|
| `timers.rs` | `set_timeout`/`set_interval`/`clear_timer` deadline ordering; virtual clock `advance_time` |
| `flexgrid.rs` | Flexbox and grid layout with taffy |
| `transforms.rs` | Affine transform application and hit-testing |
| `gradient.rs` | Gradient rendering and painting |
| `inline.rs` | Inline text flow and baseline alignment |
| `pseudo.rs` | Pseudo-class state matching (:hover, :focus, etc.) |
| `sticky.rs` | `position: sticky` on both axes, containing blocks and hit testing |
| `scrollintoview.rs` | `scroll-into-view` behavior |
| `dblclick.rs` | Double-click synthesis (4px within 500ms) |
| `slots.rs` | Shadow DOM slot content projection |
| `clipboard.rs` | Clipboard API (in-memory default + OS adapter) |

**Typical test structure**:

```rust
#[test]
fn timeout_fires_at_its_deadline_not_before() {
    let (mut window, log) = log_window();
    window.set_timeout(push(&log, "fired"), 100 * MS);
    window.advance_time(50 * MS);
    window.pump();        // not before the deadline
    assert!(log.borrow().is_empty());
    window.advance_time(50 * MS);
    window.pump();        // now it fires
    assert_eq!(&*log.borrow(), &["fired"]);
}
```

### 2. Headless GPU Tests

**Pattern**: Build a scene, present it via `WgpuBackend::new_headless()`, read pixels, and assert exact colors.

**Location**: `crates/paint-wgpu/tests/`:
- `offscreen.rs` — headless test scaffolding
- `gradient.rs` — gradient pixel assertions
- `font_face.rs` — font face registration + rendering with bundled fonts
- `shaping.rs` — text shaping test
- `inset_shadow.rs` — inset shadow rendering

**Test scaffolding** (`offscreen.rs` excerpt pattern):

```rust
fn render(window: &mut ui::Window) -> Vec<u8> {
    window.pump();
    let scene = window.scene().clone();
    let mut backend = paint_wgpu::WgpuBackend::new_headless(W, H);
    backend.set_scale_factor(1.0);
    backend.present(&scene);
    backend.read_pixels()
}

fn at(px: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * W + x) * 4) as usize;
    [px[i], px[i + 1], px[i + 2], px[i + 3]]
}
```

**Typical assertion pattern**:

```rust
// The topbar band is the brand blue; the body outside the app is the default page white.
assert_eq!(at(&px, 600, 24), [43, 58, 103, 255], "topbar #2b3a67");
assert_eq!(at(&px, 2, 2), [255, 255, 255, 255], "page background");
```

### 3. Virtual Clock & Event Loop

**Core API** (on `Window`):

| Method | Purpose |
|---|---|
| `advance_time(Delta)` | Move virtual clock forward; drives timers and microtasks deterministically |
| `pump()` | Drain one full event task: process queued events, run microtasks after, then return |
| `set_timeout(cb, ms)` | Schedule a task to fire after `ms` milliseconds (clamped to 4ms min if nested > 5 deep) |
| `set_interval(cb, ms)` | Repeating task; re-arms from scheduled deadline (no drift) |
| `clear_timer(id)` | Cancel a scheduled timer |
| `request_animation_frame(cb)` | Schedule RAF callback; runs before scene build with frame timestamp |
| `queue_microtask(cb)` | Callback drained after each task and before the next one |

**Execution model** (per spec's HTML §8.1 event loop):

```
1. Queue a task (event or timer callback)
2. Drain the task: execute its callback
3. Run a microtask checkpoint: drain all microtasks queued outside a task
4. Run due timers in deadline order (each a task, with its own microtask checkpoint)
5. Bounded fixed point: stop when next deadline exceeds a bounded point
```

**Key behaviors**:
- Timeouts nested > 5 levels deep clamp to a 4ms minimum
- Intervals re-arm from their scheduled deadline (no drift)
- RAF callbacks run before the scene build with the frame timestamp; one RAF callback runs the next frame
- Tests drive a virtual clock (`advance_time`); embedders get `next_deadline()` to sleep until the next timer is due (the demo wires it to winit's `ControlFlow::WaitUntil`/`StartCause::ResumeTimeReached`)
- Text-field carets blink on a 500ms interval while focused

### 4. Inkwell Notes Tests — End-to-End

**Location**: `examples/notes/tests/`

These are full-app tests that boot the Inkwell notes application and drive real user interactions.

Inkwell integration tests call `common::boot(path)`. The generated entry
point consumes a thread-local test path once per boot. This keeps parallel
tests independent of the working directory and the user's `INKWELL_STORE`.
Production seeds only missing notebooks. A failed load blocks writes for
the session. A failed save keeps edits in memory for Ctrl+S to retry.

**Test functions** cover:
- Boot + entry point ran
- Editing: typing, selection, clipboard (Ctrl+C/X/Ctrl+V)
- Autosave on timer debounce
- Sidebar: search filters, sort reorders, Activity chart
- Theme toggle (light/dark repaint)
- Shortcuts dialog
- Persistence: notebook survives restarts via JSON on disk

The release smoke test in `examples/notes/tests/app.rs` opens a fresh
notebook, creates a note through the UI, types its title and body, and
advances the virtual clock through autosave. It drops the first window
and boots again against the same temporary store to verify both fields.
Run it with `cargo test --release -p notes --test app release_smoke_creates_edits_and_reopens_a_note`.

**Test pattern** (from `render.rs`):

```rust
#[test]
fn renders_pixels_in_both_themes() {
    let mut window = window();
    window.set_viewport(W as f32, H as f32);
    let px = render(&mut window);

    // Topbar brand blue vs page white
    assert_eq!(at(&px, 600, 24), [43, 58, 103, 255], "topbar #2b3a67");
    assert_eq!(at(&px, 2, 2), [255, 255, 255, 255], "page background");

    // Editor card white, sidebar gray
    assert_eq!(at(&px, 600, 400), [255, 255, 255, 255], "editor card");
    assert_eq!(at(&px, 30, 660), [247, 248, 250, 255], "sidebar #f7f8fa");

    // Switch to dark theme via click
    click_exact(&mut window, "dark");
    let px = render(&mut window);
    // Dark theme elements repaint...
}
```

**`click_exact` helper** (from `render.rs`):

```rust
fn click_exact(window: &mut ui::Window, needle: &str) {
    let layout = window.document().layout_tree((W as f32, H as f32)).clone();
    fn find(lb: &ui::layout::LayoutBox, needle: &str, out: &mut Option<ui::layout::LayoutBox>) {
        if out.is_none() && lb.text.as_ref().is_some_and(|t| t.content == needle) {
            *out = Some(lb.clone());
        }
        for c in &lb.children {
            if out.is_none() { find(c, needle, out); }
        }
    }
    let mut hit = None;
    find(&layout, needle, &mut hit);
    let b = hit.unwrap_or_else(|| panic!("no layout box {needle:?}"));
    let point = (b.x + 4.0, b.y + b.height / 2.0);
    let target = window.hit_test(point).unwrap();
    let data = |buttons: u16| ui::MouseData {
        target: Some(target),
        x: point.0, y: point.1,
        button: ui::MouseButton::Left,
        buttons,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    };
    for ev in [
        ui::Event::MouseDown(data(1)),
        ui::Event::MouseUp(data(0)),
        ui::Event::Click(data(0)),
    ] {
        window.dispatch(ev);
        window.pump();
    }
}
```

## Test Organization

### Layout Studio

`cargo run -p features --bin layout-showcase` opens a five-slide desktop layout
demo. `cargo test -p features --bin layout-showcase` uses the same
`examples/features/layout-showcase.html` in a headless window to check slide
navigation, wide and narrow geometry, and batched live split-pane reflow.
The wgpu test samples solid tiles, gutters, clipped edges, and split panes away
from text and antialiased edges so it can check rendering across machines with
different fonts. The narrow split pane also compares the resized frame
with a full layout at both drag limits.

### By Crate

| Crate | Test Files | Focus |
|---|---|---|
| `crates/ui/tests/` | `pseudo.rs`, `sticky.rs`, `clipboard.rs`, `scrollintoview.rs`, `dblclick.rs`, `slots.rs`, `flexgrid.rs`, `transforms.rs`, `gradient.rs`, `inline.rs`, `timers.rs` | Unit-level DOM/event/spec tests |
| `crates/paint-wgpu/tests/` | `offscreen.rs`, `gradient.rs`, `font_face.rs`, `shaping.rs`, `inset_shadow.rs` | Headless GPU pixel assertions |
| `crates/style-stylo/tests/` | `pseudo_styles.rs`, `custom_props.rs`, `kf.rs`, `font_face.rs` | CSS cascade/pseudo-class/styling |
| `crates/style-core/tests/` | `gradient.rs` | Style value parsing/validation |
| `crates/compiler/tests/` | Component compilation backends (engine/code/macro) |
| `crates/layout/tests/` | Layout algorithm correctness |
| `crates/widgets/tests/` | Widget suite (button, choice, text, nav, disclosure) |
| `crates/dom/tests/` | DOM mutation surface basics |
| `crates/ui-event/tests/` | Event system tests |

### By App

| App | Test Files | Focus |
|---|---|---|
| `examples/demo/tests/` | `boot.rs`, `hello_handler.rs`, `click_crash.rs`, `tabs_click.rs` | Boot flow, component handling, event dispatch, crash recovery |
| `examples/notes/tests/` | `app.rs`, `persist.rs`, `profile.rs`, `render.rs` | End-to-end: editing, autosave, persistence, theming, sidebar interactions |
| `examples/features/tests/` | `binding.rs`, `dialog_resize.rs`, `inert.rs`, `modal.rs`, `pseudo.rs`, `remove.rs`, `remove_attr.rs` | Feature-specific tests |

### Test Runner

All tests are regular Rust tests (`#[test]`) run via `cargo test -p <crate>`. The example apps can be run with:

```bash
cargo run -p demo    # kitchen-sink demo
cargo run -p notes   # Inkwell notes app
```

## Known Issues & Gotchas

### 1. Font fixtures and CI

The inline and pipeline tests register both Weber Fixture faces with
`common::fixture_fonts()` on the shaping thread. The layout and GPU
font-face tests reuse the licensed subsets in `tests/fonts/`.
GitHub Actions runs `cargo test --workspace --no-fail-fast` on Ubuntu
with Mesa Vulkan for offscreen rendering and system fonts for fallback.

### 2. Debug vs Release

- Debug builds of cosmic-text are **dramatically slower** than release
- For day-to-day dev: stay responsive; ship with `--release`
- Tests should run in both configurations, but debug may be noticeably slower

### 3. Headless GPU Test Dependencies

- Headless tests require a wgpu-compatible GPU available to the test runner
- If no GPU is available, tests are skipped or run with software rendering (Mesa llvmpipe)
- The `paint-wgpu` crate's `WgpuBackend::new_headless()` works without a display (offscreen surface)

### 4. Test Isolation (Inkwell notes)

Keep the temporary directory returned by `boot_isolated()` alive for the
test. Pass its path to `boot_app(dir.path())` to reopen the same notebook.

### 5. Virtual Clock Determinism

- `advance_time` drives timers deterministically
- But `pump()` must be called after each `advance_time` to drain tasks/microtasks
- Microtasks are drained after each task and before returning to the event loop
- RAF callbacks run before the scene build with the frame timestamp

## Guidelines for Adding Tests

### When Writing a New Test

1. **Identify the testing layer**:
   - **Unit-level**: `Window::from_html()` + `pump()` + `advance_time()` + DOM assertions or scene pixel readback
   - **Headless GPU**: `WgpuBackend::new_headless()` + `present(&scene)` + `read_pixels()` + color assertions
   - **End-to-end**: boot the app via generated module; drive interactions; assert pixels or DOM state

2. **Choose the right test file**:
   - Add to `crates/ui/tests/` for DOM/event/spec conformity
   - Add to `crates/paint-wgpu/tests/` for GPU pixel assertions
   - Add to example test dirs for app-level workflows

3. **Follow existing patterns**:
   - Use `log_window()` / `push()` for timer tests
   - Use `render()` + `at()` for pixel assertions
   - Use `click_exact()` helper for mouse click tests
   - Use `boot_isolated()` + `tempfile::TempDir` for Inkwell notes tests

4. **Update spec coverage** (docs/spec-coverage.md / focused splits) if the test covers a previously undocumented area

### When Running Tests

```bash
# Run all unit tests in a crate
cargo test -p ui

# Run all headless GPU tests
cargo test -p paint-wgpu

# Run a specific test
cargo test -p ui::tests::timers::timeout_fires_at_its_deadline_not_before

# Run the demo app
cargo run -p demo

# Run the notes app tests
cargo test -p notes
```

### When Debugging Test Failures

1. **Is the issue in event timing?** → Check if `pump()` is called after `advance_time`; verify microtasks are drained
2. **Is the pixel assertion failing?** → Compare with the expected color; check if the test runs in debug (slower shaping) vs release; verify headless GPU is available
3. **Is the Inkwell test failing?** → Check the temporary notebook path and lifetime.
4. **Is the test flaky (font-related)?** → Register the fixture fonts before layout.
5. **Is the test hanging?** → Check for infinite loops in test code; verify RAF callbacks aren't re-registering indefinitely; check for deadlocks in mutex usage

## Related Documents in This Knowledge Base

- `.agents/knowledge/architecture/crate-dependencies.md` — test crates and their place in the dependency graph
- `.agents/knowledge/architecture/dirty-model.md` — how `mark_repaint` ties into scene rebuild for GPU tests
- `.agents/knowledge/architecture/event-system.md` — event dispatch testing, `window.dispatch()`, `pump()`, default actions
- `docs/spec-coverage.md` — performance notes on the three-tier dirty model (line 883-891)
- `docs/spec-coverage-css.md` — CSS spec coverage status, relevant for style-related tests
- `docs/spec-coverage-html.md` — HTML spec coverage, relevant for DOM mutation tests
- `docs/spec-coverage-js.md` — JavaScript/scripting coverage (by design: no JS engine, but Rust equivalents exist)
- `TODO.md` — "Better diagnostics (M)" and "Stable embedder facade (S/M)" and "First-class test harness (S/M)" items
- `inkwell-notes.json` — persistence data format used by notes tests

---

## Quick Agent Reference

### When Writing a Timer Test

```rust
fn log_window() -> (Window, Rc<RefCell<Vec<String>>>) {
    let window = Window::from_html("<p>timers</p>");
    (window, Rc::new(RefCell::new(Vec::new())))
}

fn push(log: &Rc<RefCell<Vec<String>>>, s: &str) -> impl FnMut(&mut Window) + 'static {
    let log = log.clone();
    let s = s.to_string();
    move |_| log.borrow_mut().push(s.clone())
}

#[test]
fn timeout_fires_at_its_deadline_not_before() {
    let (mut window, log) = log_window();
    window.set_timeout(push(&log, "fired"), 100 * MS);
    window.advance_time(50 * MS);
    window.pump();
    assert!(log.borrow().is_empty(), "not before the deadline");
    window.advance_time(50 * MS);
    window.pump();
    assert_eq!(&*log.borrow(), &["fired"]);
}
```

### When Writing a Headless GPU Test

```rust
use ui::paint::PaintBackend;
const W: u32 = 1000;
const H: u32 = 700;

fn render(window: &mut ui::Window) -> Vec<u8> {
    window.pump();
    let scene = window.scene().clone();
    let mut backend = paint_wgpu::WgpuBackend::new_headless(W, H);
    backend.set_scale_factor(1.0);
    backend.present(&scene);
    backend.read_pixels()
}

fn at(px: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * W + x) * 4) as usize;
    [px[i], px[i + 1], px[i + 2], px[i + 3]]
}

#[test]
fn gradients_render_correctly() {
    let mut window = window_from_html("<style>body{background: linear-gradient(to right, red, blue)</style></p>");
    let px = render(&mut window);
    assert_eq!(at(&px, 500, 300), [255, 0, 0, 255], "left side should be red");
    assert_eq!(at(&px, 0, 300), [0, 0, 255, 255], "right side should be blue");
}
```

### When Writing an Inkwell Notes Test

```rust
#[test]
fn editing_typing_works() {
    let (mut window, _guard) = boot_isolated();
    // Type text, assert it appears in DOM
    // Use window.dispatch(Event::Input(...)) or keyboard input
    // Advance virtual clock to trigger autosave
    // Assert persistence via JSON file
}
```

### When Running Tests

```bash
# Run all UI unit tests
cargo test -p ui

# Run all paint-wgpu headless tests
cargo test -p paint-wgpu

# Run a single test by name
cargo test -p ui -- inline::text_flows

# Run the demo with features
cargo run -p demo

# Run notes tests
cargo test -p notes
```

---

This document gives agents a complete picture of Weber's testing strategy — from unit-level DOM/event tests through headless GPU pixel assertions to end-to-end app tests — with concrete patterns, known gotchas, and guidance for adding new tests.
