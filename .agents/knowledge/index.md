# Weber Knowledge Base

## Purpose

This directory serves as the persistent knowledge base for the Weber UI framework project. It contains project-specific documentation, architectural decisions, design patterns, and reference material that should be consulted before making modifications or decisions about the codebase.

The knowledge base complements the code itself — it captures intent, constraints, and established patterns that may not be immediately evident from reading source files.

## Structure

```
.agents/knowledge/
  index.md                  ← This file: maps available knowledge documents
  architecture/             ← Architectural principles and design decisions
  css/                      ← CSS feature deep-dives (parsing → scene → paint)
  philosophy.md             ← Core framework philosophy (4 principles)
  crates/                   ← Per-crate knowledge base (17 workspace crates)
  . (other docs as added)
```

## Available Knowledge Documents

### Philosophy & Principles

- `.agents/knowledge/philosophy.md` — Core framework philosophy comprising four principles:
  1. **Native GUI Performance** — behavior and logic in native code, no JavaScript engine
  2. **Compatibility with the Web Ecosystem** — HTML, CSS, and web API familiarity
  3. **Extensibility and Convenience Trade-off** — open to extensions, enough batteries included
  4. **Cross-Platform** — abstracted differences, not concrete; mobile, desktop, auto, wear, HMI

### Project Architecture

- `.agents/knowledge/architecture/crate-dependencies.md` — Crate dependency direction rules, the 8-question guardrails test, feature flags, build.rs platform flow
- `.agents/knowledge/architecture/paint-backend-abstraction.md` — `PaintBackend` trait + `Scene` vocabulary, per-side border rendering and elliptical corner masks, global paint order (`ORDER_RECT→ORDER_BACKDROP`), how to swap wgpu↔vello without touching layout/UI
- `.agents/knowledge/architecture/dirty-model.md` — Full invalidation, restyling, component data attribute updates, viewport-aware style reuse, batched flex sizing, repainting, frame coalescing, gesture and animation motion, localized scrolling, retained drag paint ranges and overlay damage tracking
- `.agents/knowledge/architecture/event-system.md` — Event types, propagation phases, shadow boundary retargeting, mouse capture and hover during control drags, default actions, component `on_event`, desktop IME, accessibility, and known gaps.
- `.agents/knowledge/architecture/testing-infra.md` — Unit tests (`from_html`), headless GPU (`new_headless`), virtual clock (`advance_time`/`pump`), isolated Inkwell tests, font fixtures and CI
- `.agents/knowledge/architecture/component-authoring.md` — `.component.html` syntax, three compilation backends (engine/code/macro), reactive vs static, typed props, live slots, scoped CSS, [compiled cards example](../../examples/cards), custom events/paint, registration, known limitations
- `.agents/knowledge/crates/` — Per-crate knowledge base (17 workspace crates; `app`, `style-core`, `style-stylo`, `paint`, `paint-wgpu`, and `ui` are populated, the rest have an `index.md` ready for documentation)

### CSS Features

