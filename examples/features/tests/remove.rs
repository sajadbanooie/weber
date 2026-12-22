//! Clicking the per-item `×` (a `<remove-button>` child component)
//! emits `remove` and the parent keyed `{#each}` drops the item.
//!
//! Regression coverage for handlers inside `{#each}` bodies: dispatch
//! used to be emitted only for the static template, so `on:remove`
//! never fired. A template node now has one DOM instance per iteration,
//! and `Template::matches_target` considers all of them.

include!(concat!(env!("OUT_DIR"), "/app.rs"));

fn walk_all(w: &mut ui::Window, f: &mut impl FnMut(&ui::dom::Document, ui::NodeId)) {
    let root = w.document().dom().root();
    walk_from(w, root, f);
}

fn walk_from(
    w: &mut ui::Window,
    start: ui::NodeId,
    f: &mut impl FnMut(&ui::dom::Document, ui::NodeId),
) {
    fn rec(
        doc: &ui::dom::Document,
        n: ui::NodeId,
        f: &mut impl FnMut(&ui::dom::Document, ui::NodeId),
    ) {
        f(doc, n);
        if let Some(sr) = doc.shadow_root(n) {
            rec(doc, sr, f);
        }
        for &c in doc.children(n).to_vec().iter() {
            rec(doc, c, f);
        }
    }
    rec(w.document().dom(), start, f);
}

fn collect(w: &mut ui::Window, tag: &str) -> Vec<ui::NodeId> {
    let mut out = Vec::new();
    walk_all(w, &mut |doc, n| {
        if doc.element(n).map(|e| e.tag == tag).unwrap_or(false) {
            out.push(n);
        }
    });
    out
}

fn click(w: &mut ui::Window, target: ui::NodeId) {
    w.dispatch(ui::Event::Click(ui::MouseData {
        target: Some(target),
        x: 0.0,
        y: 0.0,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    w.pump();
}

fn add_item(w: &mut ui::Window, text: &str) {
    let input = collect(w, "input")[0];
    w.focus(input);
    w.pump();
    w.dispatch(ui::Event::KeyDown(ui::KeyData {
        target: Some(input),
        key: text.into(),
        code: text.into(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers::NONE,
        repeat: false,
    }));
    w.pump();
    let mut add = None;
    for n in collect(w, "button") {
        if w.document().text_content(n).trim() == "add" {
            add = Some(n);
        }
    }
    click(w, add.expect("add button"));
    // The keyed-each body (including the new `<remove-button>`) is
    // built during the click's delivery; upgrade it next pump.
    w.pump();
}

/// Click the rendered `×` inside a `<remove-button>`'s shadow tree.
fn click_remove(w: &mut ui::Window, host: ui::NodeId) {
    let inner = w
        .document()
        .dom()
        .shadow_root(host)
        .and_then(|sr| w.document().dom().children(sr).first().copied())
        .expect("remove-button shadow root has a button");
    click(w, inner);
}

/// Center of a node's layout box, if it has one.
fn box_center(lb: &ui::layout::LayoutBox, node: ui::NodeId) -> Option<(f32, f32)> {
    if lb.node == Some(node) {
        return Some((lb.x + lb.width / 2.0, lb.y + lb.height / 2.0));
    }
    for c in &lb.children {
        if let Some(p) = box_center(c, node) {
            return Some(p);
        }
    }
    if let Some(t) = &lb.text {
        if t.node == node {
            return Some((lb.x + lb.width / 2.0, lb.y + lb.height / 2.0));
        }
    }
    None
}

#[test]
fn remove_button_removes_the_item() {
    let mut w = window();
    w.set_viewport(800.0, 600.0);
    w.pump();

    add_item(&mut w, "a");
    let buttons = collect(&mut w, "remove-button");
    assert_eq!(buttons.len(), 1, "one item after add");

    click_remove(&mut w, buttons[0]);
    assert!(
        collect(&mut w, "remove-button").is_empty(),
        "clicking × removed the item"
    );
}

#[test]
fn every_item_has_its_own_handler_and_key() {
    let mut w = window();
    w.set_viewport(800.0, 600.0);
    w.pump();

    add_item(&mut w, "a");
    add_item(&mut w, "b");
    let buttons = collect(&mut w, "remove-button");
    assert_eq!(buttons.len(), 2, "two items after two adds");

    // Per-item bound attributes: each host carries its own key.
    let keys: Vec<String> = buttons
        .iter()
        .map(|&n| {
            w.document()
                .dom()
                .element(n)
                .and_then(|e| e.attr("key").map(str::to_string))
                .unwrap_or_default()
        })
        .collect();
    assert_eq!(keys, vec!["a".to_string(), "b".to_string()]);

    // Click the FIRST item's ×: the first instance's handler must fire
    // (dispatch used to resolve only the last-built instance).
    click_remove(&mut w, buttons[0]);
    let remaining = collect(&mut w, "remove-button");
    assert_eq!(remaining.len(), 1, "exactly one item was removed");
}

#[test]
fn real_pointer_click_on_the_x_removes_the_item() {
    let mut w = window();
    w.set_viewport(800.0, 600.0);
    w.pump();

    add_item(&mut w, "a");
    let host = collect(&mut w, "remove-button")[0];
    let inner = w
        .document()
        .dom()
        .shadow_root(host)
        .and_then(|sr| w.document().dom().children(sr).first().copied())
        .expect("remove-button shadow root has a button");

    // The true user flow: hit-test the × glyph, then dispatch at the
    // hit result. Retargeting must still let the parent's per-item
    // handler match.
    let point = {
        let viewport = (800.0, 600.0);
        let lb = w.document().layout_tree(viewport);
        box_center(lb, inner).unwrap_or_else(|| panic!("× has a layout box"))
    };
    let target = w.hit_test(point).expect("hit the × button");
    w.dispatch(ui::Event::Click(ui::MouseData {
        target: Some(target),
        x: point.0,
        y: point.1,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    w.pump();

    assert!(
        collect(&mut w, "remove-button").is_empty(),
        "a real pointer click on × removed the item"
    );
}
