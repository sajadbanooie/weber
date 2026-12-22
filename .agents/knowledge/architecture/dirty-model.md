# Dirty Model & Restyling Mechanics

## Overview

The Weber framework uses a **three-tier dirty model** to minimize unnecessary work when styles, layout, or scene change. This is a key performance optimization that keeps interactive frame rates achievable, especially in debug builds.

The three tiers, from most to least expensive:

```
mark_dirty    → full relayout + restyle
mark_restyle  → recompute styles; relayout only if geometry changed
mark_repaint  → scene rebuild only (no layout, no restyle)
```

These tiers are drained in order per restyle cycle: `mark_dirty` first, then `mark_restyle`, then `mark_repaint`. This means a full relayout + restyle only happens when truly necessary; otherwise the framework short-circuits to cheaper operations.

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
- Pseudo-class state changes: `:hover`, `:active`, `:focus`, `:focus-within`, `:checked`, `:enabled`, `:disabled`
- CSS custom property (`var()`) changes
- `!important` toggling
- `background-image` gradient changes (color stops, but not structure)
- Font-related changes that don't affect metrics drastically
- `@media` query changes (when evaluated per restyle against live viewport)

**What it does** (the critical part):
1. **Recomputes computed styles** for the affected nodes and their descendants that have style-dependent descendants
2. **Checks `ComputedStyle::layout_eq`** — if geometry hasn't changed, **skips relayout entirely**
3. Only if `layout_eq` returns false does it trigger a full relayout (escalating to `mark_dirty`)
4. After styles + optional relayout, **rebuilds the Scene** from the (possibly updated) layout

**Why this matters**: Hover/focus/animation state changes typically only need `mark_restyle`. The framework can recompute colors/backgrounds/transforms without reflowing the entire box tree. This is why CSS transitions/animations of `opacity`, `color`, `font-size`, `line-height`, `margin`, `padding`, `border-width`, `border-radius`, and `transform` never touch taffy — they take the restyle tier.

**`ComputedStyle::layout_eq`**: This method compares the old and new `ComputedStyle` for a `LayoutBox`. It returns `true` if the geometry (position, size, borders, margins, padding) is unchanged, allowing the framework to skip taffy relayout.

### 3. `mark_repaint` — Scene Rebuild Only

**When it's triggered**:
- Text selection changes (caret movement, drag selection)
- Caret blink (500ms timer-driven)
- Component repaints (custom paint via `Component::paint` + `Canvas2d`)
- Scroll position changes (when only the scroll offset changes, not the layout)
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

The three tiers are drained **in order** each restyle cycle:

```
restyle_cycle():
  1. Drain mark_dirty  → if any, do full relayout + restyle, then stop (or continue to step 2)
  2. Drain mark_restyle → recompute styles, check layout_eq, possibly relayout, then rebuild scene
  3. Drain mark_repaint → rebuild scene only (no layout/restyle)
```

**Key behavior**:
- If `mark_dirty` has any nodes, the cycle does a full relayout + restyle, **then** proceeds to drain `mark_restyle` and `mark_repaint` for any nodes still marked at those tiers.
- If `mark_dirty` is empty but `mark_restyle` has nodes, only styles + conditional relayout happens.
- If only `mark_repaint` has nodes, just the scene is rebuilt.
- **Nodes can be marked at multiple tiers** simultaneously — the drain order handles the escalation correctly.

## What Takes Which Tier (Reference)

| Operation | Tier | Rationale |
|---|---|---|
| `color` / `background-color` change | `mark_restyle` | Color is pure style; no geometry change |
| `font-size` / `line-height` change | `mark_restyle` | May affect text metrics but often layout_eq returns true |
| `margin` / `padding` / `border-width` change | `mark_restyle` → may escalate to `mark_dirty` | These affect box geometry; `layout_eq` decides |
| `transform` (translate/scale/rotate) | `mark_restyle` | Visual only; layout unaffected per spec, `layout_eq` usually true |
| `border-radius` change | `mark_restyle` | Affects clip but not layout sizing |
| `:hover` / `:active` / `:focus` | `mark_restyle` | State pseudo-classes; geometry unchanged |
| `width: 200px` → `width: 300px` | `mark_dirty` | Changes containing block, forces relayout |
| `display: none` → `display: block` | `mark_dirty` | Structural change |
| `position: static` → `position: absolute` | `mark_dirty` | Takes element out of flow |
| Text selection change | `mark_repaint` | Only highlight/scene rebuild needed |
| Caret blink | `mark_repaint` | Only timing + highlight update |
| `Component::request_repaint()` | `mark_repaint` | Explicit repaint request |
| Scroll offset change | `mark_repaint` | Layout unchanged; only scroll position changes |
| SVG attribute animation | `mark_restyle` → may escalate | Depends on property animated |

