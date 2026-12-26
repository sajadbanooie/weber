//! Two resizable panes with a focusable separator.

use std::{cell::Cell, rc::Rc};

use dom::NodeId;
use ui::{Component, Event, InputData, InputKind, ListenerOpts, MouseButton, Window};

const KEY_STEP: i32 = 5;

pub struct Splitter {
    host: NodeId,
    row: NodeId,
    primary: NodeId,
    divider: NodeId,
    secondary: NodeId,
    drag: Rc<Cell<Option<Drag>>>,
    previous: Option<i32>,
}

#[derive(Clone, Copy)]
struct Drag {
    host: NodeId,
    panes: [NodeId; 2],
    row: NodeId,
    divider: NodeId,
    pointer: Option<i32>,
    horizontal: bool,
    resize_on_release: bool,
    start: f32,
    origin: f32,
    live: f32,
    travel: f32,
}

fn size_pane(window: &mut Window, pane: NodeId, size: f32, preview: bool) {
    let doc = window.document();
    let hidden = doc.dom().element(pane).unwrap().attr("inert").is_some();
    if size == 0. {
        if !hidden {
            doc.set_attribute(pane, "inert", "");
            doc.set_default_style(pane, "display:none;");
        }
    } else {
        if hidden {
            doc.remove_attribute(pane, "inert");
        }
        if !preview || hidden {
            let css = format!("flex:{size} 1 0px; min-width:0; min-height:0; overflow:hidden;");
            if doc.dom().default_style(pane) != Some(css.as_str()) {
                doc.set_default_style(pane, &css);
            }
        }
    }
}

impl Drag {
    fn value_at(self, window: &mut Window, x: f32, y: f32) -> Option<f32> {
        let point = if self.horizontal { y } else { x };
        let (_, min, max) = position(window, self.host);
        point.is_finite().then(|| {
            (self.origin + (point - self.start) / self.travel * 100.).clamp(min as f32, max as f32)
        })
    }

    fn update(mut self, active: &Cell<Option<Self>>, window: &mut Window, x: f32, y: f32) {
        if let Some(value) = self.value_at(window, x, y) {
            if self.resize_on_release {
                let offset = (value - self.origin) / 100. * self.travel;
                let (x, y) = if self.horizontal {
                    (0., offset)
                } else {
                    (offset, 0.)
                };
                window.motion(self.divider).translate(x, y);
            } else if self.live != value {
                self.live = value;
                active.set(Some(self));
                let next = value.round() as i32;
                if position(window, self.host).0 == next {
                    self.resize(window, value);
                } else {
                    change(window, self.host, next);
                }
            }
        }
    }

    fn resize(self, window: &mut Window, value: f32) {
        for (pane, size) in self.panes.into_iter().zip([value, 100. - value]) {
            size_pane(window, pane, size, true);
        }
        window.update_layout(self.row, |sizes| {
            sizes.set_flex_grow(self.panes[0], value);
            sizes.set_flex_grow(self.panes[1], 100. - value);
        });
    }

    fn finish(self, window: &mut Window) {
        if self.resize_on_release {
            window.motion(self.divider).translate(0., 0.);
            return;
        }
        // Input is live, including on cancellation. Commit the latest
        // observable value (possibly changed by a listener) before clearing.
        let (value, _, _) = position(window, self.host);
        let value = self.sizing_value(value);
        for (pane, size) in self.panes.into_iter().zip([value, 100. - value]) {
            size_pane(window, pane, size, false);
            window.layout_override(pane).clear();
        }
    }

    fn sizing_value(self, value: i32) -> f32 {
        if self.live.round() as i32 == value {
            self.live
        } else {
            value as f32
        }
    }
}

fn position(window: &mut Window, host: NodeId) -> (i32, i32, i32) {
    let element = window.document().dom().element(host).unwrap();
    let read = |name, default| {
        element
            .attr(name)
            .and_then(|value| value.parse::<i32>().ok())
            .unwrap_or(default)
            .clamp(0, 100)
    };
    let min = read("min", 0);
    let max = read("max", 100).max(min);
    (read("value", 50).clamp(min, max), min, max)
}

