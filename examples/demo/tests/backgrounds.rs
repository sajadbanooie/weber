//! Exercise the background gallery through the generated demo and its asset registry.
include!(concat!(env!("OUT_DIR"), "/app.rs"));

#[test]
fn gallery_paints_layers_and_animates() {
    use std::time::Duration;
    use ui::paint::{GradientKind, Interpolation};

    let mut window = window();
    window.set_viewport(800., 2800.);
    window.advance_time(Duration::ZERO);
    window.pump();
    let scene = window.scene();
    let canvas = &scene.gradients[0];
    assert_eq!((canvas.width, canvas.height), (800., 2800.));
    assert!(
        scene
            .images
            .iter()
            .any(|img| img.tile.is_some_and(|t| t.size == [18.; 2]))
    );
    for space in [
        Interpolation::Srgb,
        Interpolation::Linear,
        Interpolation::Oklab,
    ] {
        assert!(
            scene
                .gradients
                .iter()
                .any(|g| g.interpolation == space && g.width == 144.)
        );
    }
    assert!(
        scene
            .gradients
            .iter()
            .any(|g| g.repeating && matches!(g.kind, GradientKind::Radial { .. }))
    );
    assert!(
        scene
            .gradients
            .iter()
            .any(|g| g.repeating && matches!(g.kind, GradientKind::Linear { .. }))
    );
    for repeating in [true, false] {
        assert!(
            scene
                .gradients
                .iter()
                .any(|g| g.repeating == repeating && matches!(g.kind, GradientKind::Conic { .. }))
        );
    }
    let drift = |scene: &ui::paint::Scene| {
        scene
            .gradients
            .iter()
            .filter_map(|g| g.tile)
            .find(|t| t.size == [360., 80.])
            .unwrap()
            .offset[0]
    };
    let start = drift(scene);
    let sample = window.document().query_selector(".turn").unwrap();
    assert!(window.focus(sample));
    window.pump();
    window.scene();
    window.advance_time(Duration::from_secs(1));
    let scene = window.scene();
    assert!(drift(scene) < start);
    assert!(
        scene
            .gradients
            .iter()
            .any(|g| g.kind == GradientKind::Linear { angle_deg: 225. })
    );
}
