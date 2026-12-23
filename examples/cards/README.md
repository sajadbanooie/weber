# Customizing a card

Run `cargo run -p weber-cards`. Both cards on [the page](page.html) use the
same [component](components/ui-card.component.html). Click **Save changes**
to update the second card through a listener on the first card's light DOM.
Run `cargo test -p weber-cards` to exercise Engine, Code and Macro.

## Public API of `ui-card`

| Attribute | Rust type | Default | Effect |
|---|---|---|---|
| `variant` | `String` | `"plain"` | `outlined` adds a 1px border |
| `compact` | `bool` | `false` | Presence reduces default padding to 8px |

| Slot | Content when empty | Example |
|---|---|---|
| `header` | Notice | `<h2 slot="header">Settings</h2>` |
| Unnamed | Empty | `<p>Changes apply to this device.</p>` |
| `footer` | Empty | `<button slot="footer">Save changes</button>` |

| CSS name | Default or target |
|---|---|
| `--card-surface` | White section background |
| `--card-padding` | 16px, or 8px with `compact` |
| `::part(header)` | Wrapper around the heading slot |
| `::part(footer)` | Wrapper around the action slot |

Set variables on an instance or its ancestors. Defaults belong at the point
of use, as in `padding: var(--card-padding, 16px)`. Expose only regions callers
can rely on. Removing or renaming a published part, variable or slot breaks
compatibility.

## Authoring other components

Declare one input per line in the script block, for example
`prop max_items: u8 = 7;`. The host attribute is `max-items`. A missing
attribute restores the default. Strings preserve empty values. Boolean
props must default to false and become true even for `compact="false"`.
Integer types use Rust parsing and fall back to their default on invalid
input or overflow, with a diagnostic in debug builds.

For live updates use `Window::set_attribute` and `Window::remove_attribute`
or bind a parent field with `bind:compact={self.dense}`. A false boolean
binding removes the attribute. Unchanged converted values skip rendering.
Keep local state in ordinary fields and use custom events for changes
the parent should handle.

Only direct light children are assigned. The first matching slot receives
them in order. Other slots show their own fallback. Change the child's
`slot` attribute to move it while retaining its ID, listeners and focus.
Use `:host([compact]) section` for internal styles based on the host and
`slot[name="header"]::slotted(.title)` for the assigned element itself.
Ordinary outer styles take precedence across the boundary. Important
declarations give precedence to the inner scope. A part reaches one
boundary, so nested components keep their own private styles.
