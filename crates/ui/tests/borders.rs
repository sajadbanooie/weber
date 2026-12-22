//! CSS border widths and patterns reach the scene in physical side order.
use paint::{BorderPattern::*, RectItem};
use ui::Window;

fn border(css: &str) -> RectItem {
    let mut window = Window::from_html(&format!(
        "<div id='box'></div><style>#box {{ width:100px; height:40px; {css} }}</style>"
    ));
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene();
    *scene
        .rects
        .iter()
        .find(|r| r.border_width > 0.0 || r.border_widths.is_some())
        .expect("border")
}

#[test]
fn dashed_border_uses_one_pattern_per_side() {
    let r = border("border:4px dashed red");
    assert_eq!(r.border_width, 4.0);
    assert_eq!(r.border_patterns, [Dashed; 4]);
    assert_eq!(r.border_color, [[1.0, 0.0, 0.0, 1.0]; 4]);
}

#[test]
fn per_side_widths_render_per_side() {
    let r = border("border-style:solid; border-color:blue; border-width:2px 10px 4px 0px");
    assert_eq!(r.border_widths, Some([2., 10., 4., 0.]));
    assert_eq!(r.border_color, [[0.0, 0.0, 1.0, 1.0]; 4]);
}

#[test]
fn rounded_borders_preserve_mixed_patterns_and_widths() {
    let r = border(
        "border:4px dashed red; border-radius:12px; border-right:8px solid blue; border-bottom-style:dotted; border-left-style:none",
    );
    assert_eq!(r.radius, [12.; 4]);
    assert_eq!(r.border_widths, Some([4., 8., 4., 0.]));
    assert_eq!(r.border_patterns, [Dashed, Solid, Dotted, Solid]);
}

#[test]
fn suppressed_sides_ignore_later_widths() {
    let r = border("border-style:dashed hidden solid none; border-width:2px 6px 3px");
    assert_eq!(r.border_widths, Some([2., 0., 3., 0.]));
}

#[test]
fn inline_side_shorthands_and_width_keywords() {
    let mut window = Window::from_html(
        r#"<div style="width:100px; height:40px; border:medium dashed red;
            border-left:thick solid blue; border-top-width:thin; border-radius:10px"></div>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene();
    let r = scene
        .rects
        .iter()
        .find(|r| r.border_widths.is_some())
        .unwrap();
    assert_eq!(r.border_widths, Some([1., 3., 3., 5.]));
    assert_eq!(r.border_patterns, [Dashed, Dashed, Dashed, Solid]);
}
