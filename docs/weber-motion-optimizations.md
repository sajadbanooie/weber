# Weber proposal — Motion optimizations by interaction

**Proposal and implementation notes · 23 December 2026**

Start with scrolling, slider dragging and text selection. These exercise three different kinds of work on existing Weber controls. Scrolling moves content through a clip, a slider changes an observable value, and selection changes which text pixels are highlighted. Each can reuse different parts of the previous frame.

The [interactive rendering proposal](weber-interactive-rendering.md) describes the eight implementation phases. This companion specifies how to apply them to individual interactions. The implementation notes cover existing controls. The examples for future widgets and gestures remain proposals.

## Choose work by what changed

| Interaction | Reuse while valid | Update on each visible frame | Phases |
|---|---|---|---|
| Wheel, trackpad, scrollbar or keyboard scroll | Styles, flow geometry, text runs | Scroll positions, clips, thumbs and visible content | 3, 4, 6 |
| Sticky headers and anchored popups | Measured sizes and anchor relationships | Constrained positions and placement | 4, 6 |
| Slider, seek bar or color picker | Track geometry and static artwork | Value, thumb, fill or indicator | 1, 3, 8 |
| Selection and edge autoscroll | Line breaks and glyph positions | Selection spans, scroll offset and endpoint | 3, 4, 8 |
| Drag preview and list reorder | Item measurements and preview content | Preview position, drop target and insertion marker | 1, 2, 6 |
| Pan, pinch, rotate or swipe | Local content geometry | Transform, clip and hit testing | 1, 6, 7 |
| Splitter or resize handle | Valid computed styles | Constrained size and affected layout | 2, 3 |
| Window movement and resizing | Scene on pure movement, independent styles on resize | Surface, viewport or scale-dependent resources as needed | 3, 5 |
| CSS transitions, springs and inertia | Base styles and animation parameters | Active property samples and their dependents | 1, 3, 7 |
| Caret, focus ring or tooltip | Unchanged surrounding content | Old and new painted bounds | 6, 8 |

## 1. Scrolling, sticky elements and floating controls

[Page and container scrolling](../crates/ui/src/lib.rs) now use `mark_scroll`. A single container can reposition its own subtree using its cached parent context. Scrolling the page, changing multiple scroll roots before a geometry read, or encountering ambiguous boxes triggers a full position pass. Neither path requires a cascade or reflow while styles and flow geometry are stable.

Wheel targeting still reads current positions for every event. When the root has no deferred positioned boxes, hit testing skips the search for that layer across scrolls. A scrollbar drag preserves the original grab offset and reads the current track and range on each move.

- **Wheel and trackpad.** Apply relative deltas in order. At the top edge, a delta of −20 followed by +10 should leave the scroller 10 pixels down. Summing first would incorrectly leave it at zero.
- **Scrollbar thumb.** Map the latest absolute pointer position to the current scroll range, preserving the original grab offset. Refresh the range if content or viewport dimensions change mid-drag.
- **Sticky and fixed content.** Derive each position from its original box and containing block. Recheck sticky limits when a scrollport changes. Avoid applying an ancestor displacement twice.
- **Menus and tooltips.** Reuse the measured popup while its content and available constraints remain stable. Reevaluate placement when the anchor moves near an edge. Remeasure if the new placement changes wrapping.

**Test** nested scrollports with a sticky header and an open menu. Reverse direction at both limits, resize the inner scroller and click the moved menu. Compare positions, clips and event targets against a full rebuild.

## 2. Continuous controls and live resizing

For the [range control](../crates/widgets/src/controls.rs), convert the pointer position to a clamped, stepped value before scheduling paint. Preserve the existing unchanged-value check. `Document::box_fraction` caches the most recently queried track's child indices until layout changes. It reads current bounds and applies live inverse transforms on each sample. Apply the same approach to seek bars and two-axis color pickers.

A [splitter](../crates/widgets/src/splitter.rs) changes available space. Live resizing must reflow content when widths change. An optional preview mode could move only a divider until release, but that changes when users see text wrap. Keep live resizing as the default. Preserve input events, keyboard behavior and accessibility values in both paths. Honor style invalidation caused by observable attributes and listeners.

**Test** a stepped slider with many moves inside one step, then cross a step with a listener that changes the track width. Verify the next move uses the new bounds. Drag a splitter across a text-wrap threshold and compare pane sizes with ordinary CSS sizing.

## 3. Text selection, caret and focus

Reuse shaped runs and line geometry to compute the spans that entered or left a selection. Update both foreground and highlight colors where needed. A caret blink can reuse its last painted bounds. Moving focus may change CSS geometry, so process focus styles before deciding whether a ring-only repaint is safe.

