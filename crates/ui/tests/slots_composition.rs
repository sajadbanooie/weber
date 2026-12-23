//! Slots/props + `<OtherComponent/>` composition + two-way `bind:`.

use ui::Document;
use ui::template::{TNode, Template};

// ---- slots ----------------------------------------------------------------

#[test]
fn named_and_default_slots_receive_light_dom() {
    let nodes = vec![
        TNode::Slot { name: None, id: 0 },
        TNode::Slot {
            name: Some("title".into()),
            id: 1,
        },
    ];
    let tpl = Template::<()>::new(nodes, vec![]);
    let mut doc = Document::from_html("");
    let root = doc.root();
    let host = doc.create_element("x-card");
    doc.append(root, host);

    let body = doc.dom_mut().create_text("body".to_string());
    doc.append(host, body);
    let title = doc.create_element("span");
    doc.set_attribute(title, "slot", "title");
    let t = doc.dom_mut().create_text("HEAD".to_string());
    doc.append(title, t);
    doc.append(host, title);

    let shadow = doc.dom_mut().attach_shadow(host);
    tpl.mount(&mut doc, shadow, &());
    let default = tpl.node(0).unwrap();
    let named = tpl.node(1).unwrap();
    assert_eq!(doc.dom().assigned_nodes(default), [body]);
    assert_eq!(doc.dom().assigned_nodes(named), [title]);
    assert_eq!(doc.dom().parent(title), Some(host));
    assert!(doc.text_content(shadow).is_empty());

    fn rendered(layout: &ui::layout::LayoutBox, node: ui::NodeId) -> bool {
        layout.text.as_ref().is_some_and(|run| run.node == node)
            || layout.children.iter().any(|child| rendered(child, node))
    }
    let layout = doc.layout_tree((400., 300.));
    assert!(rendered(layout, body));
    assert!(rendered(layout, t));
}
