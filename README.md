# weber

A Rust-native UI framework that implements the web platform — HTML,
CSS, DOM, events, and components — with **no JavaScript engine**.
Applications are ordinary Rust: the DOM is the view layer, Rust
closures are the scripting model, and the whole thing renders through
wgpu to a desktop window.

The goal is the familiarity of the web's document model with the
safety and single-binary deployment of Rust: you write a page in HTML,
style it with real CSS, and drive it from Rust — the framework parses,
cascades, lays out, paints, and dispatches events the way a browser
would, against the actual specs (WHATWG DOM/HTML, CSS cascade,
UI Events, HTML §8.1 event loop).

```text
page.html  ──►  DOM (html5ever)  ──►  style (Stylo)  ──►  layout (taffy + cosmic-text)
                                                          │
entry.rs   ──►  Window (events, focus, timers,          scene
                selection, components)                    │
                                                     paint-wgpu (wgpu)
```

## The crates

| Crate | Role |
|---|---|
| `dom` | The document tree: elements, text, shadow roots, attributes. |
| `style-core` | The shared computed-style vocabulary (colors, lengths, transforms). |
| `style-stylo` | The one `StyleEngine`: Servo's Stylo selector matching and cascade. |
| `layout` | Box layout: taffy for flex/grid/block, cosmic-text for inline flow and shaping. |
| `paint` | The `Scene` vocabulary and `PaintBackend` trait — no GPU types. |
| `paint-wgpu` | The wgpu backend: SDF rects, cached glyph rasterization, images. |
| `ui` | The engine: `Document` + `Window` — events, focus, selection, scrolling, timers, components. |
| `widgets` | The HTML widget suite built on the public `ui` API (buttons, inputs, select, tabs, dialog…). |
| `template` + `compiler` + `macros` | Svelte-style `.component.html` authoring, three codegen backends. |
| `app` | The build.rs platform: generate a boot module and a winit/wgpu shell from a page, components, assets, and a Rust entry point. |

Two boundaries keep the design honest: `StyleEngine` (a different
cascade could plug in without touching layout/ui) and `PaintBackend`
(the scene is the entire vocabulary — vello could replace wgpu
without touching the engine).

## What works today

- **HTML** — full HTML5 parsing via html5ever, error recovery and all.
- **CSS** — cascade/specificity/`!important` via Stylo; box model,
  flexbox and grid (via taffy), inline flow with baseline alignment
  and `vertical-align`, text wrapping, positioning (relative/absolute/
  fixed, paint-order layering), transforms (2D, hit-test aware),
  transitions and keyframe animations, `box-shadow`/`text-shadow`,
  viewport units, `calc()`. State pseudo-classes (`:hover`, `:active`,
  `:focus`, `:focus-within`, `:checked`, …) match with spec
  ancestor semantics.
- **Visual foundations** — `background-image` with `linear-gradient`
  and `radial-gradient` (over `background-color`, under border/content,
  rounded-masked); generated content via `::before`/`::after` with
  `content` strings and `attr(name)`; rounded clipping of replaced
  content (`border-radius` masks `<img>`, `<svg>`, `<canvas>`, and
  `<iframe>` external surfaces); per-corner radii.
- **DOM** — mutation surface (`appendChild`, `insertBefore`, `remove`,
  `replaceChildren`, `textContent`, `cloneNode`, `classList`,
  `dataset`), `querySelector(All)`, `MutationObserver`.
- **Events** — ~51 typed events with capture/bubble, retargeting
  across shadow boundaries, default actions, `preventDefault`;
  clipboard (cut/copy/paste) through an embedder-owned `Clipboard`
  trait (OS-backed via a feature flag).
- **Interaction** — text selection with auto-scroll at container
  edges, caret machinery, scrolling containers with draggable
  scrollbars, keyboard scrolling, Tab focus order.
- **Widgets** — `<button>`, checkbox/radio, `<select>` with popup,
  single-line `<input>` and `<textarea>` (editing, selection,
  clipboard, caret blink), `<a>` navigation events, `<details>`,
  `<dialog>`, `<fieldset>`/`<legend>`, and a tab group
  (`<ui-tabs>`/`<ui-tab>`) demonstrating multi-tag component
  association.
- **Forms** — `<form>` submission and reset as Rust events:
  `Submit` carries a `FormData` entry list (no network or
  navigation), reset restores mount-time defaults, and Enter/buttons
  trigger implicit submission. `on:submit`/`on:reset` handlers work
  in components; `window.form_data`, `request_submit`, and
  `request_reset` are the programmatic API.
- **Media** — `<img>`, `<canvas>` with an app-registered 2D painter,
  `<svg>` rendered via resvg/tiny-skia with content-hash caching
  (re-rasterized only on real change).
- **Iframe surfaces** — `<iframe>` lays out as a replaced element
  (300×150 default, attribute/CSS sizing) whose content box is handed
  to an app-registered `IframeSurface`; the engine reports geometry,
  clip, transform, opacity, and visibility changes and emits a
  `paint::SurfaceItem` in paint order for a compositing backend
  (`window.iframe_layout`, `iframe_layouts`, `iframe_at`).
- **Platform** — timers (`setTimeout`/`setInterval`/`clearTimer`),
  `requestAnimationFrame`, microtasks — spec-ordered, with a virtual
  clock for tests; components with shadow DOM, scoped stylesheets,
  custom paint hooks, and custom events.
- **Testing** — a headless wgpu backend renders real windows
  offscreen with pixel readback, so tests assert actual pixels; the
  virtual clock drives timers deterministically.

