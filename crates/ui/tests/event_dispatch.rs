//! Event dispatch completeness: capture phase, stopPropagation,
//! preventDefault (cancelable default actions), and once listeners.

use std::cell::RefCell;
use std::rc::Rc;

use ui::{Event, ListenerOpts, Modifiers, MouseButton, MouseData, Window};

const HTML: &str = r#"
<div id="outer"><div id="inner"></div></div>
<div id="a" tabindex="0"></div>
<div id="b" tabindex="0"></div>
<style>#list { height: 40px; overflow-y: auto; }</style>
<div id="list"><p id="tall">x</p></div>
<style>#tall { height: 200px; }</style>
"#;

fn click(target: Option<ui::dom::NodeId>) -> Event {
    Event::Click(MouseData {
        target,
        x: 0.0,
        y: 0.0,
        button: MouseButton::Left,
        buttons: 0,
        modifiers: Modifiers::NONE,
        detail: 1,
        related_target: None,
    })
}

#[test]
fn capture_phase_runs_root_to_target_before_bubble() {
    let mut window = Window::from_html(HTML);
    window.pump();
    let order = Rc::new(RefCell::new(Vec::new()));

    for (node, name, capture) in [
        ("outer", "outer-cap", true),
        ("inner", "inner-cap", true),
        ("outer", "outer-bub", false),
        ("inner", "inner-bub", false),
    ] {
        let id = window.document().by_id(node).unwrap();
        let order = order.clone();
        window.add_event_listener_opts(
            id,
            ListenerOpts {
                capture,
                once: false,
            },
            move |_, ev| {
                order.borrow_mut().push(name.to_string());
                let _ = ev;
            },
        );
    }

    let inner = window.document().by_id("inner").unwrap();
    window.dispatch(click(Some(inner)));
    window.pump();

    assert_eq!(
        &*order.borrow(),
        &["outer-cap", "inner-cap", "inner-bub", "outer-bub"],
        "capture root→target, then bubble target→root"
    );
}

#[test]
fn stop_propagation_halts_the_remaining_walk() {
    let mut window = Window::from_html(HTML);
    window.pump();
    let hits = Rc::new(RefCell::new(Vec::new()));

    let outer = window.document().by_id("outer").unwrap();
    {
        let hits = hits.clone();
        window.add_event_listener(outer, move |_, ev| {
            hits.borrow_mut().push("outer");
            ev.stop_propagation();
        });
    }
    let inner = window.document().by_id("inner").unwrap();
    {
        let hits = hits.clone();
        window.add_event_listener(inner, move |_, _| hits.borrow_mut().push("inner"));
    }

    window.dispatch(click(Some(inner)));
    window.pump();
    // Bubble walks inner → outer; outer stops it, but inner already
    // fired. A root listener would NOT fire after the stop.
    assert_eq!(&*hits.borrow(), &["inner", "outer"]);
}

#[test]
fn stop_propagation_during_capture_skips_bubble() {
    let mut window = Window::from_html(HTML);
    window.pump();
    let hits = Rc::new(RefCell::new(Vec::new()));

    let outer = window.document().by_id("outer").unwrap();
    {
        let hits = hits.clone();
        window.add_event_listener_opts(
            outer,
            ListenerOpts {
                capture: true,
                once: false,
            },
            move |_, ev| {
                hits.borrow_mut().push("outer-cap");
                ev.stop_propagation();
            },
        );
    }
    let inner = window.document().by_id("inner").unwrap();
    {
        let hits = hits.clone();
        window.add_event_listener(inner, move |_, _| hits.borrow_mut().push("inner-bub"));
    }

    window.dispatch(click(Some(inner)));
    window.pump();
    assert_eq!(
        &*hits.borrow(),
        &["outer-cap"],
        "bubble skipped after capture stop"
    );
}

