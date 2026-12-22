//! Flexbox and grid through the pipeline: display, direction, gap,
//! justify/align, flex-grow, grid templates and placements.

use ui::Window;

fn layout_of(window: &mut Window, id: &str) -> ui::layout::LayoutBox {
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let node = window.document().by_id(id).unwrap();
    fn find(lb: &ui::layout::LayoutBox, node: ui::dom::NodeId) -> Option<ui::layout::LayoutBox> {
        if lb.node == Some(node) {
            return Some(lb.clone());
        }
        lb.children.iter().find_map(|c| find(c, node))
    }
    find(&layout, node).expect("node has a box")
}

fn flex_window(extra: &str) -> Window {
    Window::from_html(&format!(
        r#"<div id="row"><div id="a"></div><div id="b"></div></div>
        <style>
          #row {{ display: flex; width: 400px; {extra} }}
          #a, #b {{ width: 100px; height: 20px; background: red; }}
        </style>"#
    ))
}

#[test]
fn flex_row_with_gap_places_children_side_by_side() {
    let mut window = flex_window("gap: 20px; height: 60px;");
    window.pump();
    let a = layout_of(&mut window, "a");
    let b = layout_of(&mut window, "b");
    assert_eq!((a.x, a.y), (8.0, 8.0));
    assert_eq!(b.x, 128.0, "b after a (100px) plus the 20px gap");
    assert_eq!(b.y, a.y, "same row");
}

#[test]
fn flex_justify_content_center() {
    let mut window = flex_window("justify-content: center;");
    window.pump();
    let a = layout_of(&mut window, "a");
    // Free space 400 - 200 = 200 → 100 before the first child.
    assert_eq!(a.x, 8.0 + 100.0);
}

#[test]
fn flex_grow_splits_the_space() {
    let mut window = Window::from_html(
        r#"<div id="row"><div id="a"></div><div id="b"></div></div>
        <style>
          #row { display: flex; width: 400px; }
          #a, #b { height: 20px; background: red; flex: 1; }
        </style>"#,
    );
    window.pump();
    let a = layout_of(&mut window, "a");
    let b = layout_of(&mut window, "b");
    assert_eq!((a.width, b.width), (200.0, 200.0), "flex: 1 splits evenly");
    assert_eq!(b.x, 8.0 + 200.0);
}

#[test]
fn flex_align_items_center() {
    let mut window = flex_window("align-items: center; height: 60px;");
    window.pump();
    let a = layout_of(&mut window, "a");
    assert_eq!(a.y, 8.0 + 20.0, "centered in the 60px container");
}

#[test]
fn flex_column_stacks() {
    let mut window = flex_window("flex-direction: column; gap: 10px;");
    window.pump();
    let a = layout_of(&mut window, "a");
    let b = layout_of(&mut window, "b");
    assert_eq!(a.x, b.x);
    assert_eq!(b.y, a.y + 20.0 + 10.0, "stacked with the gap");
}

#[test]
fn grid_template_columns_and_gap() {
    let mut window = Window::from_html(
        r#"<div id="grid"><div id="c1"></div><div id="c2"></div></div>
        <style>
          #grid { display: grid; grid-template-columns: 100px 1fr; column-gap: 10px; width: 400px; }
          #grid div { height: 20px; background: red; }
        </style>"#,
    );
    window.pump();
    let c1 = layout_of(&mut window, "c1");
    let c2 = layout_of(&mut window, "c2");
    assert_eq!((c1.x, c1.width), (8.0, 100.0));
    assert_eq!(c2.x, 118.0, "after the 100px track + 10px gap");
    assert_eq!(c2.width, 290.0, "1fr takes the rest");
}

#[test]
fn grid_explicit_placement_and_span() {
    let mut window = Window::from_html(
        r#"<div id="grid"><div id="c1"></div><div id="c2"></div><div id="c3"></div></div>
        <style>
          #grid { display: grid; grid-template-columns: 100px 1fr; column-gap: 10px;
                  row-gap: 5px; width: 400px; }
          #grid div { height: 20px; background: red; }
          #c3 { grid-column: 1 / 3; }
        </style>"#,
    );
    window.pump();
    let c3 = layout_of(&mut window, "c3");
    assert_eq!(c3.x, 8.0, "span starts at the first track");
    assert_eq!(c3.width, 400.0, "spans both tracks and the gap");
    assert_eq!(c3.y, 8.0 + 20.0 + 5.0, "second row, after the row gap");
}

