//! Double-click: synthesis and word selection.

use std::time::Duration;
use ui::{Event, Window};

fn down(target: Option<ui::dom::NodeId>, x: f32, y: f32) -> Event {
    Event::MouseDown(ui::MouseData {
        target,
        x,
        y,
        button: ui::MouseButton::Left,
        buttons: 1,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    })
}

fn up(target: Option<ui::dom::NodeId>, x: f32, y: f32) -> Event {
    Event::MouseUp(ui::MouseData {
        target,
        x,
        y,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    })
}

#[test]
fn double_click_selects_the_word() {
    let mut window = Window::from_html(
        r#"<p id="t">alpha beta gamma</p>
        <style>p { margin: 0; font-size: 16px; }</style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();

    // Hit the middle of "beta" (font 16px: chars ~8-9px wide; "alpha " ends ~50px).
    let point = (60.0, 12.0);
    let target = window.hit_test(point);
    // First click: caret placement, no word selection yet.
    window.dispatch(down(target, point.0, point.1));
    window.dispatch(up(target, point.0, point.1));
    window.pump();
    // Second click within 500ms: dblclick → the word selects.
    window.dispatch(down(target, point.0, point.1));
    window.dispatch(up(target, point.0, point.1));
    window.pump();
    let selected = window.document().selected_text((800.0, 600.0));
    assert_eq!(
        selected.as_deref(),
        Some("beta"),
        "double-click selects the word"
    );
}

#[test]
fn a_third_click_after_500ms_starts_a_new_sequence() {
    let mut window = Window::from_html(
        r#"<p id="t">alpha beta gamma</p>
        <style>p { margin: 0; font-size: 16px; }</style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let point = (60.0, 12.0);
    let target = window.hit_test(point);
    window.dispatch(down(target, point.0, point.1));
    window.dispatch(up(target, point.0, point.1));
    window.pump();
    window.advance_time(Duration::from_millis(700));
    window.dispatch(down(target, point.0, point.1));
    window.dispatch(up(target, point.0, point.1));
    window.pump();
    let selected = window.document().selected_text((800.0, 600.0));
    assert!(
        selected.as_deref() != Some("beta"),
        "too late for a double-click: {selected:?}"
    );
}
