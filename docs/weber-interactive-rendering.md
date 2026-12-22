# Weber proposal — Faster dragging and resizing

**Draft for review · 22 December 2026**

Expose temporary visual and layout changes through typed Rust APIs. Let Weber decide when it can reuse computed styles, layout and scene data. Start with a draggable panel and a live splitter. Use those workloads to decide whether retaining scene fragments justifies the added memory and complexity.

The cache should hold the latest valid work for each document. A drag rarely revisits an exact coordinate, and storing a style map for every window size would grow memory throughout the gesture.

## Expected work per update

| Change | Style computation | Layout | Scene |
|---|---|---|---|
| Panel translation | Reuse current styles | Reuse | Rebuild initially, reuse eligible fragments in phase 5 |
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

## 4. Viewport-aware style reuse

Route both `Window::set_viewport` and platform resize dispatch in `crates/ui/src/window.rs` through the same invalidation decision. Listeners must still observe the new dimensions immediately.

Start with a conservative document-wide check. Reuse styles only when the engine can prove that active media rules and all viewport-dependent computed values remain valid. Include inactive rules that could become active. Values resolved during layout can use the new viewport directly. Values already converted to pixels during style computation require fresh resolution.

For example, shrinking from 1200 to 900 CSS pixels can reuse styles when the only dependency is a 768px breakpoint. A computed `10vw` width invalidates that conclusion even though the breakpoint did not change.

Keep dependency tracking inside the style engine. Use a full cascade when proof is unavailable, dependencies have changed or a broader restyle is pending. Preserve compatibility with alternate engines and avoid required changes to `StyleEngine`. Consider per-node dependency tracking only after measuring the conservative version.

**Acceptance test.** Replay a resize in both directions across a breakpoint. Compare against forced full recomputation for media queries, viewport units, percentages, inherited values and resize listeners that mutate the DOM. Check that the independent case skips cascade while updating layout.

## 5. Retain reusable scene subtrees

Proceed if profiling shows scene construction remains a material cost after phases 1–4. Cache eligible subtrees in local coordinates and apply the current parent transform when assembling the scene. Begin with a static panel whose only change is translation. Keep the existing `Scene` output and `PaintBackend` contract.

Invalidate fragments when content, layout, descendant paint, resources or relevant ancestor effects change. Rebuild normally for unsupported clips, filters, custom painting or ordering dependencies. Bound memory per document, evict unused entries and release removed subtrees. Track assembly and copying costs separately because reuse may still require visiting every paint item.

**Acceptance test.** Compare headless pixels and hit targets with reuse enabled and disabled. Exercise overlapping panels, scrolling, clipped children and content mutation during drag. Require a measurable frame-time improvement and bounded memory before enabling retention by default.

## Rollout and measurement

Record a baseline before phase 1. Replay identical pointer and resize traces in release builds on the same hardware, viewport and scale factor. Count full and incremental style passes, layouts, scene builds and retained bytes. Report median and p95 frame time alongside input-to-present latency. Use deterministic UI tests for work counts and headless rendering tests for visual equivalence.

Ship each phase independently once its correctness checks pass. Keep cache controls internal. Review the public API after the panel and splitter prototypes establish whether callers need a scoped gesture handle for automatic cleanup.