## Why This Matters for Performance

The dirty model is **the primary mechanism** that lets Weber stay interactive in debug builds. Without it:

- Every CSS property change would reflow the entire document
- Every hover state would cause a full relayout
- Every animation frame would trigger a complete scene rebuild from scratch

With the three-tier model:

- **Color/opacity/transform animations**: ~0 cost — just restyle + scene rebuild, no taffy
- **Hover/focus state**: cheap — restyle tier, only nodes under the cursor are re-styled
- **Text selection / caret**: cheap — repaint tier, just highlight update
- **Initial load / major structural changes**: expensive but rare — full relayout

> **Debug vs release**: Debug builds of cosmic-text are dramatically slower than release. The dirty model is even more important in debug — it keeps the common case (hover, focus, animation) fast even when text shaping is slow.

## How to Add a New Tier or Modify Behavior

If you're extending the dirty model (e.g., adding a fourth tier for some new case):

1. **Mark values**: Add the new mark kind to the existing `mark_*` enum/set in `ui::Window` or wherever dirty flags are tracked.
2. **Drain order**: Ensure the new tier is drained in the correct position — typically between existing tiers if it's a medium-cost operation, or at the end if it's cheaper than `mark_repaint`.
3. **`layout_eq` integration**: If the new tier should sometimes skip relayout, integrate with `ComputedStyle::layout_eq` appropriately.
4. **Test**: Verify that existing behavior doesn't change — the drain order must not cause more relayouts than before, nor fewer (unless intentionally optimizing).
5. **Update docs**: This knowledge base file and the spec-coverage docs should reflect any new tiers or changed boundaries.

## Related Documents in This Knowledge Base

- `.agents/knowledge/architecture/crate-dependencies.md` — why the dirty model fits in the `ui` crate's performance budget
- `.agents/knowledge/architecture/paint-backend-abstraction.md` — how `mark_repaint` ties into scene rebuild without touching layout
- `.agents/knowledge/architecture/component-authoring.md` — `Component::request_repaint()` uses `mark_repaint`
- `docs/spec-coverage.md` — performance notes mention the three-tier dirty model explicitly (line 883-891)
- TODO.md — "Damage tracking / partial scene rebuild (L)" is listed as a must-have item (though the model already exists, it may be refined)

---

## Quick Agent Reference

### When Adding a Style/Layout Change

1. **Is it a geometry-affecting property** (margin, padding, border-width, width, height, position, float)? → Likely `mark_dirty`, but verify with `layout_eq`.
2. **Is it a visual-only property** (color, background, border-color, border-radius, transform)? → `mark_restyle`, almost certainly won't touch taffy.
3. **Is it state-related** (:hover, :focus, :checked, component state)? → `mark_restyle`.
4. **Is it selection/caret/scroll/repaint request**? → `mark_repaint`.

### When Debugging Performance

1. **Is the issue a full relayout on every hover?** → Check if the change is taking `mark_dirty` instead of `mark_restyle`. Verify `layout_eq` is returning the expected value.
2. **Is scene rebuild happening too often?** → Check if `mark_repaint` is being triggered when `mark_restyle` would suffice. Look for places calling `window.request_repaint()` unnecessarily.
3. **Is initial load slow?** → Expect `mark_dirty` behavior; this is the one case where full relayout is unavoidable.

### When Extending the Model

1. Don't add new mark tiers lightly — the existing three cover the common cases well.
2. If you do add a tier, ensure the drain order is correct and that `layout_eq` integration is consistent.
3. Update this doc and the spec-coverage performance notes.
4. Run the existing test suite to confirm no regressions (especially the headless GPU tests and the Inkwell notes tests).