fn change(window: &mut Window, host: NodeId, next: i32) {
    let (value, min, max) = position(window, host);
    let next = next.clamp(min, max);
    if next == value {
        return;
    }
    let value = next.to_string();
    window.set_component_attribute(host, "value", &value);
    window.dispatch(Event::Input(InputData {
        target: Some(host),
        kind: InputKind::Other("resize".into()),
        data: Some(value),
        is_composing: false,
    }));
}

impl Splitter {
    fn new(host: NodeId, window: &mut Window, drag: Rc<Cell<Option<Drag>>>) -> Self {
        let doc = window.document();
        let root = doc.dom_mut().attach_shadow(host);
        let row = doc.create_element("div");
        let primary = doc.create_element("div");
        let divider = doc.create_element("div");
        doc.set_attribute(divider, "part", "divider");
        for (class, part) in [("split-line", "divider-line"), ("split-thumb", "thumb")] {
            let item = doc.create_element("div");
            doc.set_attribute(item, "class", class);
            doc.set_attribute(item, "part", part);
            doc.set_attribute(item, "aria-hidden", "true");
            doc.append(divider, item);
        }
        let secondary = doc.create_element("div");
        for (pane, name) in [(primary, "primary"), (secondary, "secondary")] {
            // The clipping wrapper should not add a Tab stop.
            doc.set_attribute(pane, "tabindex", "-1");
            let slot = doc.create_element("slot");
            doc.set_attribute(slot, "name", name);
            doc.append(pane, slot);
        }
        doc.set_attribute(divider, "role", "separator");
        doc.set_attribute(divider, "tabindex", "0");
        doc.append(row, primary);
        doc.append(row, divider);
        doc.append(row, secondary);
        doc.append(root, row);
        let splitter = Self {
            host,
            row,
            primary,
            divider,
            secondary,
            drag,
            previous: None,
        };
        let retain = splitter.resize_on_release(window);
        window.motion(divider).retain_transform(retain);
        splitter.render(window);
        splitter
    }

    fn is_divider_target(&self, window: &mut Window, target: Option<NodeId>) -> bool {
        target.is_some_and(|node| {
            node == self.divider || window.document().dom().parent(node) == Some(self.divider)
        })
    }

    fn horizontal(&self, window: &mut Window) -> bool {
        window
            .document()
            .dom()
            .element(self.host)
            .unwrap()
            .attr("orientation")
            == Some("horizontal")
    }

    fn resize_on_release(&self, window: &mut Window) -> bool {
        window
            .document()
            .dom()
            .element(self.host)
            .unwrap()
            .attr("resize-on-release")
            .is_some()
    }

    fn render(&self, window: &mut Window) {
        let (value, min, max) = position(window, self.host);
        let horizontal = self.horizontal(window);
        let (orientation, direction, cursor) = if horizontal {
            ("horizontal", "column", "row-resize")
        } else {
            ("vertical", "row", "col-resize")
        };
        let doc = window.document();
        let host = doc.dom().element(self.host).unwrap();
        let label = host.attr("aria-label").unwrap_or("Resize panes").to_owned();
        let labelledby = host.attr("aria-labelledby").map(str::to_owned);
        let controls = host.attr("aria-controls").map(str::to_owned);
        for (name, value) in [
            ("aria-orientation", orientation.to_owned()),
            ("aria-valuemin", min.to_string()),
            ("aria-valuemax", max.to_string()),
            ("aria-label", label),
            ("aria-labelledby", labelledby.unwrap_or_default()),
            ("aria-controls", controls.unwrap_or_default()),
        ] {
            doc.set_attribute(self.divider, name, &value);
        }
        doc.set_default_style(
            self.row,
            &format!("display:flex; flex-direction:{direction}; width:100%; height:100%;"),
        );
        doc.set_default_style(self.divider, &format!("cursor:{cursor};"));
        self.render_value(window, value);
    }

