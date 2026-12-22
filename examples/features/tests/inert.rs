//! `inert` regions don't take events, focus, or text selection.

include!(concat!(env!("OUT_DIR"), "/app.rs"));

fn text_point(lb: &ui::layout::LayoutBox, needle: &str) -> Option<(f32, f32)> {
    if let Some(t) = &lb.text {
        if t.content.contains(needle) {
            return Some((lb.x + 2.0, lb.y + lb.height / 2.0));
        }
    }
    for c in &lb.children {
        if let Some(p) = text_point(c, needle) {
            return Some(p);
        }
    }
    None
}

#[test]
fn inert_region_text_is_not_selectable() {
    let mut w = window();
    w.set_viewport(800.0, 600.0);
    w.pump();
    w.document().set_selection(None);

    let viewport = (800.0, 600.0);
    let point = {
        let lb = w.document().layout_tree(viewport);
        text_point(lb, "This region is").expect("inert text laid out")
    };

    w.dispatch(ui::Event::MouseDown(ui::MouseData {
        target: None,
        x: point.0,
        y: point.1,
        button: ui::MouseButton::Left,
        buttons: 1,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    w.dispatch(ui::Event::MouseMove(ui::MouseData {
        target: None,
        x: point.0 + 30.0,
        y: point.1,
        button: ui::MouseButton::Left,
        buttons: 1,
        modifiers: ui::Modifiers::NONE,
        detail: 0,
        related_target: None,
    }));
    w.pump();

    assert!(
        w.document().selection().is_none(),
        "inert text is not selectable"
    );
}
