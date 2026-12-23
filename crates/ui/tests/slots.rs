//! Slots (phase 1): projection of light-DOM children into a
//! component's shadow tree; hosts render shadow-only.

use ui::{Component, Window};

struct Card;
impl Component for Card {}

/// A card component: named title slot + default slot.
fn register_card(window: &mut Window) {
    window.register_component("my-card", |host, window| {
        let root = window.document().dom_mut().attach_shadow(host);
        let card = window.document().create_element("div");
        window.document().set_attribute(card, "class", "card");
        let title_slot = window.document().create_element("slot");
        window.document().set_attribute(title_slot, "name", "title");
        let body_slot = window.document().create_element("slot");
        window.document().append(card, title_slot);
        window.document().append(card, body_slot);
        window.document().append(root, card);
        Box::new(Card)
    });
}

fn find<'a>(
    lb: &'a ui::layout::LayoutBox,
    node: ui::dom::NodeId,
) -> Option<&'a ui::layout::LayoutBox> {
    if lb.node == Some(node) {
        return Some(lb);
    }
    lb.children.iter().find_map(|c| find(c, node))
}

#[test]
fn slotless_host_renders_shadow_only() {
    // A host with a shadow root and NO slots renders only its shadow
    // tree — light children get no box at all.
    let mut window = Window::from_html(r#"<x-bare><p id="orphan">x</p></x-bare>"#);
    window.register_component("x-bare", |host, window| {
        let root = window.document().dom_mut().attach_shadow(host);
        let div = window.document().create_element("div");
        window.document().append(root, div);
        Box::new(Card)
    });
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let orphan = window.document().by_id("orphan").unwrap();
    assert!(
        find(&layout, orphan).is_none(),
        "no inline box for light children"
    );
}

#[test]
fn default_slot_projects_light_children() {
    let mut window = Window::from_html(
        r#"<my-card><p id="body">body text</p><h1 slot="title">T</h1></my-card>"#,
    );
    register_card(&mut window);
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();

    // The <p> (no slot attr) projects into the default slot — its
    // box lives inside the shadow tree's card div, NOT inline.
    let p = window.document().by_id("body").unwrap();
    let p_box = find(&layout, p).expect("projected box exists");
    let card_host = window.document().query_selector("my-card").unwrap();
    let host_box = find(&layout, card_host).unwrap();
    assert!(
        p_box.x >= host_box.x - 0.5 && p_box.y >= host_box.y - 0.5,
        "projected content sits inside the card: {:?} vs {:?}",
        (p_box.x, p_box.y),
        (host_box.x, host_box.y)
    );
}

#[test]
fn named_slot_routes_by_slot_attribute() {
    let mut window = Window::from_html(
        r#"<my-card><h1 slot="title" id="t">Title</h1><p id="b">body</p></my-card>"#,
    );
    register_card(&mut window);
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();

    let t = window.document().by_id("t").unwrap();
    let b = window.document().by_id("b").unwrap();
    let t_box = find(&layout, t).expect("title projected");
    let b_box = find(&layout, b).expect("body projected");
    // Title slot comes first in the card: the title box sits above
    // the body box.
    assert!(
        t_box.y < b_box.y,
        "named-slot content above default-slot content"
    );
}

#[test]
fn unassigned_light_children_without_default_slot_do_not_render() {
    let mut window = Window::from_html(r#"<x-bare><p id="orphan">x</p></x-bare>"#);
    window.register_component("x-bare", |host, window| {
        let root = window.document().dom_mut().attach_shadow(host);
        let div = window.document().create_element("div");
        window.document().append(root, div); // no slots at all
        Box::new(Card)
    });
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let orphan = window.document().by_id("orphan").unwrap();
    assert!(find(&layout, orphan).is_none(), "nothing to project into");
}

#[test]
fn slot_fallback_renders_when_unassigned() {
    let mut window = Window::from_html(r#"<x-fb></x-fb>"#);
    window.register_component("x-fb", |host, window| {
        let root = window.document().dom_mut().attach_shadow(host);
        let slot = window.document().create_element("slot");
        let fallback = window.document().create_element("p");
        window
            .document()
            .set_attribute(fallback, "style", "background: red;");
        window.document().append(slot, fallback);
        window.document().append(root, slot);
        Box::new(Card)
    });
    window.pump();
    let scene = window.scene().clone();
    assert!(
        scene.rects.iter().any(|r| r.color == [1.0, 0.0, 0.0, 1.0]),
        "fallback content rendered"
    );
}

#[test]
fn projected_content_keeps_its_own_style_scope() {
    // The host's shadow has scoped styles for `p`; the slotted <p> is
    // light DOM and must NOT be matched by the shadow's rules.
    struct Scoped(&'static str);
    impl Component for Scoped {
        fn stylesheet(&self) -> &'static str {
            self.0
        }
    }
    let mut window = Window::from_html(r#"<x-s><p id="light">hi</p></x-s>"#);
    window.register_component("x-s", |host, window| {
        let root = window.document().dom_mut().attach_shadow(host);
        let slot = window.document().create_element("slot");
        window.document().append(root, slot);
        Box::new(Scoped("p { background: #ff0000; }"))
    });
    window.pump();
    let scene = window.scene().clone();
    assert!(
        !scene.rects.iter().any(|r| r.color == [1.0, 0.0, 0.0, 1.0]),
        "shadow styles do not match slotted content"
    );
}

// ---- Phase 2: slot-aware event paths ---------------------------------------

struct Card2;
impl Component for Card2 {}

/// A logging component that records the target it sees per event.
struct TargetLogger {
    log: std::rc::Rc<std::cell::RefCell<Vec<(String, Option<String>)>>>,
}
impl Component for TargetLogger {
    fn on_event(&mut self, _window: &mut Window, event: &ui::Event) {
        let t = event.target().map(|n| format!("{}", n.0));
        let name = match event {
            ui::Event::Click(_) => "click",
            _ => "other",
        };
        self.log.borrow_mut().push((name.to_string(), t));
    }
}

#[test]
fn slotted_event_walks_through_the_slot() {
    use std::cell::RefCell;
    use std::rc::Rc;

    let comp_log = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::from_html(r#"<my-card2><p id="slotted">projected</p></my-card2>"#);
    window.register_component("my-card2", {
        let comp_log = comp_log.clone();
        move |host, window| {
            let root = window.document().dom_mut().attach_shadow(host);
            let slot = window.document().create_element("slot");
            window.document().append(root, slot);
            Box::new(TargetLogger {
                log: comp_log.clone(),
            })
        }
    });
    window.pump();
    window.scene();

    // Light-side listener on the slotted <p> itself: sees the TRUE
    // target (the <p> is in the light tree).
    let light_seen = Rc::new(RefCell::new(None));
    let slotted = window.document().by_id("slotted").unwrap();
    {
        let light_seen = light_seen.clone();
        window.add_event_listener(slotted, move |_w, ev| {
            *light_seen.borrow_mut() = ev.target().map(|t| t.0);
        });
    }
    // A listener on the document root: sees the retargeted HOST.
    let root_seen = Rc::new(RefCell::new(None));
    let root = window.document().root();
    {
        let root_seen = root_seen.clone();
        window.add_event_listener(root, move |_w, ev| {
            if matches!(&ev.event, ui::Event::Click(_)) {
                *root_seen.borrow_mut() = ev.target().map(|t| t.0);
            }
        });
    }

    // Hit the slotted content (projected at the slot) and dispatch.
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let p_box = find(&layout, slotted).expect("projected box");
    let point = (p_box.x + 3.0, p_box.y + 3.0);
    let hit = window.hit_test(point).expect("hit slotted content");
    assert_eq!(hit, slotted, "hit the light node itself");
    window.dispatch(ui::Event::Click(ui::MouseData {
        target: Some(hit),
        x: point.0,
        y: point.1,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();

    // Light listener: true target.
    assert_eq!(*light_seen.borrow(), Some(slotted.0));
    // Root listener: retargeted to the host.
    let host = window.document().query_selector("my-card2").unwrap();
    assert_eq!(*root_seen.borrow(), Some(host.0));
    // The component: slotted content retargets to the SLOT for the
    // shadow-side handler.
    let shadow = window.document().dom().shadow_root(host).unwrap();
    let slot = window.document().dom().children(shadow)[0];
    let seen = comp_log.borrow();
    assert!(
        seen.iter()
            .any(|(n, t)| n == "click" && t.as_deref() == Some(format!("{}", slot.0).as_str())),
        "component saw the slot as target: {seen:?}"
    );
}

#[test]
fn internal_target_still_sees_true_target_after_slot_changes() {
    use std::cell::RefCell;
    use std::rc::Rc;
    // Regression guard: the slot splice must not disturb the
    // internal-target path (component sees the true target).
    let comp_log = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::from_html(r#"<x-in><span id="lt">t</span></x-in>"#);
    window.register_component("x-in", {
        let comp_log = comp_log.clone();
        move |host, window| {
            let root = window.document().dom_mut().attach_shadow(host);
            let inner = window.document().create_element("span");
            window.document().set_attribute(
                inner,
                "style",
                "display: block; width: 40px; height: 20px;",
            );
            window.document().append(root, inner);
            Box::new(TargetLogger {
                log: comp_log.clone(),
            })
        }
    });
    window.pump();
    window.scene();

    let host = window.document().query_selector("x-in").unwrap();
    let shadow = window.document().dom().shadow_root(host).unwrap();
    let inner = window.document().dom().children(shadow)[0];

    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let b = find(&layout, inner).unwrap();
    let point = (b.x + 2.0, b.y + 2.0);
    let hit = window.hit_test(point).unwrap();
    window.dispatch(ui::Event::Click(ui::MouseData {
        target: Some(hit),
        x: point.0,
        y: point.1,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
    let seen = comp_log.borrow();
    assert!(
        seen.iter()
            .any(|(n, t)| n == "click" && t.as_deref() == Some(format!("{}", inner.0).as_str())),
        "internal target still true: {seen:?}"
    );
}

// ---- Phase 3: slotchange, assignedNodes, ::slotted, dynamic assignment ----

#[test]
fn slotchange_fires_on_initial_and_on_reassignment() {
    use std::cell::RefCell;
    use std::rc::Rc;

    struct SlotWatcher {
        changes: Rc<RefCell<Vec<Option<String>>>>,
    }
    impl Component for SlotWatcher {
        fn on_event(&mut self, _window: &mut Window, event: &ui::Event) {
            // The component observes changes to its own slots.
            if let ui::Event::SlotChange { target } = event {
                self.changes.borrow_mut().push(Some(format!("{target:?}")));
            }
        }
    }

    let changes = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::from_html(r#"<x-sc><p id="a">A</p></x-sc>"#);
    window.register_component("x-sc", {
        let changes = changes.clone();
        move |host, window| {
            let root = window.document().dom_mut().attach_shadow(host);
            let slot = window.document().create_element("slot");
            window.document().append(root, slot);
            Box::new(SlotWatcher {
                changes: changes.clone(),
            })
        }
    });
    window.pump(); // initial assignment
    window.pump(); // delivers the queued SlotChange
    assert_eq!(changes.borrow().len(), 1, "initial assignment fired");

    // Dynamic reassignment: a new light child appears.
    let host = window.document().query_selector("x-sc").unwrap();
    let b = window.document().create_element("p");
    window.document().append(host, b);
    window.pump();
    window.pump();
    assert_eq!(changes.borrow().len(), 2, "reassignment fired slotchange");
}

#[test]
fn assigned_nodes_api_reflects_projection() {
    let mut window =
        Window::from_html(r#"<x-an><p id="one">1</p><p id="two" slot="x">2</p></x-an>"#);
    window.register_component("x-an", |host, window| {
        let root = window.document().dom_mut().attach_shadow(host);
        let named = window.document().create_element("slot");
        window.document().set_attribute(named, "name", "x");
        let default = window.document().create_element("slot");
        window.document().append(root, named);
        window.document().append(root, default);
        Box::new(Card2)
    });
    window.pump();

    let host = window.document().query_selector("x-an").unwrap();
    let shadow = window.document().dom().shadow_root(host).unwrap();
    let (named, default) = {
        let kids = window.document().dom().children(shadow).to_vec();
        (kids[0], kids[1])
    };
    let one = window.document().by_id("one").unwrap();
    let two = window.document().by_id("two").unwrap();

    let default_nodes = window.document().assigned_nodes(default);
    assert_eq!(default_nodes, vec![one], "unnamed child → default slot");
    let named_nodes = window.document().assigned_nodes(named);
    assert_eq!(named_nodes, vec![two], "slot attr → named slot");
}

#[test]
fn slotted_pseudo_styles_light_children_from_the_shadow_side() {
    struct Slotted;
    impl Component for Slotted {
        fn stylesheet(&self) -> &'static str {
            "::slotted(span) { background: #00ff00; }"
        }
    }
    let mut window = Window::from_html(r#"<x-sl><span id="light">L</span></x-sl>"#);
    window.register_component("x-sl", |host, window| {
        let root = window.document().dom_mut().attach_shadow(host);
        let slot = window.document().create_element("slot");
        window.document().append(root, slot);
        Box::new(Slotted)
    });
    window.pump();
    let scene = window.scene().clone();
    assert!(
        scene.rects.iter().any(|r| r.color == [0.0, 1.0, 0.0, 1.0]),
        "::slotted painted the light child"
    );
}

#[test]
fn slotted_does_not_match_shadow_children_or_document_scope() {
    struct Slotted;
    impl Component for Slotted {
        fn stylesheet(&self) -> &'static str {
            "::slotted(span) { background: #00ff00; }"
        }
    }
    // Shadow-side span must NOT match; document-level ::slotted
    // (weird but legal-ish) must not either.
    let mut window = Window::from_html(
        r#"<x-sl2></x-sl2><style>::slotted(div) { background: #ff0000; }</style>"#,
    );
    window.register_component("x-sl2", |host, window| {
        let root = window.document().dom_mut().attach_shadow(host);
        let span = window.document().create_element("span");
        window.document().set_attribute(
            span,
            "style",
            "display: block; width: 10px; height: 10px;",
        );
        window.document().append(root, span);
        Box::new(Slotted)
    });
    window.pump();
    let scene = window.scene().clone();
    assert!(
        !scene
            .rects
            .iter()
            .any(|r| r.color == [0.0, 1.0, 0.0, 1.0] || r.color == [1.0, 0.0, 0.0, 1.0]),
        "::slotted matched nothing here"
    );
}

#[test]
fn first_slot_wins_in_tree_order_and_later_slots_show_fallback() {
    let mut w = Window::from_html(
        r#"<my-card>text<input id="a" slot=""><input id="hidden" slot="missing"></my-card>"#,
    );
    register_card(&mut w);
    w.pump();
    let doc = w.document();
    let host = doc.query_selector("my-card").unwrap();
    let shadow = doc.dom().shadow_root(host).unwrap();
    let card = doc.dom().children(shadow)[0];
    let default = doc.dom().children(card)[1];
    let text = doc.dom().children(host)[0];
    let input = doc.by_id("a").unwrap();
    let hidden = doc.by_id("hidden").unwrap();
    let duplicate = doc.create_element("slot");
    let fallback = doc.create_element("button");
    doc.append(duplicate, fallback);
    doc.append(shadow, duplicate);
    assert_eq!(doc.assigned_nodes(default), [text, input]);
    assert!(doc.assigned_nodes(duplicate).is_empty());
    assert!(doc.assigned_nodes(card).is_empty());
    assert_eq!(doc.dom().assigned_slot(host, input), Some(default));
    assert_eq!(doc.dom().assigned_slot(host, hidden), None);
    let tree = doc.layout_tree((400., 300.));
    assert!(find(tree, fallback).is_some());
    assert!(find(tree, hidden).is_none());
    w.move_focus(true);
    assert_eq!(w.active_element(), input);
    w.move_focus(true);
    assert_eq!(w.active_element(), fallback);
    w.move_focus(true);
    assert_eq!(w.active_element(), input);

    let doc = w.document();
    doc.insert_before(shadow, duplicate, Some(card));
    assert_eq!(doc.dom().assigned_slot(host, input), Some(duplicate));
    assert!(doc.assigned_nodes(default).is_empty());
    assert!(find(doc.layout_tree((400., 300.)), fallback).is_none());
    doc.set_attribute(duplicate, "name", "missing");
    assert_eq!(doc.assigned_nodes(duplicate), [hidden]);
    assert_eq!(doc.assigned_nodes(default), [text, input]);
    doc.remove(duplicate);
    assert_eq!(doc.dom().assigned_slot(host, hidden), None);
    assert!(doc.assigned_nodes(duplicate).is_empty());
}

#[test]
fn slotchange_compares_ordered_ids_and_coalesces_within_a_pump() {
    use std::{cell::RefCell, rc::Rc};
    let mut w = Window::from_html(r#"<my-card><p id="a">A</p><p id="b">B</p></my-card>"#);
    let doc = w.document();
    let host = doc.query_selector("my-card").unwrap();
    let shadow = doc.dom_mut().attach_shadow(host);
    let body = doc.create_element("slot");
    let empty = doc.create_element("slot");
    doc.append(shadow, body);
    doc.append(shadow, empty);
    let slots = [body, empty];
    let a = doc.by_id("a").unwrap();
    let b = doc.by_id("b").unwrap();
    let seen = Rc::new(RefCell::new(Vec::new()));
    for slot in slots {
        let seen = seen.clone();
        w.add_event_listener(slot, move |w, ev| {
            if matches!(ev.event, ui::Event::SlotChange { .. }) {
                seen.borrow_mut().push(slot);
                if seen.borrow().len() == 2 {
                    // A second change while delivering the first one.
                    w.document().append(host, b);
                }
            }
        });
    }
    w.pump();
    assert_eq!(*seen.borrow(), [body]);
    w.document().set_text_content(a, "edited");
    w.document().set_attribute(b, "style", "color: red");
    w.pump();
    assert_eq!(*seen.borrow(), [body]);
    w.document().append(host, a);
    w.pump();
    w.pump();
    assert_eq!(*seen.borrow(), [body, body]);
    assert_eq!(w.document().assigned_nodes(body), [a, b]);
}

#[test]
fn descendants_follow_the_current_slot_on_the_event_path() {
    use std::{cell::RefCell, rc::Rc};
    let mut w = Window::from_html(
        r#"<my-card><p id="group"><button id="child">click</button></p></my-card>"#,
    );
    register_card(&mut w);
    w.pump();
    let doc = w.document();
    let host = doc.query_selector("my-card").unwrap();
    let shadow = doc.dom().shadow_root(host).unwrap();
    let card = doc.dom().children(shadow)[0];
    let slots = doc.dom().children(card).to_vec();
    let group = doc.by_id("group").unwrap();
    let child = doc.by_id("child").unwrap();
    let seen = Rc::new(RefCell::new(Vec::new()));
    for slot in slots.iter().copied() {
        let seen = seen.clone();
        w.add_event_listener(slot, move |_, ev| {
            if matches!(ev.event, ui::Event::Click(_)) {
                seen.borrow_mut().push(slot);
            }
        });
    }
    for name in ["", "title", "missing"] {
        w.document().set_attribute(group, "slot", name);
        w.dispatch(ui::Event::Click(ui::MouseData {
            target: Some(child),
            x: 0.,
            y: 0.,
            button: ui::MouseButton::Left,
            buttons: 0,
            modifiers: ui::Modifiers::NONE,
            detail: 1,
            related_target: None,
        }));
        w.pump();
    }
    assert_eq!(*seen.borrow(), [slots[1], slots[0]]);
}
