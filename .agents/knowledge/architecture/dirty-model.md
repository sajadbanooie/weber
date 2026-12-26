# Dirty Model & Restyling Mechanics

## Overview

The Weber framework uses a **five-tier dirty model** to minimize unnecessary work when styles, layout, or scene change. This is a key performance optimization that keeps interactive frame rates achievable, especially in debug builds.

The five tiers, from most to least expensive:

```
mark_dirty    → full relayout + restyle
mark_restyle  → recompute styles; relayout only if geometry changed
mark_layout   → reuse styles and reflow the layout tree
mark_scroll   → update box positions from cached geometry
mark_repaint  → scene rebuild only (no layout, no restyle)
```

Pending style and geometry changes can coexist. Each layout consumes the
pending sizing changes, including when a restyle also changes geometry.

## Rendering within a frame

Each input turn dispatches events and pumps tasks synchronously. Visual and
sizing writes replace the current values immediately, so clearing a preview
on release leaves no queued move to replay. A layout read or hit test flushes
pending geometry and leaves scene construction for the next scene read.
Platform pointer targeting can itself require a hit test between moves.
Compare `Document::relayout_count()` and `scene_build_count()` to distinguish
these costs. See `crates/ui/tests/restyle.rs`.

The desktop shell keeps one redraw request outstanding across input, timer
and accessibility turns. It resets that flag when redraw starts so animations
can request the following frame. IME focus and composition follow input
synchronously. The shell positions the IME cursor using the rendered layout.

## Gesture and animation motion

`Window::motion(node)` controls a transient layer after CSS sampling.
`visual` is a compatibility alias. Direct writes and animation targets
replace drivers per property. A drag can read `translation()` on press
and add pointer deltas to that baseline. Writing the same displacement
takes control without repainting. `cancel()` freezes all drivers on the
node and `clear()` removes the layer, revealing current CSS.

Call `anchor(x, y)` with a parent-space point before applying pan,
uniform scale or clockwise rotation in degrees. Changing the anchor
preserves the displayed transform. Translation is applied last. Opacity
multiplies CSS opacity. Range controls use `horizontal(shift, scale)`
relative to box width and `Document::box_fraction` for inverse mapping.
The last queried box path is cached until relayout. Each sample still reads
live bounds and inverse transforms. Mouse capture skips the desktop
move hit test and keeps the hover path anchored on the range host.
Each changed range value goes through `Window::set_attribute`, preserving
component notifications and mutation records. Stylo indexes attribute
selectors while loading document and scoped sheets, including selectors
inside functional pseudo-classes. Value comparisons request a cascade.
Presence selectors request one only when the attribute appears or
disappears. The existing style comparison decides whether the cascade
needs reflow. Generated `attr(value)` text requests layout directly
because layout resolves the text from the DOM. On a shadow host such
as a mounted range, generated text surrounds the rendered shadow tree.
Listener mutations use the normal invalidation rules. The next track
geometry read flushes pending style and layout before mapping the point.

Samples within the same step skip the value write. The fill and thumb
carrier reserve independent stacking contexts with
`Motion::retain_transform(true)`. Each changed value updates their live
motion state. Redraw applies the latest transforms to both paint ranges.

The animation builder starts on drop (250 ms, CSS ease by default).
`spring()` selects a critically damped release. `momentum` and
`scroll_momentum` take caller-supplied CSS pixels per second. Scroll
samples use the normal clamping and notification path. Direct scrolling
cancels the release. `Window::scene` advances drivers from elapsed window
time, including virtual time, and delivers scroll events before painting.
See `crates/ui/src/motion.rs` and `crates/ui/tests/motion.rs`.

## Reusing transformed paint ranges

`Window::motion(node).retain_transform(true)` keeps a visual stacking
context even when its motion is the identity. Opt in on each independent
drag target before the first scene. `retain_transform(false)` releases
the reservation while keeping the current transform. `clear()` releases
it and clears motion. Existing single-node motion can still reuse a scene
while its transform establishes a stacking context.

The scene build records disjoint ranges for rectangles, text, images and
gradients, along with each context's parent matrix and box geometry.
Each redraw applies the latest motion to just the changed ranges and
keeps the existing global paint order. A zero-width horizontal scale is
assembled directly, so it can also grow again without a matrix inverse.
Hit testing reads current motion independently of the scene.

