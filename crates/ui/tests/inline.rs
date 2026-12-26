//! Inline flow: text and inline elements share wrapped lines, with
//! per-element styling, cross-boundary whitespace collapsing,
//! hit-testing into links, and inline backgrounds.

mod common;

use ui::Window;

fn boxes_with_text(window: &mut Window, needle: &str) -> Vec<ui::layout::LayoutBox> {
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    fn collect(lb: &ui::layout::LayoutBox, needle: &str, out: &mut Vec<ui::layout::LayoutBox>) {
        if lb.text.as_ref().is_some_and(|t| t.content.contains(needle)) {
            out.push(lb.clone());
        }
        for c in &lb.children {
            collect(c, needle, out);
        }
    }
    let mut out = Vec::new();
    collect(&layout, needle, &mut out);
    out
}

#[test]
fn text_flows_across_element_boundaries_on_one_line() {
    common::fixture_fonts();
    let mut window = Window::from_html(
        r#"<p id="p">hello <b>bold</b> tail</p>
        <style>p { width: 700px; font-family: "Weber Fixture"; } b { font-weight: 700; }</style>"#,
    );
    window.pump();
    let hello = boxes_with_text(&mut window, "hello");
    let bold = boxes_with_text(&mut window, "bold");
    let tail = boxes_with_text(&mut window, "tail");
    assert_eq!(hello.len(), 1);
    assert_eq!(bold.len(), 1);
    assert_eq!(tail.len(), 1);
    // Runs sit on a shared baseline; their leaded-box tops can differ
    // slightly across fonts (bold vs regular metrics), so compare
    // with a tolerance well below the line height (~19px).
    let same_line = |a: &ui::layout::LayoutBox, b: &ui::layout::LayoutBox| (a.y - b.y).abs() < 2.0;
    assert!(same_line(&hello[0], &bold[0]), "same line");
    assert!(same_line(&bold[0], &tail[0]), "same line");
    assert!(
        bold[0].x >= hello[0].x + hello[0].width - 0.5,
        "bold follows hello"
    );
    assert!(
        tail[0].x >= bold[0].x + bold[0].width - 0.5,
        "tail follows bold"
    );

    // The bold run is bold (font weight from its element's style).
    let bold_run = bold[0].text.as_ref().unwrap();
    assert_eq!(bold_run.font.weight, 700, "span style applies to its run");
}

#[test]
fn wrapping_continues_across_boundaries() {
    // Narrow paragraph: the tail of the last span wraps onto
    // continuation lines shared with the first span's text.
    let mut window = Window::from_html(
        r#"<p id="p"><span>aaaa bbbb cccc</span><span> dddd eeee</span></p>
        <style>p { width: 100px; }</style>"#,
    );
    window.pump();
    let dddd = boxes_with_text(&mut window, "dddd");
    assert!(!dddd.is_empty(), "second span's text rendered");
    // "dddd" wrapped below the first span's words (paragraph is taller
    // than one line and the spans share it).
    let aaaa = boxes_with_text(&mut window, "aaaa");
    assert!(dddd[0].y > aaaa[0].y, "wrapped as one stream");
}

