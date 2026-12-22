//! Inset box-shadow: an inner edge band, clipped to the box.

use paint::PaintBackend;
use paint_wgpu::WgpuBackend;

#[test]
fn inset_shadow_darkens_the_inside_edge() {
    let mut window = ui::Window::from_html(
        r#"<div id="box"></div>
        <style>
          #box { width: 100px; height: 100px; margin: 20px; background: white;
                 box-shadow: inset 0 0 10px black; }
        </style>"#,
    );
    window.set_viewport(160.0, 160.0);
    window.pump();
    let scene = window.scene().clone();
    let mut backend = WgpuBackend::new_headless(160, 160);
    backend.set_scale_factor(1.0);
    backend.present(&scene);
    let px = backend.read_pixels();
    let at = |x: u32, y: u32| {
        let i = ((y * 160 + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    // The box is at (28,28): probe just inside the left edge, the
    // center, and outside.
    let edge = at(30, 70);
    let deep = at(45, 70);
    let outside = at(20, 70);
    assert!(edge[0] < 200, "inside edge is shadowed: {edge:?}");
    assert!(edge[0] > 30, "but softly (blurred): {edge:?}");
    assert!(deep[0] > 240, "past the band stays white: {deep:?}");
    assert_eq!(
        outside,
        [255, 255, 255, 255],
        "nothing outside: {outside:?}"
    );
}

/// Outer box-shadow: the blur band is soft (not a hard ring) — this
/// also locks the vertex-attribute alignment of `blur` in place.
#[test]
fn outer_shadow_blur_band_is_soft() {
    let mut window = ui::Window::from_html(
        r#"<div id="box"></div>
        <style>
          #box { width: 60px; height: 60px; margin: 30px; background: white;
                 box-shadow: 10px 0 10px black; }
        </style>"#,
    );
    window.set_viewport(160.0, 160.0);
    window.pump();
    let scene = window.scene().clone();
    let mut backend = WgpuBackend::new_headless(160, 160);
    backend.set_scale_factor(1.0);
    backend.present(&scene);
    let px = backend.read_pixels();
    let at = |x: u32, y: u32| {
        let i = ((y * 160 + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    // Shadow spans x=40..110 offset +10 → 50..120. Inside the band it
    // must fade, not be uniformly black.
    let near = at(104, 60);
    let far = at(116, 60);
    assert!(near[0] < far[0], "fades outward: near {near:?} far {far:?}");
    assert!(near[0] < 200 && near[0] > 0, "soft falloff: {near:?}");
}
