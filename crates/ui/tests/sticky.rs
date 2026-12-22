//! position: sticky — sticks to the scroll container's top inset,
//! never leaves its container's bottom.

use ui::Window;

fn box_y(window: &mut Window, id: &str) -> (f32, f32) {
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
    (b.y, b.height)
}

#[test]
fn sticky_sticks_to_the_viewport_then_stops_at_container_end() {
    let mut window = Window::from_html(
        r#"<div id="c">
          <div id="s">sticky</div>
        </div>
        <div id="tall">tall</div>
        <style>
          body { margin: 0; }
          #c { height: 200px; background: #eee; }
          #s { position: sticky; top: 10px; height: 30px; background: cyan; }
          #tall { height: 2000px; }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();

    // Unscrolled: `top: 10px` means the top edge can never be above
    // viewport top + 10 — it sits at the threshold already.
    let (y0, _) = box_y(&mut window, "s");
    assert_eq!(y0, 10.0);

    // Scroll a bit: the header sticks at viewport top + 10.
    window.document().scroll_page_by(0.0, 80.0);
    let (y1, _) = box_y(&mut window, "s");
    let (_, page_off) = window.document().page_scroll();
    assert_eq!(page_off, 80.0);
    assert!(
        (y1 - (page_off + 10.0)).abs() < 0.01,
        "stuck at top+10: {y1}"
    );

    // Scroll past the container's end: it rides the container's
    // bottom edge instead of staying stuck (container is 200 tall,
    // header 30 → max stick y = 170 in container coords = 170 - 80?).
    window.document().scroll_page_by(0.0, 220.0);
    let (y2, _) = box_y(&mut window, "s");
    let (_, page_off2) = window.document().page_scroll();
    assert!(
        y2 < page_off2 + 10.0 + 1.0,
        "unsticks at container end: {y2} vs {}",
        page_off2 + 10.0
    );
}

#[test]
fn sticky_inside_a_scroll_container() {
    let mut window = Window::from_html(
        r#"<div id="sc">
          <div id="s">sticky</div>
          <div id="pad">pad</div>
        </div>
        <style>
          body { margin: 0; }
          #sc { width: 200px; height: 120px; overflow-y: auto; }
          #s { position: sticky; top: 5px; height: 20px; background: cyan; }
          #pad { height: 900px; }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let sc = window.document().by_id("sc").unwrap();
    let (y0, _) = box_y(&mut window, "s");
    assert_eq!(y0, 5.0, "already at the container threshold");
    // Scroll the container: the header sticks to its content top + 5.
    window.document().scroll_by(sc, 0.0, 100.0);
    let (y1, _) = box_y(&mut window, "s");
    assert!((y1 - 5.0).abs() < 0.01, "sticks inside the container: {y1}");
}
