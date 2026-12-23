# Component Authoring

## Overview

Weber components are authored via **Svelte-style `.component.html`** files (or `.document.html` for document-scoped scripts). Components bridge the gap between the HTML template layer and Rust logic, enabling encapsulated DOM, scoped styles, event handling, and custom painting within a shadow tree.

The compiler crate (`crates/compiler`) plus `weber-macros` and `ui::template` implement **three interchangeable backends**, chosen per compile:

| Backend | Codegen | Output Style | Use Case |
|---|---|---|---|
| `engine` | Emits code constructing `ui::template::Template` | Runtime interpretation — most readable generated code | Default; good for readability and debugging |
| `code` | Emits direct DOM-building/mutating Rust | Fastest runtime; least readable output | Performance-critical scenarios |
| `macro` | `weber-macros::component_impl!` — template inline, expands at compile time | Same output as `code`; template lives in source | When you want the template co-located with the Rust code |

All three backends produce structurally compatible output: one `Component` instance per element with that tag, registered in the window's component registry.

## `.component.html` / `.document.html` Syntax

### File Contract

**`.component.html`**: One or more `<script>` blocks + template. Each `<script>` block registers a script (run once, handlers via `window.add_event_listener`) under a derived name.

**`.document.html`**: Similar but for document-level scripts; each `<script>` block becomes a registered script on the document.

### `<script>` Block Fields

Within a `<script>` block, the following fields are recognized:

| Field | Type | Description |
|---|---|---|
| `prop max_items: u8 = 7;` | Observed input | Maps to `max-items`. Supports Rust integers, `String` and presence-based `bool` with a false default. |
| `name: Type = init;` | State field | Declares a reactive or static value. `Type` is a Rust type (e.g., `u32`, `String`, `bool`). `init` is the initializer. |
| `fn handler(&mut self, window: &mut Window) { ... }` | Method | Rust method that receives `window` and can dispatch events, mutate DOM, etc. |
| `name: Type = init;` may span multiple lines | — | Field initializers may span multiple lines (a `vec![...]` over several rows); the parser accumulates until brackets balance and the declaration terminates with `;` (brackets inside string literals count — keep them balanced in initializers). |
| Tag names may contain `-` | — | The custom-element convention: the registered tag keeps its spelling while generated modules/structs use a sanitized identifier (`rust_ident`). |
| The macro backend carries the original tag name via an optional `tag:` key. |

Generated constructors read props before mounting. Subsequent changes go through
`Window::set_attribute` and `Window::remove_attribute`. The generated observation
hooks compare converted values before rendering. Invalid integers use the default
and warn in debug builds. Parent boolean bindings remove false attributes.
See [cards](../../../examples/cards/README.md) for the public API and
`cargo test -p weber-cards` for compiled fixtures across the three backends.

### Static vs. Reactive Value Distinctions

Explicit separation of static vs. reactive is a core design principle:

| Syntax | Evaluation | Re-renders? |
|---|---|---|
| `attr="value"` | **Static** — evaluated once at build time | No |
| `attr={expr}` | **Once-evaluated** at build time | No |
| `bind:attr={expr}` | **Reactive** — re-applied every render | Yes |
| `{expr}` in text | **Once-evaluated** at build time | No |
| `{=expr}` | **Reactive** — re-evaluated per render | Yes |
| `class:name={expr}` | **Reactive** by nature | Yes |
| `{#if}` / `{#each}` | **Reactive** by nature | Yes (each re-evaluation) |

**Rule of thumb**: Use `bind:` for values that should re-run per render (e.g., computed values, function results). Use bare `=` or no brackets for values that are set at build time and never change.

### Template Expressions

Template expressions have access to the component's state:

- `{expr}` — once-evaluated at build; resolves to `self.expr` in generated code
- `{=expr}` — reactive; resolved to a per-render closure that re-reads `self.expr`
- `{#if condition}` / `{:#if condition}` — conditional block; renders its body if `condition` is truthy
- `{#each expr as item (key)}` / `{:#each expr as item (key)}` — keyed each; reuses/reorders DOM nodes by key instead of rebuilding
  - Handlers and bound attributes inside an each body are **per-instance**: a template node has one DOM node per iteration, and dispatch matches any of them
  - Keys are strings; matching is by equality (`item.key == key`)
