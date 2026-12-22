use ui::Window;

#[test]
#[ignore = "release drag timing"]
fn drag_timing() {
    let html = format!(
        "<style>#panel {{width:400px}} .row {{height:18px;background:red}}</style><div id=panel>{}</div>",
        "<div class=row>Panel row</div>".repeat(300)
    );
    let mut w = Window::from_html(&html);
    let panel = w.document().by_id("panel").unwrap();
    w.visual(panel).translate(1., 1.);
    w.scene();
    let mut samples = Vec::new();
    for i in 0..1000 {
        let start = std::time::Instant::now();
        w.visual(panel).translate(2. + (i % 200) as f32, 1.);
        std::hint::black_box(w.scene());
        samples.push(start.elapsed());
    }
    samples.sort();
    eprintln!("drag median {:?}, p95 {:?}", samples[500], samples[950]);
}

#[test]
fn translation_reuses_storage_and_coalesces_under_a_transformed_parent() {
    let mut w = Window::from_html(
        "<style>body{margin:0;transform:scale(2);transform-origin:0 0}
        #panel{width:40px;height:20px;background:red}</style><div id=panel></div>",
    );
    let panel = w.document().by_id("panel").unwrap();
    w.visual(panel).translate(1., 1.);
    let storage = w.scene().rects.as_ptr();
    let builds = w.document().scene_build_count();
    for x in 2..100 {
        w.visual(panel).translate(x as f32, 2.);
    }
    assert_eq!(w.hit_test((200., 6.)), Some(panel));
    assert_eq!(w.document().scene_reused_item_count(), 0);
    let scene = w.scene();
    assert_eq!(scene.rects.as_ptr(), storage);
    assert!(
        scene
            .rects
            .iter()
            .any(|r| r.transform == [2., 0., 0., 2., 198., 4.])
    );
    assert_eq!(w.document().scene_build_count(), builds);
    assert_eq!(w.document().scene_reused_item_count(), 1);
    w.visual(panel).translate(15., 3.);
    w.document().remove(panel);
    w.scene();
    assert_eq!(w.document().scene_build_count(), builds + 1);
    assert_eq!(w.document().scene_reused_item_count(), 1);
}

#[test]
fn unsafe_contexts_rebuild() {
    for css in [
        "overflow:hidden",
        "filter:blur(1px)",
        "transform:rotate(5deg)",
        "position:relative;z-index:-1",
    ] {
        let mut w = Window::from_html(&format!(
            "<div id=panel style='width:20px;height:10px;background:red;{css}'></div>"
        ));
        let panel = w.document().by_id("panel").unwrap();
        for x in [1., 2.] {
            w.visual(panel).translate(x, 1.);
            w.scene();
        }
        assert_eq!(w.document().scene_reused_item_count(), 0, "{css}");
        assert_eq!(w.document().scene_build_count(), 2, "{css}");
    }
}

#[test]
fn resource_and_custom_paint_changes_cancel_pending_reuse() {
    let mut w = Window::from_html(
        "<div id=panel style='background:red;height:30px'></div><canvas id=c></canvas>",
    );
    let panel = w.document().by_id("panel").unwrap();
    let canvas = w.document().by_id("c").unwrap();
    w.visual(panel).translate(1., 2.);
    w.scene();
    w.visual(panel).translate(2., 2.);
    w.document().provide_font("new", vec![]);
    w.scene();
    let paints = std::rc::Rc::new(std::cell::Cell::new(0));
    let calls = paints.clone();
    w.document()
        .set_canvas_painter(canvas, move |_| calls.set(calls.get() + 1));
    for x in [3., 4.] {
        w.visual(panel).translate(x, 2.);
        w.scene();
    }
    assert_eq!(paints.get(), 2);
    assert_eq!(w.document().scene_reused_item_count(), 0);
}

#[test]
#[ignore = "release zoom timing"]
fn zoom_timing() {
    let mut w = Window::from_html(&format!(
        "<div id=panel>{}</div>",
        "<div style='background:red'>row</div>".repeat(300)
    ));
    let panel = w.document().by_id("panel").unwrap();
    w.scene();
    let mut times = Vec::new();
    for i in 0..520 {
        let start = std::time::Instant::now();
        w.motion(panel)
            .scale(1.1 + (i % 100) as f32 * 0.001)
            .rotate(i as f32);
        std::hint::black_box(w.scene());
        if i >= 20 {
            times.push(start.elapsed());
        }
    }
    times.sort();
    eprintln!("zoom p95 {:?}", times[475]);
}

#[test]
fn anchored_zoom_and_rotation_reuse_until_transform_clears() {
    let mut w = Window::from_html("<div id=p style='width:80px;height:40px;background:red'></div>");
    let p = w.document().by_id("p").unwrap();
    w.motion(p).anchor(20., 20.).scale(1.2);
    w.scene();
    let builds = w.document().scene_build_count();
    w.motion(p).scale(1.5).rotate(30.);
    assert_eq!(w.hit_test((20., 20.)), Some(p));
    w.scene();
    assert_eq!(w.document().scene_build_count(), builds);
    assert!(w.document().scene_reused_item_count() > 0);
    w.motion(p).rotate(0.).scale(1.);
    w.scene();
    assert_eq!(w.document().scene_build_count(), builds + 1);
}
