# Crate Dependency & Build Structure

## Workspace Overview

Weber is a Rust workspace (edition 2024, resolver 2) with **17 crates** that implement a UI framework compiling HTML/CSS/DOM to wgpu-rendered windows. The workspace root is `/home/sajad/Projects/Weber/Cargo.toml`.

```
Cargo.toml members (in dependency order):
  crates/dom            → foundational: no deps beyond std
  crates/style-core     → depends only on dom
  crates/style-stylo    → the StyleEngine impl (uses style-core + dom)
  crates/layout         → taffy + cosmic-text (uses style-core)
  crates/paint          → Scene vocabulary + PaintBackend trait (uses style-core only)
  crates/paint-wgpu     → wgpu backend for Scene (uses paint + wgpu + pollster)
  crates/ui             → Window + Document engine (uses dom + style-stylo + layout + paint + all ui-* + template)
  crates/ui-event       → Event enum + typed payloads (standalone)
  crates/ui-form        → FormData, collect_form_data, submission (uses ui-event)
  crates/ui-iframe      → IframeLayout/Surface external surface (uses ui-event)
  crates/ui-svg         → SVG rendering via resvg/tiny-skia (uses ui-event)
  crates/ui-clipboard   → Clipboard trait + MemoryClipboard + os_clipboard (uses ui-event)
  crates/ui-winit       → WinitMapper: winit→web-event mapping (uses winit)
  crates/widgets        → HTML widget suite built on public ui API (uses dom + ui)
  crates/template       → Component file parser (parse_component) (standalone)
  crates/compiler       → Three backends: engine / code / macro (uses template)
  crates/macros         → Proc-macro: component_impl! (standalone)
  crates/app            → build.rs platform: Builder → boot module + run shell (uses compiler + ui[winit] + paint + paint-wgpu)
  examples/demo         → Kitchen-sink demo app
  examples/notes        → Inkwell notes app (end-to-end tests)
  examples/features     → Feature test app
  examples/starter      → Copyable desktop app with explicit path dependencies
```

## Core Dependency Direction Rules

### 1. `paint` is Intentionally Dependency-Free

The `paint` crate **must never** depend on GPU types (wgpu, glam, etc.). It defines:

- `Scene` — the entire render vocabulary (rects, images, text, surfaces, gradients) with a **global paint order** (`ORDER_RECT=0`, `IMAGE=1`, `TEXT=2`, `SURFACE=3`, `GRADIENT=4`)
- `PaintBackend` trait — the abstraction boundary; concrete backends (paint-wgpu today, vello tomorrow) implement it
- `TextItem`, `GradientItem`, `RectItem`, `ImageItem`, `SurfaceItem` — scene primitives

**Rationale**: This keeps the layout/UI layer GPU-agnostic. To switch from wgpu to vello, you only write `paint-vello` implementing the same trait; the `Scene` vocabulary and all above-layer code stay untouched.

> **Key constraint**: `paint` → never gains wgpu types. If you need GPU types, they live in `paint-wgpu` only.

### 2. `ui` is the Top Framework Layer

The `ui` crate sits at the framework boundary. Its dependencies are:

```
ui → dom (workspace)
ui → style-core (workspace)
ui → style-stylo (path)
ui → ui-event (workspace)
ui → ui-form (workspace)
ui → ui-iframe (workspace)
ui → ui-svg (workspace)
ui → ui-clipboard (workspace)
ui → layout (workspace)
ui → paint (workspace)
ui → template (workspace)
ui-winit (optional feature: dep:ui-winit)
clipboard (optional feature: dep:ui-clipboard/clipboard)
```

**What this means**:
- `ui` owns the `Window`, `Document`, event dispatch, focus/timers/selection/components
- It **does not** depend on wgpu or any renderer — that's `paint-wgpu`'s job
- `widgets` consume `ui`'s public API but never the reverse

### 3. `widgets` Consumes Only `ui` + `dom`

The widget suite is userland, not part of the engine:

```
widgets → dom (workspace)
widgets → ui (workspace)
```

All five planned widget sets (`button`, `choice`, `text`, `nav`, `disclosure`) are built on the public `ui` API. An app can copy this pattern or depend on the `widgets` crate for its own components.

### 4. `app` is the Build-RS Platform

The `app` crate is special — it's a **build dependency** only (via `build.rs`), not a runtime dependency of applications except through the generated module. Its dependency chain:

```
app → compiler (path)
app → ui (optional, features: ["winit"])
app → paint (optional)
app → paint-wgpu (optional)
app → winit (workspace, optional)
app → [features]: run = ["dep:ui", "dep:paint", "dep:paint-wgpu", "dep:winit"]
```

When `.shell()` is used in `build.rs`, the generated `app.rs` provides `run()` — the winit/wgpu event loop. Without `.shell()`, the generated `window()` constructor hands the booted window to the embedder's own event loop.

> **Architectural boundary**: `StyleEngine` trait (`style-core`) keeps the cascade pluggable without touching layout/ui. `PaintBackend` trait keeps the renderer swappable without touching the engine.

### 5. Crate-to-Crate Flow Diagram