For the precise list of what's missing (floats, pseudo-elements,
`@media`, `innerHTML`, …) see [`docs/spec-coverage.md`](docs/spec-coverage.md).
Focused per-area coverage: [`spec-coverage-css.md`](docs/spec-coverage-css.md),
[`spec-coverage-html.md`](docs/spec-coverage-html.md),
[`spec-coverage-js.md`](docs/spec-coverage-js.md).

## Writing an app

Start with [`examples/starter`](examples/starter), a complete desktop
app with a Cargo manifest, an HTML page, and one Rust event handler.
From the Weber checkout, run `cargo run -p weber-starter` and click
**Say hello** to update the page.

To start your own project, copy `examples/starter` outside the Weber
checkout, rename the package in its `Cargo.toml`, and point the four
dependency paths to the corresponding crates in your Weber checkout.
Run `cargo run` from the copied directory.

The **`app` crate's build.rs platform** connects the page, optional
components, and Rust entry point:

```rust
// build.rs
fn main() {
    app::Builder::new()
        .page("page.html")        // the first page, embedded
        .sources("components")    // .component.html files, compiled
        .entry("src/entry.rs")    // your Rust main(window)
        .os_clipboard()           // plug in the OS clipboard
        .shell()                  // generate run(): the winit/wgpu loop
        .title("my app")
        .generate();
}
```

```rust
// src/main.rs — zero boilerplate
include!(concat!(env!("OUT_DIR"), "/app.rs"));
fn main() { run(); }
```

```rust
// src/entry.rs — the app logic: listeners on the window
pub fn main(window: &mut ui::Window) {
    let button = window.document().by_id("save").unwrap();
    window.add_event_listener(button, |window, ev| {
        let ui::Event::Click(_) = &ev.event else { return };
        window.document().set_text(button, "saved!");
    });
}
```

The generated module provides `PAGE`, `boot(window)` (for embedders
with their own event loop), and `run()` (a complete shell: OS input
mapping, resize, repaint-on-demand, timer wake-ups).

### Components

`.component.html` files compile to shadow-DOM components with scoped
styles, Svelte-style reactivity, and Rust methods:

```html
<script>
count: u32 = 0;
fn bump(&mut self, window: &mut Window) { self.count += 1; }
</script>
<style> button { color: navy; } </style>
<button on:click={bump}>clicked {=self.count} times</button>
```

Reactive values (`{=expr}`, `bind:attr={expr}`, `class:name={expr}`,
`{#if}`/`{#each}`) re-evaluate per render; everything else evaluates
once at build. Components can also be registered directly in Rust,
including **custom-paint** components that draw their content box with
a 2D context and read their tag's text as input.

### Examples

- [`examples/cards`](examples/cards) — two instances of one component with
  typed attributes, named slots, CSS variables and parts. Run
  `cargo run -p weber-cards`.
- [`examples/demo`](examples/demo) — the kitchen sink: every widget,
  canvas, SVG, transforms, animations, tag groups.
- [Split-pane demo](examples/features/divider.html) — drag a retained
  divider and resize the panes on release. Run `cargo run -p features --bin divider`.
- [Weber Layout Studio](examples/features/layout-showcase.html) demonstrates grid,
  flexbox, text flow, clipping and a split pane with live reflow. Open it with
  `cargo run -p features --bin layout-showcase` and resize the window to see reflow.
  Run `cargo test -p features --bin layout-showcase` for the geometry and
  offscreen pixel checks.
- [`examples/notes`](examples/notes) — **Inkwell**, a complete notes
  app: dynamic list rendering, debounced autosave on timers, search
  and sort, tabs, a dialog, canvas charts, a custom-paint word meter,
  light/dark theming, and JSON persistence on disk (no sandbox — the
  app owns its files) — with end-to-end tests driving clicks,
  typing, and the virtual clock, plus a real-GPU pixel test.
- [`examples/greenhouse`](examples/greenhouse) — **Greenhouse**, an
  interactive climate simulator. Switch presets to see temperature and
  humidity approach their targets, or pause sampling to inspect the
  rolling history. Rust timers keep the readouts and the custom-painted
  chart in sync with the same simulation state.

Run with `cargo run -p demo`, `cargo run -p notes`, or
`cargo run -p greenhouse`.

## Performance notes

The engine is built for interactive frame rates: text shaping is
cached at both the layout and backend layers (hover/scroll repaints
reshape nothing), glyph bitmaps are rasterized once per glyph, and SVG
bitmaps are keyed by a hash of their serialized input so unrelated
style churn never re-rasterizes. Debug builds of cosmic-text are
dramatically slower than release — for day-to-day dev the framework
stays responsive, but ship with `--release`.

## Testing your app

The same harness the framework uses is available to apps: boot the
generated module in a test, drive events (`window.dispatch`,
`hit_test`), advance the virtual clock (`advance_time`), and assert
against the scene — or render offscreen and assert pixels:

```rust
include!(concat!(env!("OUT_DIR"), "/app.rs"));

#[test]
fn save_button_flips_its_label() {
    let mut window = window();
    window.pump();
    // ... dispatch a click, then assert the DOM changed.
}
```

See `examples/notes/tests/` for full patterns, including GPU pixel
readback via `paint_wgpu::WgpuBackend::new_headless`.

The Inkwell release smoke test uses a fresh temporary notebook, creates
and edits a note through the UI, advances the autosave timer, and opens
the app again to verify both fields. It runs without a desktop window.

```sh
cargo test --release -p notes --test app release_smoke_creates_edits_and_reopens_a_note
```
