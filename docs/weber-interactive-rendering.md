# Weber proposal — Faster motion, scrolling and resizing

**Draft for review · 22 December 2026**

Expose temporary visual and layout changes through typed Rust APIs. Let Weber decide when it can reuse computed styles, layout geometry, visual positions and scene data. Start with a draggable panel, a live splitter and a scrolling list. Use those workloads to decide whether retaining scene fragments justifies the added memory and complexity.

The cache should hold the latest valid work for each document. A drag rarely revisits an exact coordinate, and storing a style map for every window size would grow memory throughout the gesture.

## Expected work per update

| Change | Style computation | Layout | Scene |
|---|---|---|---|
| Panel translation | Reuse current styles | Reuse | Rebuild initially, reuse eligible fragments in phase 6 |
| Scroll offset | Reuse current styles | Update positions and clips only | Rebuild or reuse fragments |
| Caret blink | Reuse current styles | Reuse | Repaint affected region when safe in phase 8 |
| Live pane width | Reuse current styles | Reflow | Rebuild |
| Window size, proven independent styles | Reuse current styles | Reflow | Rebuild |
| Window size, changed or unknown CSS dependencies | Run cascade | Reflow | Rebuild |

These targets assume no other pending changes. A DOM mutation, hover change or animation still receives its normal processing. A cheaper update must never clear more expensive pending work.

## 1. Transient visual overrides

Keep a sparse table on the document keyed by live node identity. Apply the values after CSS animation sampling. Leave the DOM, computed CSS and animation targets intact. The following Rust calls illustrate the proposed API.

```rust
// Each move supplies the total displacement since pointer down.
window.visual(panel).translate(dx, dy);

// Release or cancel the preview.
window.visual(panel).clear();
```

Each call replaces the previous displacement. Apply it in parent coordinates after the element's CSS transform so a rotated panel still follows the pointer. Use the same effective transform for scene construction and inverse hit testing through the shared box transform logic in `crates/ui/src/lib.rs`. Account for stacking order and clipping when a transform first appears or disappears.

Start with translation. Add scale, rotation and opacity once their origin, composition and stacking behavior have tests. Ignore identical writes and request repaint for changes. Preserve overrides across unrelated restyles and discard them on node destruction. Clearing reveals the current animated value. A caller that wants a persistent result updates its model and clears the preview in the same frame.

**Acceptance test.** Drag a rotated panel during a CSS animation. Verify the new hit target, the old location, cancellation and removal. With stable hover and no other invalidation, each move should cause zero cascades and zero layout passes after warm-up.

## 2. Layout-only invalidation and typed sizing

Add a layout dirty flag that preserves computed styles. Resolve typed overrides when supplying geometry to layout, using the existing `relayout_with_current_styles` path. Apply normal min/max constraints, box sizing and flex rules. Allow the full layout tree to reflow initially because a single width can affect siblings and text wrapping.

```rust
window.layout_override(pane).flex_basis_px(size);
window.layout_override(pane).clear();
```

Also support `width_px` and `height_px`. Keep these temporary inputs separate from CSS declarations. On cancellation clear the inputs. On release commit the final model value before clearing so the pane stays in place.

Pilot this in `crates/widgets/src/splitter.rs`. Preserve live input events, observable attributes, accessibility values and keyboard behavior. If an attribute update affects selectors or triggers user code that changes styles, honor the resulting restyle. Measure those costs separately from the isolated sizing API.

**Acceptance test.** Compare pane bounds, wrapping and sibling positions against equivalent CSS sizes. Verify cancellation, constrained sizes and listener-visible values. An isolated size override should trigger layout without selector matching.

## 3. Coalesce rendering work within a frame

Trace the existing event pump and redraw path first. Add batching only where repeated work occurs. Keep event delivery and state changes synchronous. Store the latest value per node and property, accumulate dirty flags and schedule one redraw. Flush the work required by a geometry read or hit test before returning its result.

**Acceptance test.** Issue 100 writes before a redraw. With no intervening reads, expect one scene build and at most one layout pass. Insert a geometry read midway and verify it sees the intermediate size. Ensure a final release or cancellation cannot be overwritten by a queued move.

## 4. Scroll-specific invalidation

Today, `Document::scroll_page_by` and `Document::scroll_by` in `crates/ui/src/lib.rs` call `mark_dirty()` when offsets change. Layout currently incorporates scroll offsets into box coordinates. Switching directly to repaint would leave those coordinates stale.

Introduce `mark_scroll()` for wheel, trackpad, keyboard, scrollbar dragging and selection autoscroll. First reuse current styles while running the existing layout path. Then separate stable layout geometry from scroll-dependent positions in `crates/layout/src/lib.rs`. Derive positions from the original boxes and current offsets on each update to avoid cumulative drift. Recompute sticky constraints, respect fixed containing blocks and update scrollbar thumbs, clips and anchored popups. Painting, text selection and hit testing must agree on the resulting geometry.

Apply relative deltas in order, clamping each against the current scroll range. Coalesce rendering while preserving scroll notifications and any invalidation caused by listeners. Fall back to layout when content or viewport changes invalidate the cached extents.

**Acceptance test.** Scroll nested containers in both directions through sticky thresholds. Compare pixels, hit targets, scrollbar positions and selection endpoints with full layout. Include fixed children, edge autoscroll and a listener that changes content. With stable geometry and styles, the final path should run zero cascades and zero flex or grid layout passes.

## 5. Viewport-aware style reuse

Route both `Window::set_viewport` and platform resize dispatch in `crates/ui/src/window.rs` through the same invalidation decision. Listeners must still observe the new dimensions immediately.

Start with a conservative document-wide check. Reuse styles only when the engine can prove that active media rules and all viewport-dependent computed values remain valid. Include inactive rules that could become active. Values resolved during layout can use the new viewport directly. Values already converted to pixels during style computation require fresh resolution.

