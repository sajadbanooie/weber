//! The kitchen-sink page includes the CSS filters showcase: filtered
//! rects/gradients/text/images and a blurred solid box must reach the
//! scene with non-identity filter data.

include!(concat!(env!("OUT_DIR"), "/app.rs"));

const IDENTITY: [[f32; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

#[test]
fn filters_showcase_reaches_the_scene() {
    let mut window = window();
    window.set_viewport(800.0, 2400.0);
    window.pump();
    let scene = window.scene().clone();

    assert!(
        scene.rects.iter().any(|r| r.filter_matrix != IDENTITY),
        "a filtered rect (background color/gradient box) should exist"
    );
    assert!(
        scene.gradients.iter().any(|g| g.filter_matrix != IDENTITY),
        "a filtered gradient should exist"
    );
    assert!(
        scene.texts.iter().any(|t| t.filter_matrix != IDENTITY),
        "the hue-rotated text should carry a filter"
    );
    assert!(
        scene.images.iter().any(|i| i.filter_matrix != IDENTITY),
        "the filtered logo should carry a filter"
    );
    assert!(
        scene
            .order
            .iter()
            .any(|&(kind, _)| kind == ui::paint::ORDER_BLUR_START),
        "the blur() swatches should emit a blur group"
    );
}
