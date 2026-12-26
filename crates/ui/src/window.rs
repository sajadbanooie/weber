//! The window: the global object. Owns the [`Document`], the
//! viewport, focus, event dispatch and propagation, and the
//! component/script registries.
//!
//! Event propagation follows the platform model: events bubble up the
//! flat tree (crossing shadow boundaries when `composed`), each level
//! seeing the target retargeted to the shadow host. Components receive
//! events whose path passes their host; scripts and modules see only
//! events that reach the light DOM. Capture phase,
//! `stopPropagation`, `stopImmediatePropagation`, pointer capture, and
//! `MouseEnter`/`MouseLeave` + `PointerEnter`/`PointerLeave` hover
//! chains are implemented.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use dom::{self, NodeId};

use crate::{
    ClipboardData, Document, Event, FocusData, FormData, IframeLayout, IframeSurface, ImagesMap,
    MouseButton, MouseData, ResetData, SubmitData, provide_image, style,
};

type ComponentFactory = Box<dyn FnMut(NodeId, &mut Window) -> Box<dyn Component>>;
type ScriptFactory = Box<dyn FnMut(&mut Window)>;
type Handler = Box<dyn FnMut(&mut Window, &mut EventDispatch)>;

/// Options for [`Window::add_event_listener_opts`].
#[derive(Clone, Copy, Default)]
pub struct ListenerOpts {
    /// Run during the capture phase (root → target) instead of bubble.
    pub capture: bool,
    /// Remove after the first invocation.
    pub once: bool,
}

/// The mutable per-dispatch event object: the event plus the spec's
/// control flags. Listeners can call [`EventDispatch::stop_propagation`]
/// and [`EventDispatch::prevent_default`].
pub struct EventDispatch {
    pub event: Event,
    propagation_stopped: bool,
    /// `stopImmediatePropagation`: no further listeners, even on
    /// the current node.
    immediate_stopped: bool,
    default_prevented: bool,
}

impl EventDispatch {
    /// Stop the event from reaching further listeners (and the
    /// remaining phase).
    pub fn stop_propagation(&mut self) {
        self.propagation_stopped = true;
    }

    /// Stop propagation AND no further listeners on the current node.
    pub fn stop_immediate_propagation(&mut self) {
        self.propagation_stopped = true;
        self.immediate_stopped = true;
    }

    pub fn propagation_stopped(&self) -> bool {
        self.propagation_stopped
    }

    pub fn immediate_stopped(&self) -> bool {
        self.immediate_stopped
    }

    /// Cancel the default action (focus on mousedown, Tab
    /// navigation, wheel scrolling).
    pub fn prevent_default(&mut self) {
        self.default_prevented = true;
    }

    pub fn default_prevented(&self) -> bool {
        self.default_prevented
    }

    pub fn target(&self) -> Option<NodeId> {
        self.event.target()
    }
}

/// A unit of app logic, wired by the embedder (as opposed to
/// [`Script`]s, which the document activates). A module receives
/// **no events by default** — at mount it registers listeners on the
/// DOM nodes it cares about (`window.add_event_listener`), the same
/// model scripts use and the same `addEventListener` semantics as the
/// platform: a listener fires only for events whose propagation path
/// passes its node. Listen on the document root to hear everything
/// that reaches the light DOM.
pub trait Module {
    fn mount(&mut self, _window: &mut Window) {}
}

/// A component: Rust behind an HTML tag. One instance per element with
/// that tag. The component's internal DOM lives in a shadow tree
/// (attach one with `window.document().dom().attach_shadow` — a
/// `Document::attach_shadow` sugar is TODO); events routed to the
/// host arrive at `on_event`, and `observed_attributes` on the host
/// trigger `on_attribute_changed`.
pub trait Component: 'static {
    /// Events whose propagation path passes this component's host.
    /// The innermost component sees the true (internal) target;
    /// outer levels see the target retargeted to the inner host.
    fn on_event(&mut self, _window: &mut Window, _event: &Event) {}

    /// Host attributes that trigger `on_attribute_changed`.
    fn observed_attributes(&self) -> &[&str] {
        &[]
    }

    /// A component stylesheet: rules that match ONLY inside this
    /// component's shadow trees (scoped, like shadow-DOM `<style>`).
    /// The document stylesheet does NOT pierce the boundary — style
    /// isolation comes from here.
    fn stylesheet(&self) -> &'static str {
        ""
    }

    /// A per-component scoped script, run once after the shadow tree
    /// is mounted. Receives `window`; can `add_event_listener` on
    /// shadow nodes, etc. (`None` = no script.)
    fn script(&self, _window: &mut Window) {}

    fn on_attribute_changed(&mut self, _window: &mut Window, _name: &str, _value: Option<&str>) {}

    /// Custom paint: draw the host's content box with the 2D context
    /// (content-box-local coordinates, clipped to it, width/height
    /// provided). Returning `true` replaces the host's content
    /// rendering: its light children are not painted — they become
    /// pure inputs (read them via `Document::text_content`).
    /// Repaint after state changes with `Window::request_repaint`.
    fn paint(&self, _ctx: &mut crate::Canvas2d, _width: f32, _height: f32) -> bool {
        false
    }

    /// Mutations in the host's light subtree (childList/attribute/
    /// characterData records, filtered). For text-only reactions use
    /// [`Component::on_text_changed`]; for structural ones (group
    /// items added/removed) use this.
    fn on_mutation(&mut self, _window: &mut Window, _records: &[crate::MutationRecord]) {}

    /// The host's light-DOM content changed (any mutation record for
    /// the host's subtree fired). Read the new text via
    /// `Document::text_content`.
    fn on_text_changed(&mut self, _window: &mut Window) {}

    /// The host was detached from the document (removed). The
    /// instance is dropped right after this call; a re-attached host
    /// gets a FRESH instance (no state carries over).
    fn on_disconnected(&mut self, _window: &mut Window) {}
}

/// A script: Rust code activated by `<script src="name">`. Runs once,
/// in document order, at window init; afterwards it reacts only
/// through listeners it registered (`window.add_event_listener`), the
/// platform's `addEventListener` semantics.
pub trait Script: 'static {
    fn run(window: &mut Window);
}

struct ComponentEntry {
    host: NodeId,
    observed: Vec<String>,
    instance: Option<Box<dyn Component>>,
}

/// Attribute changes that arrived while the component instance was
/// on loan (mid-event-delivery); drained after delivery.
type PendingAttr = (NodeId, String, Option<String>);

/// Handle for a listener; pass to [`Window::remove_event_listener`].
pub struct ListenerId(pub usize);

/// Handle for a scheduled timer; pass to [`Window::clear_timer`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TimerId(pub u64);

/// Preserve the grab point while the track and scroll range change.
#[derive(Clone, Copy)]
struct ScrollbarDrag {
    container: Option<NodeId>,
    vertical: bool,
    grab: f32,
}

const SELECTION_TICK: Duration = Duration::from_nanos(16_666_667);

struct SelectionScroll {
    point: (f32, f32),
    last: Duration,
    anchor: NodeId,
}

struct ListenerEntry {
    node: NodeId,
    capture: bool,
    once: bool,
    handler: Option<Handler>,
}

/// Handle for a mutation observer; pass to
/// [`Window::disconnect_observer`].
pub struct ObserverId(pub usize);

/// Options for [`Window::observe_mutations`] (the `MutationObserverInit`
/// dictionary, in Rust shape).
#[derive(Clone, Default)]
pub struct MutationObserverOpts {
    pub child_list: bool,
    pub attributes: bool,
    pub character_data: bool,
    pub subtree: bool,
    /// Empty = all attributes.
    pub attribute_filter: Vec<String>,
}

struct MutationObserverEntry {
    target: NodeId,
    opts: MutationObserverOpts,
    callback: Option<Box<dyn FnMut(&mut Window, &[crate::MutationRecord])>>,
}

/// A scheduled timer task (setTimeout/setInterval).
struct TimerTask {
    id: TimerId,
    /// Virtual deadline (Duration since window creation).
    deadline: Duration,
    /// `Some` for repeating timers (setInterval).
    interval: Option<Duration>,
    /// Timer nesting depth — the HTML spec's 4ms clamp applies after
    /// five levels of nested timeouts.
    depth: u32,
    callback: Option<TimerCallback>,
}

type TimerCallback = Box<dyn FnMut(&mut Window)>;
type RafCallback = Box<dyn FnMut(&mut Window, Duration)>;

/// The global object: document + viewport + event machinery + registries.
pub struct Window {
    document: Document,
    viewport: (f32, f32),
    focused: NodeId,
    hovered: Option<NodeId>,
    /// Element under a held mouse button (`:active`).
    active: Option<NodeId>,
    /// A mouse drag selection is in progress (left button went down
    /// on document text and hasn't been released).
    selecting: bool,
    selection_scroll: Option<SelectionScroll>,
    /// A scrollbar drag is in progress (press landed on a scrollbar).
    scrollbar_drag: Option<ScrollbarDrag>,
    /// Target, position, time and click count of the previous left press.
    last_mousedown: Option<(NodeId, f32, f32, Duration, u32)>,
    event_queue: Vec<Event>,
    listeners: Vec<ListenerEntry>,
    /// Registered mutation observers.
    mutation_observers: Vec<MutationObserverEntry>,

    component_defs: HashMap<String, ComponentFactory>,
    components: Vec<ComponentEntry>,
    component_index: HashMap<NodeId, usize>,
    pending_attr_changes: Vec<PendingAttr>,
    /// Owner of the current left-button mouse drag.
    mouse_capture: Option<NodeId>,
    /// `setPointerCapture`: pointer id -> capture node.
    pointer_capture: HashMap<i32, NodeId>,
    /// Open modal `<dialog>`s (innermost last). Focus is trapped inside.
    modal_dialogs: Vec<NodeId>,

    script_defs: HashMap<String, ScriptFactory>,
    scripts_pending: Vec<String>,
    scripts_activated: bool,

    /// The clipboard (embedder-owned; in-memory by default).
    clipboard: Box<dyn crate::Clipboard>,

    // ---- task scheduling (HTML event loop) ----
    /// Queued timer tasks (setTimeout/setInterval).
    timers: Vec<TimerTask>,
    next_timer_id: u64,
    /// Timers cleared by their own callback while firing (not
    /// re-armed).
    cleared_during_fire: std::collections::HashSet<TimerId>,
    /// requestAnimationFrame callbacks, drained per frame.
    raf_queue: Vec<RafCallback>,
    /// queueMicrotask queue: drained after each task (event/timer),
    /// before returning to the event loop.
    microtasks: Vec<TimerCallback>,
    /// Window creation; the clock's epoch.
    start: Instant,
    /// Virtual clock override (tests: `advance_time`).
    virtual_now: Option<Duration>,
    /// Nesting depth of the currently-firing timer (4ms clamp).
    firing_timer_depth: u32,
}