- In `#each` bodies, the bound item is available as `item: &str` (or the declared type)

**Example component**:

```html
<script>
count: u32 = 0;
fn bump(&mut self, window: &mut Window) { self.count += 1; }
</script>
<style> button { color: navy; } </style>
<button on:click={bump}>clicked {=self.count} times</button>
```

In this example:
- `count: u32 = 0;` is a state field (initialized to 0)
- `fn bump(&mut self, window: &mut Window)` is a method that increments the counter
- `on:click={bump}` binds the click handler to the `bump` method
- `{=self.count}` is reactive — re-renders the button label every time `count` changes
- `color: navy` in `<style>` is scoped to this component's shadow tree

### Tag Name Sanitization

Tag names may contain `-` (the custom-element convention). The registered tag keeps its spelling while generated modules/structs use a sanitized identifier:

| Original Tag | Generated Struct Name | Notes |
|---|---|---|
| `<my-component>` | `my_component` or `MyComponent` | Depends on backend; `-` replaced with `_` or PascalCase |
| `<ui-button>` | `ui_button` | Underscore for clarity |
| `<simple>` | `simple` | No change needed |

The **macro backend** carries the original tag name through an optional `tag:` key, so the generated code can use the original spelling if desired.

## Three Compilation Backends

### 1. `engine` Backend

**Emits**: Rust code constructing a `ui::template::Template` value at runtime.

**Output characteristics**:
- Most readable generated code
- Template is data-driven; the `Template` struct carries the DOM structure, state, and event handlers
- Good for compile-times that benefit from human-readable output
- The template is interpreted at runtime (minor overhead, typically negligible)

**Generated pattern** (simplified):

```rust
pub fn my_component_template() -> ui::template::Template {
    ui::template::Template::new()
        .id("my-component") // or derived from tag name
        .children([
            ui::template::Template::element("button")
                .attribute("on:click", /* compiled handler reference */)
                .text("clicked 0 times") // initial value
        ])
}
```

### 2. `code` Backend

**Emits**: Direct DOM-building/mutating Rust code (fastest runtime; least readable output).

**Output characteristics**:
- Zero runtime interpretation overhead — the DOM is built mutably at component creation
- Less readable generated code (internal details exposed)
- Best for performance-critical components where the overhead of the `Template` layer matters

**Generated pattern** (simplified):

```rust
pub struct MyComponent {
    count: std::rc::Rc<std::cell::RefCell<u32>>,
}

impl MyComponent {
    pub fn new() -> Self {
        Self { count: std::rc::Rc::new(std::cell::RefCell::new(0)) }
    }
    
    fn bump(&self) {
        *self.count.borrow_mut() += 1;
    }
}
```

### 3. `macro` Backend

**Emits**: `weber-macros::component_impl!` — template inline in Rust, expanded at compile time (same output as `code`).

**How to use**:

```rust
weber_macros::component_impl! {
    name: my_widget,
    script: r#"count: u32 = 0;
               fn bump(&mut self, window: &mut Window) { self.count += 1; }"#,
    template: r#"<button on:click={bump}>{self.count}</button>"#,
}
```

**Expands to**: Same output as the `code` backend — a `pub struct my_widget`, `impl Component`, and `pub fn register(window)`.

**Advantages**:
- Template lives inline in Rust source (no separate `.component.html` file)
- Co-located with the Rust logic
- Same runtime performance as `code` backend

### Component File Parsing

The `template` crate's `parse_component` function handles:

1. **`<script>` block parsing**: Accumulates content until balanced brackets; handles multi-line initializers; brackets inside string literals count toward balancing
2. **State field extraction**: `name: Type = init;` — Type can be any Rust type; init may span multiple lines
3. **Method extraction**: `fn handler(&mut self, window: &mut Window) { ... }` — any number of methods
4. **Template extraction**: Everything outside `<script>` blocks is the template HTML
5. **Reactive vs static distinction**: `{expr}` vs `{=expr}`, `attr="v"` vs `attr={expr}`, `bind:attr={expr}` are all recognized and categorized

