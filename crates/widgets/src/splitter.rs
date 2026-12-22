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
    pointer: Option<i32>,
    horizontal: bool,
    start: f32,
    value: i32,
    travel: f32,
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
    window.set_attribute(host, "value", &value);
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
        splitter.render(window);
        splitter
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

    fn render(&self, window: &mut Window) {
        let (value, min, max) = position(window, self.host);
        let value_text = value.to_string();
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
        if host.attr("value") != Some(value_text.as_str()) {
            doc.set_attribute(self.host, "value", &value_text);
        }
        for (name, value) in [
            ("aria-orientation", orientation.to_owned()),
            ("aria-valuenow", value_text),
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
        for (pane, size) in [(self.primary, value), (self.secondary, 100 - value)] {
            let style = if size == 0 {
                doc.set_attribute(pane, "inert", "");
                "display:none;".into()
            } else {
                doc.remove_attribute(pane, "inert");
                format!("flex:{size} 1 0px; min-width:0; min-height:0; overflow:hidden;")
            };
            doc.set_default_style(pane, &style);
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
        let (start, travel) = if horizontal {
            (y, row.height - divider.height)
        } else {
            (x, row.width - divider.width)
        };
        if travel > 0. {
            let (value, _, _) = position(window, self.host);
            self.drag.set(Some(Drag {
                host: self.host,
                pointer,
                horizontal,
                start,
                travel,
                value,
            }));
        }
    }

    fn stop_drag(&self) {
        if self.drag.get().is_some_and(|drag| drag.host == self.host) {
            self.drag.set(None);
        }
    }
}

impl Component for Splitter {
    fn stylesheet(&self) -> &'static str {
        "
        [role=separator] { flex: 0 0 12px; background: #858e9b; }
        [role=separator]:hover, [role=separator]:focus { background: #06c; }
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
            "aria-label",
            "aria-labelledby",
            "aria-controls",
        ]
    }

    fn on_attribute_changed(&mut self, window: &mut Window, name: &str, _: Option<&str>) {
        if name == "orientation" {
            self.stop_drag();
        }
        self.render(window);
    }

    fn on_event(&mut self, window: &mut Window, event: &Event) {
        match event {
            Event::MouseDown(d)
                if d.target == Some(self.divider) && d.button == MouseButton::Left =>
            {
                self.start_drag(window, d.x, d.y, None);
            }
            Event::PointerDown(d)
                if d.target == Some(self.divider)
                    && d.is_primary
                    && d.button == MouseButton::Left =>
            {
                self.start_drag(window, d.x, d.y, Some(d.pointer_id));
            }
            Event::FocusOut(d) if d.target == self.divider => self.stop_drag(),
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

    fn on_disconnected(&mut self, _: &mut Window) {
        self.stop_drag();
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
            let (x, y) = match &dispatch.event {
                Event::MouseMove(d) if drag.pointer.is_none() && d.buttons & 1 != 0 => (d.x, d.y),
                Event::PointerMove(d) if drag.pointer == Some(d.pointer_id) => (d.x, d.y),
                Event::MouseUp(d) if drag.pointer.is_none() && d.button == MouseButton::Left => {
                    active.set(None);
                    return;
                }
                Event::MouseMove(_) if drag.pointer.is_none() => {
                    active.set(None);
                    return;
                }
                Event::PointerUp(d) | Event::PointerCancel(d)
                    if drag.pointer == Some(d.pointer_id) =>
                {
                    active.set(None);
                    return;
                }
                _ => return,
            };
            let point = if drag.horizontal { y } else { x };
            if point.is_finite() {
                let percent = (point - drag.start) / drag.travel * 100.;
                let next = (drag.value as f32 + percent).round().clamp(0., 100.) as i32;
                change(window, drag.host, next);
            }
        },
    );
}
