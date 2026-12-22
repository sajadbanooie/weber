//! Keyed `{#each}` diffing: reuse + reorder + update + remove + insert.

use ui::template::{EachItem, Slot, TNode, TSegment, Template};
use ui::{Document, NodeId, Window};

fn keyed_template() -> Template<Vec<(String, String)>> {
    let body = vec![TNode::Element {
        tag: "li".into(),
        attrs: vec![],
        children: vec![TNode::Text {
            segments: vec![TSegment::Dynamic("item".into())],
            id: 1,
        }],
        id: 0,
    }];
    let nodes = vec![TNode::Each {
        expr: "items".into(),
        item: "item".into(),
        body,
        id: 0,
        key: Some("key".into()),
    }];
    let slots = vec![
        Slot::KeyedEach {
            node: 0,
            eval: Box::new(|s: &Vec<(String, String)>| {
                s.iter()
                    .map(|(k, v)| EachItem {
                        key: k.clone(),
                        value: v.clone(),
                    })
                    .collect()
            }),
        },
        Slot::ItemText {
            node: 1,
            eval: Box::new(|_: &Vec<(String, String)>, item: &str| item.to_string()),
        },
    ];
    Template::new(nodes, slots)
}

fn anchor(doc: &Document, host: NodeId) -> NodeId {
    doc.dom().children(host)[0]
}

fn lis(doc: &Document, anchor: NodeId) -> Vec<(NodeId, String)> {
    doc.dom()
        .children(anchor)
        .to_vec()
        .into_iter()
        .map(|n| (n, doc.text_content(n)))
        .collect()
}

/// Build a `div` host under the root and return it.
fn host(window: &mut Window) -> NodeId {
    let root = window.document().root();
    let host = window.document().create_element("div");
    window.document().append(root, host);
    host
}

#[test]
fn keyed_each_reuses_reorders_updates_and_removes() {
    let tpl = keyed_template();
    let mut window = Window::from_html("");
    let host = host(&mut window);
    let mut state = vec![
        ("a".into(), "Apple".into()),
        ("b".into(), "Banana".into()),
        ("c".into(), "Cherry".into()),
    ];
    tpl.mount(window.document(), host, &state);
    tpl.render(&mut window, &state);

    let anchor = anchor(window.document(), host);
    let before = lis(window.document(), anchor);
    assert_eq!(before.len(), 3);
    let a_id = before.iter().find(|(_, t)| t == "Apple").unwrap().0;
    let b_id = before.iter().find(|(_, t)| t == "Banana").unwrap().0;
    let c_id = before.iter().find(|(_, t)| t == "Cherry").unwrap().0;
    assert_eq!(before[0].1, "Apple");
    assert_eq!(before[1].1, "Banana");
    assert_eq!(before[2].1, "Cherry");

    // Reorder (c, a), remove b, change a's value, add d. Keyed nodes reused.
    state = vec![
        ("c".into(), "Cherry".into()),
        ("a".into(), "Apricot".into()),
        ("d".into(), "Durian".into()),
    ];
    tpl.render(&mut window, &state);

    let after = lis(window.document(), anchor);
    let texts: Vec<String> = after.iter().map(|(_, t)| t.clone()).collect();
    assert_eq!(
        texts,
        vec!["Cherry", "Apricot", "Durian"],
        "order by key, updated value"
    );
    // Node identity preserved for retained keys.
    assert!(after.iter().any(|(n, _)| *n == c_id), "c node reused");
    assert!(after.iter().any(|(n, _)| *n == a_id), "a node reused");
    assert!(!after.iter().any(|(n, _)| *n == b_id), "b removed");
}

#[test]
fn keyed_each_reorders_without_rebuilding_inner() {
    let tpl = keyed_template();
    let mut window = Window::from_html("");
    let host = host(&mut window);
    let mut state = vec![("a".into(), "A".into()), ("b".into(), "B".into())];
    tpl.mount(window.document(), host, &state);
    tpl.render(&mut window, &state);
    let anchor = anchor(window.document(), host);
    let a_id = lis(window.document(), anchor)
        .into_iter()
        .find(|(_, t)| t == "A")
        .unwrap()
        .0;

    state.reverse();
    tpl.render(&mut window, &state);
    let after = lis(window.document(), anchor);
    assert_eq!(after[0].1, "B");
    assert_eq!(after[1].1, "A");
    assert_eq!(
        after.iter().find(|(_, t)| t == "A").unwrap().0,
        a_id,
        "same DOM node moved"
    );
}