**Edge cases handled**:
- Nested brackets in initializers: `vec![a, b, {c}]` — balanced by the parser
- String literals containing brackets: `r#"(hello)"#` or `"(hello)"` — the parser tracks which brackets are inside strings
- Multiple `<script>` blocks: each is registered as a separate script
- Tag names with `-`: kept in spelling for the registered tag, sanitized for generated identifiers

## Shadow DOM Integration

### `attach_shadow` / `attach_shadow_with`

Each component instance gets its own **shadow tree** — a separate DOM tree invisible to `query_selector`/`by_id` from the light DOM, but layout and style cascade cover it with inheritance from the host.

```rust
// Document-level API
window.document().dom().attach_shadow(host_node) → NodeId
window.document().dom().attach_shadow_with(host_node, closed, delegatesFocus) → NodeId
```

### Component Lifecycle

| Method | Fires | Description |
|---|---|---|
| `on_event` | Per-event | The innermost component sees the true (internal) target; outer levels see the target retargeted to the inner host |
| `observed_attributes` | — | Attributes that trigger `on_attribute_changed` |
| `on_attribute_changed` | When an observed attribute changes | Receives `name` and `value` |
| `stylesheet` | At component creation | Rules that match ONLY inside this component's shadow trees — document stylesheet does NOT pierce the boundary |
| `script` | Once, after shadow mount | Per-component scoped script; receives `window`; can `add_event_listener` on shadow nodes, etc. (`None` = no script) |
| `paint` | Per-render | Custom paint: draw the host's content box with the 2D context (fill_rect/stroke_rect/fill_text/draw_image). Return `true` to replace the host's content rendering: its light children become pure inputs (readable via `Document::text_content`) |
| `on_text_changed` | Any mutation in host's light subtree | Read the new text via `Document::text_content` |
| `on_mutation` | Structural mutations (childList/attribute/characterData) | For reactions to group items added/removed |
| `on_disconnected` | When host is removed from document | Instance is dropped right after; re-attached host gets a FRESH instance (no state carries over) |

### Scoped Stylesheets

`Component::stylesheet()` returns CSS scoped to the instance. Ordinary selectors match private shadow elements:

```rust
fn stylesheet(&self) -> &'static str {
    "button { color: navy; }"
}
```

- Document stylesheet does NOT pierce the boundary
- Scopes don't leak between siblings or into nested components
- Inheritance and inline styles cross the boundary as before (from host → component)
- Per-shadow-root scoping: each component gets its own scoping layer

### Slots and scoped styling

The parser preserves slot elements and fallback subtrees. Legacy `TNode::Slot`
also mounts a real slot. Use the DOM's `assigned_slot` and `assigned_nodes`
for assignment, `projected_children` for fallback and `composed_parent` for
event paths and inheritance. DOM parentage stays unchanged. The first slot of
each name wins. Slot notifications compare ordered IDs once changes are pending.

- `:host` and `:host(compound)` target the owning host and can prefix descendant selectors.
- `slot[name="header"]::slotted(.title)` matches the assigned element itself.
- Normal outer rules win across a boundary, and important inner rules win. Inline styles participate in the element's own scope.

- `host::part(name)` in the outer scope (including page CSS) styles elements with `part="name"` inside the shadow tree
- `::slotted(compound)` inside a component's stylesheet styles its **direct light children** assigned to a `<slot>` (tag/class/`*` compounds)
- Slots still project light-DOM children without the full `HTMLSlotElement` API

## Custom Events & the Component Boundary

### `emit_custom` — Outward Channel

Custom events cross the component boundary:

```
1. Dispatched on the host element
2. The innermost component sees it first (via on_event)
3. It continues into the tree that contains the host (the component's outward channel)
4. Listeners on ancestors/descendants in the light DOM can also receive it
```

Custom events have `composed: true` by default, allowing them to cross shadow boundaries.

### `Component::on_event`

```rust
pub trait Component: 'static {
    fn on_event(&mut self, _window: &mut Window, _event: &Event) {}
    // ...
}
```

- The innermost component (closest to the true target) sees the event first
- Outer levels see the target retargeted to their inner host
- This is separate from the normal listener dispatch model
- Components can also listen via `window.add_event_listener()` on shadow nodes

