//! Runtime template renderer tests (the compiler's `engine` backend
//! target): interpolation, attribute/class bindings, if-blocks,
//! each-blocks with item scope.

use template::{TAttr, TNode, TSegment};

use ui::template::{Slot, Template};
use ui::{Document, Window};

struct State {
    count: u32,
    items: Vec<String>,
    hot: bool,
}

fn fixture_template() -> Template<State> {
    Template::new(
        vec![TNode::Element {
            tag: "div".into(),
            attrs: vec![TAttr::Static {
                name: "id".into(),
                value: "root".into(),
            }],
            children: vec![
                TNode::Text {
                    segments: vec![
                        TSegment::Static("count: ".into()),
                        TSegment::Reactive("state.count".into()),
                    ],
                    id: 0,
                },
                TNode::Text {
                    // Static `{expr}`: evaluated once at mount.
                    segments: vec![
                        TSegment::Static("mounted at ".into()),
                        TSegment::Dynamic("state.count".into()),
                    ],
                    id: 8,
                },
                TNode::Element {
                    tag: "p".into(),
                    attrs: vec![
                        TAttr::Bound {
                            name: "data-n".into(),
                            expr: "state.count".into(),
                        },
                        TAttr::ClassToggle {
                            name: "hot".into(),
                            expr: "state.hot".into(),
                        },
                    ],
                    children: vec![],
                    id: 1,
                },
                TNode::If {
                    cond: "state.count > 0".into(),
                    then: vec![TNode::Text {
                        segments: vec![TSegment::Static("positive".into())],
                        id: 2,
                    }],
                    els: vec![],
                    id: 3,
                },
                TNode::Each {
                    expr: "state.items".into(),
                    item: "item".into(),
                    body: vec![TNode::Element {
                        tag: "li".into(),
                        attrs: vec![],
                        children: vec![TNode::Text {
                            segments: vec![TSegment::Dynamic("item".into())],
                            id: 4,
                        }],
                        id: 5,
                    }],
                    id: 6,
                    key: None,
                },
            ],
            id: 7,
        }],
        vec![
            Slot::Text {
                node: 0,
                eval: Box::new(|s: &State| format!("count: {}", s.count)),
            },
            Slot::Once {
                node: 8,
                eval: Box::new(|s: &State| format!("mounted at {}", s.count)),
            },
            Slot::Attr {
                node: 1,
                name: "data-n".into(),
                eval: Box::new(|s: &State| s.count.to_string()),
            },
            Slot::Class {
                node: 1,
                name: "hot".into(),
                eval: Box::new(|s: &State| s.hot),
            },
            Slot::If {
                node: 3,
                eval: Box::new(|s: &State| s.count > 0),
            },
            Slot::Each {
                node: 6,
                eval: Box::new(|s: &State| s.items.clone()),
            },
            Slot::ItemText {
                node: 4,
                eval: Box::new(|_s: &State, item: &str| item.to_string()),
            },
        ],
    )
}

fn mounted_doc(state: &State) -> (Window, ui::dom::NodeId, Template<State>) {
    let mut window = Window::from_html("<div id='host'></div>");
    let host = window.document().by_id("host").unwrap();
    let root = window.document().dom_mut().attach_shadow(host);
    let tmpl = fixture_template();
    tmpl.mount(window.document(), root, state);
    tmpl.render(&mut window, state);
    (window, host, tmpl)
}

fn shadow_text(window: &mut Window, host: ui::dom::NodeId) -> String {
    fn collect(doc: &ui::dom::Document, node: ui::dom::NodeId, out: &mut String) {
        for &c in doc.children(node) {
            match doc.kind(c) {
                ui::dom::NodeKind::Text(t) => out.push_str(t),
                _ => collect(doc, c, out),
            }
        }
    }
    let root = window.document().dom().shadow_root(host).unwrap();
    let mut s = String::new();
    collect(window.document().dom(), root, &mut s);
    s
}

