//! The DOM mutation surface: insert_before / replace_child / remove /
//! before / after / replace_with / replace_children, textContent
//! get/set, and the detached-node sweep (focus, selection, caret,
//! components).

use std::cell::RefCell;
use std::rc::Rc;

use ui::{Event, Window};

fn tags(window: &mut Window, parent: ui::dom::NodeId) -> Vec<String> {
    let doc = window.document();
    doc.dom()
        .children(parent)
        .iter()
        .filter_map(|&c| doc.dom().element(c).map(|el| el.tag.clone()))
        .collect()
}

#[test]
fn insert_replace_remove_reorder_children() {
    let mut window = Window::from_html(r#"<div id="p"><b>a</b><i>b</i></div>"#);
    let p = window.document().by_id("p").unwrap();
    let (a, b) = {
        let doc = window.document();
        let kids = doc.dom().children(p);
        (kids[0], kids[1])
    };

    // insert_before: a span before <i>.
    let s = window.document().create_element("span");
    window.document().insert_before(p, s, Some(b));
    assert_eq!(tags(&mut window, p), ["b", "span", "i"]);

    // after(): an em after <i>.
    let e = window.document().create_element("em");
    window.document().after(b, &[e]);
    assert_eq!(tags(&mut window, p), ["b", "span", "i", "em"]);

    // replace_child: the span becomes a u.
    let u = window.document().create_element("u");
    let old = window.document().replace_child(p, u, s);
    assert_eq!(old, s);
    assert_eq!(tags(&mut window, p), ["b", "u", "i", "em"]);

    // replace_with: the <u> becomes two nodes.
    let c1 = window.document().create_element("b");
    let c2 = window.document().create_element("i");
    window.document().replace_with(u, &[c1, c2]);
    assert_eq!(tags(&mut window, p), ["b", "b", "i", "i", "em"]);

    // remove + before.
    window.document().remove(c1);
    window.document().before(c2, &[c1]); // re-insert (reattach)
    assert_eq!(tags(&mut window, p), ["b", "b", "i", "i", "em"]);
    assert!(window.document().is_connected(c1));

    // replace_children: start over with one child.
    window.document().replace_children(p, &[e]);
    assert_eq!(tags(&mut window, p), ["em"]);
    assert!(!window.document().is_connected(a), "old children detached");
}

#[test]
fn text_content_get_and_set() {
    let mut window = Window::from_html(r#"<div id="p">one <b>two <i>three</i></b> four</div>"#);
    let p = window.document().by_id("p").unwrap();
    assert_eq!(window.document().text_content(p), "one two three four");

    // Set: replaces all children with a single text node.
    window.document().set_text_content(p, "flat");
    assert_eq!(window.document().text_content(p), "flat");
    let kids = window.document().dom().children(p).to_vec();
    assert_eq!(kids.len(), 1);
    assert_eq!(window.document().dom().text(kids[0]), Some("flat"));

    // Empty string removes all children.
    window.document().set_text_content(p, "");
    assert!(window.document().dom().children(p).is_empty());

    // On a text node: sets its data.
    window.document().set_text_content(p, "x");
    let t = window.document().dom().children(p)[0];
    window.document().set_text_content(t, "y");
    assert_eq!(window.document().dom().text(t), Some("y"));

    // Shadow content is not part of the host's text content.
    let mut window = Window::from_html(r#"<div id="h">light</div>"#);
    let h = window.document().by_id("h").unwrap();
    let sr = window.document().dom_mut().attach_shadow(h);
    let t = window.document().dom_mut().create_text("shadow");
    window.document().dom_mut().append_child(sr, t);
    assert_eq!(window.document().text_content(h), "light");
}

#[test]
fn removing_the_focused_element_refocuses_the_root() {
    let mut window = Window::from_html(r#"<button id="b">x</button>"#);
    let b = window.document().by_id("b").unwrap();
    let root = window.document().root();

    let events = Rc::new(RefCell::new(Vec::new()));
    {
        let events = events.clone();
        // Listen on the button: blur/focusout target it (they stay
        // deliverable on the detached node — its path is itself).
        window.add_event_listener(b, move |_w, ev| {
            let name = match &ev.event {
                Event::Blur(_) => "blur",
                Event::FocusOut(_) => "focusout",
                _ => return,
            };
            events.borrow_mut().push(name.to_string());
        });
    }

    window.focus(b);
    window.pump();
    assert_eq!(window.active_element(), b);

    window.document().remove(b);
    window.pump();
    assert_eq!(window.active_element(), root, "focus fell back to the root");
    assert!(
        events.borrow().contains(&"blur".to_string()),
        "the removed element blurred: {:?}",
        events.borrow()
    );
}

#[test]
fn removed_components_stop_receiving_events() {
    let log = Rc::new(RefCell::new(0u32));
    let constructed = Rc::new(RefCell::new(0u32));
    let mut window = Window::from_html(r#"<div id="wrap"><x-a></x-a></div>"#);
    {
        let log = log.clone();
        let constructed = constructed.clone();
        window.register_component("x-a", move |_host, _window| {
            *constructed.borrow_mut() += 1;
            struct Rc1 {
                log: Rc<RefCell<u32>>,
            }
            impl ui::Component for Rc1 {
                fn on_event(&mut self, _w: &mut Window, event: &Event) {
                    if matches!(event, Event::Click(_)) {
                        *self.log.borrow_mut() += 1;
                    }
                }
            }
            Box::new(Rc1 { log: log.clone() })
        });
    }
    window.pump();
    assert_eq!(*constructed.borrow(), 1);
    let host = window.document().query_selector("x-a").unwrap();
    let wrap = window.document().by_id("wrap").unwrap();

    let click = |window: &mut Window| {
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
    };
    click(&mut window);
    assert_eq!(*log.borrow(), 1, "component received the click");

    window.document().remove(host);
    window.pump(); // the sweep drops the instance
    click(&mut window);
    assert_eq!(*log.borrow(), 1, "removed component gets nothing");
    assert!(!window.document().is_connected(host));
    assert!(window.document().query_selector("x-a").is_none());

    // Re-attach: the upgrade scan builds a FRESH instance.
    window.document().append(wrap, host);
    window.pump();
    assert_eq!(*constructed.borrow(), 2, "fresh instance on re-attach");
    click(&mut window);
    assert_eq!(*log.borrow(), 2, "the new instance receives events");
}

#[test]
fn selection_and_caret_clear_when_their_text_is_removed() {
    let mut window = Window::from_html(r#"<p id="p">hello</p>"#);
    window.pump();
    let p = window.document().by_id("p").unwrap();
    let text = window.document().dom().children(p)[0];
    let pt = |offset| ui::TextPoint { node: text, offset };
    window.document().set_selection(Some((pt(0), pt(5))));
    window
        .document()
        .set_caret(Some((pt(5), [0.1, 0.1, 0.1, 1.0])));
    window.scene();
    assert!(window.document().selection().is_some());

    window.document().remove(p);
    window.pump();
    assert!(window.document().selection().is_none(), "selection cleared");
    assert!(window.document().caret().is_none(), "caret cleared");
}

#[test]
fn detached_ids_leave_the_index_and_reattach() {
    let mut window = Window::from_html(r#"<div id="p"><span id="x">v</span></div>"#);
    let p = window.document().by_id("p").unwrap();
    let x = window.document().by_id("x").unwrap();

    window.document().remove(x);
    assert!(
        window.document().by_id("x").is_none(),
        "detached id not findable"
    );

    window.document().append(p, x);
    assert_eq!(
        window.document().by_id("x"),
        Some(x),
        "reattached id indexed"
    );
}

#[test]
fn mutation_reflows_the_scene() {
    let mut window = Window::from_html(r#"<div id="p">before</div>"#);
    window.pump();
    let has = |window: &mut Window, needle: &str| {
        window
            .scene()
            .texts
            .iter()
            .any(|t| t.content.contains(needle))
    };
    assert!(has(&mut window, "before"));

    let p = window.document().by_id("p").unwrap();
    window.document().set_text_content(p, "after");
    window.pump();
    assert!(has(&mut window, "after"), "scene rebuilt with new text");
    assert!(!has(&mut window, "before"));
}

#[test]
fn clone_node_shallow_and_deep() {
    let mut window = Window::from_html(r#"<div id="p"><b id="b" class="x">text</b></div>"#);
    let b = window.document().by_id("b").unwrap();

    // Shallow: no children, same attributes, detached.
    let shallow = window.document().clone_node(b, false);
    assert!(window.document().dom().children(shallow).is_empty());
    assert!(!window.document().is_connected(shallow));
    assert_eq!(
        window
            .document()
            .dom()
            .element(shallow)
            .unwrap()
            .id
            .as_deref(),
        Some("b")
    );
    // Detached clone does not steal the id.
    assert_eq!(window.document().by_id("b"), Some(b));

    // Deep: children cloned, recursively.
    let deep = window.document().clone_node(b, true);
    assert_eq!(window.document().text_content(deep), "text");
    // It's a copy: mutating the original doesn't touch the clone.
    window.document().set_text_content(b, "changed");
    assert_eq!(window.document().text_content(deep), "text");

    // Attach: registers the clone's ids.
    let p = window.document().by_id("p").unwrap();
    window.document().append(p, deep);
    assert!(window.document().is_connected(deep));
}

#[test]
fn class_list_toggle_contains_replace() {
    let mut window = Window::from_html(r#"<div id="d" class="a b"></div>"#);
    let d = window.document().by_id("d").unwrap();

    assert!(window.document().has_class(d, "a"));
    assert!(!window.document().has_class(d, "c"));

    assert!(window.document().toggle_class(d, "c", None), "added");
    assert!(window.document().has_class(d, "c"));
    assert!(!window.document().toggle_class(d, "c", None), "removed");
    assert!(!window.document().has_class(d, "c"));

    // force: Some(true) never removes.
    assert!(window.document().toggle_class(d, "a", Some(true)));
    assert!(window.document().has_class(d, "a"));

    // replace swaps; absent old is a no-op.
    assert!(window.document().replace_class(d, "a", "z"));
    assert!(window.document().has_class(d, "z"));
    assert!(!window.document().has_class(d, "a"));
    assert!(!window.document().replace_class(d, "nope", "q"));

    // The class ATTRIBUTE stays in sync.
    let cls = window
        .document()
        .dom()
        .element(d)
        .and_then(|el| el.attr("class"))
        .unwrap_or("")
        .to_string();
    assert_eq!(cls, "b z");
}

#[test]
fn dataset_reads_and_writes_data_attributes() {
    let mut window = Window::from_html(r##"<div id="d" data-user-id="42"></div>"##);
    let d = window.document().by_id("d").unwrap();
    assert_eq!(
        window.document().dataset_get(d, "userId").as_deref(),
        Some("42")
    );
    assert_eq!(window.document().dataset_get(d, "missing"), None);

    window.document().dataset_set(d, "userName", "ada");
    let v = window
        .document()
        .dom()
        .element(d)
        .and_then(|el| el.attr("data-user-name"))
        .map(str::to_string);
    assert_eq!(v.as_deref(), Some("ada"));
}

#[test]
fn mutation_observer_childlist_attributes_subtree() {
    let mut window = Window::from_html(r#"<div id="p"><b id="b">x</b></div>"#);
    let p = window.document().by_id("p").unwrap();
    let b = window.document().by_id("b").unwrap();

    let log: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    {
        let log = log.clone();
        window.observe_mutations(
            p,
            ui::MutationObserverOpts {
                child_list: true,
                attributes: true,
                subtree: true,
                ..Default::default()
            },
            move |_w, records| {
                for r in records {
                    let kind = match &r.kind {
                        ui::MutationKind::ChildList { added, removed } => {
                            format!("children +{} -{}", added.len(), removed.len())
                        }
                        ui::MutationKind::Attributes { name, .. } => format!("attr {name}"),
                        ui::MutationKind::CharacterData { .. } => "chardata".to_string(),
                    };
                    log.borrow_mut().push(kind);
                }
            },
        );
    }

    // Child add under p — delivered at the pump (microtask checkpoint).
    let s = window.document().create_element("span");
    window.document().append(p, s);
    window.pump();
    assert_eq!(&*log.borrow(), &["children +1 -0".to_string()]);

    // Attribute on a DESCENDANT (subtree).
    window.document().set_attribute(b, "data-x", "1");
    window.pump();
    assert_eq!(log.borrow()[1], "attr data-x");

    // Removal of the descendant reports on p.
    window.document().remove(b);
    window.pump();
    assert_eq!(log.borrow()[2], "children +0 -1");

    // No records, no callback.
    let n = log.borrow().len();
    window.pump();
    assert_eq!(log.borrow().len(), n, "quiet pump: no callback");
}

#[test]
fn mutation_observer_filter_and_disconnect() {
    let mut window = Window::from_html(r#"<div id="p"></div>"#);
    let p = window.document().by_id("p").unwrap();
    let log = Rc::new(RefCell::new(0u32));
    let id = {
        let log = log.clone();
        window.observe_mutations(
            p,
            ui::MutationObserverOpts {
                attributes: true,
                attribute_filter: vec!["title".to_string()],
                ..Default::default()
            },
            move |_w, _records| *log.borrow_mut() += 1,
        )
    };

    window.document().set_attribute(p, "data-z", "1"); // filtered out
    window.pump();
    assert_eq!(*log.borrow(), 0, "non-matching attribute filtered");

    window.document().set_attribute(p, "title", "hi");
    window.pump();
    assert_eq!(*log.borrow(), 1, "matching attribute delivered");

    window.disconnect_observer(id);
    window.document().set_attribute(p, "title", "again");
    window.pump();
    assert_eq!(*log.borrow(), 1, "disconnected observer is silent");
}

#[test]
fn mutation_observer_runs_before_queued_microtasks() {
    let mut window = Window::from_html(r#"<div id="p"></div>"#);
    let p = window.document().by_id("p").unwrap();
    let order = Rc::new(RefCell::new(Vec::new()));
    {
        let order = order.clone();
        window.observe_mutations(
            p,
            ui::MutationObserverOpts {
                attributes: true,
                ..Default::default()
            },
            move |_w, _r| order.borrow_mut().push("observer"),
        );
    }
    {
        let order = order.clone();
        window.queue_microtask(move |_w| order.borrow_mut().push("microtask"));
    }
    window.document().set_attribute(p, "title", "x");
    window.pump();
    assert_eq!(
        &*order.borrow(),
        &["observer", "microtask"],
        "observers first (HTML checkpoint)"
    );
}

#[test]
fn component_on_disconnected_fires_on_removal() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut window = Window::from_html(r#"<div id="wrap"><x-a></x-a></div>"#);
    {
        let log = log.clone();
        window.register_component("x-a", move |_host, _window| {
            struct C {
                log: Rc<RefCell<Vec<&'static str>>>,
            }
            impl ui::Component for C {
                fn on_disconnected(&mut self, _w: &mut Window) {
                    self.log.borrow_mut().push("disconnected");
                }
            }
            Box::new(C { log: log.clone() })
        });
    }
    window.pump();
    let host = window.document().query_selector("x-a").unwrap();
    let wrap = window.document().by_id("wrap").unwrap();

    window.document().remove(host);
    window.pump();
    assert_eq!(&*log.borrow(), &["disconnected"]);

    // Re-attach: fresh instance; removing again fires again.
    window.document().append(wrap, host);
    window.pump();
    window.document().remove(host);
    window.pump();
    assert_eq!(&*log.borrow(), &["disconnected", "disconnected"]);
}
