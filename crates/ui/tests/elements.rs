//! HTML elements beyond the widget suite: lists (ul/ol markers),
//! tables (the table model over grid), and <canvas>.

use ui::Window;

/// All text items in the scene, in paint order.
fn scene_texts(window: &mut Window) -> Vec<String> {
    window
        .scene()
        .texts
        .iter()
        .map(|t| t.content.clone())
        .collect()
}

#[test]
fn ul_bullets_and_ol_numbers() {
    let mut window = Window::from_html(
        r#"<ul><li>apples</li><li>figs</li></ul>
           <ol><li>first</li><li>second</li></ol>"#,
    );
    window.pump();
    let texts = scene_texts(&mut window);
    let bullets = texts.iter().filter(|t| *t == "•").count();
    assert_eq!(bullets, 2, "one bullet per ul item: {texts:?}");
    assert!(texts.iter().any(|t| t == "1."), "ol numbers: {texts:?}");
    assert!(texts.iter().any(|t| t == "2."), "ol numbers: {texts:?}");

    // The marker sits left of its item's text, on the same line.
    let scene = window.scene();
    let marker = scene.texts.iter().find(|t| t.content == "•").unwrap();
    let item = scene.texts.iter().find(|t| t.content == "apples").unwrap();
    assert!(marker.x < item.x, "marker left of the item");
    assert!((marker.y - item.y).abs() < 2.0, "same line");
}