Layout, scroll, attribute-driven restyling and other scene invalidation
discard the ranges and rebuild them when eligible. Nested motion contexts,
clipped or filtered subtrees, nested CSS transforms, custom painting,
external surfaces, selection and caret use ordinary construction when
their ranges cannot be reused. Compare `scene_reused_item_count()` with
`scene_build_count()` to measure work. The headless tests in
`crates/paint-wgpu/tests/offscreen.rs` compare the retained result with a
forced rebuild. The ignored `panel_frame_timing` test includes GPU readback.

## Overlay damage and presentation

Set `WEBER_DAMAGE=1` before creating a wgpu backend to try partial drawing.
This is independent of UI invalidation and panel reuse. The backend still
prepares the scene. It retains one ordered snapshot of rendered quads,
including glyph keys, texture identities, transforms and clips. After
matching the common prefix and suffix, it unions old and new transformed
bounds in physical pixels. Shadows and outlines already have their own
geometry. Removal therefore restores the last painted area.

The backend clears that region to white and replays paint order with each
scissor intersected against it. An unchanged frame skips scene drawing.
Headless targets preserve pixels directly. Desktop targets retain a private
frame and copy it to each acquired surface. Any blur group or backdrop
operation in the frame disables damage tracking for that frame, even when
an unrelated control is the only thing that moved. Unavailable history,
uncertain bounds, a full rect buffer or damage covering at least half the
target also require full drawing. Scale changes and target recreation
discard history. See `crates/paint-wgpu/src/damage.rs` for the pixel tests
and the phase 8 section of `docs/weber-interactive-rendering.md` for timing.

## Tier Details

### 1. `mark_dirty` — Full Relayout + Restyle

**When it's triggered**:
- Initial document load / first render
- Structural DOM mutations: `appendChild`, `insertBefore`, `replaceChild`, `remove`, `replaceChildren`
- Inserting/removing elements that change the frame tree structure
- Changing `display: none` / `visibility: hidden` on container elements
- Adding/removing shadow DOM hosts
- Changing a node's `position` (static → absolute/fixed or vice versa)
- Changing `float` / `clear` on elements
- Explicit client-side relayout requests

**What it does**:
1. Marks the entire document as needing relayout
2. Triggers a full restyle (recomputes all computed styles)
3. Relayouts the whole LayoutBox tree via taffy
4. Rebuilds the Scene from scratch

**Cost**: Most expensive — reflows the entire document, re-evaluates all CSS, re-shapes all text. This is why the framework tries to avoid it for common operations like hover styling or animation.

### 2. `mark_restyle` — Recompute Styles, Conditional Relayout

**When it's triggered**:
- **Style-only changes**: property values changing (color, background, border, etc.) on already-laid-out elements
- Pseudo-class state changes: `:active`, `:focus`, `:focus-within`, `:checked`, `:enabled`, `:disabled`
- CSS custom property (`var()`) changes
- `!important` toggling
- `background-image` gradient changes (color stops, but not structure)
- Font-related changes that don't affect metrics drastically
- `@media` query changes (when evaluated per restyle against live viewport)

**What it does** (the critical part):
1. `Document::relayout_if_needed` computes the document's animated styles once.
2. With a cached layout, `paint_only_change` compares the old and new maps using `ComputedStyle::layout_eq`.
3. The document stores the new styles. Paint-only changes keep the cached layout. Geometry changes pass through `relayout_with_current_styles`, which uses the stored map without repeating the cascade or animation update.
4. The next scene build uses the updated styles and layout.

**`ComputedStyle::layout_eq`**: This method compares the old and new `ComputedStyle` for a `LayoutBox`. It returns `true` if the geometry (position, size, borders, margins, padding) is unchanged, allowing the framework to skip taffy relayout.

### Hover-only invalidation

`Document::set_hover` invalidates the scene. When a layout exists and no
broader restyle is pending, the document compares the last styled target
with the latest target. Stylo returns updates for changed hover dependencies
and inherited values. The animator reconciles these nodes against their
previous displayed styles. Layout runs only for geometry or generated
text changes. Engines that omit `StyleEngine::hover_updates` use a full
cascade. DOM and viewport invalidation always take precedence.

### Viewport changes

Both programmatic and platform resizes call `Document::adopt_viewport`
before listeners run. A changed size always requires layout. Stylo can
reuse styles when every document, scoped and keyframe media condition
keeps its match result, including conditions that were previously false.
Ordinary viewport lengths remain symbolic until layout. Animation samples
can contain pixel lengths, so retained animation state, pending restyles,
hover changes and missing layout force a full cascade. Alternate engines
default to a full cascade unless they implement
`StyleEngine::try_reuse_styles_for_viewport`. See `crates/ui/tests/media.rs`.