The [selection path](../crates/ui/src/window.rs) takes an immediate step on edge entry, then uses elapsed time and the latest pointer position. Each pixel of overshoot adds 60 CSS pixels per second up to 2,400 per axis. The endpoint follows newly exposed text even with a stationary pointer. Release, cancellation, focus loss in the desktop shell, loss of the anchor or reaching the scroll limit ends continuous frames.

**Test** a stationary pointer beyond the edge for one second at two frame rates. Verify comparable travel, identical selected text within rounding tolerance and no further frames after release. Include reversed selections and a line rewrap during the gesture.

## 4. Drag previews and reordering

Keep the source item in flow while a separate preview follows the pointer. Exclude the preview from drop-target hit testing. Cache candidate bounds in container coordinates and map the pointer into that space after each scroll. For a vertically sorted, non-overlapping list, search item midpoints for the insertion index. Use ordinary hit testing for overlapping or transformed targets.

Move the insertion marker only when the target changes. Commit the model reorder on drop where the interaction permits it. A live reorder must refresh measurements whenever siblings move. Cancellation removes the preview and marker without committing a deferred reorder.

**Test** dragging across a scrolling list while an item is inserted by another update. Verify the final target by node identity, including cancellation and removal of the source.

## 5. Pan, zoom, rotation and swipe

Store the content point beneath the initial gesture centroid using the inverse of the starting transform. On every sample, choose the translation that maps that same point to the current centroid after scaling and rotation. Derive each transform from the gesture baseline to avoid drift. Rebase when the pointer count changes. Reject singular transforms before inverse hit testing.

One eligible panel now reuses scene geometry for translation, uniform scale and rotation, including anchored gestures. Changes to opacity, clipping, horizontal track effects or nested transforms use ordinary scene construction. Refresh scale-sensitive raster content when necessary. A zoom that changes CSS viewport or text metrics must also take the viewport or layout path. For a swipe, constrain translation to the active axis and let release velocity determine the settling motion.

**Test** a pinch and rotation inside a scrolled, transformed parent. Verify that the anchor stays under the fingers and that lifting one finger causes no jump. Hit-test a small target after returning to the original scale.

## 6. Timed animation and momentum

Use the [animation clock](../crates/ui/src/animate.rs) for CSS sampling and gesture settling. Classify each sampled property independently. A transform can reuse layout, while a simultaneous width animation still requires reflow. Preserve the underlying CSS animation when a temporary gesture takes control.

Estimate release velocity from recent timestamped input samples before batching presentation. Advance inertia by elapsed time, apply scroll limits and stop when movement settles. On interruption, sample the displayed position before handing control to the new gesture. Respect reduced-motion preferences for optional settling effects while keeping direct manipulation responsive.

**Test** identical traces at 60 and 120 Hz, including a delayed frame and an interruption. Compare final positions, verify continuity at takeover and confirm that idle motion requests no redraws.

## 7. Window movement and display changes

A screen-position change alone can reuse the scene if no content depends on screen coordinates. Reposition native or screen-anchored surfaces as needed. On a monitor transition, check logical dimensions, physical surface size and scale independently. Refresh scale-sensitive resources even when logical dimensions stay constant.

During live resize, apply the latest dimensions for presentation while preserving listener-visible sizes. Reuse styles only when viewport dependencies are known to be unchanged. Recheck scroll limits and popup placement after layout.

**Test** moving within one display, crossing displays at constant logical size and resizing through a media breakpoint. Verify sharp text, accurate pointer mapping and correct popup alignment.

## Validation and rollout

### Local CPU measurements

Five alternating release runs compared commit `4b55722` and the updated implementation on the same machine using the same fixtures. Each cell reports the median of five p95 timings. These tests end at CPU scene assembly and exclude GPU work, presentation and display latency.

| Trace | Baseline | Updated |
|---|---:|---:|
| Eight wheel events with hit testing and dispatch | 1.535 ms | 0.868 ms |
| Same wheel burst including scene construction | 2.012 ms | 1.261 ms |
| Uniform scale and rotation of a 300-row panel | 130.006 µs | 1.371 µs |
| Translation of a 300-row panel | 1.264 µs | 0.798 µs |

The wheel fixture has 100 rows in the scrollport and 1,000 unrelated rows. Translation already used retained geometry. Its timings overlapped across runs, so the comparison does not establish a translation speedup. Run the traces with `cargo test --release -p ui --test retention --test scroll timing -- --ignored --nocapture --test-threads=1`.

### Further validation

Compare each optimized trace with the same interaction forced through full recomputation. Record event order, final model values, hit targets and headless pixels. Count cascades, layouts, position updates, scene builds and painted area separately. Report p95 input-to-present latency and peak cache memory on the same hardware.

Begin with three independent checks. A stable scroll should skip cascade, repeated slider samples within one step should produce no additional widget paints, and a caret blink should require no layout. Add retained fragments or partial drawing only where measurements show a gain. Keep a full rebuild available whenever dependencies or damaged bounds are uncertain.