## Custom Paint via `Component::paint`

Components can draw their own content box using the 2D context:

```rust
fn paint(&self, _ctx: &mut crate::Canvas2d, _width: f32, _height: f32) -> bool {
    // Draw into the host's content box
    _ctx.fill_rect(0.0, 0.0, _width, _height, [1.0, 0.0, 0.0, 1.0]); // red fill
    // Return true to replace the host's content rendering:
    // its light children become pure inputs (readable via Document::text_content)
    false // or true, depending on whether you want to replace rendering
}
```

- If `paint()` returns `true`, the host's light children are **not painted** — they become pure inputs
- Read them via `Document::text_content(host_node)`
- Repaint after state changes with `Window::request_repaint()`
- The paint fragment replaces the host's content rendering in the scene

## Component Registration

### Boot Flow

During boot (`boot(window)` in the generated module), the framework performs an **upgrade scan over all trees to a fixed point**:

1. Scan all elements for known component tags
2. For each match, create a component instance and attach its shadow tree
3. Re-scan (since new components may have children that also match)
4. Continue until no new components are found (fixed point)

This handles:
- Components added at parse time
- Components added dynamically (e.g., via `appendChild`)
- Nested components (fixed-point ensures all levels are upgraded)
- Component re-attachment (dropped instance; fresh instance on re-attach)

### Per-Component Script

```rust
fn script(&self, _window: &mut Window) {}
```

- Runs once, after the shadow tree is mounted
- Can `add_event_listener` on shadow nodes, etc.
- `None` means no script for this component type
- After the initial run, the script reacts only through listeners it registered

## Known Limitations (Documented)

| Feature | Status |
|---|---|
| Nested `each` scoping beyond one level | Missing — `{#each}` inside each bodies not fully supported |
| `class:name={expr}` inside each bodies | Expression rewriting is textual (`self.` → `state.`), so shadowing tricks can confuse it |
| The `code` backend renders each-blocks statically | The `engine` backend handles them at runtime |
| Inline `<script>` source | By design: Rust is registered and named, not compiled at runtime |
| `::first-line`/`::first-letter`/`::marker`/`::selection` pseudo-elements | Not implemented in the style engine |
| `:has()` selector matching | Stylo parses it; matching needs relative-selector evaluation not driven |
| `:visited` (history) | No history support by design |
| Case-insensitive matching quirks | Not modeled |

---

## Quick Agent Reference

### When Authoring a New Component

1. **Choose the file type**: `.component.html` for component-backed tags; `.document.html` for document-level scripts
2. **Declare state fields** in `<script>`: `count: u32 = 0;` — these become the component's reactive state
3. **Add methods** in `<script>`: `fn bump(&mut self, window: &mut Window) { ... }` — these can dispatch events, mutate DOM
4. **Write the template**: HTML structure; use `{expr}` for once-eval, `{=expr}` for reactive, `bind:attr={expr}` for per-render
5. **Add scoped styles** in `<style>`: CSS that matches only inside this component's shadow tree
6. **Register handlers** with `on:event={handler}`: these generate Rust method calls
7. **Decide on a backend**: `engine` (default, most readable), `code` (fastest runtime), `macro` (template inline in Rust)

### When the Backend Choice Matters

| Situation | Recommended Backend |
|---|---|
| You want readable generated code for debugging | `engine` |
| This is a performance-critical component (hot path) | `code` |
| You want template co-located with Rust source | `macro` (`component_impl!`) |
| You need keyed each (`{#each item (key)}`) | All backends support it; `engine` handles runtime re-evaluation |

### When Adding a New Component Feature

1. **If adding a new `<script>` field**: Ensure the compiler parser (`template::parse_component`) handles it; all three backends need to emit compatible code
2. **If adding a new template expression**: Update `template::parse_component` and all three backends' codegen
3. **If adding a new lifecycle method**: Ensure `Component` trait in `crates/ui/src/lib.rs` has the new method; update all backends' code generation
4. **If changing reactive vs static semantics**: Update the expression rewriting logic in the compiler and all backends
5. **Test with all three backends** (`engine`, `code`, `macro`) to ensure behavioral consistency

