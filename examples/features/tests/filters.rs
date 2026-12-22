//! The "recently added features" page shows a CSS filters strip; the
//! chip backgrounds (rects) and their labels (text) carry filters.

include!(concat!(env!("OUT_DIR"), "/app.rs"));

const IDENTITY: [[f32; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

#[test]
fn filter_chips_reach_the_scene() {
    let mut w = window();
    w.set_viewport(800.0, 900.0);
    w.pump();
    let scene = w.scene().clone();
    assert!(
        scene.rects.iter().any(|r| r.filter_matrix != IDENTITY),
        "a filtered chip background should exist"
    );
    assert!(
        scene.texts.iter().any(|t| t.filter_matrix != IDENTITY),
        "filtered chip labels should exist"
    );
    assert!(
        scene
            .order
            .iter()
            .any(|&(kind, _)| kind == ui::paint::ORDER_BLUR_START),
        "the blur chip should emit a blur group"
    );
}
