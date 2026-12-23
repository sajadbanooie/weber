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

#[test]
fn body_layers_propagate_once_and_resize() {
    let mut w = Window::from_html(
        "<style>body{margin:30px;background:conic-gradient(from 90deg at 20% 30% in oklab,red 0deg 90deg,blue 90deg 360deg) center/50% 40px no-repeat, repeating-linear-gradient(to right,red 0 10px, blue 10px 20px) green}</style>",
    );
    for width in [200., 400.] {
        w.set_viewport(width, 100.);
        let s = w.scene();
        assert_eq!(s.gradients.len(), 2);
        assert_eq!(s.rects.len(), 1);
        let (back, front) = (&s.gradients[0], &s.gradients[1]);
        assert_eq!((back.width, back.height), (width, 100.));
        assert!(back.repeating);
        assert_eq!(back.stops.len(), 4);
        assert!((back.stops[1].offset - 10. / width).abs() < 0.0001);
        assert_eq!(
            front.kind,
            paint::GradientKind::Conic {
                angle_deg: 90.,
                center: [0.2, 0.3]
            }
        );
        assert_eq!(front.interpolation, paint::Interpolation::Oklab);
        let tile = front.tile.unwrap();
        assert_eq!(tile.size, [width / 2., 40.]);
        assert_eq!(tile.offset, [width / 4., 30.]);
        assert_eq!(tile.stride, [0.; 2]);
    }
}

#[test]
fn registered_background_uses_intrinsic_ratio_and_content_clip() {
    let mut w = Window::from_html(
        "<div style='width:120px;height:80px;padding:8px;border:2px solid red;background-image:url(Logo.png),linear-gradient(red,blue);background-origin:padding-box;background-clip:content-box;background-position:right bottom;background-size:40px auto;background-repeat:repeat-x'></div>",
    );
    let mut data = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(4, 2)
        .write_to(&mut data, image::ImageFormat::Png)
        .unwrap();
    w.document().provide_image("Logo.png", data.into_inner());
    let s = w.scene();
    let img = &s.images[0];
    assert_eq!((img.width, img.height), (100., 60.));
    let tile = img.tile.unwrap();
    assert_eq!(tile.size, [40., 20.]);
    assert_eq!(tile.offset, [68., 48.]);
    assert_eq!(tile.stride, [40., 0.]);
    assert_eq!(s.gradients[0].tile.unwrap().size, [40., 76.]);
    assert_eq!(s.order[0].0, paint::ORDER_GRADIENT);
    assert_eq!(s.order[1].0, paint::ORDER_IMAGE);
}

#[test]
fn gradient_keyframes_and_transitions_interpolate() {
    for css in [
        "#d {animation:spin 1s linear forwards} @keyframes spin{from{background:linear-gradient(0deg,red,blue)}to{background:linear-gradient(180deg,blue,red)}}",
        "#d{background:linear-gradient(0deg,red,blue);transition:background-image 1s linear} #d.on{background:linear-gradient(180deg,blue,red)}",
    ] {
        let mut w = Window::from_html(&format!(
            "<div id=d style='height:40px'></div><style>{css}</style>"
        ));
        w.advance_time(std::time::Duration::ZERO);
        w.pump();
        w.scene();
        let d = w.document().by_id("d").unwrap();
        w.document().add_class(d, "on");
        w.pump();
        w.scene();
        w.advance_time(std::time::Duration::from_millis(500));
        let g = &w.scene().gradients[0];
        assert_eq!(g.kind, paint::GradientKind::Linear { angle_deg: 90. });
        assert!((g.stops[0].color[0] - 0.5).abs() < 0.01);
    }
}

#[test]
fn attachment_distinguishes_viewport_box_and_scrolling_content() {
    let mut w = Window::from_html(
        "<div id=d style='margin:10px;width:100px;height:60px;overflow:scroll;background-image:linear-gradient(red,blue),linear-gradient(red,blue),linear-gradient(red,blue);background-attachment:fixed,scroll,local'><div style='height:200px'></div></div>",
    );
    w.set_viewport(300., 200.);
    w.scene();
    let d = w.document().by_id("d").unwrap();
    w.document().scroll_by(d, 0., 20.);
    let g = &w.scene().gradients;
    assert_eq!(g[0].tile.unwrap().offset[1], -20.);
    assert_eq!(g[1].tile.unwrap().offset, [0.; 2]);
    assert_eq!(g[2].tile.unwrap().size, [300., 200.]);
    assert_eq!(g[2].tile.unwrap().offset, [-g[2].x, -g[2].y]);
}

#[test]
fn moving_gradient_interpolates_remaining_space() {
    let mut w = Window::from_html(
        "<style>div{width:100px;height:40px;background:linear-gradient(red,blue) 0% 0% / 200% 100%;animation:slide 1s linear forwards}@keyframes slide{to{background-position:100% 0%}}</style><div></div>",
    );
    w.advance_time(std::time::Duration::ZERO);
    w.pump();
    w.scene();
    w.advance_time(std::time::Duration::from_millis(500));
    assert_eq!(w.scene().gradients[0].tile.unwrap().offset, [-50., 0.]);
}
