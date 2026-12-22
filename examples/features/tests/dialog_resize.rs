//! Resizing with a modal open relayouts children inside `<dialog>`.

include!(concat!(env!("OUT_DIR"), "/app.rs"));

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

fn find_box(lb: &ui::layout::LayoutBox, node: ui::NodeId) -> Option<(f32, f32, f32, f32)> {
    if lb.node == Some(node) {
        return Some((lb.x, lb.y, lb.width, lb.height));
    }
    for c in &lb.children {
        if let Some(p) = find_box(c, node) {
            return Some(p);
        }
    }
    None
}

#[test]
fn modal_children_track_the_dialog_on_resize() {
    let mut w = window();
    w.set_viewport(800.0, 600.0);
    w.pump();
    let open = w.document().by_id("open-modal").unwrap();
    let modal = w.document().by_id("modal").unwrap();
    let close = w.document().by_id("close-modal").unwrap();
    click(&mut w, open);
    let _ = w.scene();

    // Close sits inside the dialog initially.
    let (dx0, dy0, _, _) = find_box(w.document().layout_tree((800.0, 600.0)), modal).unwrap();
    let (cx0, cy0, _, _) = find_box(w.document().layout_tree((800.0, 600.0)), close).unwrap();
    assert!(cx0 >= dx0 && cy0 >= dy0, "close starts inside dialog");

    // Resize; the dialog moves/resizes and children move WITH it.
    w.set_viewport(400.0, 300.0);
    w.pump();
    let _ = w.scene();
    let lb = w.document().layout_tree((400.0, 300.0)).clone();
    let (dx, dy, dw, dh) = find_box(&lb, modal).unwrap();
    let (cx, cy, _, _) = find_box(&lb, close).unwrap();
    assert!(
        cx >= dx && cy >= dy && cx < dx + dw && cy < dy + dh + 1.0,
        "close inside dialog after resize: dialog=({dx},{dy},{dw},{dh}) close=({cx},{cy})"
    );
}
