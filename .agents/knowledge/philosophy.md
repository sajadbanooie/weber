# Framework Philosophy

## Overview

Weber is built around four core principles that guide every design decision, from the lowest-level rendering to the highest-level app authoring model. These principles ensure the framework remains performant, familiar to web developers, extensible, and ready for any platform.

---

## 1. Native GUI Performance

**Principle**: The behavior and logic of the UI are done in native code. Thus, no scripts like JavaScript.

**What this means**:
- Every layer of the framework — parsing, cascade, layout, event dispatch, selection, painting — is implemented in Rust against the actual specifications (WHATWG DOM/HTML, CSS cascade, UI Events, HTML event loop).
- There is no JavaScript engine, no `window.eval`, no inline JS event handlers, and no JS runtime. The DOM is the view layer, and Rust closures are the scripting model.
- All events, timers, focus management, selection, and component lifecycle are driven by Rust task scheduling with a virtual clock for deterministic testing.
- The performance goal is interactive frame rates: text shaping is cached at both the layout and backend layers (hover/scroll repaints reshape nothing), glyph bitmaps are rasterized once per glyph, and SVG bitmaps are keyed by a hash of their serialized input so unrelated style churn never re-rasterizes.

**Why this matters**:
- Predictable performance — no GC pauses, no JS engine overhead.
- Safety — memory bugs are caught by the compiler, not runtime crashes.
- Single-binary deployment — the entire framework compiles to one Rust binary with no external JS dependencies.
- Spec compliance — the framework implements the actual specs, not a best-effort subset that "works most of the time."

**Trade-offs**:
- No JavaScript means web developers must learn Rust closures for scripting, but the learning curve is offset by the familiarity of HTML/CSS markup.
- Debugging is done through Rust tools (gdb, lldb, rr, or console output), not browser DevTools — though the framework's own test harness and virtual clock make headless testing highly ergonomic.

---

## 2. Compatibility with the Web Ecosystem

**Principle**: HTML, CSS, and the web API. Such that the framework has a familiar development workflow to web.

**What this means**:
- **HTML**: Full HTML5 parsing via html5ever, including error recovery, implied tags, and entity references. The DOM implements the WHATWG DOM Standard — `querySelector`, `classList`, `dataset`, `MutationObserver`, form elements, and all.
- **CSS**: Cascade, specificity, `!important`, box model, flexbox and grid (via taffy), inline flow with baseline alignment and `vertical-align`, text wrapping, positioning (relative/absolute/fixed), transforms (2D, hit-test aware), transitions and keyframe animations, `box-shadow`/`text-shadow`, viewport units, `calc()`. State pseudo-classes (`:hover`, `:active`, `:focus`, `:checked`, etc.) match with spec ancestor semantics.
- **Visual foundations**: `background-image` with `linear-gradient` and `radial-gradient`; generated content via `::before`/`::after` with `content` strings and `attr(name)`; rounded clipping of replaced content; per-corner radii.
- **DOM**: Mutation surface (`appendChild`, `insertBefore`, `remove`, `replaceChildren`, `textContent`, `cloneNode`, `classList`, `querySelectorAll`), `querySelectorAll`, `MutationObserver`.
- **Events**: ~51 typed events with capture/bubble, retargeting across shadow boundaries, default actions, `preventDefault`.
- **Interaction**: Text selection with auto-scroll, caret machinery, scrolling containers with draggable scrollbars, keyboard scrolling, Tab focus order.
- **Widgets**: `<button>`, checkbox/radio, `<select>` with popup, single-line `<input>` and `<textarea>` (editing, selection, clipboard, caret blink), `<a>` navigation events, `<details>`, `<dialog>`, `<fieldset>`/`<legend>`, `<ui-tabs>`/`<ui-tab>`.
- **Forms**: `<form>` submission and reset as Rust events; `Submit` carries a `FormData` entry list (no network or navigation); `request_submit`/`request_reset` programmatic API.
- **Media**: `<img>`, `<canvas>` with app-registered 2D painter, `<svg>` rendered via resvg/tiny-skia with content-hash caching.
- **Iframe surfaces**: `<iframe>` lays out as a replaced element; content box handed to an app-registered `IframeSurface`.
- **Platform**: Timers (`setTimeout`/`setInterval`/`clearTimer`), `requestAnimationFrame`, microtasks — spec-ordered, with a virtual clock for tests; components with shadow DOM, scoped stylesheets, and custom events.

