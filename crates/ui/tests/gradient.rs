//! `background-image` gradients emit paint::GradientItem in order.

use ui::Window;

#[test]
fn linear_gradient_background_emits_gradient_under_border() {
    let mut window = Window::from_html(
        r#"<div id="g">x</div>
        <style>
          #g { width:100px; height:50px;
               background-color: #111111;
               background-image: linear-gradient(to right, red, blue);
               border: 2px solid green; border-radius: 8px; }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene().clone();

    assert_eq!(
        scene.gradients.len(),
        1,
        "one gradient: {:?}",
        scene.gradients
    );
    let g = &scene.gradients[0];
    assert!((g.width - 100.0).abs() < 0.5 && (g.height - 50.0).abs() < 0.5);
    assert_eq!(g.radius, [8.0, 8.0, 8.0, 8.0]);
    assert_eq!(g.stops.len(), 2);

    // The background color rect and border rect still emit.
    assert!(!scene.rects.is_empty());

    // Order: background rect(s) before the gradient, and the
    // border-only rect after it (border paints over the image).
    let order = &scene.order;
    let grad_pos = order
        .iter()
        .position(|(k, _)| *k == paint::ORDER_GRADIENT)
        .unwrap();
    let rect_positions: Vec<usize> = order
        .iter()
        .enumerate()
        .filter(|(_, (k, _))| *k == paint::ORDER_RECT)
        .map(|(i, _)| i)
        .collect();
    assert!(
        rect_positions.iter().any(|&i| i < grad_pos),
        "background before gradient"
    );
    assert!(
        rect_positions.iter().any(|&i| i > grad_pos),
        "border re-painted after gradient"
    );
}

#[test]
fn no_gradient_without_background_image() {
    let mut window =
        Window::from_html(r#"<div style="width:10px;height:10px;background:red"></div>"#);
    window.set_viewport(800.0, 600.0);
    window.pump();
    assert!(window.scene().gradients.is_empty());
}

#[test]
fn radial_gradient_kind_passthrough() {
    let mut window = Window::from_html(
        r#"<div style="width:100px;height:100px;background-image: radial-gradient(circle at 25% 75%, white, black)"></div>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    assert_eq!(scene.gradients.len(), 1);
    assert_eq!(
        scene.gradients[0].kind,
        paint::GradientKind::Radial {
            center: [0.25, 0.75]
        }
    );
}

#[test]
fn filter_color_matrix_propagates_to_scene_rect() {
    let mut window = Window::from_html(
        r#"<div style="width:20px;height:20px;background:red;filter:grayscale(1) brightness(2)"></div>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    let r = scene
        .rects
        .iter()
        .find(|r| (r.width - 20.0).abs() < 0.5 && (r.height - 20.0).abs() < 0.5)
        .expect("background rect");
    assert_ne!(
        r.filter_matrix,
        paint::FILTER_MATRIX_IDENTITY,
        "filter should produce a non-identity matrix"
    );
}

#[test]
fn filter_blur_groups_unexpanded_rect() {
    let mut window = Window::from_html(
        r#"<div style="width:20px;height:20px;background:red;margin:10px;filter:blur(3px)"></div>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    let start = scene
        .order
        .iter()
        .position(|&(kind, _)| kind == ui::paint::ORDER_BLUR_START)
        .unwrap();
    let mask = &scene.rects[scene.order[start].1 as usize];
    assert_eq!(mask.blur, 3.);
    let (kind, index) = scene.order[start + 1];
    assert_eq!(kind, ui::paint::ORDER_RECT);
    let r = &scene.rects[index as usize];
    assert_eq!((r.width, r.height, r.blur), (20., 20., 0.));
    assert_eq!(scene.order[start + 2].0, ui::paint::ORDER_BLUR_END);
}

#[test]
fn filter_propagates_to_gradient_item() {
    let mut window = Window::from_html(
        r#"<div style="width:40px;height:20px;background-image:linear-gradient(red,blue);filter:sepia(1)"></div>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    assert_eq!(scene.gradients.len(), 1);
    assert_ne!(
        scene.gradients[0].filter_matrix,
        paint::FILTER_MATRIX_IDENTITY,
        "gradient should carry the filter matrix"
    );
}

#[test]
fn corner_gradient_uses_final_box_aspect_ratio() {
    for (direction, expected) in [
        ("to right top", 26.565),
        ("to bottom right", 153.435),
        ("to left bottom", 206.565),
        ("to top left", 333.435),
        ("45deg", 45.0),
    ] {
        let mut window = Window::from_html(&format!(
            r#"<div style="width:200px;height:100px;background-image:linear-gradient({direction}, red, blue)"></div>"#
        ));
        window.set_viewport(800.0, 600.0);
        window.pump();
        let paint::GradientKind::Linear { angle_deg } = window.scene().gradients[0].kind else {
            panic!("expected linear gradient for {direction}");
        };
        assert!(
            (angle_deg - expected).abs() < 0.001,
            "{direction}: {angle_deg}"
        );
    }
}

#[test]
fn radial_gradient_defaults_to_ellipse() {
    for prefix in ["", "ellipse, "] {
        let mut window = Window::from_html(&format!(
            r#"<div style="width:200px;height:100px;background:radial-gradient({prefix}white, black)"></div>"#
        ));
        window.set_viewport(800.0, 600.0);
        window.pump();
        assert_eq!(
            window.scene().gradients[0].kind,
            paint::GradientKind::Ellipse { center: [0.5, 0.5] }
        );
    }
}
