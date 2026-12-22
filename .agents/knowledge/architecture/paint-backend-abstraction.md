# Paint Backend Abstraction

## Overview

The `paint` crate defines a **dependency-free** abstraction layer between the UI framework's `Scene` vocabulary and the concrete renderer (currently `paint-wgpu` using wgpu, with `paint-vello` as the planned replacement). This is one of the two keep-honest boundaries in the Weber architecture (the other being `StyleEngine` in `style-core`).

The abstraction ensures that **no layout or UI code** needs to change when switching renderers. The `Scene` is the entire render vocabulary, and the backend draws it in a specified global paint order.

## PaintBackend Trait

### Location

`crates/paint/src/lib.rs`

### Signature

```rust
pub trait PaintBackend: 'static {
    /// called once per app lifetime; sets up wgpu resources.
    fn new(...): Self;

    /// called when the window/resize/config changes.
    fn resize(&mut self, width: u32, height: u32);

    /// Presents the rendered scene to the screen (or headless target).
    fn present(&mut self, scene: &Scene);

    /// Read pixels from the back buffer (for headless GPU tests).
    fn read_pixels(&self) -> Vec<u8>;

    /// Sets the scale factor for pixel coordinates vs. CSS pixels.
    fn set_scale_factor(&mut self, scale: f32);

    /// Called per-frame before present to allow per-frame setup.
    fn prepare_frame(&mut self);
}
```

> **Note**: The exact method signatures may vary; the key point is that `paint-wgpu` implements this trait, and any new backend (e.g., `paint-vello`) must implement the same trait so the engine (`ui`) can remain unchanged.

### What the trait encapsulates

| Concern | What it covers | Why it's abstracted |
|---|---|---|
| **GPU resource creation** | Device, queue, swap chain, buffers, shader modules | Only the backend knows the GPU API |
| **Instance buffer layout** | How rect/image/text glyphs are packed into GPU buffers | Backend controls vertex buffer format |
| **Shader implementation** | How each item type (rect, image, text, surface, gradient) is shaded | Per-backend; the `Scene` vocabulary is API-agnostic |
| **Render pipeline** | Pipeline creation, render pass setup, framebuffer config | Backend-specific |
| **Pixel readback** | `read_pixels()` for headless testing | Needed by tests; backend-dependent |
| **Scale factor** | CSS pixels → device pixels conversion | Window system dependent |

## Scene Vocabulary

### Location

`crates/paint/src/lib.rs`

### Global Paint Order

The `Scene` carries a **global paint order** that determines draw order across all item types. Higher layers cover lower layers, regardless of type:

```
ORDER_RECT:        0   (background boxes, borders)
ORDER_IMAGE:       1   (<img>, <canvas>, <svg>, <iframe> surfaces)
ORDER_TEXT:        2   (shaped text runs, including inline flow)
ORDER_SURFACE:     3   (iframe external surfaces, painted by compositor)
ORDER_GRADIENT:    4   (background-image gradients, underlay boxes)
ORDER_BACKDROP:    5   (rounded blur mask indexed in rects)
ORDER_BLUR_START:  6   (isolate draws, sigma and clip indexed in rects)
ORDER_BLUR_END:    7   (blur and composite into parent, index unused)
```

Tags select the item type. Emission order determines stacking. A backdrop mask filters all content painted so far, before the overlay's own background and children.

### Scene Structure

```rust
pub struct Scene {
    pub rects: Vec<RectItem>,
    pub images: Vec<ImageItem>,
    pub texts: Vec<TextItem>,
    pub surfaces: Vec<SurfaceItem>,
    pub gradients: Vec<GradientItem>,
    // Global order index for each item, enabling cross-type ordering
    pub order: [u8; ...], // or per-item order field
}
```

Each item type carries its own data:

