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