For example, shrinking from 1200 to 900 CSS pixels can reuse styles when the only dependency is a 768px breakpoint. A computed `10vw` width invalidates that conclusion even though the breakpoint did not change.

Keep dependency tracking inside the style engine. Use a full cascade when proof is unavailable, dependencies have changed or a broader restyle is pending. Preserve compatibility with alternate engines and avoid required changes to `StyleEngine`. Consider per-node dependency tracking only after measuring the conservative version.

Moving a window without changing its size or scale should preserve the scene. When crossing monitors, check the new scale factor, logical viewport and scale-dependent raster resources before reuse.

**Acceptance test.** Replay a resize in both directions across a breakpoint. Compare against forced full recomputation for media queries, viewport units, percentages, inherited values and resize listeners that mutate the DOM. Check that the independent case skips cascade while updating layout.

## 6. Retain reusable scene subtrees

Proceed if profiling shows scene construction remains a material cost after phases 1–5. Cache eligible subtrees in local coordinates and apply the current parent transform when assembling the scene. Begin with a static panel whose only change is translation. Keep the existing `Scene` output and `PaintBackend` contract.

Invalidate fragments when content, layout, descendant paint, resources or relevant ancestor effects change. Rebuild normally for unsupported clips, filters, custom painting or ordering dependencies. Bound memory per document, evict unused entries and release removed subtrees. Track assembly and copying costs separately because reuse may still require visiting every paint item.

**Acceptance test.** Compare headless pixels and hit targets with reuse enabled and disabled. Exercise overlapping panels, scrolling, clipped children and content mutation during drag. Require a measurable frame-time improvement and bounded memory before enabling retention by default.

## 7. Unified motion and animation API

Evolve the phase 1 prototype into one public entry point for direct manipulation and time-driven motion. Keep `visual` experimental until the naming decision so callers have one API to learn. Both modes write the same transient values and follow the same composition and cleanup rules.

```rust
// Pan and pinch around a gesture anchor.
window.motion(surface).translate(dx, dy).scale(zoom);

// Animate a released panel to its resting position.
window.motion(panel).animate()
    .translate(target_x, target_y)
    .duration(Duration::from_millis(250))
    .ease(Easing::EaseOut);
```

Use Weber's animation clock and frame scheduling. A new gesture takes control at the currently displayed value, cancelling the previous driver for that property. Retarget from the current sample. Stop requesting frames when motion settles or the node disappears. Start with timed easing. Add springs and momentum after interruption and cancellation are deterministic. Route inertial scrolling through phase 4 so it respects scroll limits and notifications.

Use visual updates for slider thumbs, color picker handles, swipe gestures and drag previews. Keep input values and accessibility state current. Reordering list items still requires layout when their flow positions change. For pan, pinch and rotation, preserve the content point under the gesture anchor.

**Acceptance test.** Advance the virtual clock through a release, interrupt halfway with a new drag and verify continuity. Check cancellation, removal and idle frame scheduling. Verify that pinch zoom keeps the anchor stable and that hit testing follows the transformed content.

## 8. Overlay and damage-region caching

Track changed screen regions internally for carets, focus rings, selection highlights, slider thumbs, resize handles and floating elements such as tooltips and dropdowns. Include both previous and current painted bounds, expanded for shadows, outlines and filter effects. On removal include the last visible bounds. Repaint intersecting content in paint order so exposed pixels are restored.

Separate scene reuse from partial presentation. Reuse unchanged scene content where possible, but restrict drawing to damaged regions only when the renderer can preserve unaffected pixels. Fall back to a full redraw for uncertain bounds, unsupported effects, surface recreation or widespread damage. Keep the existing backend contract and measure the cost of tracking regions before enabling this path by default.

**Acceptance test.** Compare every frame against a full redraw while blinking a caret, dragging a selection across text and moving a shadowed tooltip over overlapping content. Hide the tooltip and resize the surface. Check for stale pixels and measure repainted area and frame time.

### Phase 8 implementation and measurements

The wgpu experiment is opt-in with `WEBER_DAMAGE=1`. It retains one frame of
ordered quads and uses a single conservative damage rectangle. The existing
scene builder and backend trait are unchanged. The pixel test compares every
overlay frame against full rendering on a persistent texture and through the
desktop copy path, including removal, scale changes and target recreation.

Run `cargo test --release -p paint-wgpu --lib measure_overlays -- --ignored --nocapture`
to replay 150 measured frames after warm-up at 960 × 480 physical pixels and
3× scale. One local headless run gave the following results.

| Drawing path | Mean scene area repainted | Median | p95 |
|---|---:|---:|---:|
| Full redraw | 100% | 0.880 ms | 1.089 ms |
| Persistent target | 3.53% | 0.700 ms | 1.009 ms |
| Persistent target plus full surface copy | 3.53% | 1.126 ms | 1.437 ms |

Times include backend preparation, tracking and GPU completion for prebuilt
scenes. They exclude UI work, swapchain acquisition and display latency.
The copy touches the whole output and outweighed the savings on this trace,
so normal rendering still uses full redraws.

## Rollout and measurement

Record a baseline before phase 1. Replay identical drag, scroll, resize, animation and overlay traces in release builds on the same hardware, viewport and scale factor. Count full and incremental style passes, layouts, position updates and scene builds. Track retained bytes and damaged area. Report median and p95 frame time alongside input-to-present latency. Use deterministic UI tests for work counts and headless rendering tests for visual equivalence.

Ship each phase independently once its correctness checks pass. Keep cache controls internal. Review the public API after the panel and splitter prototypes establish whether callers need a scoped gesture handle for automatic cleanup.
