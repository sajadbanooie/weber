//! Canvas path geometry and fragment replay in CSS pixels.
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use ui::{Canvas2d, Window};

const RED: [f32; 4] = [1., 0., 0., 1.];

fn draw(painter: impl FnMut(&mut Canvas2d) + 'static) -> paint::Scene {
    let mut window = Window::from_html(
        r#"<canvas id="c" width="100" height="80" style="display:block;margin:20px"></canvas>"#,
    );
    window.pump();
    let node = window.document().by_id("c").unwrap();
    window.document().provide_image("sample", vec![42]);
    window.document().set_canvas_painter(node, painter);
    window.pump();
    window.scene().clone()
}

fn alpha(item: &paint::ImageItem, x: i32, y: i32) -> u8 {
    let [ox, oy, ..] = item.clip.unwrap();
    let x = x - (item.x - ox).round() as i32;
    let y = y - (item.y - oy).round() as i32;
    let img = image::load_from_memory(&item.bytes).unwrap().into_rgba8();
    img.get_pixel_checked(x as u32, y as u32)
        .map_or(0, |p| p[3])
}

#[test]
fn subpaths_keep_the_transform_at_construction_and_survive_paint() {
    let scene = draw(|ctx| {
        ctx.save();
        ctx.translate(10., 10.);
        ctx.scale(2., 2.);
        ctx.rect(0., 0., 20., 20.);
        ctx.restore();
        ctx.rect(30., 20., -10., 10.);
        ctx.fill(RED);
        ctx.stroke(RED, 4.);
        ctx.begin_path();
        ctx.fill(RED);
    });
    assert_eq!(scene.images.len(), 2);
    let fill = &scene.images[0];
    assert_eq!(alpha(fill, 15, 15), 255);
    assert_eq!(alpha(fill, 25, 25), 0);
    assert_eq!(alpha(fill, 49, 49), 255);
    assert_eq!(alpha(&scene.images[1], 9, 20), 255);
    assert_eq!(alpha(&scene.images[1], 15, 15), 0);
}

#[test]
fn arcs_respect_direction_and_full_turns() {
    let scene = draw(|ctx| {
        for ccw in [false, true] {
            ctx.begin_path();
            ctx.arc(30., 30., 20., 0., PI, ccw);
            ctx.fill(RED);
        }
        ctx.begin_path();
        ctx.ellipse(30., 30., 20., 8., FRAC_PI_2, 0., 2. * TAU, false);
        ctx.fill(RED);
    });
    assert_eq!(alpha(&scene.images[0], 30, 40), 255);
    assert_eq!(alpha(&scene.images[0], 30, 20), 0);
    assert_eq!(alpha(&scene.images[1], 30, 20), 255);
    assert_eq!(alpha(&scene.images[2], 30, 45), 255);
    assert_eq!(alpha(&scene.images[2], 45, 30), 0);
}

#[test]
fn curves_and_tangent_arc_follow_their_controls() {
    let scene = draw(|ctx| {
        ctx.move_to(0., 30.);
        ctx.quadratic_curve_to(20., -10., 40., 30.);
        ctx.bezier_curve_to(40., 70., 0., 70., 0., 30.);
        ctx.close_path();
        ctx.fill(RED);
        ctx.begin_path();
        ctx.line_to(10., 10.);
        ctx.arc_to(50., 10., 50., 50., 20.);
        ctx.scale(1., 2.);
        ctx.stroke(RED, 4.);
    });
    assert_eq!(alpha(&scene.images[0], 20, 12), 255);
    assert_eq!(alpha(&scene.images[0], 20, 57), 255);
    assert_eq!(alpha(&scene.images[1], 20, 7), 255);
    assert_eq!(alpha(&scene.images[1], 44, 16), 255);
    assert_eq!(alpha(&scene.images[1], 49, 10), 0);
}

#[test]
fn replay_preserves_order_and_rotates_around_the_canvas_origin() {
    let scene = draw(|ctx| {
        ctx.translate(20., 10.);
        ctx.rotate(FRAC_PI_2);
        ctx.draw_image("sample", 3., 4., 5., 6.);
        ctx.fill_rect(3., 4., 5., 6., RED);
        ctx.fill_text(3., 4., "test", 12., RED);
        ctx.reset_transform();
        ctx.restore();
        assert_eq!(ctx.get_transform(), paint::TRANSFORM_IDENTITY);
        ctx.rect(95., 75., 50., 50.);
        ctx.fill(RED);
    });
    let img = &scene.images[0];
    assert_eq!(&**img.bytes, &[42]);
    let [ox, oy, ..] = img.clip.unwrap();
    let (x, y) = ui::style::transform_point(img.transform, img.x, img.y);
    assert!((x - ox - 16.).abs() < 0.001 && (y - oy - 13.).abs() < 0.001);
    assert_eq!(scene.texts[0].transform, img.transform);
    assert_eq!(
        scene
            .rects
            .iter()
            .find(|r| r.color == RED)
            .unwrap()
            .transform,
        img.transform
    );
    let kinds: Vec<_> = scene.order.iter().map(|o| o.0).collect();
    assert!(kinds.ends_with(&[
        paint::ORDER_IMAGE,
        paint::ORDER_RECT,
        paint::ORDER_TEXT,
        paint::ORDER_IMAGE
    ]));
    assert_eq!((scene.images[1].width, scene.images[1].height), (5., 5.));
}

#[test]
fn component_applies_css_after_local_transform_to_paths_and_rects() {
    struct Badge;
    impl ui::Component for Badge {
        fn paint(&self, ctx: &mut Canvas2d, _: f32, _: f32) -> bool {
            ctx.set_transform(1., 0., 0., 1., 5., 7.);
            ctx.fill_rect(0., 0., 8., 8., RED);
            ctx.rect(0., 0., 8., 8.);
            ctx.fill(RED);
            true
        }
    }
    let mut window = Window::from_html(
        r#"<my-badge style="display:block;width:40px;height:40px;transform:scale(2);transform-origin:0 0"></my-badge>"#,
    );
    window.register_component("my-badge", |_, _| Box::new(Badge));
    window.pump();
    let scene = window.scene();
    let rect = scene.rects.iter().find(|r| r.color == RED).unwrap();
    let path = &scene.images[0];
    let [ox, oy, ..] = path.clip.unwrap();
    let expected = (ox + 10., oy + 14.);
    assert_eq!(
        ui::style::transform_point(rect.transform, rect.x, rect.y),
        expected
    );
    assert_eq!(
        ui::style::transform_point(path.transform, path.x, path.y),
        expected
    );
}