#[test]
fn prevent_default_cancels_tab_focus_navigation() {
    let mut window = Window::from_html(HTML);
    window.pump();
    let a = window.document().by_id("a").unwrap();
    let b = window.document().by_id("b").unwrap();

    window.focus(a);
    window.pump();

    // A capture listener on the root cancels Tab's default action.
    let root = window.document().root();
    window.add_event_listener_opts(
        root,
        ListenerOpts {
            capture: true,
            once: false,
        },
        |_, ev| {
            if matches!(&ev.event, Event::KeyDown(d) if d.key == "Tab") {
                ev.prevent_default();
            }
        },
    );

    window.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(a),
        key: "Tab".into(),
        code: "Tab".into(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers::NONE,
        repeat: false,
    }));
    window.pump();
    assert_eq!(
        window.active_element(),
        a,
        "focus stayed: default cancelled"
    );
    let _ = b;
}

#[test]
fn prevent_default_cancels_wheel_scrolling() {
    let mut window = Window::from_html(HTML);
    window.pump();
    window.scene();
    let tall = window.document().by_id("tall").unwrap();
    let list = window.document().by_id("list").unwrap();

    window.add_event_listener(list, |_, ev| {
        if matches!(&ev.event, Event::Wheel(_)) {
            ev.prevent_default();
        }
    });

    window.dispatch(Event::Wheel(ui::WheelData {
        target: Some(tall),
        x: 0.0,
        y: 0.0,
        delta_x: 0.0,
        delta_y: 30.0,
        delta_z: 0.0,
        delta_mode: ui::DeltaMode::Pixel,
        modifiers: ui::Modifiers::NONE,
    }));
    window.pump();
    assert_eq!(
        window.document().scroll_offset(list).1,
        0.0,
        "scroll cancelled"
    );
}

#[test]
fn once_listeners_fire_exactly_once() {
    let mut window = Window::from_html(HTML);
    window.pump();
    let hits = Rc::new(RefCell::new(0u32));

    let inner = window.document().by_id("inner").unwrap();
    {
        let hits = hits.clone();
        window.add_event_listener_opts(
            inner,
            ListenerOpts {
                capture: false,
                once: true,
            },
            move |_, _| *hits.borrow_mut() += 1,
        );
    }

    for _ in 0..3 {
        window.dispatch(click(Some(inner)));
        window.pump();
    }
    assert_eq!(*hits.borrow(), 1, "once listener fired a single time");
}

#[test]
fn default_prevented_flag_is_visible_to_later_listeners() {
    let mut window = Window::from_html(HTML);
    window.pump();
    let observed = Rc::new(RefCell::new(false));

    let inner = window.document().by_id("inner").unwrap();
    window.add_event_listener(inner, |_, ev| ev.prevent_default());
    let outer = window.document().by_id("outer").unwrap();
    {
        let observed = observed.clone();
        window.add_event_listener(outer, move |_, ev| {
            *observed.borrow_mut() = ev.default_prevented();
        });
    }

    window.dispatch(click(Some(inner)));
    window.pump();
    assert!(*observed.borrow(), "outer saw the cancelled flag");
}

// ---- stopImmediatePropagation --------------------------------------------

#[test]
fn stop_immediate_propagation_blocks_same_node_listeners() {
    let mut window = Window::from_html(HTML);
    let inner = window.document().by_id("inner").unwrap();
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let l = log.clone();
    window.add_event_listener(inner, move |_, _| l.borrow_mut().push("first".into()));
    let l = log.clone();
    window.add_event_listener(inner, move |_, d| {
        l.borrow_mut().push("second".into());
        d.stop_immediate_propagation();
    });
    let l = log.clone();
    window.add_event_listener(inner, move |_, _| l.borrow_mut().push("third".into()));
    let l = log.clone();
    let outer = window.document().by_id("outer").unwrap();
    window.add_event_listener(outer, move |_, _| l.borrow_mut().push("outer".into()));

    window.dispatch(click(Some(inner)));
    window.pump();
    let log = log.borrow();
    assert!(log.contains(&"first".to_string()));
    assert!(log.contains(&"second".to_string()));
    assert!(
        !log.contains(&"third".to_string()),
        "no further listeners on node: {log:?}"
    );
    assert!(
        !log.contains(&"outer".to_string()),
        "propagation stopped: {log:?}"
    );
}

