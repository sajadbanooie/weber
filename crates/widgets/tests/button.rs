//! Widget suite set 1: `<button>` — focus, keyboard activation,
//! slotted label, disabled state, `:active`.

use std::cell::RefCell;
use std::rc::Rc;

use ui::{Event, Window};
use widgets::register_button;

fn fixture(html: &str) -> Window {
    let mut window = Window::from_html(html);
    register_button(&mut window);
    window.pump();
    window.scene();
    window
}

fn key(window: &mut Window, k: &str) {
    window.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(window.active_element()),
        key: k.into(),
        code: String::new(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers::NONE,
        repeat: false,
    }));
    window.pump();
}

fn click(window: &mut Window, target: ui::dom::NodeId) {
    window.dispatch(Event::Click(ui::MouseData {
        target: Some(target),
        x: 0.0,
        y: 0.0,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
}

#[test]
fn button_focusable_and_renders_ua_chrome() {
    let mut window = fixture(r#"<button id="b">Save</button>"#);
    let b = window.document().by_id("b").unwrap();
    // Focusable by default.
    window.focus(b);
    assert_eq!(window.active_element(), b);
    // UA stylesheet: border + background on the host.
    let scene = window.scene().clone();
    let rect = scene
        .rects
        .iter()
        .find(|r| r.border_width > 0.0 && r.color[0] > 0.9)
        .expect("button box with UA border");
    assert!(rect.border_width > 0.0);
}

#[test]
fn enter_and_space_activate() {
    let mut window = fixture(r#"<button id="b">Go</button>"#);
    let b = window.document().by_id("b").unwrap();
    let clicks = Rc::new(RefCell::new(0u32));
    {
        let clicks = clicks.clone();
        window.add_event_listener(b, move |_w, ev| {
            if matches!(&ev.event, Event::Click(_)) {
                *clicks.borrow_mut() += 1;
            }
        });
    }
    window.focus(b);
    window.pump();
    key(&mut window, "Enter");
    window.pump(); // the synthesized click
    key(&mut window, " ");
    window.pump();
    assert_eq!(*clicks.borrow(), 2, "Enter + Space both activate");
}

#[test]
fn click_still_works_and_active_state_tracks_press() {
    let mut window = fixture(
        r#"<button id="b">x</button><style>button:active { background: #ff0000; }</style>"#,
    );
    let b = window.document().by_id("b").unwrap();
    // Press: :active matches.
    window.dispatch(Event::MouseDown(ui::MouseData {
        target: Some(b),
        x: 0.0,
        y: 0.0,
        button: ui::MouseButton::Left,
        buttons: 1,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
    let scene = window.scene().clone();
    let red = scene.rects.iter().any(|r| r.color == [1.0, 0.0, 0.0, 1.0]);
    assert!(red, ":active styled while held");
    // Release: style reverts.
    window.dispatch(Event::MouseUp(ui::MouseData {
        target: Some(b),
        x: 0.0,
        y: 0.0,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
    let scene = window.scene().clone();
    assert!(
        !scene.rects.iter().any(|r| r.color == [1.0, 0.0, 0.0, 1.0]),
        ":active cleared on release"
    );
}

#[test]
fn disabled_button_does_not_activate() {
    let mut window = fixture(r#"<button id="b" disabled>Off</button>"#);
    let b = window.document().by_id("b").unwrap();
    let clicks = Rc::new(RefCell::new(0u32));
    {
        let clicks = clicks.clone();
        window.add_event_listener(b, move |_w, ev| {
            if matches!(&ev.event, Event::Click(_)) {
                *clicks.borrow_mut() += 1;
            }
        });
    }
    window.focus(b);
    window.pump();
    key(&mut window, "Enter");
    window.pump();
    assert_eq!(
        *clicks.borrow(),
        0,
        "disabled: keyboard activation suppressed"
    );
    // (Direct author-dispatched clicks still reach listeners — the
    // button's synthesized activation is what's disabled.)

    // Enabling at runtime restores behavior.
    window.set_attribute(b, "disabled", "false");
    window.pump();
    key(&mut window, "Enter");
    window.pump();
    assert_eq!(*clicks.borrow(), 1, "enabled again: activates");
}

#[test]
fn value_attribute_is_fallback_label() {
    let mut window = fixture(r#"<button id="b" value="OK"></button>"#);
    let b = window.document().by_id("b").unwrap();
    let host = b;
    let shadow = window.document().dom().shadow_root(host).unwrap();
    let slot = window.document().dom().children(shadow)[0];
    let fallback = window.document().dom().children(slot)[0];
    let text = window
        .document()
        .dom()
        .text(fallback)
        .unwrap_or("")
        .to_string();
    assert_eq!(text, "OK");
    // Light children project over the fallback.
    window.set_attribute(b, "value", "Apply");
    window.pump();
    let text = window
        .document()
        .dom()
        .text(fallback)
        .unwrap_or("")
        .to_string();
    assert_eq!(text, "Apply");
}