```
┌─────────────────────────────────────────────────────────────────────┐
│                         WORKSPACE CRATES                               │
├─────────────────────┬─────────────────────┬───────────────────────┤
│                    Rendering                       │                     │
├─────────────────────┼─────────────────────┼───────────────────────┤
│  paint-wgpu          │  paint              │  style-stylo           │
│  (wgpu backend)      │  (Scene + trait)    │  (Stylo impl)          │
│                      │                     │                       │
├─────────────────────┼─────────────────────┼───────────────────────┤
│                     Layout & Style                 │                     │
├─────────────────────┼─────────────────────┼───────────────────────┤
│  layout              │  style-core          │  dom                   │
│  (taffy + cosmic-    │  (computed-style     │  (document tree,      │
│   text)              │   vocabulary)        │   NodeId arena)        │
├─────────────────────┼─────────────────────┼───────────────────────┤
│                     Framework                      │                     │
├─────────────────────┼─────────────────────┼───────────────────────┤
│  ui                  │  widgets             │  ui-event              │
│  (Window+Doc         │  (HTML widgets,      │  (Event enum + typed   │
│   engine, events)    │   built on ui API)   │   payloads)            │
├─────────────────────┼─────────────────────┼───────────────────────┤
│                     Authoring                      │                     │
├─────────────────────┼─────────────────────┼───────────────────────┤
│  template            │  compiler            │  macros                │
│  (.component.html   │  (3 backends:        │  (component_impl!      │
│   parsing)           │   engine/code/macro) │   proc-macro)          │
└─────────────────────┴─────────────────────┴───────────────────────┘
           ▲                ▲                ▲
           │                │                │
           └──── app ───────┘                │
                   (build.rs platform)       │
```

### 6. Feature Flags Summary

| Crate | Feature | What it enables |
|---|---|---|
| `ui` | `winit` | `WinitMapper` — spec-correct winit→web-event mapping for embedders |
| `ui` | `clipboard` | OS clipboard via arboard (adapter behind `ui-clipboard/clipboard` feature) |
| `app` | `run` | `.shell()` in build.rs → generates `run()` with winit/wgpu event loop |
| `paint-wgpu` | (default) | `WgpuBackend`, GPU resources, headless test support |
| `style-stylo` | (default) | Servo's Stylo selector matching/cascade (the one `StyleEngine` impl) |
| `ui-clipboard` | `clipboard` | OS clipboard backend (arboard) |

### 7. Build.rs Platform Flow (Minimal App)

```
build.rs:
  app::Builder::new()
    .page("page.html")           // embedded via include_str!
    .sources("components")       // recursive .component.html/.document.html scan
    .assets("assets")            // each file → <img src="stem">
    .entry("src/entry.rs")       // pub fn main(window: &mut ui::Window)
    .os_clipboard()             // plug in OS clipboard (needs ui clipboard feature)
    .shell()                     // generates run() + winit/wgpu event loop
    .title("my app")
    .generate();                // writes $OUT_DIR/app.rs

src/main.rs (zero boilerplate):
  include!(concat!(env!("OUT_DIR"), "/app.rs"));
  fn main() { run(); }          // generated: window() + the platform shell
```

Without `.shell()`, `src/main.rs` only needs:
```rust
include!(concat!(env!("OUT_DIR"), "/app.rs"));
fn main() { run(); }  // but run() isn't generated; embedder writes their own loop
```

The generated module provides:
- `PAGE` — the embedded HTML string
- `boot(window)` — initializes components, scripts, widgets
- `window()` — constructs `ui::Window` from `PAGE`, calls `boot`, returns window
- (with `.shell()`) `run()` — full winit/wgpu shell (OS input, resize, repaint-on-demand, timer wake-ups)

### 8. What to Respect / Modify Carefully

- **Don't reverse dependency direction**: `widgets` may depend on `ui`, but `ui` must never depend on `widgets`. `paint` must never depend on GPU types. `layout` must never depend on wgpu.
- **When adding a new crate**, ensure it fits one of the established layers (foundational → style → layout → framework → widgets → authoring → build).
- **Feature gates**: if a feature is optional (e.g., `winit` on `ui`, `clipboard` on `ui`, `run` on `app`), document why it's gated and what drops out when disabled.
- **The `StyleEngine` and `PaintBackend` traits** are the two keep-honest boundaries — new implementations should honor the trait signatures without forcing changes to dependent crates.

### 9. Quick Check: Does This Crate Belong Here?

Ask these questions before adding a new dependency or crate:

1. Does it belong in the **foundational** layer (dom, style-core) — no GPU, no winit, no app-specific types?
2. Does it sit in **layout** — taffy + cosmic-text, depends only on style-core + dom?
3. Does it belong in **paint** — Scene vocabulary + PaintBackend trait, dependency-free?
4. Does it belong in **ui** — Window/Document engine, may depend on all above + template?
5. Does it belong in **widgets** — HTML widgets built on public ui API only?
6. Does it belong in **template/compiler/macros** — component file parsing/codegen?
7. Does it belong in **app** — build.rs platform, generates boot module + optional run shell?
8. Is it an **example** — demo/notes/features illustrating framework usage?

If it doesn't fit 1–7, it's likely an example or external concern.

---

**Related documents in this knowledge base**:
- `.agents/knowledge/architecture/paint-backend-abstraction.md` — PaintBackend trait details, Scene vocabulary, backend swap pattern
- `.agents/knowledge/architecture/dirty-model.md` — Three-tier dirty model (mark_dirty / mark_restyle / mark_repaint)
- `.agents/knowledge/architecture/component-authoring.md` — `.component.html` syntax, reactive vs static, three backends
- `.agents/knowledge/architecture/event-system.md` — Event propagation, default actions, pointer capture
- `.agents/knowledge/architecture/testing-infra.md` — Headless GPU tests, virtual clock, known flaky tests
