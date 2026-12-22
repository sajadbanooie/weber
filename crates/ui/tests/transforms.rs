//! CSS transforms: parsing, paint-time application, stacking, and
//! inverse-transform hit-testing. Layout is unaffected (per spec).

use ui::Window;

fn find_box(lb: &ui::layout::LayoutBox, node: ui::dom::NodeId) -> Option<ui::layout::LayoutBox> {
    if lb.node == Some(node) {
        return Some(lb.clone());
    }
    lb.children.iter().find_map(|c| find_box(c, node))
}

#[test]
fn translate_moves_paint_not_layout() {
    let mut window = Window::from_html(
        r#"<div id="d" style="width: 40px; height: 40px; background: red; transform: translate(10px, 20px);"></div>"#,
    );
    window.pump();
    let d = window.document().by_id("d").unwrap();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let b = find_box(&layout, d).unwrap();
    let (lx, ly) = (b.x, b.y);
    let scene = window.scene();
    let rect = scene
        .rects
        .iter()
        .find(|r| r.color == [1.0, 0.0, 0.0, 1.0])
        .unwrap();
    assert_eq!((rect.x, rect.y), (lx, ly), "layout position unchanged");
    assert_eq!(
        rect.transform,
        [1.0, 0.0, 0.0, 1.0, 10.0, 20.0],
        "translate matrix"
    );
}

#[test]
fn hit_testing_uses_the_visual_position() {
    let mut window = Window::from_html(
        r#"<div id="d" style="width: 40px; height: 40px; transform: translate(100px, 100px);"></div>"#,
    );
    window.pump();
    let d = window.document().by_id("d").unwrap();
    // Layout position is (8, 8) (body margin); visual is (108, 108).
    assert_eq!(
        window.hit_test((120.0, 120.0)),
        Some(d),
        "hit at the visual position"
    );
    assert_ne!(
        window.hit_test((10.0, 10.0)),
        Some(d),
        "no hit at the layout position"
    );
}

#[test]
fn rotation_hit_tests_through_the_inverse() {
    // 90° rotation about the center of a wide box: its visual extent
    // becomes tall and narrow.
    let mut window = Window::from_html(
        r##"<div style="margin: 0;"><div id="d" style="width: 100px; height: 20px; transform: rotate(90deg);"></div></div>"##,
    );
    window.pump();
    let d = window.document().by_id("d").unwrap();
    let b = find_box(&window.document().layout_tree((800.0, 600.0)).clone(), d).unwrap();
    let (cx, cy) = (b.x + b.width / 2.0, b.y + b.height / 2.0);
    // Rotated 90°: the visual box is 20 wide × 100 tall — so 40px
    // BELOW center hits it, 40px RIGHT of center misses.
    assert_eq!(
        window.hit_test((cx, cy + 40.0)),
        Some(d),
        "the tall axis reaches"
    );
    assert_ne!(
        window.hit_test((cx + 40.0, cy)),
        Some(d),
        "the narrow axis doesn't"
    );
}

#[test]
fn scale_and_origin() {
    let mut window = Window::from_html(
        r##"<div style="margin: 0;"><div id="d" style="width: 100px; height: 100px; background: blue; transform: scale(2); transform-origin: 0 0;"></div></div>"##,
    );
    window.pump();
    let d = window.document().by_id("d").unwrap();
    // Origin (0,0): the box doubles toward bottom-right from its corner.
    assert_eq!(window.hit_test((190.0, 190.0)), Some(d), "scaled extent");
    // The scene item carries scale(2) sandwiched about the box's
    // top-left corner: T(o)·S(2)·T(-o) → e = o·(1-2) = -o.
    let b = find_box(&window.document().layout_tree((800.0, 600.0)).clone(), d).unwrap();
    let scene = window.scene();
    let rect = scene
        .rects
        .iter()
        .find(|r| r.color == [0.0, 0.0, 1.0, 1.0])
        .unwrap();
    assert_eq!(
        rect.transform,
        [2.0, 0.0, 0.0, 2.0, -b.x, -b.y],
        "scale about the top-left corner"
    );
}