**Why this matters**:
- Web developers can start building apps immediately using HTML/CSS they already know.
- The mental model is: "this behaves like a browser, but runs in Rust."
- No build-step friction for markup/styling — write `.html` and `.css` (or inline styles in `.component.html`).
- The generated module provides `boot(window)` and `run()` so the app's `src/main.rs` is three lines: `include!(concat!(env!("OUT_DIR"), "/app.rs")); fn main() { run(); }`.

**Trade-offs**:
- Some web APIs are out of scope by design (no fetch/history/storage/workers, no JS engine, no history/routing).
- Some CSS features are marked `Partial` or `Missing` in the spec coverage — the project documents these openly rather than faking them.
- The framework intentionally diverges from the web where Rust semantics require it (e.g., no `innerHTML` parse-on-write, no `document.write`).

---

## 3. Extensibility and Convenience Tradeoff

**Principle**: The framework should be open to extensions and each feature should be exposed with appropriate API so that anyone extending the framework can provide the means for implementing abstractions. And also the framework should have enough provided features such that creating apps would be easy. Creating a trade off such that extending and creating custom UI and features would not be so hard while preserving the ease of development.

**What this means**:

- **Extension points are explicit**: The two primary boundaries that keep the design honest are:
  - `StyleEngine` trait — a different cascade could plug in without touching layout/UI/demo.
  - `PaintBackend` trait — the `Scene` is the entire vocabulary; vello could replace wgpu without touching the engine.
- **Features are gated behind feature flags**: Optional capabilities (`winit` feature for winit mapper, `clipboard` feature for OS clipboard, `run` feature for the winit/wgpu shell) mean you don't pay for what you don't use.
- **The public API is the primary interface**: Widgets live in their own `widgets` crate, built on the public `ui` API. An app can copy this pattern or depend on the `widgets` crate for its own components.
- **Sufficient batteries included**: The framework provides HTML parsing, CSS cascade/layout, event dispatch, focus, selection, timers, a widget suite, SVG rendering, iframes, clipboard, and a build.rs platform — so most apps don't need to implement low-level infrastructure.
- **The trade-off is intentional**: Enough is provided that creating a notes app (Inkwell), a demo (kitchen sink), or a feature screen takes minimal code (`build.rs` + `page.html` + `entry.rs`), but extensions (new backends, new platforms, custom rendering) are possible because the seams (`StyleEngine`, `PaintBackend`, `Clipboard`, `IframeSurface`) are well-documented and actively maintained.

**Why this matters**:
- New contributors can start by using the provided APIs and gradually explore the extension points.
- The framework doesn't force a single way of doing things — you can swap the paint backend, add a new StyleEngine impl, or bring your own clipboard implementation.
- The feature flags and documented gaps (float placement, container queries, backdrop filtering) mean you know what's missing before you start, and the project accepts contributions that fill those gaps.

**Trade-offs**:
- Some low-level details are exposed (e.g., manually managing `TimerId`, `ListenerId`, `NodeId`), but this is necessary for the performance and extensibility goals.
- The learning curve is higher than a "magic" framework, but the trade-off is that you understand what's happening at every layer.
- Some web-standard features are intentionally omitted (`stopImmediatePropagation`, pointer capture full wiring, IME composition) to keep the core framework simple; extensions can add them if needed.

---

## 4. Cross-Platform

**Principle**: The framework should be able to be extended to other platforms and platforms would be abstracted in their differences not being concrete. For example, we would have mobile platforms, desktop platforms, auto, wear, HMI and other classes with their corresponding APIs.

**What this means**:

- **Prefer built-in date, color, and file dialogs**: Weber renders these pickers with its own widgets so apps get a consistent interface across platforms.
- **Platform abstraction is a first-class concern**: The `Clipboard` trait, `IframeSurface` trait, and `WinitMapper` are all seams for platform-specific implementations.
- **The `ui` crate is the portable layer**: It owns the `Window`, `Document`, event machinery, focus, selection, scrolling, and timers — but deliberately does not depend on wgpu, winit, or any GPU types. Those live in `paint-wgpu` and `ui-winit` optional features.
- **The `app` crate's `.shell()` is optional**: Apps can use `.shell()` for a winit/wgpu desktop session, or skip it and write their own event loop using just `window()`.
- **Platform classes are foreseen but not yet implemented**: The project acknowledges mobile (Android), desktop (Windows/macOS/Linux), auto (car infotainment), wear (smartwatch), HMI (human-machine interface) as target platforms, but each requires platform-specific work on top of the core framework.
- **The dependency direction keeps the core portable**: `paint` is dependency-free; `ui` depends only on `dom`+`style-core`+`layout`+`paint`+`template`; `paint-wgpu` adds wgpu; `ui-winit` adds winit. This means the core (`dom` → `style-core` → `layout` → `paint`) runs anywhere; platform-specific bits are layered on top.

