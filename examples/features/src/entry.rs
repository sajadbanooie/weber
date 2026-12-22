// Recently-added features demo entry. Registers widgets, modal dialog,
// pointer capture, stopImmediatePropagation, removeAttribute.

use ui::{Event, Window};

pub fn main(window: &mut Window) {
    widgets::register_all(window);

    // --- modal <dialog> + ::backdrop + inert ---
    if let (Some(open), Some(close), Some(modal)) = (
        window.document().by_id("open-modal"),
        window.document().by_id("close-modal"),
        window.document().by_id("modal"),
    ) {
        let w_open = open;
        window.add_event_listener(open, move |window, event| {
            if let Event::Click(_) = &event.event {
                window.show_modal(modal);
                let _ = w_open;
            }
        });
        window.add_event_listener(close, move |window, event| {
            if let Event::Click(_) = &event.event {
                window.close_modal(modal); // recently added: Window::close_modal
            }
        });
    }

    // --- recently added: removeAttribute ---
    if let Some(btn) = window.document().by_id("remove-attr") {
        window.add_event_listener(btn, move |window, event| {
            if let Event::Click(_) = &event.event {
                // find the hero section; remove its `title` attribute.
                // NOTE: don't let a later `<section>` overwrite the match.
                let mut hero = None;
                window.document().dom().walk(&mut |doc, n| {
                    if hero.is_none()
                        && doc
                            .element(n)
                            .map(|e| e.tag == "section" && e.classes.iter().any(|c| c == "hero"))
                            .unwrap_or(false)
                    {
                        hero = Some(n);
                    }
                });
                if let Some(h) = hero {
                    // Route through `Window` so components observing
                    // `title` are notified.
                    println!("attr remove");
                    window.remove_attribute(h, "title");
                }
            }
        });
    }

    // --- recently added: stopImmediatePropagation + hover chain + pointer capture ---
    // (stopImmediatePropagation is available per listener via
    // `event.stop_immediate_propagation()`; not hooked globally here
    // so it doesn't block other listeners.)

    // pointer capture + hover enter/leave chain example hooks
    if let Some(open) = window.document().by_id("open-modal") {
        window.add_event_listener(open, move |window, event| {
            match &event.event {
                Event::PointerDown(d) => {
                    window.set_pointer_capture(d.target.unwrap(), d.pointer_id); // recently added
                }
                Event::PointerUp(d) => {
                    if let Some(t) = d.target {
                        window.release_pointer_capture(t, d.pointer_id);
                    }
                }
                Event::MouseEnter(_) | Event::MouseLeave(_) | Event::PointerEnter(_) | Event::PointerLeave(_) => {
                    // hover enter/leave chain fires on every entered/left node
                }
                _ => {}
            }
        });
    }
}