### When Debugging Component Issues

1. **Component not upgrading**: Check that the tag name matches; verify the upgrade scan fixed-point converges; ensure `observed_attributes` is correctly set if attribute-triggered reactions are needed
2. **Styles leaking across components**: Verify `Component::stylesheet()` is returning scoped CSS; check that the style engine respects shadow boundaries (it should by default)
3. **Event not reaching component**: Check `on:event={handler}` syntax; verify the method signature matches `fn(&mut self, &mut Window)`; ensure the component is upgraded (boot scan ran)
4. **Reactive value not re-rendering**: Check that `{=expr}` is used (not `{expr}`); verify the backend correctly handles reactive expressions; check that `Window::request_repaint()` is called when the value changes
5. **Custom paint not appearing**: Verify `Component::paint()` returns `true` to replace content rendering; check that `_ctx.fill_rect`/`stroke_rect`/`fill_text`/`draw_image` are called with correct coordinates; ensure `Window::request_repaint()` is called after state changes

### When Modifying the Compiler

1. **Parser changes** (`template::parse_component`):
   - Add new `<script>` field recognition
   - Add new template expression handling
   - Update bracket-balancing logic for multi-line initializers
   - Update static vs. reactive classification

2. **Backend codegen changes** (all three: engine/code/macro):
   - Update Rust code generation for new fields/methods
   - Update template expression rewriting (`self.` → `state.`, `{expr}` → reactive closure)
   - Ensure output compatibility across all three backends
   - Update `emit_component_*` functions in `crates/compiler/src/lib.rs`

3. **Test with all three backends** to confirm no behavioral divergence

### When Using Components in Apps

1. **Boot the generated module**: The `.generate()` in `build.rs` produces `$OUT_DIR/app.rs` with `boot(window)` and component registration
2. **Register components**: `register_all(window)` in `crates/widgets/src/lib.rs` registers the shipped widget suite; apps can register their own via the same pattern
3. **Add event listeners**: `window.add_event_listener(button, |window, ev| { ... })` — works on both light DOM and shadow DOM nodes
4. **Custom paint**: If a component uses `Component::paint(...)`, repaint with `window.request_repaint()` after state changes
5. **Component scripts**: If `Component::script()` is defined, it runs once after shadow mount; can add event listeners, etc.

---

## Related Documents in This Knowledge Base

- `.agents/knowledge/architecture/crate-dependencies.md` — component authoring lives in `ui`, `widgets`, `compiler`, `macros` crates; dependency direction rules apply
- `.agents/knowledge/architecture/paint-backend-abstraction.md` — `Component::paint` + `Canvas2d` ties into the paint backend system
- `.agents/knowledge/architecture/dirty-model.md` — `Component::request_repaint()` uses `mark_repaint` tier; hover/focus take `mark_restyle`
- `.agents/knowledge/architecture/event-system.md` — `Component::on_event`, `emit_custom`, event propagation through shadow boundaries
- `docs/spec-coverage.md` — component-related coverage: shadow DOM (Done), components (Done), `::part`/`::slotted` (Done), scoped stylesheets (Done), per-component scoped scripts (Missing: `Component::script` details)
- `docs/spec-coverage-html.md` — component authoring section (by design: no JS engine; Rust equivalents exist)
- `docs/spec-coverage-js.md` — scripting section: no inline JS, `<script src>` names activate Rust-registered scripts
- `TODO.md` — "component custom CSS" (first-release must have); "lightdom composition"; "widget suits"
- `examples/demo/components/hello.component.html` and `todo.component.html` — real component files compiled by the demo's build.rs
- `crates/compiler/src/lib.rs` — compile_component function and three backend selection
- `crates/macros/src/lib.rs` — component_impl! proc-macro frontend
- `crates/template/src/lib.rs` — parse_component function

---

## Document History

| Version | Change |
|---|---|
| 0.1 | Initial creation — covers syntax, three backends, reactive vs static, shadow DOM, custom events, custom paint, registration, known limitations |
| — | — |

This is the fifth architecture document in the knowledge base, joining crate-dependencies, paint-backend-abstraction, dirty-model, and event-system to give a complete picture of Weber's design from the component authoring perspective.