- **RectItem**: pos, size, color, border_width, border_widths, border_patterns, border_color, radius
- **ImageItem**: key (lookup in backend's image cache), pos, size, radius
- **TextItem**: shaped runs (from cosmic-text), per-run FontSpec, color, clip rect
- **SurfaceItem**: `SurfaceId` (stable identifier), `IframeLayout` (geometry), opacity, visibility
- **GradientItem**: color stops, spread mode, bbox

### How Items Get Into the Scene

Layout produces `LayoutBox`es with resolved styles. During scene build (in `ui`/`Window::scene()`), each layout box may contribute zero or more `Scene` items:

- **Backgrounds**: gradient or color rect items at `ORDER_GRADIENT`/`ORDER_RECT`
- **Borders**: One rectangle carries independent widths, colors and patterns in top, right, bottom, left order. `border_widths` overrides the scalar `border_width`. The fragment shader fits dashes and round dots to each side including its corner arcs. Double borders use two bands with a transparent gap from 3 CSS px upward. Groove, ridge, inset and outset shade the side color before filtering. Collapsed table edges use separate segments.
- **Radii**: The UI resolves percentages against the border box. Scene items carry horizontal `radius` and optional vertical `radius_y` in TL, TR, BR, BL order. The backend scales overlapping radii together and subtracts each adjoining width independently for inner contours.
- **Replaced elements**: `<img>` → `ImageItem` (pipeline-SDF masked to rounded corners); `<canvas>` → textured quad; `<svg>` → rasterized PNG → `ImageItem`; `<iframe>` → `SurfaceItem`
- **Text**: each shaped run becomes a `TextItem` with its `FontSpec` and clip rect
- **Opacity/transitions**: per-item alpha modulation

## Backend Implementation: paint-wgpu

### Location

`crates/paint-wgpu/src/lib.rs`

### What it implements

The `WgpuBackend` implements `PaintBackend` using wgpu. Key aspects:

1. **Device + queue creation** (`device_and_queue()`): `wgpu::Instance` → `request_adapter` → `request_device` + `queue`
2. **Buffers**: two instance buffers — one for rects/images (SDF-based), one for text glyphs (cosmic-text rasterized to textured quads)
3. **Instance struct** (relevant excerpt):
   ```rust
   #[repr(C)]
   #[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
   struct Instance {
       pos: [f32; 2],
       size: [f32; 2],
       color: [f32; 4],
       border_width: [f32; 4],
       pattern: [f32; 4],
       border_color: [[f32; 4]; 4],  // top, right, bottom, left
       radius: [f32; 4],             // top_left, top_right, bottom_right, bottom_left
       xf0: [f32; 4],                // affine transform: [a,b,c,d] and [e,f]
   }
   ```
4. **Per-item attributes**: each instance carries its transform, color, border, radius — the GPU shader reads only the fields it needs
5. **Text pipeline**: cosmic-text shapes → glyph bitmaps rasterized into coverage bitmaps → blitted as textured quads via the instance buffer
6. **Image pipeline**: embedded PNG bytes → `image::load_from_memory` → SDF-based rect shader (for rounded-masked rendering) — the same shader draws rects, images, and borderless boxes
7. **Headless test support**: `WgpuBackend::new_headless(W, H)` creates a surface-less adapter for pixel readback tests
8. **Scale factor**: `set_scale_factor(1.0)` maps CSS pixels 1:1; the backend multiplies by the configured factor for device pixel ratio

### What paint-wgpu does NOT do

- It does **not** implement the `PaintBackend` trait alone — it builds on top of `paint`'s `Scene` and `PaintBackend` trait
- It does not dictate the `Scene` vocabulary — any backend must accept the same `Scene` struct
- It does not know about layout or style — those are upstream of scene build

## Swapping to a New Backend (e.g., vello)

### The Goal

Write `paint-vello` that implements `PaintBackend` using the vello renderer, without touching any other crate.

### What Must Change (only in the new crate)

1. **`PaintBackend` trait implementation**: `new()`, `resize()`, `present(&scene)`, `read_pixels()`, `set_scale_factor()`, `prepare_frame()`
2. **Vello-specific resources**: `vello::Factory`, `vello::CommandEncoder`, `vello::Swapchain`, vello's own text/glyph handling
3. **Instance buffer mapping**: How `Scene` items are converted into vello's vertex/ index buffers — this is the main conversion work
4. **Shader WGSL/HLGL**: How each item type (rect, image, text, surface, gradient) is shaded in vello's language

### What Stays the Same (no changes to other crates)

- `paint::Scene` struct and its item types — unchanged
- `paint::PaintBackend` trait signature — unchanged
- `ui::Window::scene()` — unchanged, still builds a `Scene`
- `ui::Window::pump()`, event dispatch, focus, timers — unchanged
- `layout` crate output (LayoutBox tree) — unchanged
- `style-stylo` cascade — unchanged
- `dom` mutation surface — unchanged

### Conversion Path (what the new backend must do)

```
LayoutBox tree (from layout) ──► ui::Window::scene() ──► Scene struct
                                                             │
                                                             ▼
                      paint-vello: Scene → vello resources → GPU draw
                                                             │
                                                             ▼
                           Present to window / read pixels
```

The `Scene` is the single source of truth; the backend's job is to map its items into the renderer's types and draw them in `ORDER_RECT/IMAGE/TEXT/SURFACE/GRADIENT` order.

### Known Limitations / Documented Gaps (from spec-coverage)

- Pattern spacing around elliptical corners uses an approximate arc length.
- Units: px/%/em/rem plus viewport units are layout-resolved; font-relative `ex`/`ch` are 0.5em approximations
- `calc()` percent terms evaluate against the correct base for font-size (parent font) — anywhere the caller knows the base
- `rem` resolves against the constant root size (16px), not a styled `<html>`
- `@layer` ordering, `@import` (rejected at parse)
- No `url()` image backgrounds, no `background-position`/`-size`/`-repeat`/`-origin`/`-clip`, no multi-layer background lists
- No `repeating-*-gradient`, no `conic-gradient`, no `color-interpolation` control
- No gradient animation, no gradient on inline-element backgrounds
- `::before`/`::after` pseudo content: strings and `attr(name)` work, but gaps remain (no `::first-line`/`::first-letter`/`::marker`/`::selection`, no block-level pseudo boxes, no `var()` in pseudo rules, no animated pseudo rules, no counters)

---

## Quick Reference for Agents

### When Adding a New Paint Feature

1. **First**: check if it fits in `paint` (dependency-free) or must go in `paint-wgpu`
2. **If in `paint`**: ensure no GPU types creep in — use f32/arrays, no wgpu types
3. **If in `paint-wgpu`**: implement `PaintBackend` trait; keep the conversion from `Scene` as the only dependency on `paint`
4. **Never**: modify `paint::Scene` or `paint::PaintBackend` signature without coordinating all backends
5. **Always**: headless test support — `new_headless(W, H)` + `present(&scene)` + `read_pixels()` should work for the new backend

### When Debugging Paint Issues

1. **Is the issue in scene build?** Check `Window::scene()` output — does the `Scene` have the right items at the right paint order?
2. **Is the issue in the backend?** Compare `WgpuBackend::new_headless` output with expected pixels; if headless matches but window doesn't, it's a presenter/swapchain issue
3. **Is the issue in layout?** Check `LayoutBox` tree — are backgrounds/borders/text being produced as expected?
4. **Is the issue in style?** Verify computed styles cascade correctly; `mark_restyle` vs `mark_dirty` tiers

### When Swapping Backends

1. **Write the new backend** implementing `PaintBackend` trait
2. **Run headless tests** first: `cargo test -p paint-wgpu -- headless` → adapt to new backend
3. **Run the demo**: `cargo run -p demo` — verify visual output matches previous backend
4. **Check spec coverage**: update `docs/spec-coverage-css.md` / `-html.md` if new gaps appear

---

## Related Documents in This Knowledge Base

- `.agents/knowledge/architecture/crate-dependencies.md` — dependency structure, why `paint` is dependency-free
- `.agents/knowledge/architecture/dirty-model.md` — how `mark_dirty`/`mark_restyle`/`mark_repaint` tiers affect scene rebuild frequency
- `.agents/knowledge/architecture/component-authoring.md` — `Component::paint` + `Canvas2d` for custom paint components
- `.agents/knowledge/spec-coverage.md` — what's done/partial/missing for painting (gradients, shadows, transforms, etc.)