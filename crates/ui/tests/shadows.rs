//! box-shadow / text-shadow: parsing, scene emission, ordering.

use ui::Window;

#[test]
fn box_shadow_emits_a_soft_rect_behind_the_box() {
    let mut window = Window::from_html(
        r#"<div id="d" style="width: 100px; height: 60px; background: white; box-shadow: 10px 8px 12px 4px rgba(0,0,0,0.5);"></div>"#,
    );
    window.pump();
    let scene = window.scene();
    // The box is at body margin (8,8), 100x60. The shadow: offset
    // (10,8), spread 4, blur 12 → three sigma plus spread grows by 22 per side.
    let shadow = scene
        .rects
        .iter()
        .find(|r| r.blur == 12.0)
        .expect("shadow rect with the blur band");
    assert_eq!((shadow.x, shadow.y), (8.0 + 10.0 - 22.0, 8.0 + 8.0 - 22.0));
    assert_eq!((shadow.width, shadow.height), (100.0 + 44.0, 60.0 + 44.0));
    let box_i = scene
        .rects
        .iter()
        .position(|r| r.color == [1.0, 1.0, 1.0, 1.0])
        .unwrap();
    let shadow_i = scene.rects.iter().position(|r| r.blur == 12.0).unwrap();
    assert!(shadow_i < box_i, "shadow paints behind the box");
    // Color: rgba(0,0,0,0.5).
    assert!((shadow.color[3] - 0.5).abs() < 0.01, "shadow alpha");
}

#[test]
fn box_shadow_none_and_inset_skipped() {
    let mut window = Window::from_html(
        r#"<div id="d" style="width: 10px; height: 10px; background: white; box-shadow: none;"></div>
           <div id="e" style="width: 10px; height: 10px; background: white; box-shadow: inset 2px 2px red;"></div>"#,
    );
    window.pump();
    let scene = window.scene();
    assert!(
        scene.rects.iter().all(|r| r.blur == 0.0),
        "no shadow rects for none/inset"
    );
}

#[test]
fn multiple_shadows_stack_in_order() {
    let mut window = Window::from_html(
        r#"<div id="d" style="width: 10px; height: 10px; background: white; box-shadow: 0 0 4px red, 0 0 8px blue;"></div>"#,
    );
    window.pump();
    let scene = window.scene();
    let blurs: Vec<f32> = scene
        .rects
        .iter()
        .map(|r| r.blur)
        .filter(|b| *b > 0.0)
        .collect();
    // First-listed (red, blur 4) paints topmost → emitted last.
    assert_eq!(blurs, vec![8.0, 4.0], "reverse emission order");
}

#[test]
fn text_shadow_duplicates_the_text_offset() {
    let mut window = Window::from_html(r#"<p style="text-shadow: 3px 4px red;">hello</p>"#);
    window.pump();
    let scene = window.scene();
    let mains: Vec<_> = scene
        .texts
        .iter()
        .filter(|t| t.content == "hello")
        .collect();
    assert_eq!(mains.len(), 2, "shadow copy + main text");
    let (shadow, main) = if mains[0].color == [1.0, 0.0, 0.0, 1.0] {
        (mains[0], mains[1])
    } else {
        (mains[1], mains[0])
    };
    assert_eq!(shadow.color, [1.0, 0.0, 0.0, 1.0], "shadow in its color");
    assert!(
        (shadow.x - main.x - 3.0).abs() < 0.01 && (shadow.y - main.y - 4.0).abs() < 0.01,
        "offset by (3,4)"
    );
}

#[test]
fn text_shadow_inherits() {
    let mut window =
        Window::from_html(r#"<div style="text-shadow: 2px 2px #888;"><p>nested</p></div>"#);
    window.pump();
    let scene = window.scene();
    let mains: Vec<_> = scene
        .texts
        .iter()
        .filter(|t| t.content == "nested")
        .collect();
    assert_eq!(mains.len(), 2, "shadow inherited by the nested text");
}

#[test]
fn inline_blur_wraps_text_and_its_separately_blurred_shadow() {
    use ui::paint::{ORDER_BLUR_END, ORDER_BLUR_START, ORDER_TEXT};
    let mut window = Window::from_html(
        r#"<span style="filter:blur(2px);text-shadow:3px 4px 6px red">hello</span>"#,
    );
    window.pump();
    let scene = window.scene();
    let groups: Vec<_> = scene
        .order
        .iter()
        .filter_map(|&(kind, i)| match kind {
            ORDER_BLUR_START => Some((kind, scene.rects[i as usize].blur)),
            ORDER_BLUR_END | ORDER_TEXT => Some((kind, 0.)),
            _ => None,
        })
        .collect();
    assert_eq!(
        groups,
        [
            (ORDER_BLUR_START, 2.),
            (ORDER_BLUR_START, 3.),
            (ORDER_TEXT, 0.),
            (ORDER_BLUR_END, 0.),
            (ORDER_TEXT, 0.),
            (ORDER_BLUR_END, 0.)
        ]
    );
}