A scale-only change can reuse the logical scene. The wgpu backend projects
CSS coordinates against the logical viewport and keys glyph placements by
scale, with physical raster sizes and scissor rectangles.

### 3. `mark_layout` — Reflow with current styles

Typed sizing changes set `layout_dirty` and invalidate the scene. The
cached layout remains present so the engine knows it has valid styles.
For an isolated change, `relayout_if_needed` calls
`relayout_with_current_styles` without matching selectors.

`Window::update_layout(root, |sizes| ...)` applies typed sizing changes
as a batch. It shares the temporary overrides used by
`Window::layout_override(node)`. A geometry read sees the newest complete
batch. Otherwise the desktop redraw coalesces pending writes to the
same root. Width and height use ordinary reflow. For flex grow and
basis, Weber can keep the Taffy tree and remeasure the hinted flex
container's inline contexts while reusing measurements outside it.
The engine validates the direct-child relationship and falls back when
outside inline measurement changes or when the layout uses floats,
inline atoms, or extracted containing-block proxies. A restyle also
drops the solver cache. Box extraction and scene construction still run
for a resized frame. Compare `reused_sizing_count()`, `relayout_count()`,
and `scene_build_count()`.

`Window::set_component_attribute` writes component data with no built-in
engine semantics. It preserves notifications and mutation records and
checks CSS attribute selectors and generated content. The splitter uses
this API for its value and separator accessibility value during drag.
Use ordinary attribute writes for data with built-in semantics.

### 4. `mark_scroll` — Update positions

Page and container deltas clamp in order and queue a Scroll event for
each change. A pending content or size change refreshes the ranges first.
The next geometry read or scene build updates positions from the original
box origins, including sticky constraints and fixed containing blocks.
A single uniquely indexed scroller reuses its incoming positioning context
and preorder origin index. Repositioning refreshes nested contexts. Mixed
roots, page movement and ambiguous paths use the full position pass.
Hit testing can reuse the absence of a deferred root layer across scrolls,
never a prior event target. Scrollbar drags resolve current geometry by
container and axis while preserving the original grab offset.

Selection edge scrolling takes one immediate step, then `Window::scene`
advances from elapsed time while `wants_frame()` is true. Embedders should
call `Window::cancel_drag` on loss of platform pointer input.

A full layout consumes pending scroll work. Track scroll-only passes with
`Document::position_update_count()`. See `crates/ui/tests/scroll.rs` and
`crates/paint-wgpu/tests/scroll.rs` for work counts and pixel comparisons.

### 5. `mark_repaint` — Scene Rebuild Only

**When it's triggered**:
- Text selection changes (caret movement, drag selection)
- Caret blink (500ms timer-driven)
- Component repaints (custom paint via `Component::paint` + `Canvas2d`)
- Focus ring / highlight repaint
- `Window::request_repaint()` explicit requests
- Selection highlight updates

**What it does**:
1. **Does NOT recompute styles** — assumes styles are already current
2. **Does NOT relayout** — assumes layout is current
3. **Rebuilds the Scene** from the existing LayoutBox tree, using current computed styles
4. May update per-item data (e.g., selection highlights, caret position, component state)
5. Triggers apresent to the backend with the new scene

**Cost**: Least expensive — only re-renders what's already laid out and styled. This is the tier used for most per-frame operations.

## Drain Order & Interaction

A missing layout requires a cascade and reflow. With a cached layout,
process pending restyles or incremental hover updates first. Reflow if
geometry changed or `layout_dirty` is set, even for paint-only hover
updates. A repaint alone can reuse both styles and layout.

## What Takes Which Tier (Reference)