#[test]
fn grid_repeat_and_auto_flow() {
    let mut window = Window::from_html(
        r#"<div id="grid"><div id="a"></div><div id="b"></div><div id="c"></div><div id="d"></div></div>
        <style>
          #grid { display: grid; grid-template-columns: repeat(3, 1fr); width: 300px; }
          #grid div { height: 20px; background: red; }
        </style>"#,
    );
    window.pump();
    let a = layout_of(&mut window, "a");
    let c = layout_of(&mut window, "c");
    let d = layout_of(&mut window, "d");
    assert_eq!(a.width, 100.0, "300px / 3 equal tracks");
    assert_eq!(c.x, 8.0 + 200.0, "third column");
    assert_eq!((d.x, d.y), (8.0, 28.0), "auto-flow wraps to the next row");
}

#[test]
fn flex_order_restyles_without_reordering_the_dom() {
    let mut window = Window::from_html(
        r#"<div id="row"><div id="a"></div><div id="b"></div><div id="c"></div></div>
        <style>
          #row { display: flex; }
          #row > div { width: 40px; height: 20px; }
          #a, #c { order: 1; }
          #c.first { order: -1; }
        </style>"#,
    );
    let [a, b, c] = ["a", "b", "c"].map(|id| window.document().by_id(id).unwrap());
    assert_eq!(layout_of(&mut window, "b").x, 8.0);
    assert_eq!(layout_of(&mut window, "a").x, 48.0);
    assert_eq!(layout_of(&mut window, "c").x, 88.0);

    window.document().add_class(c, "first");
    assert_eq!(layout_of(&mut window, "c").x, 8.0);
    assert_eq!(layout_of(&mut window, "b").x, 48.0);
    assert_eq!(layout_of(&mut window, "a").x, 88.0);
    let row = window.document().by_id("row").unwrap();
    assert_eq!(window.document().dom().children(row), [a, b, c]);
}

#[test]
fn grid_order_controls_placement_and_hit_testing() {
    let mut window = Window::from_html(
        r#"<div id="grid"><div id="a"></div><div id="b"></div><div id="c"></div></div>
        <style>
          #grid { display: grid; grid-template-columns: repeat(2, 40px); grid-auto-rows: 20px; }
          #a { order: 2; background: red; }
          #b { order: -1; background: blue; }
          #c { background: green; }
          .overlap > div { grid-area: 1 / 1; }
        </style>"#,
    );
    assert_eq!(layout_of(&mut window, "b").x, 8.0);
    assert_eq!(layout_of(&mut window, "c").x, 48.0);
    assert_eq!(layout_of(&mut window, "a").y, 28.0);

    let grid = window.document().by_id("grid").unwrap();
    let a = window.document().by_id("a").unwrap();
    window.document().add_class(grid, "overlap");
    assert_eq!(layout_of(&mut window, "a").y, 8.0);
    assert_eq!(window.hit_test((18.0, 18.0)), Some(a));
}

#[test]
fn grid_intrinsic_tracks_measure_text_and_honor_fit_content_limit() {
    let mut window = Window::from_html(
        r#"<div id="grid"><div id="a">One two three</div><div id="b">One two three</div><div id="c">One two three</div><div id="word">three</div></div>
        <style>
          #grid { display: grid; width: 400px;
                  grid-template-columns: minmax(min-content, min-content) max-content fit-content(70px) max-content; }
        </style>"#,
    );
    let a = layout_of(&mut window, "a");
    let b = layout_of(&mut window, "b");
    let c = layout_of(&mut window, "c");
    let word = layout_of(&mut window, "word");
    assert!(word.width > 0.0 && word.width < 70.0);
    assert_eq!(a.width, word.width, "min-content fits the longest word");
    assert!(b.width > 70.0, "max-content width: {}", b.width);
    assert_eq!(c.width, 70.0);
}

#[test]
fn grid_place_shorthands_set_both_alignment_axes() {
    let mut window = Window::from_html(
        r#"<div id="grid"><div id="a"></div><div id="b" style="place-self: start right"></div></div>
        <style>
          #grid { display: grid; grid-template-columns: repeat(2, 100px);
                  grid-template-rows: 80px; place-items: end center; }
          #grid > div { width: 40px; height: 20px; }
        </style>"#,
    );
    let a = layout_of(&mut window, "a");
    let b = layout_of(&mut window, "b");
    assert_eq!((a.x, a.y), (38.0, 68.0));
    assert_eq!((b.x, b.y), (168.0, 8.0));
}