#[test]
fn transformed_boxes_paint_above_later_siblings() {
    // A transformed box is a stacking context painting in the
    // positioned z-auto layer — above later in-flow siblings.
    let mut window = Window::from_html(
        r#"<div id="a" style="width: 50px; height: 50px; background: red; transform: translate(0px, 25px);"></div>
           <div id="b" style="width: 50px; height: 50px; background: blue;"></div>"#,
    );
    window.pump();
    let scene = window.scene();
    let red = scene
        .rects
        .iter()
        .position(|r| r.color == [1.0, 0.0, 0.0, 1.0])
        .unwrap();
    let blue = scene
        .rects
        .iter()
        .position(|r| r.color == [0.0, 0.0, 1.0, 1.0])
        .unwrap();
    assert!(
        red > blue,
        "transformed box paints later (on top): red {red} blue {blue}"
    );
    // And hit-testing agrees: the overlap point belongs to the red box.
    let a = window.document().by_id("a").unwrap();
    assert_eq!(window.hit_test((20.0, 45.0)), Some(a));
}

#[test]
fn individual_transforms_move_hit_testing_with_paint() {
    let mut window = Window::from_html(
        r#"<div id="d" style="width: 40px; height: 40px; background: red;
           scale: 50%; translate: 100px 100px;"></div>"#,
    );
    window.pump();
    let d = window.document().by_id("d").unwrap();
    let b = find_box(&window.document().layout_tree((800., 600.)), d).unwrap();
    let center = (b.x + 120., b.y + 120.);
    assert_eq!(window.hit_test(center), Some(d));
    assert_ne!(window.hit_test((center.0 + 15., center.1)), Some(d));
    let scene = window.scene();
    let rect = scene
        .rects
        .iter()
        .find(|r| r.color == [1., 0., 0., 1.])
        .unwrap();
    assert_eq!(rect.transform[0], 0.5);
}

#[test]
fn preview_moves_its_own_clip_but_respects_ancestor_clips() {
    let mut w = Window::from_html(
        r#"<div id="outer" style="overflow:hidden;width:80px;height:60px">
        <div id="panel" style="overflow:hidden;width:60px;height:40px">
        <div id="content" style="width:100px;height:40px;background:red"></div></div></div>"#,
    );
    w.pump();
    let panel = w.document().by_id("panel").unwrap();
    let content = w.document().by_id("content").unwrap();
    let bounds = |w: &mut Window| {
        w.scene()
            .rects
            .iter()
            .find(|r| r.color == [1., 0., 0., 1.])
            .unwrap()
            .clip
            .unwrap()
    };
    let [x, y, _, _] = bounds(&mut w);
    w.visual(panel).translate(40., 0.);
    assert_eq!(bounds(&mut w), [x + 40., y, 40., 40.]);
    assert_eq!(w.hit_test((x + 70., y + 10.)), Some(content));
    assert_ne!(w.hit_test((x + 90., y + 10.)), Some(content));
    w.visual(panel).translate(0., 0.);
    assert_eq!(bounds(&mut w), [x, y, 60., 40.]);
    assert_ne!(w.hit_test((x + 70., y + 10.)), Some(content));
}

#[test]
fn translation_temporarily_establishes_a_stacking_context() {
    let mut w = Window::from_html(
        r#"<div id="panel" style="width:60px;height:40px;background:red"></div>
        <div id="cover" style="margin-top:-40px;width:60px;height:40px;background:blue"></div>"#,
    );
    w.pump();
    let panel = w.document().by_id("panel").unwrap();
    let cover = w.document().by_id("cover").unwrap();
    let top = |w: &mut Window| w.scene().rects.last().unwrap().color;
    assert_eq!(w.hit_test((25., 25.)), Some(cover));
    w.visual(panel).translate(5., 0.);
    assert_eq!(top(&mut w), [1., 0., 0., 1.]);
    assert_eq!(w.hit_test((25., 25.)), Some(panel));
    w.visual(panel).clear();
    assert_eq!(top(&mut w), [0., 0., 1., 1.]);
    assert_eq!(w.hit_test((25., 25.)), Some(cover));
}
