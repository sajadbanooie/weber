//! Focus management through the public Window API: focus steps, event
//! sequencing, default actions (mousedown focus, Tab navigation).

use ui::{Event, FocusData, KeyData, KeyLocation, Modifiers, MouseButton, MouseData, Window};

const HTML: &str = r#"
<div id="a" tabindex="2"></div>
<div id="b" tabindex="0"></div>
<div id="c" tabindex="-1"></div>
<button id="btn"></button>
"#;

/// Dispatch + pump + collect focus events through a root listener.
/// (Focus events are delivered within the pump that runs the default
/// action — the spec fires them synchronously.)
fn click_on(window: &mut Window, target: Option<ui::dom::NodeId>) -> Vec<&'static str> {
    let kinds = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    {
        let kinds = kinds.clone();
        let root = window.document().root();
        window.add_event_listener(root, move |_w, ev| {
            let k = match &ev.event {
                Event::FocusOut(_) => Some("focusout"),
                Event::Blur(_) => Some("blur"),
                Event::FocusIn(_) => Some("focusin"),
                Event::Focus(_) => Some("focus"),
                _ => None,
            };
            if let Some(k) = k {
                kinds.borrow_mut().push(k);
            }
        });
    }
    window.dispatch(Event::MouseDown(MouseData {
        target,
        x: 0.0,
        y: 0.0,
        button: MouseButton::Left,
        buttons: 1,
        modifiers: Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
    kinds.borrow().clone()
}

fn tab(window: &mut Window, shift: bool) -> Vec<&'static str> {
    let kinds = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    {
        let kinds = kinds.clone();
        let root = window.document().root();
        window.add_event_listener(root, move |_w, ev| {
            let k = match &ev.event {
                Event::FocusOut(_) => Some("focusout"),
                Event::Blur(_) => Some("blur"),
                Event::FocusIn(_) => Some("focusin"),
                Event::Focus(_) => Some("focus"),
                _ => None,
            };
            if let Some(k) = k {
                kinds.borrow_mut().push(k);
            }
        });
    }
    window.dispatch(Event::KeyDown(KeyData {
        target: Some(window.active_element()),
        key: "Tab".into(),
        code: "Tab".into(),
        location: KeyLocation::Standard,
        modifiers: Modifiers {
            shift,
            ..Modifiers::NONE
        },
        repeat: false,
    }));
    window.pump();
    kinds.borrow().clone()
}

#[test]
fn focus_steps_fire_spec_event_sequence() {
    let mut window = Window::from_html(HTML);
    let b = window.document().by_id("b").unwrap();
    let root = window.document().root();

    assert!(window.focus(b), "focus moves to focusable element");
    let events = window.drain_events();
    let kinds: Vec<&str> = events
        .iter()
        .map(|e| match e {
            Event::FocusOut(_) => "focusout",
            Event::Blur(_) => "blur",
            Event::FocusIn(_) => "focusin",
            Event::Focus(_) => "focus",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["focusout", "blur", "focusin", "focus"]);

    // Spec-correct related targets.
    let Event::FocusOut(FocusData { target, related }) = events[0] else {
        panic!("expected focusout")
    };
    assert_eq!(target, root);
    assert_eq!(related, Some(b));
    let Event::Focus(FocusData { target, related }) = events[3] else {
        panic!("expected focus")
    };
    assert_eq!(target, b);
    assert_eq!(related, Some(root));

    assert_eq!(window.active_element(), b);
}

#[test]
fn unfocusable_elements_reject_focus() {
    let mut window = Window::from_html(HTML);
    // Plain element without tabindex.
    let plain = window.document().create_element("div");
    let root = window.document().root();
    window.document().append(root, plain);
    assert!(!window.focus(plain));
    assert!(
        window.drain_events().is_empty(),
        "no events when focus fails"
    );
}

#[test]
fn mousedown_default_action_focuses_target() {
    let mut window = Window::from_html(HTML);
    let a = window.document().by_id("a").unwrap();
    let kinds = click_on(&mut window, Some(a));

    // Default action (focus) ran during the pump: the spec fires the
    // focus events in the same task, after delivering the mousedown.
    assert_eq!(kinds, ["focusout", "blur", "focusin", "focus"]);
    assert_eq!(window.active_element(), a);
}

#[test]
fn mousedown_on_unfocusable_moves_focus_to_root() {
    // Browser behavior: clicking non-focusable content moves focus to
    // the body (our root) — this is what arms keyboard page scrolling
    // after a click anywhere.
    let mut window = Window::from_html(HTML);
    let b = window.document().by_id("b").unwrap();
    window.focus(b);
    window.drain_events();

    // Click a plain (non-focusable) element.
    let plain = window.document().create_element("div");
    let root = window.document().root();
    window.document().append(root, plain);
    let kinds = click_on(&mut window, Some(plain));
    assert!(!kinds.is_empty(), "focus moved: {kinds:?}");
    assert_eq!(
        window.active_element(),
        root,
        "focus falls back to the root"
    );
}

#[test]
fn tab_walks_sequential_order_and_wraps() {
    let mut window = Window::from_html(HTML);
    let a = window.document().by_id("a").unwrap();
    let b = window.document().by_id("b").unwrap();
    let btn = window.document().by_id("btn").unwrap();
    // c has tabindex=-1: focusable, but not in the tab order.
    let c = window.document().by_id("c").unwrap();
    assert!(!tab(&mut window, false).is_empty());
    assert_eq!(window.active_element(), a, "positive tabindex comes first");

    tab(&mut window, false);
    assert_eq!(window.active_element(), b, "then tabindex=0 in tree order");
    tab(&mut window, false);
    assert_eq!(window.active_element(), btn, "native focusable follows");
    tab(&mut window, false);
    assert_eq!(window.active_element(), a, "wraps around");

    tab(&mut window, true);
    assert_eq!(window.active_element(), btn, "shift-tab goes backwards");

    // Direct focus of a tabindex=-1 element works, but Tab skips it.
    assert!(window.focus(c));
    tab(&mut window, false);
    assert_eq!(window.active_element(), a);
}