// ---- hover enter/leave chain ---------------------------------------------

#[test]
fn hover_emits_enter_leave_chain() {
    let mut window = Window::from_html(HTML);
    window.set_viewport(800.0, 600.0);
    window.pump();
    let outer = window.document().by_id("outer").unwrap();
    let inner = window.document().by_id("inner").unwrap();
    let log = Rc::new(RefCell::new(Vec::<(String, String)>::new()));

    let l = log.clone();
    window.add_event_listener(outer, move |_, e| {
        l.borrow_mut().push(("outer".into(), event_kind(&e.event)))
    });
    let l = log.clone();
    window.add_event_listener(inner, move |_, e| {
        l.borrow_mut().push(("inner".into(), event_kind(&e.event)))
    });

    let mouse_move = |t: Option<ui::dom::NodeId>| {
        Event::MouseMove(MouseData {
            target: t,
            x: 0.0,
            y: 0.0,
            button: MouseButton::Left,
            buttons: 0,
            modifiers: Modifiers::NONE,
            detail: 0,
            related_target: None,
        })
    };

    window.dispatch(mouse_move(Some(inner)));
    window.pump();
    assert!(
        log.borrow()
            .iter()
            .any(|(n, k)| n == "inner" && k == "MouseEnter"),
        "inner enter"
    );
    assert!(
        log.borrow()
            .iter()
            .any(|(n, k)| n == "outer" && k == "MouseEnter"),
        "outer enter chain"
    );

    let n_after_enter = log.borrow().len();
    window.dispatch(mouse_move(None));
    window.pump();
    let tail: Vec<(String, String)> = log.borrow()[n_after_enter..].to_vec();
    assert!(
        tail.iter().any(|(n, k)| k == "MouseLeave"),
        "leave chain: {tail:?}"
    );
}

// ---- pointer capture ------------------------------------------------------

#[test]
fn pointer_capture_routes_events_to_capture_node() {
    let mut window = Window::from_html(HTML);
    let inner = window.document().by_id("inner").unwrap();
    let outer = window.document().by_id("outer").unwrap();

    let seen = Rc::new(RefCell::new(Vec::<ui::dom::NodeId>::new()));
    let s = seen.clone();
    window.add_event_listener(outer, move |_, e| {
        if let Some(t) = e.event.target() {
            s.borrow_mut().push(t);
        }
    });

    let pd = |t: Option<ui::dom::NodeId>| ui::PointerData {
        target: t,
        pointer_id: 1,
        pointer_type: ui::PointerType::Mouse,
        is_primary: true,
        x: 0.0,
        y: 0.0,
        button: MouseButton::Left,
        buttons: 1,
        pressure: 0.5,
        width: 1.0,
        height: 1.0,
        modifiers: Modifiers::NONE,
    };

    window.dispatch(Event::PointerDown(pd(Some(inner))));
    window.pump();
    window.set_pointer_capture(inner, 1);
    assert!(window.has_pointer_capture(inner, 1));
    window.dispatch(Event::PointerMove(pd(Some(outer)))); // would hit outer; capture sends to inner
    window.pump();
    assert!(
        seen.borrow().iter().any(|n| *n == inner),
        "captured target routed: {:?}",
        seen.borrow()
    );
    window.dispatch(Event::PointerUp(pd(Some(outer))));
    window.pump();
    assert!(
        !window.has_pointer_capture(inner, 1),
        "PointerUp releases capture"
    );
    window.release_pointer_capture(inner, 1); // no-op; no panic
}

fn event_kind(e: &ui::Event) -> String {
    let d = format!("{e:?}");
    d.split('(').next().unwrap_or("").to_string()
}