impl Window {
    pub fn new(mut document: Document) -> Self {
        let viewport = (800.0, 600.0);
        document.adopt_viewport(viewport);
        let root = document.root();
        Window {
            document,
            viewport,
            focused: root,
            hovered: None,
            active: None,
            selecting: false,
            selection_scroll: None,
            last_mousedown: None,
            scrollbar_drag: None,
            event_queue: Vec::new(),
            listeners: Vec::new(),
            mutation_observers: Vec::new(),
            component_defs: HashMap::new(),
            components: Vec::new(),
            component_index: HashMap::new(),
            pending_attr_changes: Vec::new(),
            mouse_capture: None,
            pointer_capture: HashMap::new(),
            modal_dialogs: Vec::new(),
            script_defs: HashMap::new(),
            scripts_pending: Vec::new(),
            scripts_activated: false,
            clipboard: Box::new(crate::MemoryClipboard::default()),
            timers: Vec::new(),
            next_timer_id: 1,
            cleared_during_fire: std::collections::HashSet::new(),
            raf_queue: Vec::new(),
            microtasks: Vec::new(),
            start: Instant::now(),
            virtual_now: None,
            firing_timer_depth: 0,
        }
    }

    /// Parse a document and create its window.
    pub fn from_html(html: &str) -> Self {
        let scripts = Document::script_sources(html);
        let mut window = Window::new(Document::from_html(html));
        window.scripts_pending = scripts;
        window
    }

    pub fn from_html_with_engine(
        html: &str,
        engine: impl FnOnce(&str) -> Box<dyn style::StyleEngine>,
    ) -> Self {
        let scripts = Document::script_sources(html);
        let mut window = Window::new(Document::from_html_with_engine(html, engine));
        window.scripts_pending = scripts;
        window
    }

    // ---- globals ----------------------------------------------------------

    pub fn document(&mut self) -> &mut Document {
        &mut self.document
    }

