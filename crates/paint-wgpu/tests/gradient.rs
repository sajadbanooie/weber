//! Headless rendering of CSS gradients through the image pipeline.

use paint::{GradientItem, GradientKind, GradientStop, PaintBackend, RectItem, Scene, color_u8};
use paint_wgpu::WgpuBackend;

fn render(scene: &Scene, w: u32, h: u32) -> (Vec<u8>, u32) {
    let mut backend = WgpuBackend::new_headless(w, h);
    backend.set_scale_factor(1.0);
    backend.present(scene);
    let px = backend.read_pixels();
    let pitch = w * 4;
    (px, pitch)
}

fn pixel(img: &(Vec<u8>, u32), x: u32, y: u32) -> [u8; 4] {
    let (buf, pitch) = img;
    let i = (y * pitch + x * 4) as usize;
    [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
}

#[test]
fn linear_gradient_paints_left_to_right() {
    let mut scene = Scene::new();
    scene.push_rect(RectItem::filled(
        0.0,
        0.0,
        200.0,
        200.0,
        color_u8(255, 255, 255, 255),
    ));
    scene.push_gradient(GradientItem {
        tile: None,
        repeating: false,
        interpolation: Default::default(),
        x: 50.0,
        y: 50.0,
        width: 100.0,
        height: 50.0,
        radius: [0.0; 4],
        radius_y: None,
        kind: GradientKind::Linear { angle_deg: 90.0 },
        stops: vec![
            GradientStop {
                offset: 0.0,
                color: color_u8(255, 0, 0, 255),
            },
            GradientStop {
                offset: 1.0,
                color: color_u8(0, 0, 255, 255),
            },
        ],
        clip: None,
        transform: paint::TRANSFORM_IDENTITY,
        opacity: 1.0,
        filter_matrix: paint::FILTER_MATRIX_IDENTITY,
        filter_translation: [0.0, 0.0, 0.0, 0.0],
    });

    let img = render(&scene, 200, 200);
    let left = pixel(&img, 52, 75);
    let mid = pixel(&img, 100, 75);
    let right = pixel(&img, 148, 75);
    assert!(left[0] > left[2], "left edge red-ish: {left:?}");
    assert!(right[2] > right[0], "right edge blue-ish: {right:?}");
    // Pixel center is 50.5% across the gradient in encoded sRGB.
    assert_eq!(mid, [126, 0, 129, 255]);
    // Outside the gradient box: background.
    assert_eq!(pixel(&img, 10, 10), [255, 255, 255, 255]);
}

#[test]
fn vertical_gradient_top_to_bottom() {
    let mut scene = Scene::new();
    scene.push_rect(RectItem::filled(
        0.0,
        0.0,
        100.0,
        100.0,
        color_u8(0, 0, 0, 255),
    ));
    scene.push_gradient(GradientItem {
        tile: None,
        repeating: false,
        interpolation: Default::default(),
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 100.0,
        radius: [0.0; 4],
        radius_y: None,
        kind: GradientKind::Linear { angle_deg: 180.0 },
        stops: vec![
            GradientStop {
                offset: 0.0,
                color: color_u8(255, 255, 255, 255),
            },
            GradientStop {
                offset: 1.0,
                color: color_u8(0, 0, 0, 255),
            },
        ],
        clip: None,
        transform: paint::TRANSFORM_IDENTITY,
        opacity: 1.0,
        filter_matrix: paint::FILTER_MATRIX_IDENTITY,
        filter_translation: [0.0, 0.0, 0.0, 0.0],
    });
    let img = render(&scene, 100, 100);
    assert!(
        pixel(&img, 50, 4)[0] > pixel(&img, 50, 95)[0],
        "top lighter than bottom"
    );
}

#[test]
fn radial_gradient_center_bright() {
    let mut scene = Scene::new();
    scene.push_rect(RectItem::filled(
        0.0,
        0.0,
        100.0,
        100.0,
        color_u8(0, 0, 0, 255),
    ));
    scene.push_gradient(GradientItem {
        tile: None,
        repeating: false,
        interpolation: Default::default(),
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 100.0,
        radius: [0.0; 4],
        radius_y: None,
        kind: GradientKind::Radial { center: [0.5, 0.5] },
        stops: vec![
            GradientStop {
                offset: 0.0,
                color: color_u8(255, 255, 255, 255),
            },
            GradientStop {
                offset: 1.0,
                color: color_u8(0, 0, 0, 255),
            },
        ],
        clip: None,
        transform: paint::TRANSFORM_IDENTITY,
        opacity: 1.0,
        filter_matrix: paint::FILTER_MATRIX_IDENTITY,
        filter_translation: [0.0, 0.0, 0.0, 0.0],
    });
    let img = render(&scene, 100, 100);
    assert!(pixel(&img, 50, 50)[0] > 200, "center white");
    assert!(
        pixel(&img, 2, 2)[0] < pixel(&img, 50, 50)[0],
        "corner darker than center"
    );
}

#[test]
fn gradient_respects_rounded_radius() {
    let mut scene = Scene::new();
    scene.push_rect(RectItem::filled(
        0.0,
        0.0,
        100.0,
        100.0,
        color_u8(255, 255, 255, 255),
    ));
    scene.push_gradient(GradientItem {
        tile: None,
        repeating: false,
        interpolation: Default::default(),
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 100.0,
        radius: [50.0; 4],
        radius_y: None,
        kind: GradientKind::Linear { angle_deg: 90.0 },
        stops: vec![
            GradientStop {
                offset: 0.0,
                color: color_u8(255, 0, 0, 255),
            },
            GradientStop {
                offset: 1.0,
                color: color_u8(255, 0, 0, 255),
            },
        ],
        clip: None,
        transform: paint::TRANSFORM_IDENTITY,
        opacity: 1.0,
        filter_matrix: paint::FILTER_MATRIX_IDENTITY,
        filter_translation: [0.0, 0.0, 0.0, 0.0],
    });
    let img = render(&scene, 100, 100);
    assert_eq!(pixel(&img, 50, 50), [255, 0, 0, 255], "center painted");
    assert_eq!(
        pixel(&img, 1, 1),
        [255, 255, 255, 255],
        "corner masked by radius"
    );
}

#[test]
fn off_center_ellipse_and_circle_have_distinct_textures() {
    let mut scene = Scene::new();
    let center = [0.25, 0.5];
    let circle = GradientItem {
        tile: None,
        repeating: false,
        interpolation: Default::default(),
        x: 0.0,
        y: 0.0,
        width: 200.0,
        height: 100.0,
        radius: [0.0; 4],
        radius_y: None,
        kind: GradientKind::Radial { center },
        stops: vec![
            GradientStop {
                offset: 0.0,
                color: [1.0; 4],
            },
            GradientStop {
                offset: 1.0,
                color: [0.0, 0.0, 0.0, 1.0],
            },
        ],
        clip: None,
        transform: paint::TRANSFORM_IDENTITY,
        opacity: 1.0,
        filter_matrix: paint::FILTER_MATRIX_IDENTITY,
        filter_translation: [0.0; 4],
    };
    scene.push_gradient(circle.clone());
    scene.push_gradient(GradientItem {
        tile: None,
        repeating: false,
        interpolation: Default::default(),
        y: 100.0,
        kind: GradientKind::Ellipse { center },
        ..circle
    });
    let img = render(&scene, 200, 200);
    // At the bottom edge below the center the circle reaches ~31%
    // of its radius, while the ellipse reaches ~70% on either far side.
    for (x, y, expected) in [
        (50, 99, 175u8),
        (50, 199, 76),
        (199, 150, 75),
        (199, 199, 2),
    ] {
        let actual = pixel(&img, x, y)[0];
        assert!(actual.abs_diff(expected) <= 2, "({x}, {y}): {actual}");
    }
}

#[test]
fn tiled_stripes_conic_and_interpolation_reach_pixels() {
    let mut w = ui::Window::from_html(
        "<style>body{margin:0;background:repeating-linear-gradient(90deg,red 0 5px,blue 5px 10px) 0 0/20px 20px repeat-x,conic-gradient(red 0deg 180deg,blue 180deg 360deg) 0 20px/100px 40px no-repeat,linear-gradient(90deg in srgb-linear,black,white)}</style>",
    );
    w.set_viewport(100., 100.);
    let img = render(w.scene(), 100, 100);
    for x in [2, 12, 22, 92] {
        assert!(pixel(&img, x, 10)[0] > 240);
        assert!(pixel(&img, x + 5, 10)[2] > 240);
    }
    assert!(pixel(&img, 80, 40)[0] > 240);
    assert!(pixel(&img, 20, 40)[2] > 240);
    let mid = pixel(&img, 50, 80)[0];
    assert!((180..=195).contains(&mid), "{mid}");
}

#[test]
fn registered_url_is_positioned_and_clipped_over_the_lower_layer() {
    let mut w = ui::Window::from_html(
        "<style>body{background:url('Logo.png') right center / 20px 10px no-repeat, linear-gradient(blue,blue)}</style>",
    );
    let mut data = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(2, 1, image::Rgba([255, 0, 0, 255]))
        .write_to(&mut data, image::ImageFormat::Png)
        .unwrap();
    w.document().provide_image("Logo.png", data.into_inner());
    w.set_viewport(100., 100.);
    let img = render(w.scene(), 100, 100);
    assert!(pixel(&img, 90, 50)[0] > 240);
    assert!(pixel(&img, 70, 50)[2] > 240);
    assert!(pixel(&img, 90, 40)[2] > 240);
}

#[test]
fn gradient_cache_pressure_preserves_earlier_draws() {
    let mut window =
        ui::Window::from_html("<style>body{margin:0;background:linear-gradient(red,red)}</style>");
    window.set_viewport(16., 16.);
    let background = window.scene().gradients[0].clone();
    let mut scene = Scene::new();
    scene.push_gradient(background.clone());
    // Simulate distinct animation samples crossing the cache limit after
    // the canvas draw has already been queued.
    for angle in 0..256 {
        scene.push_gradient(GradientItem {
            width: 2.,
            height: 2.,
            tile: None,
            kind: GradientKind::Linear {
                angle_deg: angle as f32,
            },
            ..background.clone()
        });
    }
    assert_eq!(pixel(&render(&scene, 16, 16), 8, 8), [255, 0, 0, 255]);
}

#[test]
fn repeating_hard_stops_have_partial_coverage_and_solid_interiors() {
    let mut window = ui::Window::from_html(
        "<style>body{margin:0}div{width:64px;height:64px}
         #a{background:repeating-linear-gradient(120deg,black 0 7px,white 7px 12px)}
         #b{background:repeating-radial-gradient(circle at 30% 75%,black 0 7px,white 7px 12px)}
         #c{background:repeating-conic-gradient(from 15deg,black 0deg 15deg,white 15deg 30deg)}
         </style><div id=a></div><div id=b></div><div id=c></div>",
    );
    window.set_viewport(64., 192.);
    let img = render(window.scene(), 64, 192);
    for top in [0, 64, 128] {
        let mut mixed = 0;
        for y in top..top + 64 {
            for x in 0..64 {
                if (10..245).contains(&pixel(&img, x, y)[0]) {
                    mixed += 1;
                }
            }
        }
        assert!(
            (200..1600).contains(&mixed),
            "row {top}: {mixed} mixed pixels"
        );
    }
}
