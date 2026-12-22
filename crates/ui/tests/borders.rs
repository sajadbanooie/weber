//! Border styles: dashed/dotted segments, per-side widths, none.

use ui::Window;

#[test]
fn dashed_border_renders_segments() {
    let mut window = Window::from_html(
        r#"<div id="box"></div>
        <style>#box { width: 100px; height: 40px; margin: 0; border: 4px dashed red; }</style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    let segments = scene
        .rects
        .iter()
        .filter(|r| r.color[0] > 0.9 && r.color[1] < 0.2)
        .count();
    assert!(segments > 4, "dashed: many segments, got {segments}");
    // Dots vs dashes: segment height equals the border width.
    let top = scene
        .rects
        .iter()
        .find(|r| r.color[0] > 0.9 && r.y == 8.0)
        .expect("top border segment");
    assert_eq!(top.height, 4.0);
}

#[test]
fn per_side_widths_render_per_side() {
    let mut window = Window::from_html(
        r#"<div id="box"></div>
        <style>#box { width: 100px; height: 40px; margin: 0;
               border-style: solid; border-color: blue;
               border-width: 2px 10px 4px 0px; }</style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    let blues: Vec<_> = scene
        .rects
        .iter()
        .filter(|r| r.color[2] > 0.9 && r.color[0] < 0.2)
        .collect();
    let right = blues
        .iter()
        .find(|r| r.width == 10.0)
        .expect("right side 10px");
    let top = blues
        .iter()
        .find(|r| r.height == 2.0)
        .expect("top side 2px");
    assert!(right.x > top.x, "right side at the right edge");
    assert!(
        !blues.iter().any(|r| r.width == 0.0 && r.x == 8.0),
        "no left side"
    );
}

#[test]
fn border_style_none_removes_the_side() {
    let mut window = Window::from_html(
        r#"<div id="box"></div>
        <style>#box { width: 100px; height: 40px; margin: 0;
               border: 4px solid green; border-left-style: none; }</style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    let greens: Vec<_> = scene
        .rects
        .iter()
        .filter(|r| r.color[1] > 0.4 && r.color[0] < 0.2)
        .collect();
    assert!(
        !greens.iter().any(|r| r.x == 8.0 && r.width == 4.0),
        "no left border"
    );
    assert!(greens.iter().any(|r| r.height == 4.0), "top/bottom remain");
}
