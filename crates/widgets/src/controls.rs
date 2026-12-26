//! Non-text range and file inputs.
use crate::input_types::Scale;
use dom::NodeId;
use ui::{Component, Event, InputData, InputKind, MouseButton, Window};

fn mount(window: &mut Window, host: NodeId) -> NodeId {
    let doc = window.document();
    if doc.dom().element(host).unwrap().attr("tabindex").is_none() {
        doc.set_attribute(host, "tabindex", "0");
    }
    let root = doc.dom_mut().attach_shadow(host);
    let row = doc.create_element("div");
    doc.append(root, row);
    row
}

fn change(window: &mut Window, host: NodeId, value: String) {
    window.set_attribute(host, "value", &value);
    window.dispatch(Event::Input(InputData {
        target: Some(host),
        kind: InputKind::Other("change".into()),
        data: Some(value),
        is_composing: false,
    }));
}

pub(crate) struct Range {
    host: NodeId,
    track: NodeId,
    fill: NodeId,
    handle: NodeId,
}

impl Range {
    pub fn new(host: NodeId, window: &mut Window) -> Self {
        let track = mount(window, host);
        let doc = window.document();
        doc.set_attribute(track, "part", "track");
        doc.dom_mut().set_control_box(host, track);
        doc.set_default_style(
            track,
            "display:block; position:relative; width:100%; min-width:100px; height:6px; margin:10px 0; \
             background:#bbb; border-radius:3px;",
        );
        let fill = doc.create_element("div");
        doc.set_attribute(fill, "part", "fill");
        doc.set_default_style(
            fill,
            "position:absolute; left:0; top:50%; margin-top:-3px; width:100%; height:6px; background:#06c; border-radius:3px;",
        );
        // A zero-height carrier follows the track width without scaling the thumb.
        let handle = doc.create_element("div");
        doc.set_default_style(
            handle,
            "position:absolute; left:0; top:50%; width:100%; height:0;",
        );
        let thumb = doc.create_element("div");
        doc.set_attribute(thumb, "part", "thumb");
        doc.set_default_style(
            thumb,
            "position:absolute; left:-7px; top:-7px; width:14px; height:14px; \
             border-radius:7px; background:#06c;",
        );
        doc.append(handle, thumb);
        doc.append(track, fill);
        doc.append(track, handle);
        let el = doc.dom().element(host).unwrap();
        if el.attr("data-default-value").is_none() {
            let initial = el.attr("value").unwrap_or("").to_owned();
            doc.set_attribute(host, "data-default-value", &initial);
        }
        let control = Self {
            host,
            track,
            fill,
            handle,
        };
        window.motion(fill).retain_transform(true);
        window.motion(handle).retain_transform(true);
        control.render(window);
        control
    }

    fn render(&self, window: &mut Window) {
        let doc = window.document();
        let el = doc.dom().element(self.host).unwrap();
        let scale = Scale::new(el, true);
        let value = scale.adjust(scale.position(el.attr("value").unwrap_or("")), 0);
        let fraction = if scale.max > scale.min {
            (scale.position(&value) - scale.min) / (scale.max - scale.min)
        } else {
            0.
        };
        if el.attr("value") != Some(value.as_str()) {
            doc.set_attribute(self.host, "value", &value);
        }
        window.motion(self.fill).horizontal(0., fraction as f32);
        window.motion(self.handle).horizontal(fraction as f32, 1.);
    }

    fn point(&self, window: &mut Window, x: f32, y: f32) -> Option<f64> {
        let vp = window.viewport();
        let (fraction, _) = window.document().box_fraction(self.track, (x, y), vp)?;
        Some(f64::from(fraction.clamp(0., 1.)))
    }
}

impl Component for Range {
    fn observed_attributes(&self) -> &[&str] {
        &["min", "max", "step", "value", "disabled"]
    }
    fn on_attribute_changed(&mut self, w: &mut Window, name: &str, value: Option<&str>) {
        if name == "disabled" {
            if value.is_some() {
                w.release_mouse_capture(self.host);
            }
        } else {
            self.render(w);
        }
    }
    fn on_event(&mut self, w: &mut Window, event: &Event) {
        if matches!(event, Event::Blur(_)) {
            w.release_mouse_capture(self.host);
            return;
        }
        let el = w.document().dom().element(self.host).unwrap();
        if el.attr("disabled").is_some() {
            return;
        }
        let scale = Scale::new(el, true);
        let old = el.attr("value").unwrap_or("").to_owned();
        let v = scale.position(&old);
        let next = match event {
            Event::KeyDown(d) if w.active_element() == self.host => match d.key.as_str() {
                "ArrowRight" | "ArrowUp" => scale.adjust(v, 1),
                "ArrowLeft" | "ArrowDown" => scale.adjust(v, -1),
                "Home" => scale.adjust(scale.min, 0),
                "End" => scale.adjust(scale.max, 0),
                _ => return,
            },
            Event::MouseDown(d) if d.button == MouseButton::Left => {
                let Some(t) = self.point(w, d.x, d.y) else {
                    return;
                };
                w.set_mouse_capture(self.host);
                scale.adjust(scale.min * (1. - t) + scale.max * t, 0)
            }
            Event::MouseMove(d) if w.mouse_capture_target() == Some(self.host) => {
                let Some(t) = self.point(w, d.x, d.y) else {
                    return;
                };
                scale.adjust(scale.min * (1. - t) + scale.max * t, 0)
            }
            _ => return,
        };
        if old != next {
            change(w, self.host, next)
        }
    }
}

/// Complete a file chooser request with a display name. The embedder owns
/// the file handle and contents. Only the basename enters string form data.
pub fn set_file_name(window: &mut Window, host: NodeId, name: &str) {
    let Some(el) = window.document().dom().element(host) else {
        return;
    };
    if el.tag != "input"
        || !el
            .attr("type")
            .is_some_and(|t| t.eq_ignore_ascii_case("file"))
        || el.attr("disabled").is_some()
    {
        return;
    }
    change(
        window,
        host,
        name.rsplit(['/', '\\']).next().unwrap_or("").to_owned(),
    );
}

pub(crate) struct FileInput {
    host: NodeId,
    row: NodeId,
}
impl FileInput {
    pub fn new(host: NodeId, w: &mut Window) -> Self {
        let row = mount(w, host);
        let doc = w.document();
        doc.set_attribute(row, "part", "field");
        doc.dom_mut().set_control_box(host, row);
        doc.set_default_style(host, "color:black;");
        doc.set_default_style(
            row,
            "display:block; padding:6px; border:1px solid #888; border-radius:4px; \
             background:#eee;",
        );
        doc.set_attribute(host, "value", "");
        doc.set_text(row, "Choose file — No file selected");
        Self { host, row }
    }
}
impl Component for FileInput {
    fn observed_attributes(&self) -> &[&str] {
        &["value"]
    }
    fn on_attribute_changed(&mut self, w: &mut Window, _: &str, value: Option<&str>) {
        let name = value.unwrap_or("").rsplit(['/', '\\']).next().unwrap_or("");
        let doc = w.document();
        doc.set_attribute(self.host, "value", name);
        doc.set_text(
            self.row,
            format!(
                "Choose file — {}",
                if name.is_empty() {
                    "No file selected"
                } else {
                    name
                }
            ),
        );
    }
}
