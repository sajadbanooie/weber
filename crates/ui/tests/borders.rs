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

#[test]
fn elliptical_radii_and_relief_styles_reach_the_scene() {
    let r = border(
        "border:6px double red; border-style:groove ridge inset outset;
        border-radius:30px 12px / 8px 6px; border-bottom-left-radius:25% 50%",
    );
    assert_eq!(r.border_patterns, [Groove, Ridge, Inset, Outset]);
    assert_eq!(r.radius, [30., 12., 30., r.width / 4.]);
    assert_eq!(r.radius_y, Some([8., 6., 8., r.height / 2.]));
    assert_eq!(border("border:6px double red").border_patterns, [Double; 4]);
}

#[test]
fn inline_elliptical_shorthand_and_radius_transition() {
    let mut window = Window::from_html(
        r#"<div id="box" style="border:6px double red; width:100px; height:60px;
            border-radius:10px 20px/5px 15px"></div>"#,
    );
    window.pump();
    let r = window
        .scene()
        .rects
        .iter()
        .find(|r| r.border_width == 6.)
        .unwrap();
    assert_eq!(r.border_patterns, [Double; 4]);
    assert_eq!(r.radius, [10., 20., 10., 20.]);
    assert_eq!(r.radius_y, Some([5., 15., 5., 15.]));

    let mut window = Window::from_html(
        r#"<style>#box {width:100px;height:60px;border:2px solid red;
        border-radius:10px / 4px; transition:border-radius 1s linear}
        #box.on {border-radius:30px / 12px}</style><div id="box"></div>"#,
    );
    window.pump();
    window.scene();
    let node = window.document().by_id("box").unwrap();
    window.document().add_class(node, "on");
    window.pump();
    window.scene();
    window.advance_time(std::time::Duration::from_millis(500));
    let r = window
        .scene()
        .rects
        .iter()
        .find(|r| r.border_width == 2.)
        .unwrap();
    assert!(r.radius.iter().all(|v| (v - 20.).abs() < 0.1));
    assert!(r.radius_y.unwrap().iter().all(|v| (v - 8.).abs() < 0.1));
}
