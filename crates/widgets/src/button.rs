//! Set 1 — basic controls: `<button>`.

use dom::NodeId;
use ui::{Component, Event, MouseButton, MouseData, Window};

/// A `<button>`: focusable, activatable by click or by
/// Space/Enter when focused, with a slotted label.
///
/// - The label comes from light DOM children (projected through a
///   default slot); the `value` attribute provides fallback text.
/// - `disabled` disables activation and matches `:disabled`.
/// - Activation synthesizes a real `Click` on the host (delivered
///   next pump), so scripts/modules listen for `Click` exactly as
///   they would for a native click.
/// - Styling targets the HOST (`button { … }`, `button:active { … }`
///   in document CSS); the UA stylesheet provides the default look.
pub struct Button {
    host: NodeId,
    /// The slot's fallback text node (mirrors `value`).
    fallback: NodeId,
}

impl Button {
    pub(crate) fn new(host: NodeId, window: &mut Window) -> Self {
        let doc = window.document();
        let disabled = Self::disabled(doc.dom(), host);
        if !disabled {
            if doc
                .dom()
                .element(host)
                .and_then(|el| el.attr("tabindex"))
                .is_none()
            {
                doc.set_attribute(host, "tabindex", "0");
            }
        }
        let root = doc.dom_mut().attach_shadow(host);
        let slot = doc.create_element("slot");
        let value = Self::value_of(doc.dom(), host);
        let fallback = doc.dom_mut().create_text(value);
        doc.append(slot, fallback);
        doc.append(root, slot);
        Button { host, fallback }
    }

    fn value_of(doc: &dom::Document, host: NodeId) -> String {
        doc.element(host)
            .and_then(|el| el.attr("value"))
            .unwrap_or("")
            .to_string()
    }

    fn disabled(doc: &dom::Document, host: NodeId) -> bool {
        doc.element(host)
            .and_then(|el| el.attr("disabled"))
            .is_some_and(|v| v != "false")
    }
}

impl Component for Button {
    fn observed_attributes(&self) -> &[&str] {
        &["value", "disabled"]
    }

    fn on_attribute_changed(&mut self, window: &mut Window, name: &str, _value: Option<&str>) {
        let doc = window.document();
        if name == "value" {
            let text = Self::value_of(doc.dom(), self.host);
            doc.set_text(self.fallback, text);
        }
        if name == "disabled" {
            let disabled = Self::disabled(doc.dom(), self.host);
            if disabled {
                doc.set_attribute(self.host, "tabindex", "-1");
            } else {
                doc.set_attribute(self.host, "tabindex", "0");
            }
        }
    }

    fn on_event(&mut self, window: &mut Window, event: &Event) {
        if Self::disabled(window.document().dom(), self.host) {
            return;
        }
        // Keyboard activation: Space/Enter on the focused button.
        if let Event::KeyDown(data) = event {
            if window.active_element() == self.host && (data.key == "Enter" || data.key == " ") {
                window.dispatch(Event::Click(MouseData {
                    target: Some(self.host),
                    x: 0.0,
                    y: 0.0,
                    button: MouseButton::Left,
                    buttons: 0,
                    modifiers: data.modifiers,
                    detail: 1,
                    related_target: None,
                }));
            }
        }
    }
}

/// Register the `<button>` component on the window.
pub fn register_button(window: &mut Window) {
    window.register_component("button", |host, window| Box::new(Button::new(host, window)));
}
