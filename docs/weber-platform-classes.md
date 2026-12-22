# Proposal for Weber platform classes

**Status** — Draft for discussion. The profiles, host interfaces and tests below are proposed work.

## Decision

Give each Weber window a host-supplied platform class. Use it to choose default navigation, control placement and interaction patterns. Let available space determine layout, connected devices determine input options, and host policy determine which actions are permitted.

A tablet in split view might show the same single pane as a phone. Attaching a keyboard should enable shortcuts immediately while keeping touch targets usable. A wide automotive display can still require a much simpler interface than either device.

## Five experiences for one application

Consider a media player with a shared Rust playback model and HTML/CSS components. The same **Play** action has five different entry points.

| Class | What the user sees | How the user starts playback | What happens next |
| --- | --- | --- | --- |
| Desktop | Library, queue and player together | Double-click a track or focus it and press Enter | Keep the selection and keyboard focus in the library |
| Tablet | Library beside track details when space allows | Tap a track, then tap Play in the detail pane | Keep the library position when the panes collapse |
| Mobile | A list with a persistent mini-player | Tap a track’s Play button | Update the mini-player without taking over the screen |
| Wear | Current track and one prominent control | Tap Play or press the assigned hardware control | Confirm the state briefly and return to a low-power view when idle |
| Auto | Host-approved playback controls and favorites | Select a favorite with the rotary controller or use an allowed voice command | Confirm playback in place and keep Pause easy to reach |

The application owns playback and selection. Weber should let each presentation invoke the same action once, whether the user taps, presses a key or activates an accessible control.

## Requirements by class

### Desktop

Support long sessions, precise editing and work across multiple windows.

- **Layout and navigation.** Offer resizable panes, menus, toolbars, dialogs and independent window focus. Restore window geometry within the available display area after a monitor disconnects.
- **Interaction.** Support pointer selection, Shift-range and modifier-based selection, secondary click, wheel and trackpad scrolling, and drag and drop. Provide keyboard equivalents for moving items. Use Tab between controls, arrows within composite widgets and Escape to dismiss transient UI.
- **Host services.** Provide clipboard, file dialogs, external file drops, system shortcuts, cursor changes, text composition and native accessibility. Respect platform conventions for shortcut modifiers.

### Tablet

Support direct manipulation and longer editing sessions as users change posture or attach accessories.

- **Layout and navigation.** Use list and detail panes when both fit. In narrow windows, show the active pane and let Back return to the list. Anchor popovers to their source and switch to sheets when space runs out.
- **Interaction.** Support touch scrolling, long press for context actions, two-finger zoom on suitable content and pen strokes with optional pressure and tilt. Keep an explicit menu and zoom buttons available. Allow keyboard navigation and pointer hover alongside touch.
- **Host services.** Report split-window bounds, keyboard occlusion, safe areas and any hinge obstruction. Honor host palm rejection and pointer cancellation. Preserve the active edit, selection and scroll position through rotation or docking.

### Mobile

Make frequent tasks reachable with one hand and easy to resume after interruption.

- **Layout and navigation.** Default to a single navigation stack, reachable primary actions and sheets for short tasks. Respect reserved system gesture areas. Let the host dismiss the keyboard first when appropriate, then close the top overlay, pop the current view or return Back to the host.
- **Interaction.** Distinguish taps from pans before activating controls. Support momentum scrolling, selection handles and long press. Pair swipe actions with visible alternatives and offer Undo for reversible changes. Keep the caret and submit action visible above the software keyboard.
- **Host services.** Request the appropriate keyboard and return-key action. Support share sheets, photo and file pickers, deep links, notifications and optional haptics. Save drafts incrementally so restoration works even without a final suspend callback.

### Wear

Prioritize a short glance and a single immediate action on a small, possibly round display.

- **Layout and navigation.** Keep essential information inside the visible shape. Center the primary action, use short lists and offer a direct route back. Move lengthy setup to a companion device when available.
- **Interaction.** Let a crown or bezel scroll the active list or adjust a selected value. Show which control owns rotation. Require an explicit press or tap to commit a choice. Offer touch alternatives on devices without a crown and presets when dictation is unavailable.
- **Host services.** Support optional haptics, hardware buttons, dictation and companion handoff. On entering ambient mode, stop continuous animation, simplify content and follow the host refresh budget. Refresh stale values on wake before accepting time-sensitive actions.

### Auto

Scope the first version to infotainment. Vehicle control, instrument clusters and safety alerts remain outside this proposal.

