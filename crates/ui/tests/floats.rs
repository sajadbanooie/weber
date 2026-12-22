//! Floats: placement, shrink-to-fit, clearance, line shortening.

use ui::Window;

fn layout_box(window: &mut Window, id: &str) -> (f32, f32, f32, f32) {
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    fn find<'a>(
        lb: &'a ui::layout::LayoutBox,
        node: ui::dom::NodeId,
    ) -> Option<&'a ui::layout::LayoutBox> {
        if lb.node == Some(node) {
            return Some(lb);
        }
        lb.children.iter().find_map(|c| find(c, node))
    }
    let n = window.document().by_id(id).unwrap();
    let b = find(&layout, n).expect("box");
    (b.x, b.y, b.width, b.height)
}

#[test]
fn float_right_sits_at_the_right_edge_and_shrinks() {
    let mut window = Window::from_html(
        r#"<div id="c">
          <div id="f">float me</div>
          <p id="t">some longer paragraph text that should flow around the float and wrap in the remaining space nicely</p>
        </div>
        <style>
          #c { width: 400px; margin: 0; }
          #f { float: right; background: cyan; padding: 4px; }
          p { margin: 0; }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let (fx, fy, fw, _) = layout_box(&mut window, "f");
    assert!(
        fx + fw > 390.0 && fx + fw <= 408.0,
        "at the right edge: {fx}+{fw}"
    );
    assert_eq!(fy, 8.0, "at the container top");
    assert!(fw < 120.0, "shrink-to-fit, not full width: {fw}");
    // The paragraph's first line shortens beside the float.
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    fn all_text_xw(lb: &ui::layout::LayoutBox, out: &mut Vec<(String, f32, f32, f32)>) {
        if let Some(run) = &lb.text {
            out.push((run.content.clone(), lb.x, lb.y, lb.width));
        }
        for c in &lb.children {
            all_text_xw(c, out);
        }
    }
    let mut runs = Vec::new();
    all_text_xw(&layout, &mut runs);
    let first: Vec<_> = runs
        .iter()
        .filter(|(c, x, y, _)| {
            (*y - fy).abs() < 24.0 && *x < fx && !c.starts_with("fl") && *c != "o"
        })
        .collect();
    assert!(
        !first.is_empty(),
        "paragraph text on the float's band: {runs:?}"
    );
    let line_right: f32 = first
        .iter()
        .map(|(_, x, _, w)| x + w)
        .fold(0.0f32, f32::max);
    assert!(
        line_right <= fx + 1.0,
        "line ends before the float: {line_right} vs {fx} ({first:?})"
    );
}

#[test]
fn float_left_shifts_lines_right() {
    let mut window = Window::from_html(
        r#"<div id="c">
          <div id="f">F</div>
          <p id="t">text text text text text text text text text text text text</p>
        </div>
        <style>
          #c { width: 300px; margin: 0; }
          #f { float: left; background: cyan; padding: 10px; }
          p { margin: 0; }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let (fx, _, fw, _) = layout_box(&mut window, "f");
    assert_eq!(fx, 8.0, "left edge");
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    fn first_line_x(lb: &ui::layout::LayoutBox, out: &mut Option<f32>) {
        if out.is_some() {
            return;
        }
        if let Some(run) = &lb.text {
            if run.content.contains("text text") {
                *out = Some(lb.x);
                return;
            }
        }
        for c in &lb.children {
            first_line_x(c, out);
        }
    }
    let mut x = None;
    first_line_x(&layout, &mut x);
    let x = x.expect("a paragraph line");
    assert!(
        x >= fx + fw - 1.0,
        "line starts after the float: {x} vs {}",
        fx + fw
    );
}

#[test]
fn clear_both_drops_below() {
    let mut window = Window::from_html(
        r#"<div id="c">
          <div id="f">float</div>
          <div id="cleared">cleared</div>
        </div>
        <style>
          #c { width: 400px; margin: 0; }
          #f { float: left; background: cyan; height: 60px; }
          #cleared { clear: both; background: yellow; }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let (_, fy, _, fh) = layout_box(&mut window, "f");
    let (cx, cy, _, _) = layout_box(&mut window, "cleared");
    assert!(
        cy >= fy + fh - 1.0,
        "cleared below the float: {cy} vs {}",
        fy + fh
    );
    assert_eq!(cx, 8.0, "cleared starts at the left edge");
}