#[test]
fn whitespace_collapses_across_boundaries() {
    let mut window = Window::from_html(r#"<p><b>one</b>   <i>two</i></p>"#);
    window.pump();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let mut texts = Vec::new();
    fn collect(lb: &ui::layout::LayoutBox, out: &mut Vec<String>) {
        if let Some(t) = &lb.text {
            out.push(t.content.clone());
        }
        for c in &lb.children {
            collect(c, out);
        }
    }
    collect(&layout, &mut texts);
    let joined: String = texts.concat();
    assert_eq!(joined, "one two", "single space across the boundary");
}

#[test]
fn hit_testing_a_link_inside_a_paragraph_targets_the_link() {
    let mut window = Window::from_html(
        r##"<p style="width: 700px;">read <a id="lnk" href="#x">the docs</a> please</p>"##,
    );
    window.pump();
    let lnk = window.document().by_id("lnk").unwrap();
    let docs = boxes_with_text(&mut window, "the docs");
    assert_eq!(docs.len(), 1);
    let point = (docs[0].x + 3.0, docs[0].y + 3.0);
    assert_eq!(
        window.hit_test(point),
        Some(lnk),
        "link hit through the flow"
    );
}

#[test]
fn inline_background_paints_behind_the_text() {
    let mut window = Window::from_html(
        r#"<p style="width: 700px;">plain <span id="hl">marked</span> text</p>
        <style>#hl { background: #00ff00; }</style>"#,
    );
    window.pump();
    let scene = window.scene().clone();
    assert!(
        scene.rects.iter().any(|r| r.color == [0.0, 1.0, 0.0, 1.0]),
        "inline background painted"
    );
}

#[test]
fn a_block_child_breaks_the_flow() {
    let mut window = Window::from_html(
        r#"<p style="width: 700px;">before <span>inside</span></p><div id="block">blocked</div>"#,
    );
    window.pump();
    let before = boxes_with_text(&mut window, "before");
    let inside = boxes_with_text(&mut window, "inside");
    let blocked = boxes_with_text(&mut window, "blocked");
    assert_eq!(before[0].y, inside[0].y, "inline shares the line");
    assert!(blocked[0].y > before[0].y, "the block starts a new line");
}

#[test]
fn br_breaks_the_line() {
    let mut window = Window::from_html(r#"<p style="width: 700px;">one<br>two</p>"#);
    window.pump();
    let one = boxes_with_text(&mut window, "one");
    let two = boxes_with_text(&mut window, "two");
    assert_eq!(one.len(), 1);
    assert_eq!(two.len(), 1);
    assert!(two[0].y > one[0].y, "after the break");
}

/// The demo's 8x8 PNG asset — real, decodable bytes.
fn tiny_png() -> Vec<u8> {
    include_bytes!("../../../examples/demo/assets/logo.png").to_vec()
}

#[test]
fn mixed_font_sizes_share_a_baseline() {
    let mut window = Window::from_html(
        r##"<p id="p">small <span style="font-size: 32px">BIG</span> small</p>
        <style>p { width: 700px; }</style>"##,
    );
    window.pump();
    let small = boxes_with_text(&mut window, "small");
    let big = boxes_with_text(&mut window, "BIG");
    assert_eq!(big.len(), 1);
    assert!(!small.is_empty());
    // Baseline alignment: the smaller run sits LOWER (its top is
    // further down) and its bottom stays above the big run's bottom.
    assert!(small[0].y > big[0].y, "small run drops to the baseline");
    assert!(
        small[0].y + small[0].height < big[0].y + big[0].height + 0.01,
        "shared baseline: small bottom above big bottom"
    );
}

#[test]
fn vertical_align_super_and_sub_shift_off_the_baseline() {
    let mut window = Window::from_html(
        r##"<p id="p">x<span style="vertical-align: super">up</span><span style="vertical-align: sub">dn</span></p>
        <style>p { width: 700px; }</style>"##,
    );
    window.pump();
    let base = boxes_with_text(&mut window, "x");
    let up = boxes_with_text(&mut window, "up");
    let dn = boxes_with_text(&mut window, "dn");
    assert_eq!(up.len(), 1);
    assert_eq!(dn.len(), 1);
    assert!(
        up[0].y < base[0].y - 3.0,
        "super raises: {} vs {}",
        up[0].y,
        base[0].y
    );
    assert!(
        dn[0].y > base[0].y + 1.0,
        "sub lowers: {} vs {}",
        dn[0].y,
        base[0].y
    );
}

#[test]
fn sub_sup_ua_styles_apply() {
    let mut window = Window::from_html(r#"<p>e=mc<sup>2</sup> h<sub>2</sub>o</p>"#);
    window.pump();
    let base = boxes_with_text(&mut window, "e=mc");
    let twos = boxes_with_text(&mut window, "2");
    let (sup, sub) = (&twos[0], &twos[1]);
    assert!(sup.y < base[0].y, "superscript raised by UA style");
    assert!(sub.y > base[0].y, "subscript lowered by UA style");
}

#[test]
fn inline_block_flows_as_an_atomic_box() {
    let mut window = Window::from_html(
        r##"<p id="p">before <span id="ib" style="display: inline-block; width: 50px; height: 20px; background: red"></span> after</p>
        <style>p { width: 700px; }</style>"##,
    );
    window.pump();
    let before = boxes_with_text(&mut window, "before");
    let after = boxes_with_text(&mut window, "after");
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let ib = {
        fn find(
            lb: &ui::layout::LayoutBox,
            node: ui::dom::NodeId,
        ) -> Option<ui::layout::LayoutBox> {
            if lb.node == Some(node) {
                return Some(lb.clone());
            }
            lb.children.iter().find_map(|c| find(c, node))
        }
        let id = window.document().by_id("ib").unwrap();
        find(&layout, id).expect("inline-block box")
    };
    assert_eq!((ib.width, ib.height), (50.0, 20.0), "its own box");
    // On the same line: bottoms align (atom baseline = bottom edge).
    assert!(
        (ib.y + ib.height - (before[0].y + before[0].height)).abs() < 6.0,
        "roughly baseline-aligned: ib bottom {}, text bottom {}",
        ib.y + ib.height,
        before[0].y + before[0].height
    );
    assert!(
        ib.x >= before[0].x + before[0].width - 0.5,
        "after 'before'"
    );
    assert!(
        after[0].x >= ib.x + ib.width - 0.5,
        "'after' follows the box"
    );
}

#[test]
fn inline_images_flow_with_text() {
    let mut window = Window::from_html(
        r##"<p id="p">a <img id="pic" src="pic"> b</p>
        <style>p { width: 700px; }</style>"##,
    );
    window.provide_image("pic", tiny_png());
    window.pump();
    let (img_pos, img_size) = {
        let scene = window.scene();
        assert_eq!(scene.images.len(), 1, "image painted inline");
        let img = &scene.images[0];
        ((img.x, img.y), (img.width, img.height))
    };
    assert_eq!(img_size, (8.0, 8.0), "intrinsic size inline");
    let a = boxes_with_text(&mut window, "a");
    let b = boxes_with_text(&mut window, "b");
    assert!(
        img_pos.0 >= a[0].x + a[0].width - 0.5 && b[0].x >= img_pos.0 + img_size.0 - 0.5,
        "image between the words"
    );
    assert!(
        (img_pos.1 - a[0].y).abs() < 12.0,
        "image shares the text line: {} vs {}",
        img_pos.1,
        a[0].y
    );
}

#[test]
fn inline_padding_pushes_text_apart() {
    let mut window = Window::from_html(
        r##"<p id="p">a<span style="padding: 0 10px">b</span>c</p>
        <style>p { width: 700px; }</style>"##,
    );
    window.pump();
    let a = boxes_with_text(&mut window, "a");
    let b = boxes_with_text(&mut window, "b");
    let c = boxes_with_text(&mut window, "c");
    let gap_left = b[0].x - (a[0].x + a[0].width);
    let gap_right = c[0].x - (b[0].x + b[0].width);
    assert!((gap_left - 10.0).abs() < 0.5, "left padding: {gap_left}");
    assert!((gap_right - 10.0).abs() < 0.5, "right padding: {gap_right}");
}

fn decorated_lines(
    mode: &str,
    width: f32,
    text: &str,
) -> (Vec<ui::paint::RectItem>, Vec<ui::layout::LayoutBox>) {
    let mut window = Window::from_html(&format!(
        r#"<div style="width:{width}px;font-size:16px;line-height:24px"><span>{text}</span></div>
        <style>span {{background: #00ff00; padding: 5px 8px; border: 2px solid red;
        border-radius: 4px; {mode} }}</style>"#
    ));
    window.pump();
    let boxes = boxes_with_text(&mut window, "word");
    let rects = window
        .scene()
        .rects
        .iter()
        .copied()
        .filter(|r| r.color == [0., 1., 0., 1.])
        .collect();
    (rects, boxes)
}

#[test]
fn inline_slice_keeps_only_outer_edges_and_preserves_line_height() {
    let (rects, runs) = decorated_lines("", 70., "word word word");
    assert_eq!(rects.len(), 3);
    assert_eq!(runs.len(), 3);
    for (i, (rect, run)) in rects.iter().zip(&runs).enumerate() {
        let left = i == 0;
        let right = i == 2;
        assert_eq!(
            rect.border_widths,
            Some([
                2.,
                if right { 2. } else { 0. },
                2.,
                if left { 2. } else { 0. }
            ])
        );
        assert_eq!(rect.radius[0], if left { 4. } else { 0. });
        assert_eq!(rect.radius[1], if right { 4. } else { 0. });
        assert!((rect.height - 30.).abs() < 0.01);
        assert!(rect.y < run.y && rect.y + rect.height > run.y + run.height);
        assert!((run.x - rect.x - if left { 10. } else { 0. }).abs() < 0.01);
        assert!((run.y - runs[0].y - 24. * i as f32).abs() < 0.01);
    }
}

#[test]
fn cloned_inline_edges_repeat_and_affect_wrapping() {
    let (rects, runs) = decorated_lines("box-decoration-break:clone", 70., "word word word");
    assert_eq!(rects.len(), 3);
    for (rect, run) in rects.iter().zip(&runs) {
        assert_eq!(rect.border_width, 2.);
        assert_eq!(rect.radius, [4.; 4]);
        assert!((run.x - rect.x - 10.).abs() < 0.01);
        assert!((rect.width - rects[0].width).abs() < 0.01);
    }
    let (single, _) = decorated_lines("", 400., "word word");
    let width = single[0].width - 5.;
    let text = "word word word word";
    assert_eq!(
        decorated_lines("box-decoration-break:slice", width, text)
            .0
            .len(),
        2
    );
    assert_eq!(
        decorated_lines("box-decoration-break:clone", width, text)
            .0
            .len(),
        4
    );
}

#[test]
fn nested_text_and_atomic_children_share_one_inline_border() {
    let (rects, _) = decorated_lines(
        "",
        500.,
        "word <b>word</b><i style='display:inline-block;width:25px'></i>word",
    );
    assert_eq!(rects.len(), 1);
    assert_eq!(rects[0].border_width, 2.);
    assert!(rects[0].width > 100.);
}

#[test]
fn forced_break_inside_a_span_respects_decoration_break() {
    for text in ["word<br>word", "word\nword"] {
        let (rects, _) = decorated_lines("white-space:pre-wrap", 500., text);
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[0].border_widths, Some([2., 0., 2., 2.]));
        assert_eq!(rects[1].border_widths, Some([2., 2., 2., 0.]));
        let (rects, _) = decorated_lines(
            "white-space:pre-wrap;box-decoration-break:clone",
            500.,
            text,
        );
        assert_eq!(rects.len(), 2);
        assert!(rects.iter().all(|rect| rect.border_width == 2.));
    }
}

#[test]
fn sliced_gradient_continues_across_lines_while_clone_restarts() {
    for mode in ["slice", "clone"] {
        let mut window = Window::from_html(&format!(
            r#"<span style="background-image:linear-gradient(to right,red,blue);box-decoration-break:{mode}">word<br>word</span>"#
        ));
        window.pump();
        let gradients = &window.scene().gradients;
        assert_eq!(gradients.len(), 2);
        let (a, b) = (&gradients[0], &gradients[1]);
        if mode == "slice" {
            let width = a.clip.unwrap()[2];
            assert!((a.width - 2. * width).abs() < 0.01);
            assert!((a.x - b.x - width).abs() < 0.01);
        } else {
            assert_eq!(a.x, b.x);
            assert_eq!(a.width, b.width);
        }
    }
}

#[test]
fn inline_block_uses_last_in_flow_line_as_baseline() {
    common::fixture_fonts();
    let mut window = Window::from_html(
        r#"<p>label <span style="display:inline-block;padding:8px;position:relative">first<br>last<span style="position:absolute;top:50px">popup</span></span></p>
        <style>p { font-family: "Weber Fixture"; }</style>"#,
    );
    window.pump();
    let label = boxes_with_text(&mut window, "label");
    let last = boxes_with_text(&mut window, "last");
    assert!((label[0].y - last[0].y).abs() < 1.);
}

#[test]
fn percentage_inline_atoms_use_grid_cell_width() {
    let mut window = Window::from_html(
        r#"<div id="grid">
             <div class="cell"><span id="block" class="atom"></span></div>
             <div class="cell"><svg id="svg" class="atom"></svg></div>
           </div>
           <style>
             * { box-sizing: border-box; }
             body { margin: 0; }
             #grid { display: grid; grid-template-columns: 200px 300px; width: 500px; }
             .cell { min-width: 0; }
             .atom { display: inline-block; width: 100%; height: 10px; }
           </style>"#,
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
    let block = window.document().by_id("block").unwrap();
    let svg = window.document().by_id("svg").unwrap();
    assert_eq!(find(&layout, block).unwrap().width, 200.0);
    assert_eq!(find(&layout, svg).unwrap().width, 300.0);
}
