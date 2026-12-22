//! Set 5 — disclosure/overlays: `<details>` and `<dialog>`.

use dom::NodeId;
use ui::{Component, Event, Window};

use crate::truthy;

/// `<details>` with a `<summary>`: toggling hides/shows the content.
///
/// - The first `<summary>` light child is projected into a named
///   slot; everything else goes into the content area behind a
///   default slot (the host's shadow tree renders instead of the
///   light children, per the component model).
/// - Clicking the summary, or Space/Enter while it is focused,
///   toggles the host's `open` attribute (the state of record) and
///   emits a `toggle` custom event. With no `<summary>` child, a
///   "Details" fallback label renders instead.
///
/// Known v1 gaps: `toggle` bubbles (the spec's event does not), and
/// dynamically added `<summary>` elements after upgrade are not
/// re-assigned to the named slot.
pub struct Details {
    host: NodeId,
    /// The named slot the summary projects into (the toggle handle).
    summary_slot: NodeId,
    /// The content wrapper, display-toggled with `open`.
    content: NodeId,
}

impl Details {
    fn new(host: NodeId, window: &mut Window) -> Self {
        let doc = window.document();
        // Assign the first <summary> light child to the named slot.
        let summary = doc
            .dom()
            .children(host)
            .iter()
            .copied()
            .find(|&c| doc.dom().element(c).is_some_and(|el| el.tag == "summary"));
        if let Some(s) = summary {
            if doc
                .dom()
                .element(s)
                .and_then(|el| el.attr("slot"))
                .is_none()
            {
                doc.set_attribute(s, "slot", "summary");
            }
        }
        let root = doc.dom_mut().attach_shadow(host);
        let slot = doc.create_element("slot");
        doc.set_attribute(slot, "name", "summary");
        let fallback = doc.dom_mut().create_text("Details");
        doc.append(slot, fallback);
        doc.append(root, slot);
        let content = doc.create_element("div");
        let default_slot = doc.create_element("slot");
        doc.append(content, default_slot);
        doc.append(root, content);
        let mut d = Details {
            host,
            summary_slot: slot,
            content,
        };
        d.sync(window);
        d
    }

    fn is_open(&self, window: &mut Window) -> bool {
        window
            .document()
            .dom()
            .element(self.host)
            .and_then(|el| el.attr("open"))
            .is_some_and(truthy)
    }

    fn sync(&mut self, window: &mut Window) {
        let open = self.is_open(window);
        let doc = window.document();
        doc.set_attribute(
            self.content,
            "style",
            if open {
                "display: block;"
            } else {
                "display: none;"
            },
        );
    }

    fn toggle(&mut self, window: &mut Window) {
        let next = !self.is_open(window);
        // The attribute is the state of record; the change
        // notification routes back through on_attribute_changed.
        window.set_attribute(self.host, "open", if next { "true" } else { "false" });
        // Spec fires `toggle` asynchronously; ours lands next pump.
        window.emit_custom(self.host, "toggle", None, false);
    }
}

impl Component for Details {
    fn observed_attributes(&self) -> &[&str] {
        &["open"]
    }

    fn on_attribute_changed(&mut self, window: &mut Window, _name: &str, _v: Option<&str>) {
        self.sync(window);
    }

    fn on_event(&mut self, window: &mut Window, event: &Event) {
        // Slotted content reaches the component retargeted to its
        // assigned slot (see Window::propagate).
        match event {
            Event::Click(d) if d.target == Some(self.summary_slot) => {
                self.toggle(window);
            }
            Event::KeyDown(d)
                if d.target == Some(self.summary_slot) && (d.key == " " || d.key == "Enter") =>
            {
                self.toggle(window);
            }
            _ => {}
        }
    }
}

/// Register the `<details>` component on the window.
pub fn register_details(window: &mut Window) {
    window.register_component("details", |host, window| {
        Box::new(Details::new(host, window))
    });
}

/// The fixed overlay box while `open` (crude centering: no transforms
/// yet). Author `style` on the host is replaced while the widget owns
/// it — a documented v1 gap.
const DIALOG_OPEN_STYLE: &str = "display: block; position: fixed; top: 15%; left: 25%; \
    width: 50%; background: white; border: 1px solid #888; border-radius: 6px; \
    padding: 16px; z-index: 1000;";
const DIALOG_CLOSED_STYLE: &str = "display: none;";

/// A `<dialog>`: `open` shows a fixed overlay box; Escape cancels.
///
/// - The `open` attribute is the state of record; the widget restyles
///   the host with it (no shadow tree — the content is the light DOM).
/// - Opening focuses the dialog (`tabindex="-1"` by default, so it
///   stays out of the Tab order).
/// - Escape (while focus is inside) emits a `cancel` custom event,
///   then closes; closing by any path emits `close`. Both are
///   composed:false, matching the spec.
///
/// Modal: `showModal()` traps focus and renders `::backdrop`; `close()`
/// releases it. (`close(returnValue)` return value not yet modeled.)
pub struct Dialog {
    host: NodeId,
    open: bool,
}

