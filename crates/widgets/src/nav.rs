//! Set 4 — navigation: `<a href>`.

use dom::NodeId;
use ui::{Component, Event, Window};

/// An `<a href="...">` link.
///
/// There is no networking by design (docs/spec-coverage.md), so
/// activation — a click anywhere inside the link, or Enter while
/// focused — emits a composed `navigate` custom event on the host
/// with the href as `detail`: the app's router hook. Fragment hrefs
/// (`#id`) additionally scroll the target's nearest scroll container
/// to bring it into view.
pub struct Link {
    host: NodeId,
}

impl Link {
    fn new(host: NodeId, window: &mut Window) -> Self {
        let doc = window.document();
        // Default link affordance; author styles win when present.
        if doc
            .dom()
            .element(host)
            .and_then(|el| el.attr("style"))
            .is_none()
        {
            doc.set_attribute(host, "style", "color: #0645ad;");
        }
        Link { host }
    }

    fn activate(&self, window: &mut Window) {
        let href = window
            .document()
            .dom()
            .element(self.host)
            .and_then(|el| el.attr("href"))
            .map(str::to_string);
        let Some(href) = href else { return };
        if let Some(fragment) = href.strip_prefix('#') {
            scroll_to_fragment(window, fragment);
        }
        window.emit_custom(self.host, "navigate", Some(href), true);
    }
}

/// Fragment navigation: scroll the target's nearest clipping ancestor
/// so the target's top meets the container's top (clamped to the
/// content extent by `scroll_by`).
fn scroll_to_fragment(window: &mut Window, fragment: &str) {
    let viewport = window.viewport();
    let Some(target) = window.document().by_id(fragment) else {
        return;
    };
    // Lay out first: `scrollable_ancestor` reads the styles of the
    // last relayout.
    let layout = window.document().layout_tree(viewport).clone();
    let Some(container) = window.document().scrollable_ancestor(target) else {
        return;
    };
    let (Some(tb), Some(cb)) = (
        crate::find_box(&layout, target),
        crate::find_box(&layout, container),
    ) else {
        return;
    };
    window.document().scroll_by(container, 0.0, tb.y - cb.y);
}

impl Component for Link {
    fn on_event(&mut self, window: &mut Window, event: &Event) {
        match event {
            Event::Click(d) => {
                let Some(t) = d.target else { return };
                let inside = {
                    let doc = window.document().dom();
                    t == self.host || crate::is_within(doc, self.host, t)
                };
                if inside {
                    self.activate(window);
                }
            }
            Event::KeyDown(d) if d.key == "Enter" && window.active_element() == self.host => {
                self.activate(window);
            }
            _ => {}
        }
    }
}

/// Register the `<a>` component on the window.
pub fn register_link(window: &mut Window) {
    window.register_component("a", |host, window| Box::new(Link::new(host, window)));
}