    /// Temporarily size an element without editing its CSS declarations.
    pub fn layout_override(&mut self, node: NodeId) -> crate::LayoutOverride<'_> {
        crate::LayoutOverride {
            document: &mut self.document,
            node,
        }
    }

    /// Apply temporary sizing inputs together. The common flex parent
    /// allows reuse of the layout solver for eligible flex changes.
    /// Other changes use ordinary layout. A geometry read flushes the batch.
    pub fn update_layout(&mut self, root: NodeId, update: impl FnOnce(&mut crate::LayoutUpdate)) {
        let mut batch = crate::LayoutUpdate::default();
        update(&mut batch);
        batch.apply(&mut self.document, root);
    }

    /// Control transient presentation or animate it on the window clock.
    pub fn motion(&mut self, node: NodeId) -> crate::Motion<'_> {
        let now = self.now();
        crate::Motion {
            document: &mut self.document,
            node,
            now,
        }
    }

    /// Experimental compatibility spelling for [Window::motion].
    pub fn visual(&mut self, node: NodeId) -> crate::Visual<'_> {
        self.motion(node)
    }

    pub fn viewport(&self) -> (f32, f32) {
        self.viewport
    }

    /// Resize the viewport programmatically: queues `Event::Resize`
    /// for the next pump and schedules layout, reusing styles when
    /// the engine confirms they remain valid. A no-op when the size is
    /// unchanged — embedders can call it on every platform resize
    /// without producing echo events.
    pub fn set_viewport(&mut self, width: f32, height: f32) {
        if self.viewport == (width, height) {
            return;
        }
        self.viewport = (width, height);
        self.document.adopt_viewport(self.viewport);
        self.event_queue.push(Event::Resize { width, height });
    }

    /// Provide bytes for `<img src="key">` (see `Document`).
    pub fn provide_image(&mut self, key: impl Into<String>, bytes: Vec<u8>) {
        provide_image(&mut self.document.images_mut(), key, bytes);
    }

    // ---- external `<iframe>` surfaces --------------------------------------

    /// Register the external renderer for an `<iframe>`'s content box
    /// (see [`Document::set_iframe_surface`]). The callback is notified
    /// whenever the surface's on-screen geometry or visibility changes.
    pub fn set_iframe_surface(&mut self, node: dom::NodeId, surface: impl IframeSurface) {
        self.document.set_iframe_surface(node, surface);
    }

    /// Unregister an iframe surface (see
    /// [`Document::remove_iframe_surface`]).
    pub fn remove_iframe_surface(&mut self, node: dom::NodeId) {
        self.document.remove_iframe_surface(node);
    }

    /// The last reported layout of an iframe. Builds the scene first if
    /// needed, so the geometry is current.
    pub fn iframe_layout(&mut self, node: dom::NodeId) -> Option<IframeLayout> {
        let _ = self.scene();
        self.document.iframe_layout(node)
    }

    /// Every known iframe layout (see [`Window::iframe_layout`]).
    pub fn iframe_layouts(&mut self) -> Vec<IframeLayout> {
        let _ = self.scene();
        self.document.iframe_layouts()
    }

    /// Hit-test `point` (CSS px) and return the iframe containing it,
    /// if any. Hosts use this to route pointer input into the nested
    /// surface.
    pub fn iframe_at(&mut self, point: (f32, f32)) -> Option<dom::NodeId> {
        let node = self.hit_test(point)?;
        let doc = self.document.dom();
        let mut cur = Some(node);
        while let Some(n) = cur {
            if doc.element(n).is_some_and(|el| el.tag == "iframe") {
                return Some(n);
            }
            cur = doc.flat_parent(n);
        }
        None
    }

    // A picker is an activation default action, so preventDefault works
    // even when the original click came from a control's shadow tree.
    fn request_picker(&mut self, target: NodeId, file_only: bool) {
        let dom = self.document.dom();
        let Some(el) = dom.element(target) else {
            return;
        };
        if el.tag != "input" || el.attr("disabled").is_some() || dom.is_inert(target) {
            return;
        }
        let ty = el.attr("type").unwrap_or("");
        if ty.eq_ignore_ascii_case("file") {
            let old = el.attr("value").unwrap_or("").to_owned();
            self.emit_custom(target, "file-request", Some(old), true);
        } else if !file_only
            && el.attr("readonly").is_none()
            && (ty.eq_ignore_ascii_case("date") || ty.eq_ignore_ascii_case("color"))
        {
            self.emit_custom(target, "show-picker", None, false);
        }
    }

    /// Plug in the platform clipboard (embedders). The default is an
    /// in-memory clipboard; with the `clipboard` feature,
    /// [`crate::os_clipboard`] adapts the OS one.
    pub fn set_clipboard(&mut self, clipboard: Box<dyn crate::Clipboard>) {
        self.clipboard = clipboard;
    }

    /// Mark the document dirty so the next frame repaints —
    /// components whose `paint` output depends on internal state
    /// call this after changing it.
    pub fn request_repaint(&mut self) {
        self.document.mark_repaint();
    }

    /// Copy text to the clipboard.
    pub fn clipboard_set_text(&mut self, text: String) {
        self.clipboard.set_text(text);
    }

    /// The current clipboard text, if any.
    pub fn clipboard_text(&mut self) -> Option<String> {
        self.clipboard.get_text()
    }

    // ---- task scheduling (HTML event loop) --------------------------------
    //
    // The platform's timer API, in Rust shape: `set_timeout` /
    // `set_interval` / `clear_timer` (the shared clearTimeout/
    // clearInterval), `request_animation_frame`, `queue_microtask`.
    // Callbacks receive `&mut Window` like any handler. Timers never
    // fire early or synchronously — they run from `pump`, at or after
    // their deadline, in deadline order. Per the HTML spec, timers
    // nested more than five levels deep are clamped to 4ms.

    /// Virtual time since window creation.
    pub fn now(&self) -> Duration {
        self.virtual_now.unwrap_or_else(|| self.start.elapsed())
    }

    /// Advance the virtual clock (tests, headless embedding). Once
    /// called, the clock stays virtual.
    pub fn advance_time(&mut self, delta: Duration) {
        self.virtual_now = Some(self.now() + delta);
    }

    /// The instant the next timer is due — the embedder's wake-up
    /// (e.g. winit's `ControlFlow::WaitUntil`). `None` in virtual-time
    /// mode (the embedder drives the clock itself) or with no timers.
    pub fn next_deadline(&mut self) -> Option<Instant> {
        if self.virtual_now.is_some() {
            return None;
        }
        let earliest = self
            .timers
            .iter()
            .filter(|t| t.callback.is_some())
            .map(|t| t.deadline)
            .chain(
                self.selection_scroll
                    .as_ref()
                    .map(|s| s.last + SELECTION_TICK),
            )
            .min()?;
        Some(self.start + earliest)
    }

    /// `setTimeout`: run `callback` once, at or after `delay`.
    pub fn set_timeout(
        &mut self,
        callback: impl FnMut(&mut Window) + 'static,
        delay: Duration,
    ) -> TimerId {
        self.schedule(callback, delay, None)
    }

    /// `setInterval`: run `callback` every `interval`, re-armed from
    /// the scheduled deadline (no drift).
    pub fn set_interval(
        &mut self,
        callback: impl FnMut(&mut Window) + 'static,
        interval: Duration,
    ) -> TimerId {
        self.schedule(callback, interval, Some(interval))
    }

    fn schedule(
        &mut self,
        callback: impl FnMut(&mut Window) + 'static,
        mut delay: Duration,
        interval: Option<Duration>,
    ) -> TimerId {
        // HTML spec: timers nested more than five levels deep clamp
        // to a 4ms minimum. `firing_timer_depth` is the depth to
        // assign: 0 outside a timer callback, else the firing timer's
        // depth + 1 (set by `fire_due_timers`).
        let depth = self.firing_timer_depth;
        if depth > 5 && delay < Duration::from_millis(4) {
            delay = Duration::from_millis(4);
        }
        let id = TimerId(self.next_timer_id);
        self.next_timer_id += 1;
        self.timers.push(TimerTask {
            id,
            deadline: self.now() + delay,
            interval,
            depth,
            callback: Some(Box::new(callback)),
        });
        id
    }

    /// `clearTimeout` / `clearInterval`.
    pub fn clear_timer(&mut self, id: TimerId) {
        let before = self.timers.len();
        self.timers.retain(|t| t.id != id);
        if self.timers.len() == before {
            // Not queued: it may be firing right now — don't re-arm.
            self.cleared_during_fire.insert(id);
        }
    }

    /// `requestAnimationFrame`: run `callback` before the next frame
    /// (the next `scene()` build), with the frame timestamp.
    pub fn request_animation_frame(
        &mut self,
        callback: impl FnMut(&mut Window, Duration) + 'static,
    ) {
        self.raf_queue.push(Box::new(callback));
    }

    /// `queueMicrotask`: run `callback` after the current task,
    /// before returning to the event loop.
    pub fn queue_microtask(&mut self, callback: impl FnMut(&mut Window) + 'static) {
        self.microtasks.push(Box::new(callback));
    }

    /// `MutationObserver.observe`: the callback runs with its matching
    /// records at microtask checkpoints (per HTML, observers are
    /// notified as part of the checkpoint, before queued microtasks).
    /// v1 observes the light DOM only.
    pub fn observe_mutations(
        &mut self,
        target: NodeId,
        opts: MutationObserverOpts,
        callback: impl FnMut(&mut Window, &[crate::MutationRecord]) + 'static,
    ) -> ObserverId {
        self.mutation_observers.push(MutationObserverEntry {
            target,
            opts,
            callback: Some(Box::new(callback)),
        });
        ObserverId(self.mutation_observers.len() - 1)
    }

    /// `MutationObserver.disconnect` (no-op if already disconnected).
    pub fn disconnect_observer(&mut self, id: ObserverId) {
        if let Some(entry) = self.mutation_observers.get_mut(id.0) {
            entry.callback = None;
        }
    }

    /// Does this record match the observer's target and options?
    fn observer_matches(
        &self,
        entry: &MutationObserverEntry,
        record: &crate::MutationRecord,
    ) -> bool {
        let on_target = record.target == entry.target;
        let in_subtree = entry.opts.subtree && {
            let mut cur = self.document.dom().parent(record.target);
            let mut found = false;
            while let Some(n) = cur {
                if n == entry.target {
                    found = true;
                    break;
                }
                cur = self.document.dom().parent(n);
            }
            found
        };
        if !(on_target || in_subtree) {
            return false;
        }
        match &record.kind {
            crate::MutationKind::ChildList { .. } => entry.opts.child_list,
            crate::MutationKind::Attributes { name, .. } => {
                entry.opts.attributes
                    && (entry.opts.attribute_filter.is_empty()
                        || entry.opts.attribute_filter.contains(name))
            }
            crate::MutationKind::CharacterData { .. } => entry.opts.character_data,
        }
    }

    /// Deliver matching record batches to observers. Returns whether
    /// any records were delivered. Callbacks may mutate the DOM (new
    /// records) and register/disconnect observers.
    fn deliver_mutation_records(&mut self) -> bool {
        let records = self.document.take_mutation_log();
        if records.is_empty() {
            return false;
        }
        // Components: mutations in the host's light subtree →
        // on_mutation (filtered batch) and on_text_changed.
        for idx in 0..self.components.len() {
            let host = self.components[idx].host;
            let batch: Vec<crate::MutationRecord> = records
                .iter()
                .filter(|r| {
                    let mut cur = Some(r.target);
                    while let Some(n) = cur {
                        if n == host {
                            return true;
                        }
                        cur = self.document.dom().parent(n);
                    }
                    false
                })
                .cloned()
                .collect();
            if batch.is_empty() {
                continue;
            }
            if let Some(mut instance) = self.components[idx].instance.take() {
                instance.on_mutation(self, &batch);
                instance.on_text_changed(self);
                self.components[idx].instance = Some(instance);
            }
        }
        let mut observers = std::mem::take(&mut self.mutation_observers);
        for entry in &mut observers {
            if entry.callback.is_none() {
                continue;
            }
            let batch: Vec<crate::MutationRecord> = records
                .iter()
                .filter(|r| self.observer_matches(entry, r))
                .cloned()
                .collect();
            if !batch.is_empty() {
                (entry.callback.as_mut().unwrap())(self, &batch);
            }
        }
        let mut kept: Vec<MutationObserverEntry> = observers
            .into_iter()
            .filter(|e| e.callback.is_some())
            .collect();
        kept.append(&mut self.mutation_observers);
        self.mutation_observers = kept;
        true
    }

    /// The microtask checkpoint: notify mutation observers first (per
    /// HTML), then drain the microtask queue — to a fixed point
    /// (observer callbacks and microtasks may queue more of either).
    fn run_microtasks(&mut self) {
        for _ in 0..32 {
            let delivered = self.deliver_mutation_records();
            if self.microtasks.is_empty() {
                if !delivered {
                    break;
                }
                continue;
            }
            let mut queue = std::mem::take(&mut self.microtasks);
            for cb in &mut queue {
                cb(self);
            }
        }
    }

    /// Fire all due timers, earliest first; returns how many fired.
    fn fire_due_timers(&mut self) -> usize {
        let mut fired = 0;
        loop {
            let now = self.now();
            let next = self
                .timers
                .iter()
                .enumerate()
                .filter(|(_, t)| t.callback.is_some() && t.deadline <= now)
                .min_by_key(|(_, t)| t.deadline)
                .map(|(i, _)| i);
            let Some(idx) = next else { break };
            let mut task = self.timers.remove(idx);
            let mut callback = task.callback.take().unwrap();
            let prev_depth = self.firing_timer_depth;
            self.firing_timer_depth = task.depth + 1;
            callback(self);
            self.firing_timer_depth = prev_depth;
            fired += 1;
            if let Some(interval) = task.interval {
                if self.cleared_during_fire.remove(&task.id) {
                    continue; // cleared by its own callback
                }
                task.deadline += interval;
                task.callback = Some(callback);
                self.timers.push(task);
            }
            // A timer callback may run microtasks (checkpoint).
            self.run_microtasks();
        }
        fired
    }

    /// Run the animation-frame callbacks with the frame timestamp.
    /// Callbacks registered from a RAF callback run next frame.
    fn run_animation_frame_callbacks(&mut self) {
        let queue = std::mem::take(&mut self.raf_queue);
        if queue.is_empty() {
            return;
        }
        let now = self.now();
        for mut cb in queue {
            cb(self, now);
        }
        self.run_microtasks();
    }

    /// Register a component for an HTML tag. Elements with the tag —
    /// at parse or added later — get an instance (upgrade scan runs
    /// before every event batch and frame).
    pub fn register_component(
        &mut self,
        tag: &str,
        factory: impl FnMut(NodeId, &mut Window) -> Box<dyn Component> + 'static,
    ) {
        self.component_defs
            .insert(tag.to_ascii_lowercase(), Box::new(factory));
    }

    /// Register script code under a name; `<script src="name">`
    /// activates it, in document order, at init.
    pub fn register_script(&mut self, name: &str, factory: impl FnMut(&mut Window) + 'static) {
        self.script_defs.insert(name.to_string(), Box::new(factory));
    }

    /// Register an event listener on a DOM node — `addEventListener`.
    /// The listener fires, bubble phase, for every event whose
    /// propagation path passes `node`; events from inside components
    /// arrive retargeted to the component host. A listener on the
    /// document root hears everything that reaches the light DOM.
    /// Scripts and modules register here at init; components receive
    /// their host's events through [`Component::on_event`] instead.
    pub fn add_event_listener(
        &mut self,
        node: NodeId,
        handler: impl FnMut(&mut Window, &mut EventDispatch) + 'static,
    ) -> ListenerId {
        self.add_event_listener_opts(node, ListenerOpts::default(), handler)
    }

    /// Register with options: capture phase, once, or both.
    pub fn add_event_listener_opts(
        &mut self,
        node: NodeId,
        opts: ListenerOpts,
        handler: impl FnMut(&mut Window, &mut EventDispatch) + 'static,
    ) -> ListenerId {
        self.listeners.push(ListenerEntry {
            node,
            capture: opts.capture,
            once: opts.once,
            handler: Some(Box::new(handler)),
        });
        ListenerId(self.listeners.len() - 1)
    }

    /// Remove a listener (no-op if already removed).
    pub fn remove_event_listener(&mut self, id: ListenerId) {
        if let Some(entry) = self.listeners.get_mut(id.0) {
            entry.handler = None;
        }
    }

    /// Set an attribute, notifying the owning component if it
    /// observes the attribute (the inward channel).
    pub fn set_attribute(&mut self, node: NodeId, name: &str, value: &str) {
        self.document.set_attribute(node, name, value);
        self.notify_attribute_set(node, name, value);
    }

    /// Set component data that has no built-in DOM or HTML semantics.
    /// CSS selector and generated-content dependencies are still tracked,
    /// and mutation observers and component callbacks still receive the write.
    /// Use [Self::set_attribute] for attributes such as class, style, slot,
    /// or input state that can change engine behavior directly.
    pub fn set_component_attribute(&mut self, node: NodeId, name: &str, value: &str) {
        self.document.set_component_attribute(node, name, value);
        self.notify_attribute_set(node, name, value);
    }

    fn notify_attribute_set(&mut self, node: NodeId, name: &str, value: &str) {
        if let Some(&idx) = self.component_index.get(&node) {
            if self.components[idx].observed.iter().any(|n| n == name) {
                if self.components[idx].instance.is_some() {
                    let mut instance = self.components[idx].instance.take().unwrap();
                    instance.on_attribute_changed(self, name, Some(value));
                    self.components[idx].instance = Some(instance);
                } else {
                    // On loan mid-delivery: queue, drained after the
                    // current event finishes.
                    self.pending_attr_changes.push((
                        node,
                        name.to_string(),
                        Some(value.to_string()),
                    ));
                }
            }
        }
    }

    /// Remove an attribute, notifying the owning component if it
    /// observes the attribute (`on_attribute_changed(.., None)`).
    pub fn remove_attribute(&mut self, node: NodeId, name: &str) {
        self.document.remove_attribute(node, name);
        if let Some(&idx) = self.component_index.get(&node) {
            if self.components[idx].observed.iter().any(|n| n == name) {
                if self.components[idx].instance.is_some() {
                    let mut instance = self.components[idx].instance.take().unwrap();
                    instance.on_attribute_changed(self, name, None);
                    self.components[idx].instance = Some(instance);
                } else {
                    // On loan mid-delivery: queue, drained after the
                    // current event finishes.
                    self.pending_attr_changes
                        .push((node, name.to_string(), None));
                }
            }
        }
    }

    // ---- pointer capture -------------------------------------------------

    /// Route mouse moves and the left-button release to this node.
    pub fn set_mouse_capture(&mut self, node: NodeId) {
        self.cancel_selection_drag();
        self.mouse_capture = Some(node);
    }

    /// Release mouse capture if this node owns it.
    pub fn release_mouse_capture(&mut self, node: NodeId) {
        if self.mouse_capture == Some(node) {
            self.mouse_capture = None;
        }
    }

    /// Resolve capture before hit-testing a mouse move.
    pub fn mouse_capture_target(&self) -> Option<NodeId> {
        self.mouse_capture.filter(|&node| {
            self.document.is_connected(node)
                && !self.document.dom().is_inert(node)
                && self.modal_allows_target(node)
                && self
                    .document
                    .dom()
                    .element(node)
                    .is_none_or(|el| el.attr("disabled").is_none())
        })
    }

    /// `setPointerCapture`: route all `pointer_id` events to `node`.
    pub fn set_pointer_capture(&mut self, node: NodeId, pointer_id: i32) {
        self.pointer_capture.insert(pointer_id, node);
        self.dispatch(Event::PointerCapture(pointer_data_for(node, pointer_id)));
    }

    /// `releasePointerCapture`. Emits `PointerLostCapture`.
    pub fn release_pointer_capture(&mut self, node: NodeId, pointer_id: i32) {
        if self.pointer_capture.remove(&pointer_id).is_some() {
            self.dispatch(Event::PointerLostCapture(pointer_data_for(
                node, pointer_id,
            )));
        }
    }

    /// `hasPointerCapture`.
    pub fn has_pointer_capture(&self, node: NodeId, pointer_id: i32) -> bool {
        self.pointer_capture.get(&pointer_id) == Some(&node)
    }

    /// Drain queued attribute-change notifications (called after
    /// each delivered event, when the instance is back in place).
    fn flush_attr_changes(&mut self) {
        let pending = std::mem::take(&mut self.pending_attr_changes);
        for (node, name, value) in pending {
            let Some(&idx) = self.component_index.get(&node) else {
                continue;
            };
            let Some(mut instance) = self.components[idx].instance.take() else {
                // Still loaned (nested delivery): requeue for later.
                self.pending_attr_changes.push((node, name, value));
                continue;
            };
            instance.on_attribute_changed(self, &name, value.as_deref());
            self.components[idx].instance = Some(instance);
        }
    }

    /// Dispatch a custom event on a host element (the outward
    /// channel). `composed: true` lets it bubble past the host into
    /// the containing tree.
    pub fn emit_custom(
        &mut self,
        target: NodeId,
        name: impl Into<String>,
        detail: Option<String>,
        composed: bool,
    ) {
        self.dispatch(Event::Custom {
            name: name.into(),
            target,
            composed,
            detail,
        });
    }

    // ---- forms (HTML §4.10) ------------------------------------------------

    /// Construct the form's entry list — the Rust equivalent of
    /// `new FormData(form)`. Named, enabled controls in tree order;
    /// unchecked checkboxes/radios are skipped; submit buttons are
    /// excluded (they only contribute when they are the submitter).
    pub fn form_data(&self, form: NodeId) -> FormData {
        crate::form::collect_form_data(self.document.dom(), form, None)
    }

    /// `form.requestSubmit()`: queue a `Submit` event carrying the
    /// form's entry list. There is no network or navigation, so the
    /// default action is a no-op; apps consume the event (and may call
    /// `prevent_default` to mark it handled).
    pub fn request_submit(&mut self, form: NodeId) {
        self.request_submit_with(form, None);
    }

    /// Like [`Window::request_submit`], recording the activating submit
    /// button (its name/value then joins the entry list).
    pub fn request_submit_with(&mut self, form: NodeId, submitter: Option<NodeId>) {
        if !self.is_form(form) {
            return;
        }
        let data = crate::form::collect_form_data(self.document.dom(), form, submitter);
        self.dispatch(Event::Submit(SubmitData {
            target: form,
            submitter,
            data,
        }));
    }

    /// `form.reset()`: queue a `Reset` event. Unless prevented, controls
    /// return to the defaults captured when their widgets mounted.
    pub fn request_reset(&mut self, form: NodeId) {
        self.request_reset_with(form, None);
    }

    /// Like [`Window::request_reset`], recording the activating reset
    /// button.
    pub fn request_reset_with(&mut self, form: NodeId, submitter: Option<NodeId>) {
        if !self.is_form(form) {
            return;
        }
        self.dispatch(Event::Reset(ResetData {
            target: form,
            submitter,
        }));
    }

    fn is_form(&self, node: NodeId) -> bool {
        self.document
            .dom()
            .element(node)
            .is_some_and(|el| el.tag == "form")
    }

    // ---- focus (HTML §6.5) -------------------------------------------------

    /// The element that currently receives keyboard events
    /// (`Document.activeElement`). The document root means "body".
    pub fn active_element(&self) -> NodeId {
        self.focused
    }

    /// Run the spec's focus steps: blur the old element (focusout,
    /// blur), focus the new one (focusin, focus), with related
    /// targets. No-op if `node` is not focusable or already focused.
    /// Scroll containers are focusable (as in modern browsers), so
    /// keyboard scrolling can target them.
    /// Events are queued; drain delivers them.
    pub fn focus(&mut self, node: NodeId) -> bool {
        // The document root is always a valid focus target ("body").
        let is_root = node == self.document.root();
        let focusable = crate::is_focusable(self.document.dom(), node)
            || self.document.is_scroll_container(node);
        if node == self.focused || (!is_root && !focusable) {
            return false;
        }
        // `inert` subtrees can't receive focus.
        if self.document.dom().is_inert(node) && !is_root {
            return false;
        }
        // `delegatesFocus`: focusing the host focuses the first
        // focusable inside its shadow tree.
        if let Some(el) = self.document.dom().element(node) {
            if el.delegates_focus && el.shadow_root.is_some() {
                if let Some(sr) = self.document.dom().shadow_root(node) {
                    if let Some(first) =
                        crate::focus::sequential_order(self.document.dom(), &|_, _| false)
                            .into_iter()
                            .find(|&n| crate::focus::is_within(self.document.dom(), sr, n))
                    {
                        return self.focus(first);
                    }
                }
            }
        }
        // Modal `<dialog>`: focus trapped inside the innermost modal.
        if let Some(&modal) = self.modal_dialogs.last() {
            if !is_root
                && node != modal
                && !crate::focus::is_within(self.document.dom(), modal, node)
            {
                return false;
            }
        }
        let old = self.focused;
        self.release_mouse_capture(old);
        self.event_queue
            .push(Event::FocusOut(Event::focus_data(old, Some(node))));
        self.event_queue
            .push(Event::Blur(Event::focus_data(old, Some(node))));
        self.focused = node;
        self.document.mark_restyle();
        self.event_queue
            .push(Event::FocusIn(Event::focus_data(node, Some(old))));
        self.event_queue
            .push(Event::Focus(Event::focus_data(node, Some(old))));
        true
    }

    /// Move focus back to the document root ("blur the active element").
    pub fn blur(&mut self) {
        self.focus(self.document.root());
    }

    /// Tab / Shift+Tab: walk the sequential focus navigation order,
    /// wrapping around. No-op when no element is focusable. Scroll
    /// containers participate (they are focusable).
    pub fn move_focus(&mut self, forward: bool) {
        let order = {
            let doc = self.document.dom();
            let mut order =
                crate::focus::sequential_order(doc, &|_, n| self.document.is_scroll_container(n));
            // Modal dialog: trap focus inside the innermost modal.
            if let Some(&modal) = self.modal_dialogs.last() {
                order.retain(|&n| n == modal || crate::focus::is_within(doc, modal, n));
            }
            order
        };
        if order.is_empty() {
            // Keep focus on the modal itself.
            if let Some(&modal) = self.modal_dialogs.last() {
                self.focus(modal);
            }
            return;
        }
        let next = match order.iter().position(|&n| n == self.focused) {
            Some(i) => {
                let step = if forward { 1 } else { order.len() - 1 };
                order[(i + step) % order.len()]
            }
            None => order[0],
        };
        self.focus(next);
    }

    // ---- modal dialog -----------------------------------------------------

    /// `showModal()`: open a `<dialog>` modally, trap focus, emit `::backdrop`.
    pub fn show_modal(&mut self, dialog: NodeId) {
        // Route through `Window` so the `<dialog>` widget observes the
        // state-of-record attribute and restyles itself visible. A raw
        // `Document::set_attribute` left it `display: none`.
        self.set_attribute(dialog, "open", "true");
        self.set_attribute(dialog, "modal", "true");
        self.document.mark_dirty();
        if !self.modal_dialogs.contains(&dialog) {
            self.modal_dialogs.push(dialog);
        }
        self.focus(dialog);
    }

    /// `close()`: close a modal `<dialog>`, release focus trapping.
    pub fn close_modal(&mut self, dialog: NodeId) {
        self.remove_attribute(dialog, "open");
        self.remove_attribute(dialog, "modal");
        self.modal_dialogs.retain(|&n| n != dialog);
        // Don't leave focus on a now-hidden dialog.
        let focused_inside = self.focused == dialog
            || crate::focus::is_within(self.document.dom(), dialog, self.focused);
        if focused_inside {
            self.focus(self.document.root());
        }
        self.document.mark_dirty();
    }

    /// Is a modal `<dialog>` currently trapping focus?
    pub fn is_modal(&self, dialog: NodeId) -> bool {
        self.modal_dialogs.contains(&dialog)
    }

    /// Is any modal `<dialog>` open? The rest of the document is inert
    /// (focus + events + text selection) while one is.
    pub fn modal_open(&self) -> bool {
        !self.modal_dialogs.is_empty()
    }

    /// Is `target` allowed to receive interaction while a modal is
    /// open? Only the innermost modal and its descendants.
    fn modal_allows_target(&self, target: NodeId) -> bool {
        match self.modal_dialogs.last() {
            None => true,
            Some(&modal) => self.document.dom().is_descendant_or_self(target, modal),
        }
    }

    /// Would a press at `point` interact with content inside the
    /// modal (or is no modal open)? Used to block text selection
    /// behind the backdrop.
    fn point_allows_selection(&mut self, point: (f32, f32)) -> bool {
        // `inert` subtrees aren't selectable; a modal `<dialog>`
        // blocks selection outside itself.
        match self.document.hit_test(point, self.viewport) {
            Some(t) => {
                if self.document.dom().is_inert(t) {
                    return false;
                }
                if !self.modal_open() {
                    return true;
                }
                self.modal_allows_target(t)
            }
            None => !self.modal_open(),
        }
    }

    // ---- event dispatch ----------------------------------------------------

    /// End engine-owned drags on loss of platform pointer input.
    pub fn cancel_drag(&mut self) {
        if let Some(owner) = self.mouse_capture.take() {
            self.dispatch(Event::PointerCancel(pointer_data_for(owner, 0)));
        }
        self.cancel_selection_drag();
    }

    fn cancel_selection_drag(&mut self) {
        self.selecting = false;
        self.selection_scroll = None;
        self.scrollbar_drag = None;
    }

    /// Queue an input event for delivery. Default actions (focus on
    /// mousedown, Tab navigation, wheel scrolling) run AFTER
    /// listeners, and only if no listener called
    /// [`EventDispatch::prevent_default`] — the spec model.
    /// `Event::Resize` is the exception: viewport adoption is not a
    /// default action and cannot be prevented (CSSOM View §13.1).
    /// Call [`Window::pump`] to deliver the queue.
    ///
    /// Text selection is engine behavior handled here, before
    /// delivery: a left press on document (light-DOM) text starts a
    /// selection, dragging extends it, release ends it; shift+click
    /// extends the existing selection; a press elsewhere clears it.
    /// Changes queue a `Select` event after the input event.
    pub fn dispatch(&mut self, mut event: Event) {
        let target = event.target();
        match &mut event {
            Event::MouseDown(d) if d.buttons != 0 => {
                // :active while a button is held (any press sets it;
                // a release clears it).
                let t = target.map(|t| self.retargeted_target(t));
                if self.active != t {
                    self.active = t;
                    self.document.mark_restyle();
                }
                // Carry the count on each queued press, even when several
                // input events arrive before pump().
                if d.button == MouseButton::Left {
                    let now = self.now();
                    let target = t.or_else(|| self.hit_test((d.x, d.y)));
                    d.detail = 1;
                    if let Some((prev, x, y, when, count)) = self.last_mousedown
                        && Some(prev) == target
                        && !d.modifiers.shift
                        && (d.x - x).abs() <= 4.
                        && (d.y - y).abs() <= 4.
                        && now.saturating_sub(when) <= Duration::from_millis(500)
                    {
                        d.detail = count + 1;
                    }
                    self.last_mousedown = target
                        .filter(|_| d.detail < 3 && !d.modifiers.shift)
                        .map(|t| (t, d.x, d.y, now, d.detail));
                }
            }
            Event::MouseUp(_) | Event::PointerCancel(_) => {
                if self.active.take().is_some() {
                    self.document.mark_restyle();
                }
                self.cancel_selection_drag();
            }
            _ => {}
        }

        // Selection flow. The Select notification queues after the
        // input event that caused it.
        let mut select_event_at: Option<NodeId> = None;
        match &event {
            Event::MouseDown(d) if d.button == MouseButton::Left => {
                let point = (d.x, d.y);
                self.cancel_selection_drag();
                // A modal `<dialog>` blocks text selection behind it.
                let allowed = self.point_allows_selection(point);
                // A press on a scrollbar starts a thumb drag instead
                // of a text selection (and does not clear it).
                if allowed && !self.start_scrollbar_drag(point) {
                    let hit = self.document.hit_text(point, self.viewport);
                    match (hit, d.modifiers.shift) {
                        // Shift+click extends the existing selection.
                        (Some(p), true) if self.document.selection().is_some() => {
                            if self.extend_selection(p) {
                                select_event_at = Some(self.select_event_target(p));
                            }
                        }
                        (Some(p), _) => {
                            self.selecting = true;
                            let prev = self.document.selection();
                            self.document.set_selection(Some((p, p)));
                            if prev != Some((p, p)) {
                                select_event_at = Some(self.select_event_target(p));
                            }
                        }
                        // Press on non-text clears the selection.
                        (None, _) => {
                            self.selecting = false;
                            if self.document.selection().is_some() {
                                self.document.set_selection(None);
                                select_event_at = Some(self.document.root());
                            }
                        }
                    }
                }
            }
            Event::MouseMove(d) if self.scrollbar_drag.is_some() => {
                let drag = self.scrollbar_drag.unwrap();
                let pointer = if drag.vertical { d.y } else { d.x };
                let doc = &mut self.document;
                doc.relayout_if_needed(self.viewport);
                let current = match drag.container {
                    None => doc.page_scrollbar(drag.vertical, self.viewport),
                    Some(id) => doc
                        .layout
                        .as_ref()
                        .and_then(|layout| {
                            layout
                                .scroll_box(id)
                                .or_else(|| crate::find_box(layout, id))
                        })
                        .and_then(|lb| {
                            crate::Scrollbar::for_container(lb, &doc.styles, &doc.scroll)
                                .into_iter()
                                .flatten()
                                .find(|sb| sb.vertical == drag.vertical)
                        }),
                };
                if let Some(sb) = current {
                    let i = usize::from(drag.vertical);
                    let travel = sb.track[i + 2] - sb.thumb[i + 2];
                    if travel > 0. {
                        let value = (pointer - sb.track[i] - drag.grab) / travel * sb.max_offset;
                        doc.scroll_abs(drag.container, drag.vertical, value);
                    }
                } else {
                    self.scrollbar_drag = None;
                }
            }
            Event::MouseMove(d) if self.selecting => {
                let point = (d.x, d.y);
                let previous = self.selection_scroll.take();
                // Dragging a selection outside a modal can't extend
                // past the backdrop.
                if !self.point_allows_selection(point) {
                    // ignore
                } else if let Some(p) = self.document.hit_text(point, self.viewport) {
                    if self.extend_selection(p) {
                        select_event_at = Some(self.select_event_target(p));
                    }
                } else {
                    // Dragged off the text: auto-scroll the region
                    // toward the pointer and extend at its edge.
                    if let Some(previous) = previous {
                        self.selection_scroll = Some(SelectionScroll { point, ..previous });
                    } else {
                        select_event_at = self.autoscroll_selection(point, self.now(), 1.);
                    }
                }
            }
            _ => {}
        }
        self.event_queue.push(event);
        if let Some(target) = select_event_at {
            self.event_queue.push(Event::Select { target });
        }
    }

    fn select_click_unit(&mut self, data: &MouseData, line: bool) {
        let point = (data.x, data.y);
        if self.focus_in_component()
            || self.scrollbar_drag.is_some()
            || !self.point_allows_selection(point)
        {
            return;
        }
        let unit = self.document.click_unit(line, point, self.viewport);
        if let Some(unit) = unit
            && self.document.selection() != Some(unit)
        {
            self.document.set_selection(Some(unit));
            let target = self.select_event_target(unit.1);
            self.event_queue.push(Event::Select { target });
        }
    }

    /// Move the selection's focus end (drag / shift+click). Returns
    /// whether the selection changed.
    fn extend_selection(&mut self, p: crate::TextPoint) -> bool {
        if let Some((anchor, focus)) = self.document.selection() {
            if focus != p {
                self.document.set_selection(Some((anchor, p)));
                return true;
            }
        }
        false
    }

    /// The Select event target for an endpoint: the containing
    /// element (the text node's parent).
    fn select_event_target(&self, p: crate::TextPoint) -> NodeId {
        self.document
            .dom()
            .parent(p.node)
            .unwrap_or_else(|| self.document.root())
    }

    /// Drag selection past the edge of the scroll region: scroll the
    /// anchor's container (or the page) toward the pointer, then
    /// extend the selection at the region's clamped edge. Selected
    /// text that scrolls out of view stays selected (offsets are in
    /// text coordinates, not pixels). Returns the Select event target
    /// when the selection changed.
    fn autoscroll_selection(
        &mut self,
        point: (f32, f32),
        now: Duration,
        frames: f32,
    ) -> Option<NodeId> {
        let (anchor, _) = self.document.selection()?;
        if !crate::visual_connected(self.document.dom(), anchor.node)
            || !self.modal_allows_target(anchor.node)
        {
            return None;
        }
        let container = self.document.scrollable_ancestor(anchor.node);
        let vp = self.viewport;
        let region = match container {
            Some(n) => {
                let layout = self.document.layout_tree(vp);
                let b = crate::find_box(layout, n)?;
                [b.x, b.y, b.width, b.height]
            }
            None => [0.0, 0.0, vp.0, vp.1],
        };
        let step = |overshoot: f32| overshoot.clamp(-40.0, 40.0) * frames;
        let dx = if point.0 > region[0] + region[2] {
            step(point.0 - (region[0] + region[2]))
        } else if point.0 < region[0] {
            step(point.0 - region[0])
        } else {
            0.0
        };
        let dy = if point.1 > region[1] + region[3] {
            step(point.1 - (region[1] + region[3]))
        } else if point.1 < region[1] {
            step(point.1 - region[1])
        } else {
            0.0
        };
        if dx == 0.0 && dy == 0.0 {
            return None;
        }
        if region[2] < 1. || region[3] < 1. {
            return None;
        }
        let offset = |doc: &crate::Document| {
            container.map_or_else(|| doc.page_scroll(), |n| doc.scroll_offset(n))
        };
        let before = offset(&self.document);
        match container {
            Some(n) => self.document.scroll_by(n, dx, dy),
            None => self.document.scroll_page_by(dx, dy),
        }
        let after = offset(&self.document);
        let (w, h) = match container {
            Some(id) => self
                .document
                .scroll
                .extents
                .get(&id)
                .copied()
                .unwrap_or_default(),
            None => self.document.scroll.page_extent,
        };
        let can_move = |pos: f32, delta: f32, limit: f32| {
            (delta > 0. && pos < limit) || (delta < 0. && pos > 0.)
        };
        if before != after
            && (can_move(after.0, dx, w - region[2]) || can_move(after.1, dy, h - region[3]))
        {
            self.selection_scroll = Some(SelectionScroll {
                point,
                last: now,
                anchor: anchor.node,
            });
        }
        // Extend at the clamped edge point — the content just moved
        // under it, revealing further text to select.
        let clamped = (
            point.0.clamp(region[0], region[0] + region[2] - 1.0),
            point.1.clamp(region[1], region[1] + region[3] - 1.0),
        );
        let p = self.document.hit_text(clamped, vp)?;
        self.extend_selection(p)
            .then(|| self.select_event_target(p))
    }

    /// A press landed on a scrollbar: grab the thumb (or, on a track
    /// click, center the thumb under the pointer — the page-jump
    /// behavior) and start a drag. Returns true when the point was on
    /// a scrollbar; the press then starts no text selection and moves
    /// no focus.
    fn start_scrollbar_drag(&mut self, point: (f32, f32)) -> bool {
        let Some(sb) = self.document.scrollbar_at(point, self.viewport) else {
            return false;
        };
        let (pointer, track_start, track_len, thumb_start, thumb_len) = if sb.vertical {
            (point.1, sb.track[1], sb.track[3], sb.thumb[1], sb.thumb[3])
        } else {
            (point.0, sb.track[0], sb.track[2], sb.thumb[0], sb.thumb[2])
        };
        let travel = (track_len - thumb_len).max(0.0);
        let grab = if pointer >= thumb_start && pointer <= thumb_start + thumb_len {
            pointer - thumb_start
        } else {
            thumb_len / 2.0
        };
        let value = if travel > 0.0 {
            (pointer - track_start - grab) / travel * sb.max_offset
        } else {
            0.0
        };
        self.document.scroll_abs(sb.container, sb.vertical, value);
        self.scrollbar_drag = Some(ScrollbarDrag {
            container: sb.container,
            vertical: sb.vertical,
            grab,
        });
        true
    }

    /// Default actions, run after delivery unless prevented. May
    /// enqueue follow-up events (focus changes), delivered on the
    /// next pump. (Resize is not here: viewport adoption is not a
    /// default action — see `propagate`.)
    ///
    /// `mousedown_focus` is the focus target computed BEFORE delivery
    /// (see `propagate`) — components may mutate the DOM mid-event,
    /// e.g. a widget re-render detaching the hit node.
    fn run_default_action(&mut self, dispatch: &EventDispatch, mousedown_focus: Option<NodeId>) {
        match &dispatch.event {
            Event::MouseDown(data) => {
                // Scrollbar presses start a drag instead of focusing.
                if data.button == MouseButton::Left && self.scrollbar_drag.is_none() {
                    if let Some(t) = mousedown_focus {
                        self.focus(t);
                    }
                }
                // Deliver after the second press and before a possible
                // third press already waiting in this batch.
                if data.button == MouseButton::Left {
                    match data.detail {
                        2 => self.propagate(&Event::DblClick(*data)),
                        3 => self.select_click_unit(data, true),
                        _ => {}
                    }
                }
            }
            Event::DblClick(data) => self.select_click_unit(data, false),
            // Activation behavior for submit/reset buttons: a click on
            // the button (or any descendant, including its shadow
            // chrome) submits or resets the owning form.
            Event::Click(data) => {
                let Some(target) = data.target else { return };
                let target = self.retargeted_target(target);
                if data.button == MouseButton::Left {
                    self.request_picker(target, false);
                }
                let found = {
                    let doc = self.document.dom();
                    crate::form::click_activation(doc, target).and_then(|(button, action)| {
                        crate::form::owner_form(doc, button).map(|form| (form, button, action))
                    })
                };
                if let Some((form, button, action)) = found {
                    match action {
                        crate::form::Activation::Submit => {
                            self.request_submit_with(form, Some(button));
                        }
                        crate::form::Activation::Reset => {
                            self.request_reset_with(form, Some(button));
                        }
                    }
                }
            }
            Event::KeyDown(data) if data.key == "Tab" => {
                self.move_focus(!data.modifiers.shift);
            }
            Event::KeyDown(data)
                if !data.repeat
                    && (data.key == "F4" || (data.modifiers.alt && data.key == "ArrowDown")) =>
            {
                self.request_picker(self.focused, false);
            }
            Event::KeyDown(data)
                if !data.repeat
                    && matches!(data.key.as_str(), "Enter" | " ")
                    && self.document.dom().element(self.focused).is_some_and(|el| {
                        el.tag == "input"
                            && el
                                .attr("type")
                                .is_some_and(|ty| ty.eq_ignore_ascii_case("file"))
                    }) =>
            {
                self.request_picker(self.focused, true);
            }
            // Existing file-request listeners may cancel or satisfy the request.
            Event::Custom {
                name,
                target,
                detail: Some(old),
                ..
            } if name == "file-request" => {
                if self
                    .document
                    .dom()
                    .element(*target)
                    .is_some_and(|el| el.attr("value").unwrap_or("") == old)
                {
                    self.emit_custom(*target, "show-picker", None, false);
                }
            }
            // Implicit submission: Enter in a single-line text entry
            // activates the form's default submit button, or (with no
            // button) submits when the form has exactly one text entry.
            // `textarea` and widget-internal fields are excluded.
            Event::KeyDown(data) if data.key == "Enter" => {
                let focused = self.focused;
                let plan = {
                    let doc = self.document.dom();
                    if !crate::form::is_text_entry(doc, focused) {
                        None
                    } else {
                        crate::form::owner_form(doc, focused).and_then(|form| {
                            match crate::form::default_submit_button(doc, form) {
                                Some(button) => Some((form, Some(button))),
                                None if crate::form::text_entry_count(doc, form) == 1 => {
                                    Some((form, None))
                                }
                                None => None,
                            }
                        })
                    }
                };
                match plan {
                    // The spec's implicit submission fires a click on
                    // the default button; that click's default action
                    // performs the actual submit (and records the
                    // submitter). A click listener may cancel it.
                    Some((_, Some(button))) => {
                        self.dispatch(Event::Click(MouseData {
                            target: Some(button),
                            x: 0.0,
                            y: 0.0,
                            button: MouseButton::Left,
                            buttons: 0,
                            modifiers: data.modifiers,
                            detail: 0,
                            related_target: None,
                        }));
                    }
                    Some((form, None)) => self.request_submit(form),
                    None => {}
                }
            }
            // Reset's default action: restore every control's
            // mount-time default. Attribute writes notify the widgets.
            Event::Reset(data) => {
                let updates = crate::form::reset_updates(self.document.dom(), data.target);
                for (node, name, value) in updates {
                    self.set_attribute(node, name, &value);
                }
            }
            // Document-level clipboard keys. Components (widgets with
            // their own selections) handle their own — skip when the
            // focus is inside one.
            Event::KeyDown(data)
                if data.modifiers.ctrl
                    && !data.modifiers.meta
                    && matches!(data.key.as_str(), "c" | "x" | "v")
                    && !self.focus_in_component() =>
            {
                self.clipboard_key(&data.key.clone());
            }
            // Keyboard scrolling: arrows/page keys scroll the focused
            // element's nearest scroller (or the page); Home/End go
            // to the edges. Components own their keys (text fields
            // move the caret instead).
            Event::KeyDown(data)
                if !data.modifiers.ctrl && !data.modifiers.meta && !self.focus_in_component() =>
            {
                let focused = self.focused;
                let vp = self.viewport;
                self.document.scroll_key(focused, &data.key, vp);
            }
            Event::Wheel(data) => {
                // Line-mode (mouse wheel): one notch ≈ 53px, matching
                // the browser/desktop scroll distance; pixel deltas
                // (touchpads) are exact.
                let scale = match data.delta_mode {
                    crate::DeltaMode::Line => 53.0,
                    _ => 1.0,
                };
                if let Some(t) = dispatch.target() {
                    self.document.ensure_scroll_ranges();
                    match self.document.scrollable_ancestor(t) {
                        Some(container) => {
                            self.document.scroll_by(
                                container,
                                data.delta_x * scale,
                                data.delta_y * scale,
                            );
                        }
                        // No clipping ancestor: scroll the page.
                        None => {
                            self.document
                                .scroll_page_by(data.delta_x * scale, data.delta_y * scale);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn update_hover(&mut self, target: Option<NodeId>) {
        if self.hovered == target {
            return;
        }
        let old = self.hovered;
        // Hover enter/leave chains: every node entered/left, not just
        // the target. `related_target` = the other end of the move.
        let old_chain = old
            .map(|n| self.propagation_path(n, true))
            .unwrap_or_default();
        let new_chain = target
            .map(|n| self.propagation_path(n, true))
            .unwrap_or_default();
        self.hovered = target;
        self.document.set_hover(target);
        // Deliver boundary events before the move that caused them.
        for &n in old_chain.iter().filter(|n| !new_chain.contains(n)) {
            self.propagate(&Event::MouseLeave(mouse_data(n, target)));
            self.run_microtasks();
            self.propagate(&Event::PointerLeave(pointer_data(n, target)));
            self.run_microtasks();
        }
        for &n in new_chain.iter().filter(|n| !old_chain.contains(n)) {
            self.propagate(&Event::MouseEnter(mouse_data(n, old)));
            self.run_microtasks();
            self.propagate(&Event::PointerEnter(pointer_data(n, old)));
            self.run_microtasks();
        }
    }

    /// Is the focused element a component host or inside a shadow
    /// tree? Components handle their own clipboard keys (widgets with
    /// text selections do).
    fn focus_in_component(&self) -> bool {
        self.component_index.contains_key(&self.focused)
            || crate::style::scope_of(self.document.dom(), self.focused).is_some()
    }

    /// Document-level cut/copy/paste. Copy/cut read the current
    /// light-DOM selection (widget selections reference shadow text —
    /// the widget handles those keys itself). Cut copies but does not
    /// delete: document text is not editable. Paste delivers a `Paste`
    /// event with the clipboard text to the focused element — nothing
    /// at document level is editable, so there is no insertion.
    fn clipboard_key(&mut self, key: &str) {
        match key {
            "c" | "x" => {
                let light = self.document.selection().is_some_and(|(a, b)| {
                    let doc = self.document.dom();
                    crate::style::scope_of(doc, a.node).is_none()
                        && crate::style::scope_of(doc, b.node).is_none()
                });
                if !light {
                    return;
                }
                let Some(text) = self.document.selected_text(self.viewport) else {
                    return;
                };
                self.clipboard.set_text(text.clone());
                let target = self
                    .document
                    .selection()
                    .and_then(|(_, f)| self.document.dom().parent(f.node))
                    .unwrap_or_else(|| self.document.root());
                let data = ClipboardData {
                    target: Some(target),
                    text,
                };
                self.event_queue.push(if key == "c" {
                    Event::Copy(data)
                } else {
                    Event::Cut(data)
                });
            }
            "v" => {
                if let Some(text) = self.clipboard.get_text() {
                    let target = self.focused;
                    self.event_queue.push(Event::Paste(ClipboardData {
                        target: Some(target),
                        text,
                    }));
                }
            }
            _ => {}
        }
    }

    /// Take the raw event queue without delivering (engine-produced
    /// focus events plus dispatched input events, in order).
    pub fn drain_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.event_queue)
    }

    /// Detached-node cleanup, run at the top of every pump and scene
    /// build: nodes removed from the document must not keep focus,
    /// selection, caret, hover/active state, or live component
    /// instances. Focus falls back to the root (the "focus the body"
    /// behavior) with the usual event sequence.
    fn sweep_detached(&mut self) {
        self.mouse_capture = self.mouse_capture_target();
        let root = self.document.root();
        if self.focused != root && !self.document.is_connected(self.focused) {
            self.focus(root);
        }
        let sel_gone = self.document.selection().is_some_and(|(a, f)| {
            !self.document.is_connected(a.node) || !self.document.is_connected(f.node)
        });
        if sel_gone {
            self.document.set_selection(None);
        }
        let caret_gone = self
            .document
            .caret()
            .is_some_and(|(p, _)| !self.document.is_connected(p.node));
        if caret_gone {
            self.document.set_caret(None);
        }
        if self.hovered.is_some_and(|n| !self.document.is_connected(n)) {
            self.hovered = None;
            self.document.set_hover(None);
        }
        if self.active.is_some_and(|n| !self.document.is_connected(n)) {
            self.active = None;
            self.document.mark_restyle();
        }
        // Components on detached hosts get their `on_disconnected`
        // callback, then are dropped.
        if self
            .components
            .iter()
            .any(|c| !self.document.is_connected(c.host))
        {
            let comps = std::mem::take(&mut self.components);
            let mut keep = Vec::new();
            let mut gone = Vec::new();
            for c in comps {
                if self.document.is_connected(c.host) {
                    keep.push(c);
                } else {
                    gone.push(c);
                }
            }
            self.components = keep;
            self.component_index = self
                .components
                .iter()
                .enumerate()
                .map(|(i, c)| (c.host, i))
                .collect();
            for mut entry in gone {
                if let Some(mut instance) = entry.instance.take() {
                    instance.on_disconnected(self);
                }
            }
        }
    }

    /// Deliver all queued events: propagate each through the
    /// component chain, then to listeners along the path. Scripts
    /// activate on the first pump.
    ///
    /// This is the event-loop turn: each event is a task; microtasks
    /// drain after every task; due timers then fire (each a task);
    /// events queued by any of those are delivered before returning
    /// (bounded fixed point, like the component upgrade scan).
    pub fn pump(&mut self) {
        self.sweep_detached();
        self.activate_scripts();
        self.upgrade_components();
        let mut notified_slots = std::collections::HashSet::new();
        let now = self.now();
        if self
            .selection_scroll
            .as_ref()
            .is_some_and(|s| now >= s.last + SELECTION_TICK)
        {
            self.tick_selection_scroll(now);
        }
        for _ in 0..32 {
            let mut did_work = false;
            // Microtasks queued outside a task (by the embedder or a
            // script) run before the next task — the spec's "perform
            // a microtask checkpoint" when the stack empties. Pending
            // mutation records also wake the checkpoint.
            if !self.microtasks.is_empty() || self.document.has_mutation_records() {
                self.run_microtasks();
                did_work = true;
            }
            let events = std::mem::take(&mut self.event_queue);
            for event in events {
                self.deliver_queued_event(event);
                // A microtask checkpoint after every task.
                self.run_microtasks();
                did_work = true;
            }
            // Slot assignments may have changed with the mutations
            // above; diff and queue SlotChange before draining.
            self.document.check_slot_changes(&mut notified_slots);
            // Engine-produced events (Scroll, SlotChange).
            let pending = self.document.drain_pending_events();
            for event in pending {
                self.propagate(&event);
                self.run_microtasks();
                did_work = true;
            }
            // Due timers fire, in deadline order.
            if self.fire_due_timers() > 0 {
                did_work = true;
            }
            if !did_work {
                break;
            }
        }
        self.sync_style_state();
    }

    fn deliver_queued_event(&mut self, mut event: Event) {
        // Resolve capture in delivery order so a queued press can
        // capture before the moves and release in the same batch.
        match &mut event {
            Event::MouseMove(data) => {
                if let Some(owner) = self.mouse_capture_target() {
                    data.target = Some(owner);
                }
                self.update_hover(data.target);
            }
            Event::MouseUp(data) if data.button == MouseButton::Left => {
                if let Some(owner) = self.mouse_capture_target() {
                    let physical_target = data.target;
                    data.target = Some(owner);
                    self.propagate(&event);
                    self.release_mouse_capture(owner);
                    self.update_hover(physical_target.filter(|&node| {
                        self.document.is_connected(node)
                            && !self.document.dom().is_inert(node)
                            && self.modal_allows_target(node)
                    }));
                    return;
                }
                self.mouse_capture = None;
            }
            Event::PointerCancel(_) => self.mouse_capture = None,
            _ => {}
        }
        self.propagate(&event);
        if matches!(event, Event::MouseDown(_))
            && let Some(owner) = self.mouse_capture_target()
        {
            self.update_hover(Some(owner));
        }
    }

    /// Where an event targeted at `node` is treated as targeted for
    /// default actions and hover: the innermost component host.
    pub fn retargeted_target(&self, node: NodeId) -> NodeId {
        self.document
            .dom()
            .containing_component_host(node)
            .unwrap_or(node)
    }

    /// The element a mousedown focuses: the (retargeted) hit element
    /// if focusable, else its nearest ancestor that is focusable or a
    /// scroll container (clicking inside a scroller arms keyboard
    /// scrolling for it), else the document root — clicking
    /// non-focusable content moves focus to the "body", like browsers.
    fn focus_target_for(&self, node: NodeId) -> NodeId {
        let mut cur = self.retargeted_target(node);
        loop {
            if crate::is_focusable(self.document.dom(), cur)
                || self.document.is_scroll_container(cur)
            {
                return cur;
            }
            match self.document.dom().composed_parent(cur) {
                Some(p) => cur = p,
                None => return self.document.root(),
            }
        }
    }

    /// The propagation path: the flat-tree chain from the target
    /// upward — light ancestors, then (for slotted content) through
    /// the assigned slot into the shadow tree, crossing boundaries
    /// for composed events only.
    fn propagation_path(&self, target: NodeId, composed: bool) -> Vec<NodeId> {
        let doc = self.document.dom();
        let mut path = vec![target];
        let mut cur = target;
        while let Some(p) = doc.composed_parent(cur) {
            if matches!(doc.kind(cur), dom::NodeKind::ShadowRoot) && !composed {
                break;
            }
            path.push(p);
            cur = p;
        }
        path
    }

    fn propagate(&mut self, event: &Event) {
        // `inert`: events are not dispatched to inert subtrees.
        if let Some(t) = event.target() {
            if self.document.dom().is_inert(t) {
                return;
            }
            // Opening a modal moves focus inside it. The previous control
            // still needs its queued blur events to clear editing state.
            if !self.modal_allows_target(t) && !matches!(event, Event::Blur(_) | Event::FocusOut(_))
            {
                return;
            }
        }
        let mut dispatch = EventDispatch {
            event: event.clone(),
            propagation_stopped: false,
            immediate_stopped: false,
            default_prevented: false,
        };
        let Some(target) = event.target() else {
            // Window-level event (e.g. Resize): no capture/bubble
            // distinction — root listeners fire regardless of their
            // phase registration.
            //
            // Resize: adopt the new viewport FIRST, and not as a
            // default action. Per CSSOM View §13.1 the viewport change
            // is the source of truth and `resize` a non-cancelable,
            // after-the-fact notification fired at the Window — neither
            // `prevent_default` nor `stop_propagation` can veto the
            // reflow, and listeners already observe the new size.
            if let Event::Resize { width, height } = &dispatch.event {
                let size = (*width, *height);
                if self.viewport != size {
                    self.viewport = size;
                    self.document.adopt_viewport(size);
                }
            }
            self.deliver_to_path(&mut dispatch, &[self.document.root()], true);
            if !dispatch.propagation_stopped() {
                self.deliver_to_path(&mut dispatch, &[self.document.root()], false);
            }
            if !dispatch.default_prevented() {
                self.run_default_action(&dispatch, None);
            }
            return;
        };

        let path = self.propagation_path(target, event.composed());

        // Pointer capture: all events for `pointer_id` go to the
        // capture node while it is set.
        let mut event = event.clone();
        if let Some(pid) = pointer_id_of(&event)
            && let Some(&capture) = self.pointer_capture.get(&pid)
        {
            event = event.retargeted(capture);
        }
        // PointerUp / PointerCancel releases capture.
        if matches!(&event, Event::PointerUp(_) | Event::PointerCancel(_))
            && let Some(pid) = pointer_id_of(&event)
        {
            if let Some(node) = self.pointer_capture.remove(&pid) {
                let _ = self.dispatch(Event::PointerLostCapture(pointer_data_for(node, pid)));
            }
        }
        let event = &event;

        // A mousedown's focus target is computed BEFORE delivery: the
        // spec's focus target is the event's original target, and
        // components may mutate the DOM mid-propagation (a widget
        // re-render can detach the hit node, orphaning the ancestor
        // walk).
        let mousedown_focus = if matches!(event, Event::MouseDown(d) if d.button == MouseButton::Left)
        {
            Some(self.focus_target_for(target))
        } else {
            None
        };

        // Components first (per-element by design; see docs): each
        // component sees the target as it appears in that component's
        // own tree. A target inside the component's shadow tree is the
        // true target; a target from a nested tree is the boundary
        // node (the host) where the event entered this tree; slotted
        // light content is the assigned slot.
        let reported = reported_targets(self.document.dom(), &path);
        for &node in &path {
            let Some(&idx) = self.component_index.get(&node) else {
                continue;
            };
            let host = self.components[idx].host;
            // The entry node of the component's tree is the reported
            // target of the node just below the component's shadow
            // root on the path. When the shadow root is absent (the
            // event targets the host itself or arrives from outside),
            // the component sees its host.
            let component_target = match self.document.dom().shadow_root(host) {
                Some(sr) => match path.iter().position(|&n| n == sr) {
                    Some(pos) if pos > 0 => reported[pos - 1],
                    _ => host,
                },
                None => host,
            };
            let ev = if component_target == event.target().unwrap() {
                event.clone()
            } else {
                event.retargeted(component_target)
            };
            let mut instance = self.components[idx].instance.take().unwrap();
            instance.on_event(self, &ev);
            self.components[idx].instance = Some(instance);
            self.flush_attr_changes();
        }

        // The path ends at the document root unless the event is
        // non-composed inside a shadow tree (stops at the boundary)
        // or the target is detached (its own root). Either way the
        // COLLECTED path gets its listeners — only default actions
        // require reaching the document.
        let reached_document = matches!(path.last(), Some(&n) if n == self.document.root());

        // Capture phase: root → target. Then bubble: target → root.
        self.deliver_to_path(&mut dispatch, &path, true);
        if !dispatch.propagation_stopped() {
            self.deliver_to_path(&mut dispatch, &path, false);
        }
        self.flush_attr_changes();

        if reached_document && !dispatch.default_prevented() {
            self.run_default_action(&dispatch, mousedown_focus);
        }
    }

    /// Deliver `dispatch` to listeners registered on path nodes for
    /// the given phase. Capture walks root → target, bubble target →
    /// root. Each listener sees the target retargeted for its own
    /// tree depth. `stop_propagation` halts the walk; `once`
    /// listeners are removed after firing.
    fn deliver_to_path(&mut self, dispatch: &mut EventDispatch, path: &[NodeId], capture: bool) {
        let doc = self.document.dom();
        let true_target = dispatch.event.target().unwrap_or(path[0]);
        // Segment-based retargeting: the path is partitioned into
        // per-tree segments (light DOM, each shadow tree, each
        // shadow-root marker). A listener sees the FIRST node of its
        // segment as the target — the true target in the innermost
        // tree, the boundary node (host or slot) elsewhere.
        let reported = reported_targets(doc, path);

        let order: Vec<usize> = if capture {
            (0..path.len()).rev().collect()
        } else {
            (0..path.len()).collect()
        };

        // Listeners taken out so they can register/remove listeners
        // and mutate the window while running; additions during
        // delivery stay in self.listeners and survive.
        let mut listeners = std::mem::take(&mut self.listeners);
        'walk: for &i in &order {
            if dispatch.propagation_stopped() {
                break;
            }
            let node = path[i];
            let target = reported[i];
            let is_target_node = target == true_target && node == path[0];
            let ev = if is_target_node {
                dispatch.event.clone()
            } else {
                dispatch.event.retargeted(target)
            };
            let mut fired_once = Vec::new();
            for (li, entry) in listeners.iter_mut().enumerate() {
                if entry.node != node || entry.handler.is_none() || entry.capture != capture {
                    continue;
                }
                let mut d = EventDispatch {
                    event: ev.clone(),
                    propagation_stopped: dispatch.propagation_stopped(),
                    immediate_stopped: dispatch.immediate_stopped(),
                    default_prevented: dispatch.default_prevented(),
                };
                if let Some(handler) = entry.handler.as_mut() {
                    handler(self, &mut d);
                }
                dispatch.propagation_stopped =
                    dispatch.propagation_stopped() || d.propagation_stopped();
                dispatch.immediate_stopped = dispatch.immediate_stopped() || d.immediate_stopped();
                dispatch.default_prevented = dispatch.default_prevented() || d.default_prevented();
                if entry.once {
                    fired_once.push(li);
                }
                if dispatch.immediate_stopped() {
                    break; // no further listeners on this node, then stop walk
                }
                if dispatch.propagation_stopped() {
                    break 'walk;
                }
            }
            for li in fired_once {
                listeners[li].handler = None;
            }
        }
        let mut kept: Vec<ListenerEntry> = listeners
            .into_iter()
            .filter(|e| e.handler.is_some())
            .collect();
        kept.append(&mut self.listeners);
        self.listeners = kept;
    }

    // ---- component lifecycle ----------------------------------------------

    fn upgrade_components(&mut self) {
        if self.component_defs.is_empty() {
            return;
        }
        // Fixed-point: creating a component can add component-tagged
        // elements inside its shadow tree (nested components).
        for _ in 0..32 {
            if self.upgrade_pass() == 0 {
                break;
            }
        }
    }

    fn upgrade_pass(&mut self) -> usize {
        let mut to_create: Vec<(NodeId, String)> = Vec::new();
        {
            let doc = self.document.dom();
            // Scan from the document root: the walk descends into
            // shadow roots itself (the push below), so starting from
            // tree_roots() would visit shadow content twice and
            // create nested components twice.
            let mut stack = vec![doc.root()];
            while let Some(n) = stack.pop() {
                if let dom::NodeKind::Element(el) = doc.kind(n) {
                    if self.component_index.contains_key(&n) {
                        // Already upgraded; still descend (a
                        // component's subtree may hold more).
                    } else if let Some(def) = self.component_defs.get(&el.tag) {
                        let _ = def;
                        to_create.push((n, el.tag.clone()));
                        continue; // instance will build its subtree
                    }
                    if let Some(sr) = el.shadow_root {
                        stack.push(sr);
                    }
                }
                for &c in doc.children(n).iter().rev() {
                    stack.push(c);
                }
            }
        }
        let created = to_create.len();
        for (host, tag) in to_create {
            // Take the factory out so it can hold `&mut Window`.
            let mut factory = self.component_defs.remove(&tag).unwrap();
            let instance = factory(host, self);
            self.component_defs.insert(tag, factory);
            let observed = instance
                .observed_attributes()
                .iter()
                .map(|s| s.to_string())
                .collect();
            let stylesheet = instance.stylesheet();
            let idx = self.components.len();
            self.components.push(ComponentEntry {
                host,
                observed,
                instance: Some(instance),
            });
            self.component_index.insert(host, idx);
            // Scoped styles: the component's stylesheet matches only
            // inside its shadow tree.
            if !stylesheet.is_empty() {
                if let Some(sr) = self.document.dom().shadow_root(host) {
                    self.document.add_scoped_styles(sr, stylesheet);
                }
            }
            // Per-component scoped script, run once after mounting.
            if let Some(instance) = self.components[idx].instance.take() {
                let mut instance = instance;
                instance.script(self);
                self.components[idx].instance = Some(instance);
            }
        }
        created
    }

    fn activate_scripts(&mut self) {
        if self.scripts_activated {
            return;
        }
        self.scripts_activated = true;
        let pending = std::mem::take(&mut self.scripts_pending);
        for name in pending {
            // Take the factory out so it can hold `&mut Window`.
            if let Some(mut factory) = self.script_defs.remove(&name) {
                factory(self);
                self.script_defs.insert(name, factory);
            }
        }
    }

    // ---- rendering ----------------------------------------------------------

    fn sync_style_state(&mut self) {
        let focused = (self.focused != self.document.root()).then_some(self.focused);
        self.document.set_style_state(style::StyleState {
            focused,
            hovered: self.hovered,
            active: self.active,
        });
    }

    // Frame and timer wake-ups share the last timestamp so that a
    // pump followed by a redraw cannot apply the same interval twice.
    fn tick_selection_scroll(&mut self, now: Duration) -> bool {
        let mut selected = false;
        if let Some(SelectionScroll {
            point,
            last,
            anchor,
        }) = self.selection_scroll.take()
            && self
                .document
                .selection()
                .is_some_and(|(a, _)| a.node == anchor)
            && self.point_allows_selection(point)
        {
            let elapsed = now.saturating_sub(last);
            if elapsed.is_zero() {
                self.selection_scroll = Some(SelectionScroll {
                    point,
                    last,
                    anchor,
                });
            } else if let Some(target) =
                self.autoscroll_selection(point, now, elapsed.as_secs_f32() * 60.)
            {
                self.event_queue.push(Event::Select { target });
                selected = true;
            }
        }
        selected
    }

    /// The scene to paint this frame. Animation-frame callbacks run
    /// first (before the scene is built — they may dirty it).
    pub fn scene(&mut self) -> &paint::Scene {
        self.sweep_detached();
        self.upgrade_components();
        self.activate_scripts();
        self.sync_style_state();
        self.run_animation_frame_callbacks();
        let now = self.now();
        self.document.advance_animations(now, self.viewport);
        let pending = self.document.pending_events.len();
        self.document.tick_motion(now);
        let selected = self.tick_selection_scroll(now);
        // A release may reach the scroll limit on the last scheduled frame.
        // Deliver its notification even if no further input arrives.
        if selected || self.document.pending_events.len() > pending {
            self.pump();
        }
        // Paint hooks: when the scene is stale, lay out first (the
        // hooks see their host's content-box size), then collect the
        // fragments of components that custom-paint.
        if self.document.scene_is_stale() {
            let layout = self.document.layout_tree(self.viewport);
            let mut fragments = std::collections::HashMap::new();
            for entry in &self.components {
                let Some(instance) = &entry.instance else {
                    continue;
                };
                let Some(b) = crate::find_box(layout, entry.host) else {
                    continue;
                };
                let mut ctx = crate::Canvas2d::new(b.width, b.height);
                if instance.paint(&mut ctx, b.width, b.height) {
                    fragments.insert(entry.host, ctx);
                }
            }
            return self.document.scene_with_fragments(self.viewport, fragments);
        }
        self.document.scene(self.viewport)
    }

    /// Whether the engine wants continuous frames (running
    /// transitions/animations, or pending animation-frame callbacks) —
    /// the embedder should keep repainting while true.
    pub fn wants_frame(&self) -> bool {
        self.selection_scroll.is_some() || self.document.animating() || !self.raf_queue.is_empty()
    }

    /// Resolve a point (CSS pixels) to the deepest node containing
    /// it, browser-style: the TRUE target — a hit inside a component
    /// returns the internal node. Retargeting to the host happens per
    /// listener during propagation (and in default actions via
    /// [`Window::retargeted_target`]), so the innermost component
    /// always sees the real target, like the platform.
    pub fn hit_test(&mut self, point: (f32, f32)) -> Option<NodeId> {
        self.sweep_detached();
        self.upgrade_components();
        self.sync_style_state();
        let viewport = self.viewport;
        self.document.hit_test(point, viewport)
    }
}

impl Document {
    pub(crate) fn images_mut(&mut self) -> &mut ImagesMap {
        &mut self.images
    }
}

fn pointer_id_of(event: &Event) -> Option<i32> {
    match event {
        Event::PointerDown(d)
        | Event::PointerUp(d)
        | Event::PointerMove(d)
        | Event::PointerEnter(d)
        | Event::PointerLeave(d)
        | Event::PointerOver(d)
        | Event::PointerOut(d)
        | Event::PointerCancel(d)
        | Event::PointerCapture(d)
        | Event::PointerLostCapture(d) => Some(d.pointer_id),
        _ => None,
    }
}

fn pointer_data_for(node: NodeId, pointer_id: i32) -> crate::PointerData {
    crate::PointerData {
        target: Some(node),
        pointer_id,
        pointer_type: crate::PointerType::Mouse,
        is_primary: true,
        x: 0.0,
        y: 0.0,
        button: MouseButton::Left,
        buttons: 0,
        pressure: 0.0,
        width: 1.0,
        height: 1.0,
        modifiers: crate::Modifiers::NONE,
    }
}

fn mouse_data(target: NodeId, related: Option<NodeId>) -> MouseData {
    MouseData {
        target: Some(target),
        x: 0.0,
        y: 0.0,
        button: MouseButton::Left,
        buttons: 0,
        modifiers: crate::Modifiers::NONE,
        detail: 0,
        related_target: related,
    }
}

fn pointer_data(target: NodeId, related: Option<NodeId>) -> crate::PointerData {
    let _ = related;
    let mut d = pointer_data_for(target, 0);
    d.target = Some(target);
    d
}

/// Per-node retargeted target along a propagation path.
///
/// The path is partitioned into per-tree segments (light DOM, each
/// shadow tree, each shadow-root marker). Every node in a segment
/// reports the FIRST node of that segment: the true target in the
/// innermost tree, the boundary node (host or slot) elsewhere.
fn reported_targets(doc: &dom::Document, path: &[NodeId]) -> Vec<NodeId> {
    let seg_key = |n: NodeId| -> (Option<NodeId>, bool) {
        if matches!(doc.kind(n), dom::NodeKind::ShadowRoot) {
            (Some(n), true)
        } else {
            (crate::style::scope_of(doc, n), false)
        }
    };
    let mut out = Vec::with_capacity(path.len());
    let mut seg_start = 0;
    for (i, &n) in path.iter().enumerate() {
        if i > 0 && seg_key(n) != seg_key(path[i - 1]) {
            seg_start = i;
        }
        out.push(path[seg_start]);
    }
    out
}