- **Layout and navigation.** Prefer host templates where required. Provide stable control positions, legible labels, high contrast and a short route to the current task. Keep frequent actions on the first screen. Avoid moving controls during interaction.
- **Interaction.** Support predictable directional focus, rotary movement, explicit selection, Back and host-routed steering-wheel or voice commands. Keep a visible focus indicator. Provide an allowed physical or on-screen alternative when voice is unavailable.
- **Host services and policy.** Obtain surface role and permitted actions from the host. For a driver-facing display, propose a restricted set such as Pause, Next and approved favorites. Defer typing, pairing and complex browsing until explicitly permitted. Treat unknown or stale policy as restricted. Never infer permission from speed, screen size or a passenger setting in the app.
- **Policy changes.** If permission changes during text entry, close the editor, preserve the draft and move focus to an allowed control. Recheck permission at execution, including queued voice, shortcut and accessibility actions. Resume editing only after permission returns and the user chooses to continue.

## Shared Weber contract

The host supplies a per-window snapshot at creation and sends changes through the UI event loop. These names illustrate the proposed Rust interface.

| Input | Examples | Consumer |
| --- | --- | --- |
| `PlatformClass` | `Desktop`, `Tablet`, `Mobile`, `Wear`, `Auto` | Application chooses an initial presentation |
| `Viewport` | CSS pixel bounds, scale, shape, insets, occluded regions | Components choose panes, spacing and popup placement |
| `InputCapabilities` | Touch, fine pointer, hover, keyboard, pen, rotary | Widgets expose appropriate affordances concurrently |
| `Preferences` | Text scale, contrast, reduced motion, reading direction | Styles and interaction defaults |
| `Lifecycle` | Active, background, ambient, suspended | Scheduling, restoration and resource use |
| `HostPolicy` | Allowed actions, surface role, required templates | Host and application enforce restrictions |
| `PlatformServices` | Clipboard, picker, sharing, notifications, haptics | Rust handlers request optional operations |

Use an explicit class from the embedder. For an unclassified general-purpose window, start with a responsive single pane and visible controls. Require an automotive host to identify its surface and supply policy before enabling restricted features. Recompute affected defaults on changes without rebuilding the entire document.

### Input and accessibility

1. The platform adapter translates native input into Weber events, preserving pointer identity, type and cancellation. The widget resolves gestures. A pan that began over Play must scroll without firing Play on release.
2. Keep standard DOM activation and default actions for native controls. Route additional commands such as Back through the active overlay or view before returning unhandled commands to the host. Avoid synthesizing a second click from a handled input.
3. Give every action an accessible name, role, state and focus order. Provide visible alternatives to hover, timed gestures, dragging and voice. Honor text scaling and reduced motion. Size and space hit areas according to host guidance, including on hybrid devices.
4. When a layout changes, restore focus by logical item identity. If the item disappeared, choose the nearest meaningful control and expose the updated state to assistive technology.

### Services and framework boundaries

Keep native APIs in the host adapter. Expose optional operations to Rust handlers with distinct outcomes for success, cancellation, denial, unavailable service and failure. For example, canceling a file picker leaves the draft unchanged. If sharing is unavailable, offer Copy Link only when clipboard access is allowed.

Keep HTML semantics and CSS layout shared. Use standard viewport and input media features as Weber supports them. Let Rust choose a different component when the task itself changes, such as a watch playback view. Keep platform checks out of the DOM, layout and paint backends. Preserve the existing `StyleEngine` and `PaintBackend` boundaries.

## Delivery and acceptance

Weber’s [platform coverage](spec-coverage.md#platform-bindings) documents desktop mouse and keyboard mapping, IME and partial accessibility support. [Event definitions](../crates/ui-event/src/lib.rs) include touch types, while the [winit mapper](../crates/ui-winit/src/lib.rs) still needs touch mapping. A profile alone does not provide a native host.

| Stage | Work | Acceptance check |
| --- | --- | --- |
| 1. Desktop baseline | Introduce the window snapshot and a simulated host | Resize a keyboard-driven library and move it between displays. Focus survives and Enter activates once. |
| 2. Mobile and tablet | Add touch mapping, gesture cancellation, Back, insets and restoration | Pan across Play without activating it. Rotate while editing, attach a keyboard and continue with the same selection. |
| 3. Wear | Add shape-aware placement, rotary input and ambient scheduling | Complete playback on round and rectangular screens with and without a crown. Verify idle animation stops. |
| 4. Auto | Add host policy, templates and directional navigation | Revoke permission mid-edit. Confirm a queued command cannot submit the draft and permitted controls remain reachable. |

Use headless event tests and Weber’s virtual clock for deterministic transitions. Check rendered bounds at enlarged text sizes. Validate native gestures, assistive technology, power behavior and host restrictions on representative devices before claiming support for a class.