**Why this matters**:
- The same core framework can power a desktop app, a kiosk UI, an in-car infotainment screen, or a smartwatch — with platform-specific backends.
- Embedders can bring their own event loop and rendering loop via `window()` without `.shell()`, or get a full shell via `.shell()`.
- The knowledge base documents the seams (`Clipboard`, `IframeSurface`, `StyleEngine`, `PaintBackend`) so platform contributors know where to add code.

**Trade-offs**:
- The core framework is deliberately conservative — it implements a fixed set of web-platform features that are most likely to be reusable across platforms.
- Platform-specific features (touch events, IME, hardware sensors) are not in scope for the initial Rust implementation; they would be added via the extension points above.
- The "platform classes" vision (mobile, desktop, auto, wear, HMI) is a roadmap item, not a shipped feature set today.

---

## How the Principles Interact

These four principles are not independent — they shape each other:

| Principle | Interacts With |
|---|---|
| **Native GUI Performance** | Enables the cross-platform goal by keeping the core CPU-bound logic in Rust without a JS engine overhead. Also interacts with the extensibility trade-off: native performance means extensions don't have to worry about JS engine bottlenecks. |
| **Web Ecosystem Compatibility** | Is the primary user-facing goal. Native performance is the engine under the familiar web workflow. The extensibility trade-off ensures web-style ease-of-use doesn't freeze the framework into a single paradigm. Cross-platform is the long-term extension of web compatibility to non-browser devices. |
| **Extensibility and Convenience Trade-off** | Is the mechanism by which the other three principles are sustained: new platforms get added via extension points, new backends swap in via the `StyleEngine`/`PaintBackend` traits, and web-standard gaps are filled by contributors without rewriting the whole framework. |
| **Cross-Platform** | Is the ultimate extensibility goal. The framework's portable core (dom → style-core → layout → paint) is small enough to be embedded in any device, while the extension points make it possible to add platform-specific features without breaking the web-like workflow for desktop developers. |

---

## Quick Reference

| Principle | Key Phrase | Primary Seams |
|---|---|---|
| Native GUI Performance | "Native code, no JS" | `StyleEngine` trait, `PaintBackend` trait |
| Web Ecosystem Compatibility | "Familiar web workflow" | HTML parsing, CSS cascade, event types, widget suite |
| Extensibility/Convenience Trade-off | "Open to extensions, enough batteries included" | Feature flags, `Clipboard` trait, `IframeSurface` trait, optional `winit`/`run` features |
| Cross-Platform | "Abstracted differences, not concrete" | `WinitMapper`, `Clipboard`, `IframeStyle`, platform-specific backends (`paint-vello`, `paint-metal`, etc.) |

---

## Related Documents in This Knowledge Base

- `.agents/knowledge/architecture/crate-dependencies.md` — dependency direction rules that enforce the philosophy
- `.agents/knowledge/architecture/paint-backend-abstraction.md` — the `PaintBackend` trait as the extensibility seam for renderers
- `.agents/knowledge/architecture/dirty-model.md` — the performance optimization that makes native GUI feasible
- `.agents/knowledge/architecture/event-system.md` — the event model that balances web familiarity with Rust semantics
- `.agents/knowledge/architecture/testing-infra.md` — the virtual clock and headless GPU tests that validate the native performance claim
- `.agents/knowledge/architecture/component-authoring.md` — how the web-like workflow (.component.html, `on:click`) maps to Rust closures
- `docs/spec-coverage*.md` — the open documentation of what's Done/Partial/Missing, reflecting the extensibility trade-off
- `TODO.md` — the roadmap items that drive the cross-platform and feature-gap goals

---

This philosophy document joins the other knowledge base files in describing not just *what* Weber does, but *why* it makes the design choices it does. Every line of code, every API surface, every documented gap can be traced back to one or more of these four principles.
