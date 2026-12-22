//! Repro: clicking the text input / textarea crashes.

include!(concat!(env!("OUT_DIR"), "/app.rs"));

fn find_box(lb: &ui::layout::LayoutBox, node: ui::dom::NodeId) -> Option<ui::layout::LayoutBox> {
    if lb.node == Some(node) {
        return Some(lb.clone());
    }
    lb.children.iter().find_map(|c| find_box(c, node))
}

fn click_at(window: &mut ui::Window, point: (f32, f32), buttons: u16) {
    let target = window.hit_test(point);
    window.dispatch(ui::Event::MouseDown(ui::MouseData {
        target,
        x: point.0,
        y: point.1,
        button: ui::MouseButton::Left,
        buttons,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
    window.dispatch(ui::Event::MouseUp(ui::MouseData {
        target,
        x: point.0,
        y: point.1,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
    window.dispatch(ui::Event::Click(ui::MouseData {
        target,
        x: point.0,
        y: point.1,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
    window.scene();
}

#[test]
fn clicking_the_text_fields_does_not_crash() {
    let mut window = window();
    window.pump();
    window.scene();
    for id in ["name", "notes"] {
        let host = window.document().by_id(id).unwrap();
        let b = find_box(window.document().layout_tree((800.0, 600.0)), host).unwrap();
        click_at(&mut window, (b.x + 10.0, b.y + 10.0), 1);
    }
}