#[test]
fn nested_lists_get_their_own_markers() {
    let mut window =
        Window::from_html(r#"<ol><li>outer<ol><li>inner a</li><li>inner b</li></ol></li></ol>"#);
    window.pump();
    let texts = scene_texts(&mut window);
    let ones = texts.iter().filter(|t| *t == "1.").count();
    let twos = texts.iter().filter(|t| *t == "2.").count();
    assert_eq!((ones, twos), (2, 1), "counters reset per list: {texts:?}");
}

#[test]
fn table_cells_land_in_a_grid() {
    let mut window = Window::from_html(
        r#"<table>
             <tr><td id="a">r1c1</td><td id="b">r1c2-longer</td></tr>
             <tr><td id="c">r2c1</td><td id="d">r2c2</td></tr>
           </table>"#,
    );
    window.pump();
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
    let (a, b, c, d) = (
        window.document().by_id("a").unwrap(),
        window.document().by_id("b").unwrap(),
        window.document().by_id("c").unwrap(),
        window.document().by_id("d").unwrap(),
    );
    let (a, b, c, d) = (
        find(&layout, a).unwrap(),
        find(&layout, b).unwrap(),
        find(&layout, c).unwrap(),
        find(&layout, d).unwrap(),
    );
    // Two columns: same x per column, wider column 2 starts after column 1's content.
    assert_eq!(a.x, c.x, "column 1 aligned");
    assert_eq!(b.x, d.x, "column 2 aligned");
    assert!(b.x > a.x + a.width, "column 2 right of column 1");
    // Two rows: same y per row, row 2 below row 1.
    assert_eq!(a.y, b.y, "row 1 aligned");
    assert_eq!(c.y, d.y, "row 2 aligned");
    assert!(c.y >= a.y + a.height - 0.5, "row 2 below row 1");
    // th is bold.
    let mut window = Window::from_html(r#"<table><tr><th id="h">h</th></tr></table>"#);
    window.pump();
    let h = window.document().by_id("h").unwrap();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let hb = find(&layout, h).unwrap();
    fn find_text(lb: &ui::layout::LayoutBox) -> Option<ui::layout::TextRun> {
        if let Some(t) = &lb.text {
            return Some(t.clone());
        }
        lb.children.iter().find_map(find_text)
    }
    let text = find_text(hb).expect("th text");
    assert_eq!(text.font.weight, 700, "th bold");
}

#[test]
fn nested_tables_own_their_rows() {
    let mut window = Window::from_html(
        r#"<table><tr><td>outer<table><tr><td id="in">inner</td></tr></table></td></tr></table>"#,
    );
    window.pump();
    let texts = scene_texts(&mut window);
    assert!(
        texts.iter().any(|t| t == "inner"),
        "inner cell rendered: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "outer"),
        "outer cell rendered: {texts:?}"
    );
}

#[test]
fn canvas_paints_its_fragment_in_the_box() {
    let mut window = Window::from_html(
        r#"<div style="margin: 50px"><canvas id="c" width="100" height="60"></canvas></div>"#,
    );
    window.pump();
    let c = window.document().by_id("c").unwrap();
    window.document().set_canvas_painter(c, |ctx| {
        ctx.fill_rect(0.0, 0.0, 50.0, 30.0, [1.0, 0.0, 0.0, 1.0]);
        ctx.fill_text(4.0, 40.0, "hi", 16.0, [0.0, 0.0, 0.0, 1.0]);
    });
    window.pump();

    // The canvas box (from layout), then the fragment must offset to
    // it and clip to it.
    let cb = {
        let layout = window.document().layout_tree((800.0, 600.0)).clone();
        fn find(
            lb: &ui::layout::LayoutBox,
            node: ui::dom::NodeId,
        ) -> Option<ui::layout::LayoutBox> {
            if lb.node == Some(node) {
                return Some(lb.clone());
            }
            lb.children.iter().find_map(|c| find(c, node))
        }
        find(&layout, c).expect("canvas box")
    };
    let scene = window.scene();
    let rect = scene
        .rects
        .iter()
        .find(|r| r.color == [1.0, 0.0, 0.0, 1.0])
        .expect("painted rect");
    assert_eq!((rect.x, rect.y), (cb.x, cb.y), "offset to the box");
    assert_eq!((rect.width, rect.height), (50.0, 30.0));
    assert_eq!(
        rect.clip,
        Some([cb.x, cb.y, cb.width, cb.height]),
        "clipped to the box"
    );
    let text = scene
        .texts
        .iter()
        .find(|t| t.content == "hi")
        .expect("canvas text");
    assert_eq!(
        (text.x, text.y),
        (cb.x + 4.0, cb.y + 40.0),
        "text offset to the box"
    );
}

#[test]
fn canvas_intrinsic_size_and_css_override() {
    let mut window = Window::from_html(r#"<canvas id="c" width="120" height="70"></canvas>"#);
    window.pump();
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
    let c = window.document().by_id("c").unwrap();
    let cb = find(&layout, c).unwrap();
    assert_eq!((cb.width, cb.height), (120.0, 70.0), "attribute size");

    let mut window =
        Window::from_html(r#"<canvas id="c" style="width: 50px; height: 40px"></canvas>"#);
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let c = window.document().by_id("c").unwrap();
    let cb = find(&layout, c).unwrap();
    assert_eq!(
        (cb.width, cb.height),
        (50.0, 40.0),
        "CSS wins (300x150 default overridden)"
    );
}

fn find_box(lb: &ui::layout::LayoutBox, node: ui::dom::NodeId) -> Option<ui::layout::LayoutBox> {
    if lb.node == Some(node) {
        return Some(lb.clone());
    }
    lb.children.iter().find_map(|c| find_box(c, node))
}

#[test]
fn th_centers_its_text_in_the_cell() {
    // The wide td drives the column width; the th's text must center
    // within the CELL (not the table — the pre-measure bug).
    let mut window = Window::from_html(
        r#"<table><tr><th id="h">x</th><td id="w">a-much-wider-cell-text</td></tr></table>"#,
    );
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let th = find_box(&layout, window.document().by_id("h").unwrap()).unwrap();
    let run = {
        fn find_text(lb: &ui::layout::LayoutBox) -> Option<ui::layout::LayoutBox> {
            if lb.text.is_some() {
                return Some(lb.clone());
            }
            lb.children.iter().find_map(find_text)
        }
        find_text(&th).expect("th text run")
    };
    let expected = th.x + (th.width - run.width) / 2.0;
    assert!(
        (run.x - expected).abs() < 1.0,
        "text centered in the cell: run.x {} vs expected {expected} (cell {}w)",
        run.x,
        th.width
    );
}

#[test]
fn text_wraps_to_its_grid_cell() {
    // A 60px column: the sentence wraps to several lines (measure-
    // driven layout replaced shape-at-max-content).
    let mut window = Window::from_html(
        r#"<div style="display: grid; grid-template-columns: 60px;"><span>word word word word word</span></div>"#,
    );
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    fn max_text_right(lb: &ui::layout::LayoutBox) -> f32 {
        let own = if lb.text.is_some() {
            lb.x + lb.width
        } else {
            0.0
        };
        lb.children.iter().map(max_text_right).fold(own, f32::max)
    }
    let right = max_text_right(&layout);
    assert!(right <= 70.0, "wrapped to the column (right edge {right})");
    let scene = window.scene();
    let lines: std::collections::HashSet<i32> = scene.texts.iter().map(|t| t.y as i32).collect();
    assert!(lines.len() > 1, "multiple lines: {lines:?}");
}

#[test]
fn text_wraps_to_its_flex_item() {
    let mut window = Window::from_html(
        r#"<div style="display: flex; width: 100px;"><span>word word word word word word</span></div>"#,
    );
    window.pump();
    let scene = window.scene();
    let lines: std::collections::HashSet<i32> = scene.texts.iter().map(|t| t.y as i32).collect();
    assert!(lines.len() > 1, "wrapped inside the flex row: {lines:?}");
}

#[test]
fn table_spans_reserve_slots_and_stop_at_row_groups() {
    let mut window = Window::from_html(
        r#"<table><tbody>
        <tr><th id="a" colspan="2" rowspan="0">A</th><td id="b">B</td></tr>
        <tr><td id="c">C</td></tr></tbody>
        <tbody><tr><td id="d" colspan="0">D</td><td id="e">E</td><td id="f">F</td></tr>
        </tbody></table>"#,
    );
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let cell = |id| find_box(&layout, window.document().by_id(id).unwrap()).unwrap();
    let [a, b, c, d, e, f] = ["a", "b", "c", "d", "e", "f"].map(cell);
    assert_eq!(a.x, d.x);
    assert_eq!(a.x + a.width, e.x + e.width);
    assert_eq!(a.y + a.height, c.y + c.height);
    assert_eq!(b.x, c.x);
    assert_eq!(c.x, f.x);
    assert_eq!(d.x + d.width + 2., e.x);
}

#[test]
fn collapsed_table_resolves_each_part_of_a_spanning_edge() {
    let mut window = Window::from_html(
        r#"<style>table {border-collapse:collapse} td {border:2px solid red}
        #b {border-left:6px solid blue} #c {border-left-style:hidden}</style>
        <table><tr><td id="a" rowspan="2">A</td><td id="b">B</td></tr>
        <tr><td id="c">C</td></tr></table>"#,
    );
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let cell = |id| find_box(&layout, window.document().by_id(id).unwrap()).unwrap();
    let [a, b, c] = ["a", "b", "c"].map(cell);
    assert_eq!(a.x + a.width, b.x);
    assert_eq!(b.y + b.height, c.y);
    assert_eq!(a.height, b.height + c.height);
    let scene = window.scene().clone();
    let shared: Vec<_> = scene
        .rects
        .iter()
        .filter(|r| r.x + r.width / 2. == b.x && r.height > 6.)
        .collect();
    assert_eq!(shared.len(), 1, "hidden suppresses the lower segment");
    let line = shared[0];
    assert_eq!((line.width, line.y, line.height), (6., b.y, b.height));
    assert!(line.color[2] > 0.9 && line.color[0] < 0.1);
}

#[test]
fn nested_tables_inherit_and_can_reset_border_collapse() {
    let mut window = Window::from_html(
        r#"<table style="border-collapse: collapse"><tr><td>
          <table><tr><td id="a" style="border-right: 4px solid red">A</td>
          <td id="b" style="border-left: 2px solid blue">B</td></tr></table>
          <table style="border-collapse: separate"><tr><td id="c">C</td><td id="d">D</td></tr></table>
        </td></tr></table>"#,
    );
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let cell = |id| find_box(&layout, window.document().by_id(id).unwrap()).unwrap();
    let [a, b, c, d] = ["a", "b", "c", "d"].map(cell);
    assert_eq!(a.x + a.width, b.x);
    assert_eq!(c.x + c.width + 2., d.x);
    assert!(
        window
            .scene()
            .rects
            .iter()
            .any(|r| r.x == b.x - 2. && r.width == 4. && r.color[0] > 0.9)
    );
}

#[test]
fn collapsed_table_shares_its_perimeter_with_sized_cells() {
    let mut window = Window::from_html(
        r#"<style>table {border-collapse: collapse; border: 6px solid blue; width: 300px}
        td {width: 50px; border: 2px solid red}</style>
        <table id="t"><tr><td id="a">A</td><td id="b">B</td></tr></table>"#,
    );
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let cell = |id| find_box(&layout, window.document().by_id(id).unwrap()).unwrap();
    let [t, a, b] = ["t", "a", "b"].map(cell);
    assert_eq!(t.x + 3., a.x);
    assert_eq!(a.x + a.width, b.x);
    assert_eq!(b.x + b.width + 3., t.x + t.width);
    let scene = window.scene().clone();
    let red: Vec<_> = scene
        .rects
        .iter()
        .filter(|r| r.color[0] > 0.9 && r.color[2] < 0.1)
        .collect();
    assert_eq!(red.len(), 1);
    assert_eq!(red[0].width, 2.);
}