impl Dialog {
    fn new(host: NodeId, window: &mut Window) -> Self {
        let doc = window.document();
        if doc
            .dom()
            .element(host)
            .and_then(|el| el.attr("tabindex"))
            .is_none()
        {
            doc.set_attribute(host, "tabindex", "-1");
        }
        let mut d = Dialog { host, open: false };
        d.open = d.is_open(window);
        d.sync(window);
        d
    }

    fn is_open(&self, window: &mut Window) -> bool {
        window
            .document()
            .dom()
            .element(self.host)
            .and_then(|el| el.attr("open"))
            .is_some_and(truthy)
    }

    fn sync(&mut self, window: &mut Window) {
        let doc = window.document();
        doc.set_attribute(
            self.host,
            "style",
            if self.open {
                DIALOG_OPEN_STYLE
            } else {
                DIALOG_CLOSED_STYLE
            },
        );
        if self.open {
            window.focus(self.host);
        }
    }
}

impl Dialog {
    /// `showModal()`.
    pub fn show_modal(&mut self, window: &mut Window) {
        window.show_modal(self.host);
        self.open = true;
    }

    /// `close()`.
    pub fn close(&mut self, window: &mut Window) {
        window.close_modal(self.host);
        self.open = false;
    }
}

impl Component for Dialog {
    fn observed_attributes(&self) -> &[&str] {
        &["open", "modal"]
    }

    fn on_attribute_changed(&mut self, window: &mut Window, _name: &str, _v: Option<&str>) {
        let now = self.is_open(window);
        if now == self.open {
            return;
        }
        self.open = now;
        self.sync(window);
        if !now {
            window.emit_custom(self.host, "close", None, false);
        }
    }

    fn on_event(&mut self, window: &mut Window, event: &Event) {
        let Event::KeyDown(d) = event else { return };
        if d.key != "Escape" || !self.open {
            return;
        }
        let active = window.active_element();
        let inside = {
            let doc = window.document().dom();
            active == self.host || crate::is_within(doc, self.host, active)
        };
        if inside {
            // Spec order: `cancel` first (cancelable there), then close.
            window.emit_custom(self.host, "cancel", None, false);
            if self.open {
                if window.is_modal(self.host) {
                    window.close_modal(self.host);
                } else {
                    window.set_attribute(self.host, "open", "false");
                }
            }
        }
    }
}

/// Register the `<dialog>` component on the window.
pub fn register_dialog(window: &mut Window) {
    window.register_component("dialog", |host, window| Box::new(Dialog::new(host, window)));
}

// ---- fieldset / legend --------------------------------------------------------

/// `<fieldset>` with a `<legend>`: the first `<legend>` light child
/// projects into a named slot positioned on the fieldset's top border
/// (the browser look), the rest of the children into the content area.
/// Containment association (see [`crate::group`]).
pub struct Fieldset {
    host: NodeId,
}

impl Fieldset {
    fn new(host: NodeId, window: &mut Window) -> Self {
        let doc = window.document();
        // Assign the first <legend> light child to the named slot.
        let legend = doc
            .dom()
            .children(host)
            .iter()
            .copied()
            .find(|&c| doc.dom().element(c).is_some_and(|el| el.tag == "legend"));
        if let Some(l) = legend {
            if doc
                .dom()
                .element(l)
                .and_then(|el| el.attr("slot"))
                .is_none()
            {
                doc.set_attribute(l, "slot", "legend");
            }
        }
        let root = doc.dom_mut().attach_shadow(host);
        let field = doc.create_element("div");
        doc.set_attribute(
            field,
            "style",
            "position: relative; border: 1px solid #999; border-radius: 4px; \
             padding: 14px 8px 8px; margin-top: 10px; background: white;",
        );
        let legend_slot = doc.create_element("slot");
        doc.set_attribute(legend_slot, "name", "legend");
        doc.set_attribute(
            legend_slot,
            "style",
            "position: absolute; top: -11px; left: 10px; padding: 0 4px; background: white;",
        );
        doc.append(field, legend_slot);
        let content = doc.create_element("slot");
        doc.append(field, content);
        doc.append(root, field);
        Fieldset { host }
    }
}

impl Component for Fieldset {}

/// Register the fieldset/legend group: the parent `fieldset` and the
/// passive `legend` item.
pub fn register_fieldset(window: &mut Window) {
    for tag in ["fieldset", "legend"] {
        window.register_component(tag, |host, window| {
            let tag = window
                .document()
                .dom()
                .element(host)
                .map(|el| el.tag.clone())
                .unwrap_or_default();
            match tag.as_str() {
                "fieldset" => Box::new(Fieldset::new(host, window)) as Box<dyn Component>,
                _ => Box::new(Fieldset { host }),
            }
        });
    }
}
