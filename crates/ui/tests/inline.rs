//! Inline flow: text and inline elements share wrapped lines, with
//! per-element styling, cross-boundary whitespace collapsing,
//! hit-testing into links, and inline backgrounds.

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
    let mut window = Window::from_html(
        r#"<p id="p">hello <b>bold</b> tail</p>
        <style>p { width: 700px; }</style>"#,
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
    // Wait — <b> has no UA weight yet; set via CSS:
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
