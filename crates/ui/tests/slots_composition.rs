//! Slots/props + `<OtherComponent/>` composition + two-way `bind:`.

use ui::template::{Slot, TAttr, TNode, TSegment, Template};
use ui::{Document, NodeId};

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
    let text = doc.text_content(shadow);
    assert!(
        text.contains("body"),
        "default slot got light child: {text:?}"
    );
    assert!(
        text.contains("HEAD"),
        "named slot got slot=\"title\": {text:?}"
    );
}
