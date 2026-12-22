//! Components (custom elements + shadow DOM), event propagation
//! across shadow boundaries, and scripts (`<script src>`).

use std::cell::RefCell;
use std::rc::Rc;

use ui::{Component, Event, Module, Window};

/// A component that records every event it sees, with the target it
/// observed.
struct Recorder {
    events: Rc<RefCell<Vec<(String, Option<String>)>>>,
}

impl Recorder {
    fn name_of(ev: &Event) -> &'static str {
        match ev {
            Event::Click(_) => "click",
            Event::MouseDown(_) => "mousedown",
            Event::Focus(_) => "focus",
            Event::Custom { .. } => "custom",
            _ => "other",
        }
    }
}

impl Component for Recorder {
    fn on_event(&mut self, _window: &mut Window, event: &Event) {
        let target = event.target().map(|t| format!("{:?}", t.0));
        self.events
            .borrow_mut()
            .push((Self::name_of(event).to_string(), target));
    }
}

/// Register a `Recorder` on `tag`, giving the host a shadow tree with
/// one inner `div` (class "in", fixed size).
fn register_recorder(
    window: &mut Window,
    tag: &str,
    log: &Rc<RefCell<Vec<(String, Option<String>)>>>,
) {
    let log = log.clone();
    window.register_component(tag, move |host, window| {
        let log = log.clone();
        let root = window.document().dom_mut().attach_shadow(host);
        let inner = window.document().create_element("div");
        window.document().set_attribute(inner, "class", "in");
        window.document().set_attribute(
            inner,
            "style",
            "width: 40px; height: 40px; background: gray;",
        );
        window.document().append(root, inner);
        window.document().set_attribute(
            host,
            "style",
            "display: block; width: 100px; height: 100px; margin: 10px; background: lightgray;",
        );
        Box::new(Recorder { events: log })
    });
}

