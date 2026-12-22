# Crates Knowledge Base

## Purpose

This directory contains crate-specific knowledge for the Weber UI framework workspace. Each crate has its own subdirectory with an `index.md` file documenting its purpose, dependencies, key types, and important patterns.

## Available Crates

| Crate | Role |
|---|---|
| `crates/dom` | The document tree: elements, text, shadow roots, attributes. |
| `crates/style-core` | The shared computed-style vocabulary (colors, lengths, transforms). |
| `crates/style-stylo` | The one `StyleEngine`: Servo's Stylo selector matching and cascade. |
| `crates/layout` | Box layout: taffy for flex/grid/block, cosmic-text for inline flow and shaping. | `.agents/knowledge/crates/layout/index.md` |
| `crates/paint` | The `Scene` vocabulary and `PaintBackend` trait — no GPU types. |
| `crates/paint-wgpu` | The wgpu backend: SDF rects, cached glyph rasterization, images. |
| `crates/ui` | The engine: `Document` + `Window` — events, focus, selection, scrolling, timers, components. |
| `crates/ui-event` | The event enum and typed payloads (mouse, keyboard, focus, clipboard, etc.). |
| `crates/ui-form` | FormData, form submission, reset, and related APIs. |
| `crates/ui-iframe` | IframeLayout/Surface external surface and geometry reporting. |
| `crates/ui-svg` | SVG rendering via resvg/tiny-skia with content-hash caching. |
| `crates/ui-clipboard` | Clipboard trait and in-memory + OS clipboard adapters. |
| `crates/ui-winit` | WinitMapper: winit→web-event mapping for embedders. |
| `crates/widgets` | The HTML widget suite built on the public `ui` API (buttons, inputs, select, tabs, dialog). |
| `crates/template` | Svelte-style `.component.html` parsing and template segments. |
| `crates/compiler` | Three codegen backends (engine/code/macro) for component compilation. |
| `crates/macros` | Proc-macro frontend: `weber-macros::component_impl!`. |
| `crates/app` | The build.rs platform: generate a boot module and winit/wgpu shell from page, components, and entry point. |

## How to Use This Knowledge Base

1. **Before working on a crate**: Read its `index.md` for quick reference on its role and boundaries.
2. **When crossing crate boundaries**: Check the dependency direction rules in `crate-dependencies.md` to ensure you don't create invalid dependencies.
3. **When exploring a new crate**: Start with its `index.md`, then explore its `src/lib.rs` for the public API.
4. **After modifying a crate**: Update its `index.md` with new findings, decisions, or API changes.

## Crate Directory Structure

Each crate subdirectory contains:
- `index.md` — crate-specific documentation (purpose, key types, dependencies, patterns, known gaps)
- Additional markdown files as needed for deeper topics
