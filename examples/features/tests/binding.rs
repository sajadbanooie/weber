//! End-to-end regression test for `bind:value` in the generated app.
//!
//! Reproduces the "one character then clears" bug: the generated
//! `on_event` used to re-render on every event, including `BeforeInput`,
//! which wrote the stale bound value back over the widget's just-edited
//! value before the `Input` event arrived.

include!(concat!(env!("OUT_DIR"), "/app.rs"));

/// Walk the flat tree, descending into shadow roots.
fn walk_all(w: &mut ui::Window, f: &mut impl FnMut(&ui::dom::Document, ui::NodeId)) {
    let root = w.document().dom().root();
    walk_from(w, root, f);
}

/// Walk a subtree, descending into shadow roots.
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

fn walk_collect(w: &mut ui::Window, tag: &str) -> Vec<ui::NodeId> {
    let mut out = Vec::new();
    walk_all(w, &mut |doc, n| {
        if doc.element(n).map(|e| e.tag == tag).unwrap_or(false) {
            out.push(n);
        }
    });
    out
}

fn key(w: &mut ui::Window, target: ui::NodeId, k: &str) {
    w.dispatch(ui::Event::KeyDown(ui::KeyData {
        target: Some(target),
        key: k.into(),
        code: k.into(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers::NONE,
        repeat: false,
    }));
    w.pump();
}

#[test]
fn bind_value_keeps_typed_text() {
    let mut w = window();
    w.set_viewport(800.0, 600.0);
    w.pump();

    let input = *walk_collect(&mut w, "input")
        .first()
        .expect("feature-card input exists");
    w.focus(input);
    w.pump();

    key(&mut w, input, "a");
    key(&mut w, input, "b");

    let value = w
        .document()
        .dom()
        .element(input)
        .and_then(|e| e.attr("value"))
        .unwrap_or("")
        .to_string();
    assert_eq!(value, "ab", "bound value keeps both characters");

    // The widget's shadow tree mirrors the state of record.
    let mut texts = Vec::new();
    walk_all(&mut w, &mut |doc, n| {
        if let Some(t) = doc.text(n) {
            texts.push(t.to_string());
        }
    });
    assert!(
        texts.iter().any(|t| t == "ab"),
        "input renders both characters, saw {texts:?}"
    );
}

#[test]
fn add_clears_bound_value_and_renders_empty() {
    let mut w = window();
    w.set_viewport(800.0, 600.0);
    w.pump();

    let input = walk_collect(&mut w, "input")[0];
    w.focus(input);
    w.pump();
    key(&mut w, input, "x");

    // Click the component's `add` button (text "add").
    let mut add = None;
    for n in walk_collect(&mut w, "button") {
        if w.document().text_content(n).trim() == "add" {
            add = Some(n);
        }
    }
    let add = add.expect("add button exists");
    w.dispatch(ui::Event::Click(ui::MouseData {
        target: Some(add),
        x: 0.0,
        y: 0.0,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    w.pump();

    let value = w
        .document()
        .dom()
        .element(input)
        .and_then(|e| e.attr("value"))
        .unwrap_or("")
        .to_string();
    assert_eq!(value, "", "add clears the bound value");

    // The widget must be notified of the external change and redraw
    // empty (its shadow tree should no longer show "x").
    let input_shadow = w
        .document()
        .dom()
        .shadow_root(input)
        .expect("input has a shadow root");
    let mut texts = Vec::new();
    walk_from(&mut w, input_shadow, &mut |doc, n| {
        if let Some(t) = doc.text(n) {
            texts.push(t.to_string());
        }
    });
    assert!(
        !texts.iter().any(|t| t == "x"),
        "input redraws after external clear, saw {texts:?}"
    );
}