#[test]
fn shadow_content_hidden_from_selectors_but_laid_out() {
    let mut window = Window::from_html(r#"<div id="host"></div>"#);
    let host = window.document().by_id("host").unwrap();
    let root = window.document().dom_mut().attach_shadow(host);
    let inner = window.document().create_element("span");
    window.document().set_attribute(inner, "id", "secret");
    window.document().append(root, inner);
    let text = window.document().dom_mut().create_text("secret text");
    window.document().append(inner, text);

    // Selectors don't see shadow content.
    assert!(window.document().by_id("secret").is_none());
    assert!(window.document().query_selector("span").is_none());
    assert_eq!(window.document().query_selector_all("div"), vec![host]);

    // But it lays out: the text inside the span (inline, so it joins
    // the paragraph flow — the span itself has no box of its own)
    // produces a text box inside the host's box.
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    fn has_text(lb: &ui::layout::LayoutBox, node: ui::dom::NodeId) -> bool {
        lb.node == Some(node) || lb.children.iter().any(|c| has_text(c, node))
    }
    assert!(has_text(&layout, text));
}

#[test]
fn hit_test_returns_the_true_internal_target() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::from_html(r#"<x-a></x-a>"#);
    register_recorder(&mut window, "x-a", &log);
    window.pump();
    let host = window
        .document()
        .query_selector("x-a")
        .expect("component upgraded");
    let shadow = window.document().dom().shadow_root(host).unwrap();
    let inner = window.document().dom().children(shadow)[0];

    // A point inside the host's box hits the INTERNAL node — the
    // pixels there were painted by shadow content, and the
    // innermost component must see the true target. (Retargeting to
    // the host happens per-listener during propagation.)
    assert_eq!(window.hit_test((20.0, 20.0)), Some(inner));
}

#[test]
fn component_receives_clicks_with_internal_target() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::from_html(r#"<x-a></x-a>"#);
    register_recorder(&mut window, "x-a", &log);
    let host = {
        let mut modules: Vec<Box<dyn Module>> = Vec::new();
        window.pump();
        window.document().query_selector("x-a").unwrap()
    };

    // Dispatch a click addressed to the component host.
    window.dispatch(Event::MouseDown(ui::MouseData {
        target: Some(host),
        x: 0.0,
        y: 0.0,
        button: ui::MouseButton::Left,
        buttons: 1,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();

    let seen = log.borrow();
    assert!(
        seen.iter().any(|(name, t)| name == "mousedown"
            && t.as_deref() == Some(format!("{:?}", host.0).as_str()))
    );
}

#[test]
fn nested_components_compose_events_outward() {
    let outer_log = Rc::new(RefCell::new(Vec::new()));
    let inner_log = Rc::new(RefCell::new(Vec::new()));

    let mut window = Window::from_html(r#"<x-outer></x-outer>"#);

    // The outer component's shadow tree contains an <x-inner>.
    {
        let log = outer_log.clone();
        window.register_component("x-outer", move |host, window| {
            let root = window.document().dom_mut().attach_shadow(host);
            let inner = window.document().create_element("x-inner");
            window.document().append(root, inner);
            window.document().set_attribute(
                host,
                "style",
                "display: block; width: 100px; height: 100px;",
            );
            Box::new(Recorder {
                events: log.clone(),
            })
        });
    }
    {
        let log = inner_log.clone();
        window.register_component("x-inner", move |host, window| {
            let log = log.clone();
            let root = window.document().dom_mut().attach_shadow(host);
            let deep = window.document().create_element("div");
            window.document().set_attribute(
                deep,
                "style",
                "width: 10px; height: 10px; background: black;",
            );
            window.document().append(root, deep);
            window.document().set_attribute(
                host,
                "style",
                "display: block; width: 50px; height: 50px;",
            );
            Box::new(Recorder { events: log })
        });
    }

    window.pump();
    // x-inner lives in the outer component's shadow tree, invisible
    // to document selectors — reach it through the shadow root.
    let outer = window.document().query_selector("x-outer").unwrap();
    let shadow = window.document().dom().shadow_root(outer).unwrap();
    let inner_host = *window.document().dom().children(shadow).first().unwrap();

    // A composed click addressed to the inner host: both levels see
    // it, the outer level with the target retargeted to the inner
    // host.
    window.dispatch(Event::Click(ui::MouseData {
        target: Some(inner_host),
        x: 0.0,
        y: 0.0,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    let outer_host_pre = window.document().query_selector("x-outer").unwrap();
    let script_seen: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));
    {
        let script_seen2 = script_seen.clone();
        window.add_event_listener(outer_host_pre, move |_w, ev| {
            script_seen2
                .borrow_mut()
                .push(ev.target().map(|t| t.0.to_string()));
        });
    }
    window.pump();

    let inner_target = format!("{}", inner_host.0);
    assert!(
        inner_log
            .borrow()
            .iter()
            .any(|(n, t)| n == "click" && t.as_deref() == Some(inner_target.as_str()))
    );
    assert!(
        outer_log
            .borrow()
            .iter()
            .any(|(n, t)| n == "click" && t.as_deref() == Some(inner_target.as_str()))
    );
    // Scripts see the outermost host, not the internal node.
    let outer_host = window.document().query_selector("x-outer").unwrap();
    assert!(
        script_seen
            .borrow()
            .iter()
            .any(|t| t.as_deref() == Some(format!("{}", outer_host.0).as_str()))
    );
}

#[test]
fn non_composed_events_stay_inside_the_boundary() {
    let outer_log = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::from_html(r#"<x-outer><div id="in-host-tree"></div></x-outer>"#);
    register_recorder(&mut window, "x-outer", &outer_log);
    window.pump();
    let outer_host = window.document().query_selector("x-outer").unwrap();

    // `focus` is not composed: dispatched at an element inside the
    // shadow tree, it must not reach scripts or outer levels.
    let script_hits = Rc::new(RefCell::new(0u32));
    {
        let root = window.document().root();
        let hits = script_hits.clone();
        window.add_event_listener(root, move |_, ev| {
            if matches!(&ev.event, Event::Focus(_)) {
                *hits.borrow_mut() += 1;
            }
        });
    }

    // Target something inside the shadow tree: use a custom
    // non-composed event to make the target explicit.
    let root = window.document().dom().shadow_root(outer_host).unwrap();
    window.dispatch(Event::Custom {
        name: "private".into(),
        target: root,
        composed: false,
        detail: None,
    });
    window.pump();
    // Component saw nothing target-worthy? The event targeted the
    // shadow root itself, which belongs to the component's tree, so
    // the component DOES see it (true target), but scripts do not.
    assert_eq!(*script_hits.borrow(), 0, "non-composed stays inside");

    // A composed custom event escapes to scripts.
    window.dispatch(Event::Custom {
        name: "public".into(),
        target: outer_host,
        composed: true,
        detail: Some("hello".into()),
    });
    window.pump();
    assert_eq!(
        *script_hits.borrow(),
        0,
        "custom events are not focus events"
    );
    let custom_hits = Rc::new(RefCell::new(0u32));
    {
        let root = window.document().root();
        let hits = custom_hits.clone();
        window.add_event_listener(root, move |_, ev| {
            if matches!(&ev.event, Event::Custom { name, .. } if name == "public") {
                *hits.borrow_mut() += 1;
            }
        });
    }
    window.dispatch(Event::Custom {
        name: "public".into(),
        target: outer_host,
        composed: true,
        detail: None,
    });
    window.pump();
    assert_eq!(*custom_hits.borrow(), 1, "composed custom reaches scripts");
}

#[test]
fn observed_attributes_notify_the_component() {
    struct AttrWatcher {
        changes: Rc<RefCell<Vec<(String, Option<String>)>>>,
    }
    impl Component for AttrWatcher {
        fn observed_attributes(&self) -> &[&str] {
            &["value"]
        }
        fn on_attribute_changed(&mut self, _window: &mut Window, name: &str, value: Option<&str>) {
            self.changes
                .borrow_mut()
                .push((name.to_string(), value.map(str::to_string)));
        }
    }

    let changes = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::from_html(r#"<x-field></x-field>"#);
    let changes2 = changes.clone();
    window.register_component("x-field", move |_host, _window| {
        Box::new(AttrWatcher {
            changes: changes2.clone(),
        })
    });
    window.pump();
    let host = window.document().query_selector("x-field").unwrap();

    // Through the Window API (notifies)...
    window.set_attribute(host, "value", "42");
    // ...but a direct document mutation does not (document-level API
    // is below the component layer; scripts use window.set_attribute).
    window.document().set_attribute(host, "value", "ignored");

    assert_eq!(
        &*changes.borrow(),
        &[("value".to_string(), Some("42".to_string()))]
    );
}

#[test]
fn scripts_run_once_in_document_order_and_receive_light_events() {
    let run_order = Rc::new(RefCell::new(Vec::new()));
    let clicks = Rc::new(RefCell::new(0u32));

    let mut window = Window::from_html(
        r#"<div id="btn"></div><script src="first"></script><script src="second"></script>"#,
    );

    for name in ["first", "second"] {
        let order = run_order.clone();
        let clicks = clicks.clone();
        window.register_script(name, move |window| {
            order.borrow_mut().push(name.to_string());
            let clicks = clicks.clone();
            let btn = window.document().by_id("btn").unwrap();
            window.add_event_listener(btn, move |_w, ev| {
                if matches!(&ev.event, Event::Click(_)) {
                    *clicks.borrow_mut() += 1;
                }
            });
        });
    }

    let mut modules: Vec<Box<dyn Module>> = Vec::new();
    window.pump();
    window.pump(); // second pump: scripts must NOT re-run
    assert_eq!(&*run_order.borrow(), &["first", "second"]);

    let btn = window.document().by_id("btn");
    window.dispatch(Event::Click(ui::MouseData {
        target: btn,
        x: 0.0,
        y: 0.0,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
    assert_eq!(*clicks.borrow(), 2, "both registered handlers fire");
}

#[test]
fn unregistered_nodes_receive_nothing_and_removal_works() {
    let mut window =
        Window::from_html(r#"<div id="parent"><div id="child"></div></div><div id="other"></div>"#);
    let hits = Rc::new(RefCell::new(Vec::new()));
    let parent = window.document().by_id("parent").unwrap();
    let child = window.document().by_id("child").unwrap();
    let other = window.document().by_id("other").unwrap();

    let id = {
        let hits = hits.clone();
        window.add_event_listener(child, move |_, ev| {
            if matches!(&ev.event, Event::Click(_)) {
                hits.borrow_mut().push("child");
            }
        })
    };
    // Listener on an ancestor: bubble phase reaches it.
    {
        let hits = hits.clone();
        window.add_event_listener(parent, move |_, ev| {
            if matches!(&ev.event, Event::Click(_)) {
                hits.borrow_mut().push("parent");
            }
        });
    }
    // No listener on #other: it hears nothing even as the target.
    // No listener on root either.

    let click = |window: &mut Window, target| {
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
    };

    click(&mut window, other);
    assert!(hits.borrow().is_empty(), "no listener, no events");

    click(&mut window, child);
    assert_eq!(
        &*hits.borrow(),
        &["child", "parent"],
        "bubbled innermost-first"
    );

    hits.borrow_mut().clear();
    window.remove_event_listener(id);
    click(&mut window, child);
    assert_eq!(
        &*hits.borrow(),
        &["parent"],
        "removed listener stays silent"
    );
}

#[test]
fn document_root_listener_hears_everything_in_the_light_dom() {
    let mut window = Window::from_html(r#"<div id="a"></div><x-c></x-c>"#);
    register_recorder(&mut window, "x-c", &Rc::new(RefCell::new(Vec::new())));
    window.pump();
    let root = window.document().root();

    let hits = Rc::new(RefCell::new(0u32));
    {
        let hits = hits.clone();
        window.add_event_listener(root, move |_, ev| {
            if matches!(&ev.event, Event::Click(_)) {
                *hits.borrow_mut() += 1;
            }
        });
    }

    let a = window.document().by_id("a").unwrap();
    window.dispatch(Event::Click(ui::MouseData {
        target: Some(a),
        x: 0.0,
        y: 0.0,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
    assert_eq!(*hits.borrow(), 1, "root hears light-DOM clicks");

    // A click inside the component (composed) reaches the root
    // listener retargeted to the host.
    let host = window.document().query_selector("x-c").unwrap();
    window.dispatch(Event::Click(ui::MouseData {
        target: Some(host),
        x: 0.0,
        y: 0.0,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
    assert_eq!(*hits.borrow(), 2);
}

#[test]
fn hit_test_then_click_reaches_component_handler_with_true_target() {
    // The real user flow: hit-test a point inside the component, then
    // dispatch a click addressed at the hit result. The innermost
    // component must receive the TRUE (internal) target so template
    // `on:event` dispatch matches internal nodes.
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::from_html(r#"<x-a></x-a>"#);
    register_recorder(&mut window, "x-a", &log);
    window.pump();

    let host = window.document().query_selector("x-a").unwrap();
    let shadow = window.document().dom().shadow_root(host).unwrap();
    let inner = window.document().dom().children(shadow)[0];

    let target = window.hit_test((20.0, 20.0)).expect("a hit");
    window.dispatch(Event::Click(ui::MouseData {
        target: Some(target),
        x: 20.0,
        y: 20.0,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();

    let seen = log.borrow();
    assert!(
        seen.iter()
            .any(|(n, t)| n == "click" && t.as_deref() == Some(format!("{}", inner.0).as_str())),
        "component saw the click with the TRUE internal target: {:?}",
        &*seen
    );
}

#[test]
fn nested_components_upgrade_exactly_once() {
    // Regression: the upgrade scan visited shadow content twice
    // (tree_roots plus the walk's own shadow-root descent), so a
    // component inside a component got two instances — its shadow
    // content rendered twice.
    struct Marker;
    impl ui::Component for Marker {}
    let creates = Rc::new(RefCell::new(0u32));
    let mut window = Window::from_html(r#"<x-outer></x-outer>"#);
    window.register_component("x-inner", {
        let creates = creates.clone();
        move |_host, _window| {
            *creates.borrow_mut() += 1;
            Box::new(Marker)
        }
    });
    window.register_component("x-outer", |host, window| {
        let doc = window.document();
        let root = doc.dom_mut().attach_shadow(host);
        let inner = doc.create_element("x-inner");
        doc.append(root, inner);
        Box::new(Marker)
    });
    window.pump();
    assert_eq!(*creates.borrow(), 1, "inner component created exactly once");
}