    fn render_value(&self, window: &mut Window, value: i32) {
        let doc = window.document();
        let text = value.to_string();
        if doc.dom().element(self.host).unwrap().attr("value") != Some(text.as_str()) {
            doc.set_component_attribute(self.host, "value", &text);
        }
        if doc
            .dom()
            .element(self.divider)
            .unwrap()
            .attr("aria-valuenow")
            != Some(text.as_str())
        {
            doc.set_component_attribute(self.divider, "aria-valuenow", &text);
        }
        let drag = self
            .drag
            .get()
            .filter(|drag| drag.host == self.host && !drag.resize_on_release);
        let value = drag.map_or(value as f32, |drag| drag.sizing_value(value));
        if let Some(drag) = drag {
            drag.resize(window, value);
        } else {
            for (pane, size) in [(self.primary, value), (self.secondary, 100. - value)] {
                size_pane(window, pane, size, false);
            }
        }
    }

    fn start_drag(&self, window: &mut Window, x: f32, y: f32, pointer: Option<i32>) {
        if self.drag.get().is_some() {
            return;
        }
        window.focus(self.divider);
        let horizontal = self.horizontal(window);
        let viewport = window.viewport();
        let tree = window.document().layout_tree(viewport);
        let (Some(row), Some(divider)) = (
            crate::find_box(tree, self.row),
            crate::find_box(tree, self.divider),
        ) else {
            return;
        };
        let (start, travel, pane_length) = if horizontal {
            (y, row.height - divider.height, divider.y - row.y)
        } else {
            (x, row.width - divider.width, divider.x - row.x)
        };
        if travel > 0. {
            let (value, min, max) = position(window, self.host);
            let resize_on_release = self.resize_on_release(window);
            let origin = if resize_on_release {
                value as f32
            } else {
                (pane_length / travel * 100.).clamp(min as f32, max as f32)
            };
            if pointer.is_none() {
                window.set_mouse_capture(self.divider);
            }
            self.drag.set(Some(Drag {
                host: self.host,
                panes: [self.primary, self.secondary],
                row: self.row,
                divider: self.divider,
                pointer,
                horizontal,
                resize_on_release,
                start,
                travel,
                origin,
                live: origin,
            }));
        }
    }

    fn stop_drag(&self, window: &mut Window) {
        if let Some(drag) = self.drag.get().filter(|drag| drag.host == self.host) {
            self.drag.set(None);
            window.release_mouse_capture(self.divider);
            drag.finish(window);
        }
    }
}

