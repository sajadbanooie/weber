//! CSS backdrop blur across the scene and headless GPU boundaries.
use paint::{PaintBackend, RectItem, Scene};
use paint_wgpu::WgpuBackend;

#[test]
fn blur_is_ordered_clipped_and_separable() {
    let mut window = ui::Window::from_html(
        r#"
        <style>
          body { margin: 0 }
          div { position: absolute; top: 0; left: 0; }
          #black { width: 32px; height: 32px; background: black }
          #overlay { width: 32px; height: 32px; left: 16px; top: 16px;
                     backdrop-filter: blur(3px) blur(4px); border-radius: 12px }
          #front { width: 4px; height: 4px; top: 30px; left: 30px; background: red }
        </style>
        <div id="black"></div><div id="overlay"></div><div id="front"></div>
    "#,
    );
    window.set_viewport(64.0, 64.0);
    window.pump();
    let scene = window.scene();
    let masks: Vec<_> = scene
        .order
        .iter()
        .filter(|(k, _)| *k == paint::ORDER_BACKDROP)
        .map(|(_, i)| &scene.rects[*i as usize])
        .collect();
    assert_eq!(masks.len(), 1);
    assert_eq!(masks[0].blur, 5.0);
    let mut gpu = WgpuBackend::new_headless(64, 64);
    gpu.present(scene);
    let pixels = gpu.read_pixels();
    let pixel = |x: usize, y: usize| &pixels[(y * 64 + x) * 4..(y * 64 + x + 1) * 4];
    for (x, y) in [(31, 24), (24, 31)] {
        assert!(
            (90..155).contains(&pixel(x, y)[0]),
            "edge {x},{y} {:?}",
            pixel(x, y)
        );
    }
    assert_eq!(pixel(29, 10), [0, 0, 0, 255]);
    assert_eq!(pixel(31, 31), [255, 0, 0, 255]);

    // A second overlay must sample intervening paint. Exercise resize too.
    gpu.set_viewport(80, 64);
    let mut scene = Scene::new();
    let mut mask = RectItem::filled(0., 0., 80., 64., [1.; 4]);
    mask.blur = 4.;
    mask.radius = [20.; 4];
    mask.clip = Some([0., 0., 80., 40.]);
    scene.push_backdrop(mask);
    scene.push_rect(RectItem::filled(0., 0., 5., 64., [0., 0., 0., 1.]));
    scene.push_backdrop(mask);
    gpu.present(&scene);
    let pixels = gpu.read_pixels();
    let red = |x: usize, y: usize| pixels[(y * 80 + x) * 4];
    assert_eq!(red(3, 1), 0, "rounded corner");
    assert!((80..150).contains(&red(4, 30)));
    assert_eq!(red(3, 42), 0, "outside clip");
}

#[test]
fn modal_blurs_before_tint_and_zero_blur_is_skipped() {
    let mut window = ui::Window::from_html(
        r#"
        <style>
          div { width: 50px; height: 50px; backdrop-filter: blur(0px) }
          dialog::backdrop { backdrop-filter: blur(6px); background: rgba(0,0,0,.4) }
        </style>
        <div></div><dialog open modal>Modal</dialog>
    "#,
    );
    window.set_viewport(320., 240.);
    window.pump();
    let scene = window.scene();
    let mut masks = scene
        .order
        .iter()
        .enumerate()
        .filter(|(_, (k, _))| *k == paint::ORDER_BACKDROP);
    let (pos, &(_, i)) = masks.next().expect("modal blur");
    assert!(masks.next().is_none());
    assert_eq!(scene.rects[i as usize].blur, 6.);
    let (kind, tint) = scene.order[pos + 1];
    assert_eq!(kind, paint::ORDER_RECT);
    assert!((scene.rects[tint as usize].color[3] - 0.4).abs() < 0.01);
}

#[test]
fn filtered_subtree_matches_gaussian_on_both_axes() {
    let mut window = ui::Window::from_html(
        r#"
        <style>
          body { margin: 0 }
          div { position: absolute; }
          #group { filter: blur(3px) blur(4px); width: 10px; height: 10px }
          #child { left: 24px; top: 24px; width: 16px; height: 16px;
                   background: linear-gradient(red, red); z-index: 3 }
          #front { left: 31px; top: 31px; width: 2px; height: 2px; background: blue }
        </style>
        <div id="group"><div id="child"></div></div><div id="front"></div>
    "#,
    );
    window.set_viewport(64., 64.);
    window.pump();
    let mut gpu = WgpuBackend::new_headless(64, 64);
    gpu.present(window.scene());
    let pixels = gpu.read_pixels();
    let weight = |d: i32| (-0.5 * (d as f64 / 5.).powi(2)).exp();
    let norm: f64 = (-15..=15).map(weight).sum();
    let coverage = |x: i32| {
        (24..40)
            .map(|i| x - i)
            .filter(|d| d.abs() <= 15)
            .map(weight)
            .sum::<f64>()
            / norm
    };
    for y in 0..64 {
        for x in 0..64 {
            let i = ((y * 64 + x) * 4) as usize;
            let pixel = &pixels[i..i + 4];
            if (31..33).contains(&x) && (31..33).contains(&y) {
                assert_eq!(pixel, [0, 0, 255, 255]);
            } else {
                let expected = (255. * (1. - coverage(x) * coverage(y))).round() as u8;
                assert_eq!(pixel[0], 255, "red fringe at {x},{y}");
                assert!(
                    pixel[1].abs_diff(expected) <= 2 && pixel[2].abs_diff(expected) <= 2,
                    "{x},{y}: {pixel:?}, expected {expected}"
                );
            }
        }
    }
}

#[test]
fn nested_blurs_restore_parent_target_and_clip_after_filtering() {
    let mut gpu = WgpuBackend::new_headless(64, 64);
    gpu.set_scale_factor(2.);
    let mut scene = Scene::new();
    scene.begin_blur(1.5, Some([16., 0., 16., 32.]));
    scene.begin_blur(2., None);
    scene.push_rect(RectItem::filled(0., 0., 16., 32., [0., 0., 0., 1.]));
    scene.end_blur();
    scene.end_blur();
    gpu.present(&scene);
    let pixels = gpu.read_pixels();
    let red = |x: usize| pixels[(32 * 64 + x) * 4];
    assert_eq!(red(31), 255);
    assert!(red(32).abs_diff(138) <= 2);
    assert!(red(37).abs_diff(221) <= 2);
}