| Operation | Tier | Rationale |
|---|---|---|
| `color` / `background-color` change | `mark_restyle` | Color is pure style; no geometry change |
| `font-size` / `line-height` change | `mark_restyle` | May affect text metrics but often layout_eq returns true |
| `margin` / `padding` / `border-width` change | `mark_restyle` → may require layout | These affect box geometry; `layout_eq` decides |
| `transform` (translate/scale/rotate) | `mark_restyle` | Visual only; layout unaffected per spec, `layout_eq` usually true |
| `border-radius` change | `mark_restyle` | Affects clip but not layout sizing |
| `:hover` | `set_hover` | Incremental cascade when available |
| `:active` / `:focus` | `mark_restyle` | Geometry checked after the cascade |
| `width: 200px` → `width: 300px` | `mark_dirty` | Changes containing block, forces relayout |
| `display: none` → `display: block` | `mark_dirty` | Structural change |
| `position: static` → `position: absolute` | `mark_dirty` | Takes element out of flow |
| Text selection change | `mark_repaint` | Only highlight/scene rebuild needed |
| Caret blink | `mark_repaint` | Only timing + highlight update |
| `Component::request_repaint()` | `mark_repaint` | Explicit repaint request |
| Scroll offset change | `mark_scroll` | Update positions without reflow |
| SVG attribute animation | `mark_restyle` → may escalate | Depends on property animated |

## Why This Matters for Performance

The dirty model is **the primary mechanism** that lets Weber stay interactive in debug builds. Without it:

- Every CSS property change would reflow the entire document
- Every hover state would cause a full relayout
- Every animation frame would trigger a complete scene rebuild from scratch

With the five-tier model:

- **Color/opacity/transform animations** sample cached base styles and rebuild the scene without selector matching or layout.
- **Hover and focus** reuse layout for paint-only changes.
- **Text selection / caret**: cheap — repaint tier, just highlight update
- **Initial load / major structural changes**: expensive but rare — full relayout

> **Debug vs release**: Debug builds of cosmic-text are dramatically slower than release. The dirty model is even more important in debug — it keeps the common case (hover, focus, animation) fast even when text shaping is slow.

## How to Add a New Tier or Modify Behavior

If you're extending the dirty model:

1. **Mark values**: Add the new mark kind to the existing `mark_*` enum/set in `ui::Window` or wherever dirty flags are tracked.
2. **Drain order**: Ensure the new tier is drained in the correct position — typically between existing tiers if it's a medium-cost operation, or at the end if it's cheaper than `mark_repaint`.
3. **`layout_eq` integration**: If the new tier should sometimes skip relayout, integrate with `ComputedStyle::layout_eq` appropriately.
4. **Test**: Verify that existing behavior doesn't change — the drain order must not cause more relayouts than before, nor fewer (unless intentionally optimizing).
5. **Update docs**: This knowledge base file and the spec-coverage docs should reflect any new tiers or changed boundaries.

## Related Documents in This Knowledge Base

- `.agents/knowledge/architecture/crate-dependencies.md` — why the dirty model fits in the `ui` crate's performance budget
- `.agents/knowledge/architecture/paint-backend-abstraction.md` — how `mark_repaint` ties into scene rebuild without touching layout
- `.agents/knowledge/architecture/component-authoring.md` — `Component::request_repaint()` uses `mark_repaint`
- `docs/spec-coverage.md` — performance notes mention the five-tier dirty model
- TODO.md — "Damage tracking / partial scene rebuild (L)" is listed as a must-have item (though the model already exists, it may be refined)

---

## Quick Agent Reference

### When Adding a Style/Layout Change

1. **Is it a geometry-affecting property** (margin, padding, border-width, width, height, position, float)? → Likely `mark_dirty`, but verify with `layout_eq`.
2. **Is it a visual-only property** (color, background, border-color, border-radius, transform)? → `mark_restyle`, almost certainly won't touch taffy.
3. **Is it state-related** (:focus, :checked, component state)? → `mark_restyle`.
4. **Is it a temporary size change?** → `mark_layout`.
5. **Is it a scroll offset change?** → `mark_scroll`.
6. **Is it selection/caret/repaint request**? → `mark_repaint`.

### When Debugging Performance

1. **Is the issue a full relayout on every hover?** → Check if the change is taking `mark_dirty` instead of `mark_restyle`. Verify `layout_eq` is returning the expected value.
2. **Is scene rebuild happening too often?** → Check if `mark_repaint` is being triggered when `mark_restyle` would suffice. Look for places calling `window.request_repaint()` unnecessarily.
3. **Is initial load slow?** → Expect `mark_dirty` behavior; this is the one case where full relayout is unavoidable.

### When Extending the Model

1. Don't add new mark tiers lightly — the existing five cover the common cases well.
2. If you do add a tier, ensure the drain order is correct and that `layout_eq` integration is consistent.
3. Update this doc and the spec-coverage performance notes.
4. Run the existing test suite to confirm no regressions (especially the headless GPU tests and the Inkwell notes tests).