- [Canvas and layered backgrounds](crates/ui/index.md#html-canvas-and-layered-backgrounds) covers propagation, tile geometry and gradient caching.

- `.agents/knowledge/css/css-filters.md` — CSS `filter`/`backdrop-filter`: parsing, pre-computed color matrices on scene items, wgpu shader application, Gaussian subtree and backdrop blur

### Spec Coverage (the "what's done/partial/missing" source)

- `docs/spec-coverage.md` — Long-term spec compliance goals (the main spec coverage document)
- `docs/spec-coverage-css.md` — CSS + selectors coverage and the checked inventory of unsupported Stylo longhands
- `docs/spec-coverage-html.md` — HTML parsing + rendering + elements/forms coverage
- `docs/spec-coverage-js.md` — JavaScript/scripting coverage (by design: no JS engine; Rust equivalents)

### Design Decisions & Patterns

- Component authoring patterns (`.component.html` syntax)
- Reactive vs. static value distinctions
- Dirty-model tiers (`mark_dirty` / `mark_restyle` / `mark_layout` / `mark_scroll` / `mark_repaint`)
- Text shaping and font handling
- SVG and iframe integration patterns
- Per-crate documentation (see `crates/` directory)

### Testing Infrastructure

- Headless GPU test patterns (`WgpuBackend::new_headless`)
- [Layout Studio](architecture/testing-infra.md#layout-studio) shares five desktop demo slides with headless geometry and pixel tests.
- Virtual clock / `advance_time` testing
- End-to-end test patterns (Inkwell notes)
- Bundled font fixtures and headless Linux CI
- Unit test files per crate (`crates/*/tests/`)

### TODO & Roadmap

- [Weber Web proposal](../../docs/weber-web.md) — Draft for an independent browser runtime with Rust/Wasm, a JavaScript bridge and browser-owned rendering.

- `TODO.md` — First-release and next-version goals
- Focused spec-coverage gaps and planned work

## How to Use This Knowledge Base

1. **Before starting work**: Read this `index.md` and identify relevant documents for your task. Start with the philosophy doc if you're unsure of the guiding principles, then check the architecture documents for the specific area you're working in.

2. **When investigating**: Search the knowledge base for previously documented decisions, rejected alternatives, or experimental outcomes. The architecture docs are the primary source for design intent; the philosophy doc frames the "why."

3. **When making decisions**: Respect documented architectural constraints and design patterns. Prefer reusing established conventions over inventing new ones. Check the crate dependency rules before adding new cross-crate dependencies.

4. **After producing work**: Update appropriate existing documents. Create new documents when the information does not fit an existing category. Update `INDEX.md` when adding, removing, or renaming documents — keep this index current so other agents can find the knowledge they need.

## Related Knowledge Bases

- **`.agents/skills/`** — Reusable reasoning frameworks (CoQ chain-of-queries, knowledge-lookup)
- **`docs/`** — Spec coverage documents (the authoritative "what's done/partial/missing" source)
- **`crates/`** — The 17 workspace crates implementing the Weber framework (also listed per-crate in `crates/` subdirectory)
- **`examples/`** — Copyable desktop starter and framework examples (demo, notes, features)

## Guidelines

- Knowledge lookup is part of the normal project workflow, not optional.
- Read only documents relevant to the task rather than loading the entire knowledge base unnecessarily.
- Prefer existing knowledge over rediscovering established project decisions.
- Treat the knowledge base as persistent project context, not as an unquestionable source of truth.
- Never claim to have consulted a document that you have not actually read.

If you discover useful knowledge while working, please:
- Update the appropriate existing document.
- Create a new document when the information does not fit an existing category.
- Update `INDEX.md` when adding, removing, or renaming documents.
- Record the reasoning behind important decisions.
- Correct outdated information when verified to be incorrect.

## Crate Directory

The `.agents/knowledge/crates/` directory contains per-crate knowledge base entries for all 17 workspace crates:

| Crate | Documentation |
|---|---|
| `app` | build.rs platform, generated boot module, and [desktop window configuration and shutdown](crates/app/index.md) |
| `compiler` | Three codegen backends (engine/code/macro) |
| `dom` | Document tree: elements, text, shadow roots, attributes |
| `style-core` | Shared computed-style vocabulary, UA styles, choice label alignment, sRGB color mixing, button icons and dialog defaults |
| `style-stylo` | Servo's Stylo selector matching and cascade |
| `layout` | Box layout with Taffy and cosmic-text, inline-block baselines, inline decorations and line breaks, table spans, collapsed borders and sticky positioning |
| `paint` | Scene vocabulary + PaintBackend trait (dependency-free) |
| `paint-wgpu` | wgpu backend: sRGB color handling, SDF rects, glyph/image caches, [gradient sampling and eviction](crates/paint-wgpu/index.md#gradient-geometry) |
| `ui` | Engine: Document + Window, events, focus, selection, transient translations and sizing, Canvas2d |
| `ui-event` | Event enum + typed payloads (~51 types) |
| `ui-form` | FormData, submission, reset APIs |
| `ui-iframe` | IframeLayout/Surface external surface |
| `ui-svg` | SVG rendering via resvg/tiny-skia |
| `ui-clipboard` | Clipboard trait + in-memory + OS adapters |
| `ui-winit` | WinitMapper: winit→web-event mapping |
| [`widgets`](crates/widgets/index.md) | HTML widget suite (button, choice, text, nav, disclosure) and typed inputs |
| `template` | `.component.html` parsing and template segments |

Each crate subdirectory contains an `index.md` documenting that crate's purpose, key types, dependencies, patterns, and known gaps. It starts with the crate's role and is filled in as work touches that crate.
