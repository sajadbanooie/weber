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
