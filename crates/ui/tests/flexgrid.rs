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
fn clipped_width_sizer_does_not_inflate_flex_row_height() {
    let mut window = Window::from_html(
        r#"<style>
          * { box-sizing: border-box; }
          #row { display: flex; align-items: center; gap: 12px; font: 13px Arial, sans-serif; }
          #control { min-width: 80px; border: 1px solid; padding: 7px; }
          #value, #sizer > div { padding-right: 16px; }
          #sizer { height: 0; overflow: hidden; }
        </style>
        <div id="row">Speed <div><div><div id="control"><span id="value">1×</span>
          <div id="sizer"><div>0.5×</div><div>1×</div><div>2×</div></div>
        </div></div></div></div>"#,
    );
    window.pump();

    let row = layout_of(&mut window, "row");
    let control = layout_of(&mut window, "control");
    let sizer = layout_of(&mut window, "sizer");
    assert_eq!(sizer.height, 0.0);
    assert_eq!(control.width, 80.0);
    assert_eq!(row.height, control.height);
    assert!(
        (control.y + control.height - sizer.y - 8.0).abs() <= 1.0,
        "the control ends after its visible text plus padding and border"
    );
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

#[test]
fn flex_auto_margin_preserves_gaps_before_and_after_items() {
    let mut window = Window::from_html(
        r#"<div id="row"><div id="a"></div><div id="b"></div><div id="c"></div></div>
        <style>
          #row { display:flex; flex-wrap:wrap; width:400px; gap:12px }
          #row > div { width:80px; height:20px }
          #c { margin-left:auto }
        </style>"#,
    );
    window.pump();
    let row = layout_of(&mut window, "row");
    let a = layout_of(&mut window, "a");
    let b = layout_of(&mut window, "b");
    let c = layout_of(&mut window, "c");
    assert_eq!(b.x - (a.x + a.width), 12.);
    assert_eq!(c.x + c.width, row.x + row.width);
}

#[test]
fn flex_labels_with_percent_inputs_resolve_against_assigned_width() {
    let mut window = Window::from_html(
        r#"<main id="main">
             <section></section>
             <aside id="aside">
               <div id="fields">
                 <label id="real-label">Real<input id="real"></label>
                 <label id="imag-label">Imaginary<input id="imag"></label>
               </div>
             </aside>
           </main>
           <style>
             * { box-sizing: border-box; }
             body { margin: 0; font-family: Arial, sans-serif; }
             #main {
               display: grid;
               grid-template-columns: minmax(0, 1fr) 314px;
               gap: 18px;
               width: 1000px;
             }
             #aside { border: 1px solid #29323e; padding: 23px; }
             #fields { display: flex; align-items: center; gap: 12px; font-size: 13px; }
             #fields input {
               width: 100%;
               margin-top: 7px;
               padding: 10px 13px;
               border: 1px solid #323d4b;
             }
           </style>"#,
    );
    window.pump();
    let fields = layout_of(&mut window, "fields");
    let real_label = layout_of(&mut window, "real-label");
    let imag_label = layout_of(&mut window, "imag-label");
    let real = layout_of(&mut window, "real");
    let imag = layout_of(&mut window, "imag");

    assert_eq!(fields.width, 266.0, "aside content width");
    assert!(
        ((real_label.width + imag_label.width + 12.0) - fields.width).abs() <= 1.0,
        "labels split the row after the gap: {} + {}",
        real_label.width,
        imag_label.width
    );
    assert!(
        imag_label.width > real_label.width,
        "longer label text contributes more max-content width"
    );
    assert!(
        real_label.width > 80.0 && real_label.width < 180.0,
        "Real label sized from text plus input intrinsic width, not grid width: {}",
        real_label.width
    );
    assert!(
        (real.width - real_label.width).abs() <= 1.0,
        "100% input fills its label ({} vs {})",
        real.width,
        real_label.width
    );
    assert!(
        (imag.width - imag_label.width).abs() <= 1.0,
        "100% input fills its label ({} vs {})",
        imag.width,
        imag_label.width
    );
    assert!(
        (real.y - real_label.y) >= 20.0,
        "input wraps below the label text with its top margin"
    );
    assert!(
        real_label.height >= real.height + 20.0,
        "label contains both the text line and the wrapped input"
    );
    assert_eq!(real_label.y, imag_label.y);
}