#[test]
fn interpolation_attr_class_and_if_render() {
    let state = State {
        count: 3,
        items: vec![],
        hot: true,
    };
    let (mut window, host, _t) = mounted_doc(&state);

    let text = shadow_text(&mut window, host);
    assert!(text.contains("count: 3"), "{text}");
    assert!(text.contains("positive"));

    // Attribute binding + class toggle landed.
    let root = window.document().dom().shadow_root(host).unwrap();
    let div = window.document().dom().children(root)[0];
    let kids = window.document().dom().children(div).to_vec();
    let p = kids
        .iter()
        .copied()
        .find(|&c| {
            window
                .document()
                .dom()
                .element(c)
                .is_some_and(|e| e.tag == "p")
        })
        .unwrap();
    let _ = p;
    assert_eq!(
        window.document().dom().element(p).unwrap().attr("data-n"),
        Some("3")
    );
    assert!(
        window
            .document()
            .dom()
            .element(p)
            .unwrap()
            .classes
            .iter()
            .any(|c| c == "hot")
    );

    // Re-render with different state updates in place.
    let state2 = State {
        count: 0,
        items: vec![],
        hot: false,
    };
    let mut window = Window::from_html("<div id='host'></div>");
    let host = window.document().by_id("host").unwrap();
    let root = window.document().dom_mut().attach_shadow(host);
    let tmpl = fixture_template();
    tmpl.mount(window.document(), root, &state2);
    tmpl.render(&mut window, &state2);
    let text = shadow_text(&mut window, host);
    assert!(text.contains("count: 0"));
    // If-blocks hide via display:none on their anchor (raw DOM text
    // remains — visibility is a layout/render concern).
    let then_anchor = window.document().dom().children(div)[3];
    let style = window
        .document()
        .dom()
        .element(then_anchor)
        .unwrap()
        .attr("style")
        .unwrap_or("");
    assert!(style.contains("display: none"), "if-block hidden: {style}");
    let p = {
        let div = window.document().dom().children(root)[0];
        window.document().dom().children(div)[2]
    };
    assert!(
        !window
            .document()
            .dom()
            .element(p)
            .unwrap()
            .classes
            .iter()
            .any(|c| c == "hot")
    );
}

#[test]
fn static_text_evaluated_once_reactive_updates() {
    let state = State {
        count: 3,
        items: vec![],
        hot: true,
    };
    let (mut window, host, _t) = mounted_doc(&state);
    let text = shadow_text(&mut window, host);
    assert!(text.contains("count: 3"), "reactive: {text}");
    assert!(text.contains("mounted at 3"), "static: {text}");

    // Re-render with a different state: reactive text follows,
    // static text keeps its mount-time value.
    let state2 = State {
        count: 9,
        items: vec![],
        hot: false,
    };
    // Rebuild a mounted template bound to state2.
    let mut window = Window::from_html("<div id='host'></div>");
    let host = window.document().by_id("host").unwrap();
    let root = window.document().dom_mut().attach_shadow(host);
    let tmpl = fixture_template();
    tmpl.mount(window.document(), root, &state);
    tmpl.render(&mut window, &state2);
    let text = shadow_text(&mut window, host);
    assert!(text.contains("count: 9"), "reactive followed: {text}");
    assert!(text.contains("mounted at 3"), "static frozen: {text}");
}

#[test]
fn each_block_renders_items() {
    let state = State {
        count: 1,
        items: vec!["alpha".into(), "beta".into()],
        hot: false,
    };
    let (mut window, host, _t) = mounted_doc(&state);
    let text = shadow_text(&mut window, host);
    assert!(text.contains("alpha"), "{text}");
    assert!(text.contains("beta"), "{text}");
}

#[test]
fn each_block_updates_on_rerender() {
    let mut window = Window::from_html("<div id='host'></div>");
    let host = window.document().by_id("host").unwrap();
    let root = window.document().dom_mut().attach_shadow(host);
    let tmpl = fixture_template();
    tmpl.mount(
        window.document(),
        root,
        &State {
            count: 0,
            items: vec![],
            hot: false,
        },
    );

    let one = State {
        count: 1,
        items: vec!["alpha".into()],
        hot: false,
    };
    tmpl.render(&mut window, &one);
    assert!(shadow_text(&mut window, host).contains("alpha"));

    let two = State {
        count: 1,
        items: vec!["x".into(), "y".into(), "z".into()],
        hot: false,
    };
    tmpl.render(&mut window, &two);
    let text = shadow_text(&mut window, host);
    assert!(!text.contains("alpha"), "stale item removed: {text}");
    assert!(text.contains('x') && text.contains('y') && text.contains('z'));
}

#[test]
fn bindings_distinguish_presence_from_string_contents() {
    use ui::template::{Binding, StringBinding as _, set_binding};

    let mut window = Window::from_html("<x-flag id='host'></x-flag>");
    let host = window.document().by_id("host").unwrap();
    let mut check = |value, expected: Option<&str>| {
        set_binding(&mut window, host, "flag", value);
        assert_eq!(
            window.document().dom().element(host).unwrap().attr("flag"),
            expected
        );
    };
    check(Binding(&false).attribute(), None);
    check(Binding(&true).attribute(), Some(""));
    check(Binding(&false).attribute(), None);
    check(Binding(&String::new()).attribute(), Some(""));
    check(Binding(&"false").attribute(), Some("false"));
    check(Binding(&0_u8).attribute(), Some("0"));
}
