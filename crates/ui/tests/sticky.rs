//! Sticky geometry in viewport coordinates.

use ui::Window;

fn box_xy(window: &mut Window, id: &str) -> (f32, f32) {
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
    (b.x, b.y)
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
    let (_, y0) = box_xy(&mut window, "s");
    assert_eq!(y0, 10.0);

    // Scroll a bit: the header sticks at viewport top + 10.
    window.document().scroll_page_by(0.0, 80.0);
    let (_, y1) = box_xy(&mut window, "s");
    let (_, page_off) = window.document().page_scroll();
    assert_eq!(page_off, 80.0);
    assert_eq!(y1, 10.0);
    let sticky = window.document().by_id("s").unwrap();
    assert_eq!(
        window.document().hit_test((100., 15.), (800., 600.)),
        Some(sticky)
    );

    // The parent ends at y = 200 - 300. The header is 30px tall.
    window.document().scroll_page_by(0.0, 220.0);
    assert_eq!(box_xy(&mut window, "s").1, -130.0);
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
    let (_, y0) = box_xy(&mut window, "s");
    assert_eq!(y0, 5.0, "already at the container threshold");
    // Scroll the container: the header sticks to its content top + 5.
    window.document().scroll_by(sc, 0.0, 100.0);
    let (_, y1) = box_xy(&mut window, "s");
    assert!((y1 - 5.0).abs() < 0.01, "sticks inside the container: {y1}");
}

fn scroller(content: &str, css: &str) -> Window {
    let mut window = Window::from_html(&format!(
        "<style>body {{ margin: 0 }} #sc {{ width: 200px; height: 100px; overflow: auto }}
         #s {{ position: sticky; width: 40px; height: 20px }} {css}</style>
         <div id=sc>{content}</div>"
    ));
    window.set_viewport(800., 600.);
    window.pump();
    window.document().layout_tree((800., 600.));
    window
}

#[test]
fn bottom_and_right_release_when_normal_position_enters_view() {
    let mut w = scroller(
        "<div id=content><div id=row><div id=space></div><div id=s></div></div></div>",
        "#content { width: 500px; height: 420px }
         #row { display: flex; height: 420px; align-items: center } #space { width: 300px } #s { right: 10%; bottom: 10% }",
    );
    assert_eq!(box_xy(&mut w, "s"), (140., 70.));
    let sc = w.document().by_id("sc").unwrap();
    w.document().scroll_by(sc, 250., 180.);
    assert_eq!(box_xy(&mut w, "s"), (50., 20.));
    w.document().scroll_by(sc, 50., 100.);
    assert_eq!(box_xy(&mut w, "s"), (0., -80.));
}

#[test]
fn nested_parent_limits_both_axes_and_carries_children() {
    let mut w = scroller(
        "<div id=parent><div id=s><div id=child></div></div></div><div id=tail></div>",
        "#parent { width: 300px; height: 150px } #tail { width: 800px; height: 600px }
         #s { inset: 10% auto auto 10%; margin: 0 5px 7px 0; overflow: hidden }
         #child { width: 10px; height: 10px }",
    );
    let sc = w.document().by_id("sc").unwrap();
    w.document().scroll_by(sc, 100., 80.);
    assert_eq!(box_xy(&mut w, "child"), (20., 10.));
    w.document().scroll_by(sc, 150., 40.);
    assert_eq!(box_xy(&mut w, "s"), (5., 3.));
}

#[test]
fn oversized_box_keeps_start_inset_and_auto_axis_scrolls() {
    let mut w = scroller(
        "<div id=s></div><div id=tail></div>",
        "#s { top: -5px; bottom: 15px; height: 150px } #tail { width: 600px; height: 600px }",
    );
    let sc = w.document().by_id("sc").unwrap();
    w.document().scroll_by(sc, 50., 300.);
    assert_eq!(box_xy(&mut w, "s"), (-50., -5.));
}

#[test]
fn positioned_scroller_uses_its_inner_border_edge() {
    let mut w = scroller(
        "<div id=s></div><div id=tail></div>",
        "#sc { position: relative; top: 30px; border: 3px solid black; padding: 12px }
         #s { top: 5px } #tail { height: 500px }",
    );
    let sc = w.document().by_id("sc").unwrap();
    assert_eq!(box_xy(&mut w, "s").1, 45.);
    w.document().scroll_by(sc, 0., 100.);
    assert_eq!(box_xy(&mut w, "s").1, 38.);
}

#[test]
fn sticky_with_auto_z_index_contains_positioned_descendants() {
    let mut w = scroller(
        "<div id=s><div id=high></div></div><div id=overlay></div>",
        "#high, #overlay { position: relative; width: 40px; height: 20px }
         #high { z-index: 10 } #overlay { top: -20px; z-index: 1 }",
    );
    let overlay = w.document().by_id("overlay").unwrap();
    assert_eq!(
        w.document().hit_test((10., 10.), (800., 600.)),
        Some(overlay)
    );
}

#[test]
fn fixed_children_follow_only_their_fixed_containing_block() {
    let mut w = scroller(
        "<div id=viewport></div><div id=layer><div id=local></div></div>",
        "#layer { transform: translateX(1px); margin-top: 40px; height: 300px }
         #local, #viewport { position: fixed; top: 8px; left: 10px; height: 5px; width: 5px }",
    );
    let sc = w.document().by_id("sc").unwrap();
    assert_eq!(box_xy(&mut w, "local"), (10., 48.));
    w.document().scroll_by(sc, 0., 25.);
    assert_eq!(box_xy(&mut w, "viewport"), (10., 8.));
    assert_eq!(box_xy(&mut w, "local"), (10., 23.));
}

#[test]
fn nested_scroll_contexts_match_full_layout_after_outer_and_mixed_scrolls() {
    let mut w = scroller(
        "<div id=inner><div id=s></div><div id=f></div><div id=rows></div></div><div id=tail></div>",
        "#inner{height:80px;overflow:auto;transform:translateX(1px)} #s{top:3px}
        #f{position:fixed;top:10px;width:10px;height:10px} #rows,#tail{height:500px}",
    );
    let outer = w.document().by_id("sc").unwrap();
    let inner = w.document().by_id("inner").unwrap();
    let trace = [(12., 0.), (0., 25.), (8., 7.), (0., -15.)];
    let run = |w: &mut Window, full: bool| {
        trace.map(|(dy, nested)| {
            w.document().scroll_by(outer, 0., dy);
            w.document().scroll_by(inner, 0., nested);
            if full {
                let _ = w.document().dom_mut();
            }
            ["s", "f", "rows"].map(|id| box_xy(w, id))
        })
    };
    let actual = run(&mut w, false);
    w.document().scroll_abs(Some(outer), true, 0.);
    w.document().scroll_abs(Some(inner), true, 0.);
    assert_eq!(actual, run(&mut w, true));
}