impl Component for Splitter {
    fn stylesheet(&self) -> &'static str {
        "
        [role=separator] {
            flex: 0 0 12px; position: relative; display: flex;
            align-items: center; justify-content: center;
        }
        .split-line {
            align-self: stretch; width: 2px;
            background: var(--split-line-color, #858e9b);
        }
        .split-thumb {
            position: absolute; width: 12px; height: 40px;
            border-radius: 6px; background: var(--split-thumb-color, #46576b);
        }
        [aria-orientation=horizontal] { flex-direction: column; }
        [aria-orientation=horizontal] .split-line { width: auto; height: 2px; }
        [aria-orientation=horizontal] .split-thumb { width: 40px; height: 12px; }
        [role=separator]:hover .split-thumb, [role=separator]:focus .split-thumb {
            background: var(--split-thumb-active-color, #06c);
        }
        "
    }

    fn script(&self, window: &mut Window) {
        // The default mouse focus targets the shadow host. Keep focus on the divider.
        window.add_event_listener(self.divider, |_, dispatch| {
            if matches!(dispatch.event, Event::MouseDown(d) if d.button == MouseButton::Left) {
                dispatch.prevent_default();
            }
        });
    }

    fn observed_attributes(&self) -> &[&str] {
        &[
            "value",
            "min",
            "max",
            "orientation",
            "resize-on-release",
            "aria-label",
            "aria-labelledby",
            "aria-controls",
        ]
    }

    fn on_attribute_changed(&mut self, window: &mut Window, name: &str, _: Option<&str>) {
        if name == "value" {
            if self
                .drag
                .get()
                .is_some_and(|drag| drag.host == self.host && drag.resize_on_release)
            {
                self.stop_drag(window);
            }
            let (value, _, _) = position(window, self.host);
            return self.render_value(window, value);
        }
        if matches!(name, "orientation" | "resize-on-release" | "min" | "max") {
            self.stop_drag(window);
        }
        if name == "resize-on-release" {
            let retain = self.resize_on_release(window);
            window.motion(self.divider).retain_transform(retain);
        }
        self.render(window);
    }

    fn on_event(&mut self, window: &mut Window, event: &Event) {
        match event {
            Event::MouseDown(d)
                if self.is_divider_target(window, d.target) && d.button == MouseButton::Left =>
            {
                self.start_drag(window, d.x, d.y, None);
            }
            Event::PointerDown(d)
                if self.is_divider_target(window, d.target)
                    && d.is_primary
                    && d.button == MouseButton::Left =>
            {
                self.start_drag(window, d.x, d.y, Some(d.pointer_id));
            }
            Event::FocusOut(d) if d.target == self.divider => self.stop_drag(window),
            Event::KeyDown(d) if window.active_element() == self.divider => {
                let horizontal = self.horizontal(window);
                let (value, min, max) = position(window, self.host);
                let next = match d.key.as_str() {
                    "ArrowLeft" if !horizontal => value - KEY_STEP,
                    "ArrowRight" if !horizontal => value + KEY_STEP,
                    "ArrowUp" if horizontal => value - KEY_STEP,
                    "ArrowDown" if horizontal => value + KEY_STEP,
                    "Home" => min,
                    "End" => max,
                    "Enter" if !d.repeat && value > min => {
                        self.previous = Some(value);
                        min
                    }
                    "Enter" if !d.repeat => self.previous.unwrap_or((min + max) / 2),
                    _ => return,
                };
                change(window, self.host, next);
            }
            _ => {}
        }
    }

    fn on_disconnected(&mut self, window: &mut Window) {
        self.stop_drag(window);
    }
}

/// Register the `<ui-splitter>` component on the window.
pub fn register_splitter(window: &mut Window) {
    let drag = Rc::new(Cell::<Option<Drag>>::new(None));
    let active = drag.clone();
    window.register_component("ui-splitter", move |host, window| {
        Box::new(Splitter::new(host, window, drag.clone()))
    });

    // Track movement across both panes and outside the splitter, including
    // embedders that deliver mouse events without synthesizing PointerEvents.
    let root = window.document().root();
    window.add_event_listener_opts(
        root,
        ListenerOpts {
            capture: true,
            ..Default::default()
        },
        move |window, dispatch| {
            let Some(drag) = active.get() else { return };
            let release = match &dispatch.event {
                Event::MouseMove(d)
                    if drag.pointer.is_none()
                        && d.buttons & 1 != 0
                        && window.mouse_capture_target() == Some(drag.divider) =>
                {
                    drag.update(&active, window, d.x, d.y);
                    return;
                }
                Event::PointerMove(d) if drag.pointer == Some(d.pointer_id) => {
                    drag.update(&active, window, d.x, d.y);
                    return;
                }
                Event::MouseUp(d) if drag.pointer.is_none() && d.button == MouseButton::Left => {
                    (window.mouse_capture_target() == Some(drag.divider)).then_some((d.x, d.y))
                }
                Event::PointerUp(d) if drag.pointer == Some(d.pointer_id) => Some((d.x, d.y)),
                Event::MouseMove(_) if drag.pointer.is_none() => None,
                Event::PointerCancel(d)
                    if drag.pointer == Some(d.pointer_id)
                        || (drag.pointer.is_none() && d.pointer_type == ui::PointerType::Mouse) =>
                {
                    None
                }
                _ => return,
            };
            if matches!(dispatch.event, Event::MouseMove(_)) {
                window.release_mouse_capture(drag.divider);
            }
            if !drag.resize_on_release {
                // Commit the release coordinate while writes still use the
                // live sizing path. Listeners may end or replace the drag.
                if let Some((x, y)) = release {
                    drag.update(&active, window, x, y);
                }
            }
            let Some(current) = active
                .get()
                .filter(|current| current.divider == drag.divider)
            else {
                return;
            };
            active.set(None);
            current.finish(window);
            if drag.resize_on_release
                && let Some((x, y)) = release
                && let Some(value) = drag.value_at(window, x, y)
            {
                change(window, drag.host, value.round() as i32);
            }
        },
    );
}
