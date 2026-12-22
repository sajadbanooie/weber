//! Paint-only restyles keep the cached layout tree; geometry-moving
//! restyles force a relayout.

use ui::{Event, Window};

fn mouse_move(target: Option<ui::dom::NodeId>, x: f32, y: f32) -> Event {
    Event::MouseMove(ui::MouseData {
        target,
        x,
        y,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 0,
        related_target: None,
    })
}

#[test]
fn hover_color_restyle_keeps_the_layout() {
    let mut window = Window::from_html(
        r#"<div id="box"></div>
        <style>
          #box { width: 100px; height: 40px; background: white; }
          #box:hover { background: red; }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let _ = window.scene();
    let layouts = window.document().relayout_count();
    assert_eq!(layouts, 1);

    // Hover the box: only the background changes.
    let target = window.hit_test((20.0, 20.0));
    window.dispatch(mouse_move(target, 20.0, 20.0));
    window.pump();
    let scene = window.scene().clone();
    assert!(
        scene.rects.iter().any(|r| r.color == [1.0, 0.0, 0.0, 1.0]),
        "hover style applied"
    );
    assert_eq!(
        window.document().relayout_count(),
        layouts,
        "paint-only restyle reused the layout tree"
    );
}

#[test]
fn hover_geometry_restyle_relayouts() {
    let mut window = Window::from_html(
        r#"<div id="box"></div>
        <style>
          #box { width: 100px; height: 40px; background: white; }
          #box:hover { width: 200px; }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let _ = window.scene();
    let target = window.hit_test((20.0, 20.0));
    window.dispatch(mouse_move(target, 20.0, 20.0));
    window.pump();
    let scene = window.scene().clone();
    assert!(
        scene.rects.iter().any(|r| r.width == 200.0),
        "geometry change applied"
    );
    assert_eq!(
        window.document().relayout_count(),
        2,
        "geometry moved: relayout"
    );
}

#[test]
fn selection_and_caret_repaints_keep_the_layout() {
    let mut window = Window::from_html(
        r#"<p id="t">some selectable text here</p>
        <style>p { width: 300px; }</style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let _ = window.scene();
    // Select programmatically: a full-document selection.
    let t = window.document().by_id("t").unwrap();
    let text = window.document().dom().children(t)[0];
    window.document().set_selection(Some((
        ui::TextPoint {
            node: text,
            offset: 0,
        },
        ui::TextPoint {
            node: text,
            offset: 5,
        },
    )));
    let _ = window.scene();
    assert_eq!(
        window.document().relayout_count(),
        1,
        "selection repaint reused the layout tree"
    );
}
