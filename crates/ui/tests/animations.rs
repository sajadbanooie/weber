//! CSS transitions and keyframe animations: driven by the document
//! clock (virtual time via `advance_time`).

use ui::Window;

fn box_width(window: &mut Window, id: &str) -> f32 {
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    fn find(lb: &ui::layout::LayoutBox, node: ui::dom::NodeId) -> Option<ui::layout::LayoutBox> {
        if lb.node == Some(node) {
            return Some(lb.clone());
        }
        lb.children.iter().find_map(|c| find(c, node))
    }
    let n = window.document().by_id(id).unwrap();
    find(&layout, n).unwrap().width
}

#[test]
fn a_width_transition_interpolates_over_its_duration() {
    let mut window = Window::from_html(
        r#"<div id="d"></div>
        <style>
          #d { width: 100px; height: 20px; transition: width 1s linear; }
          #d.on { width: 200px; }
        </style>"#,
    );
    window.pump();
    window.scene(); // settle: natural styles, no transition yet
    assert_eq!(box_width(&mut window, "d"), 100.0);

    let d = window.document().by_id("d").unwrap();
    window.document().add_class(d, "on");
    window.pump();
    window.scene(); // transition starts now (t=0): still at the old value
    assert_eq!(
        box_width(&mut window, "d"),
        100.0,
        "starts from the old value"
    );

    window.advance_time(std::time::Duration::from_millis(500));
    window.scene();
    let mid = box_width(&mut window, "d");
    assert!((mid - 150.0).abs() < 2.0, "halfway: {mid}");

    window.advance_time(std::time::Duration::from_millis(600));
    window.scene();
    assert_eq!(box_width(&mut window, "d"), 200.0, "finished at the target");
    assert!(!window.wants_frame(), "done animating");
}

#[test]
fn an_opacity_transition_fades_the_scene_alpha() {
    let mut window = Window::from_html(
        r#"<div id="d"></div>
        <style>
          #d { width: 50px; height: 50px; background: red; opacity: 1; transition: opacity 1s linear; }
          #d.dim { opacity: 0; }
        </style>"#,
    );
    window.pump();
    window.scene();
    let d = window.document().by_id("d").unwrap();
    window.document().add_class(d, "dim");
    window.pump();
    window.scene();
    let layouts = window.document().relayout_count();
    let alpha = |window: &mut Window| {
        window
            .scene()
            .rects
            .iter()
            .find(|r| r.color[0] == 1.0 && r.color[1] == 0.0)
            .unwrap()
            .color[3]
    };
    window.advance_time(std::time::Duration::from_millis(500));
    let a = alpha(&mut window);
    assert!((a - 0.5).abs() < 0.05, "half-faded: {a}");
    window.advance_time(std::time::Duration::from_millis(600));
    assert_eq!(alpha(&mut window), 0.0, "faded out");
    assert_eq!(window.document().relayout_count(), layouts);
}

#[test]
fn keyframes_spin_a_transform() {
    let mut window = Window::from_html(
        r#"<div id="d"></div>
        <style>
          @keyframes spin { from { transform: rotate(0deg); } to { transform: rotate(180deg); } }
          #d { margin: 50px; width: 50px; height: 50px; background: red; animation: spin 2s linear infinite; }
        </style>"#,
    );
    window.pump();
    window.scene(); // t=0: rotate(0)
    let xf_at = |window: &mut Window| {
        window.scene();
        window
            .scene()
            .rects
            .iter()
            .find(|r| r.color[0] == 1.0 && r.color[1] == 0.0)
            .unwrap()
            .transform
    };
    let at = |m: [f32; 6]| (m[1], m[2]); // (sin, -sin) of the rotation
    let _ = at(xf_at(&mut window));

    window.advance_time(std::time::Duration::from_millis(1000));
    let m = xf_at(&mut window);
    assert!(
        (m[1] - 1.0).abs() < 0.02 && (m[2] + 1.0).abs() < 0.02,
        "90° at halfway: {m:?}"
    );

    // Infinite: still animating past the duration.
    window.advance_time(std::time::Duration::from_millis(1500));
    let m = xf_at(&mut window);
    assert!((m[1] - 0.7071).abs() < 0.05, "keeps spinning: {m:?}");
    assert!(
        window.wants_frame(),
        "infinite animation keeps frames coming"
    );
}

#[test]
fn keyframes_finish_and_fill() {
    let mut window = Window::from_html(
        r#"<div id="d"></div>
        <style>
          @keyframes grow { from { width: 50px } to { width: 150px } }
          #d { height: 20px; width: 300px; animation: grow 1s linear; animation-fill-mode: forwards; }
        </style>"#,
    );
    window.pump();
    window.scene();
    assert_eq!(box_width(&mut window, "d"), 50.0, "starts at 'from'");
    window.advance_time(std::time::Duration::from_millis(1200));
    window.scene();
    assert_eq!(
        box_width(&mut window, "d"),
        150.0,
        "fill forwards holds the end"
    );
    window.advance_time(std::time::Duration::from_secs(2));
    window.scene();
    assert_eq!(
        box_width(&mut window, "d"),
        150.0,
        "no restart after finishing"
    );
}

fn assert_width_near(window: &mut Window, expected: f32) {
    let width = box_width(window, "d");
    assert!(
        (width - expected).abs() < 2.0,
        "expected {expected}, got {width}"
    );
}

#[test]
fn alternate_reverse_uses_directed_fill_and_fractional_iterations() {
    let mut window = Window::from_html(
        r#"<div id="d"></div>
        <style>
          @keyframes grow { from { width: 40px } to { width: 120px } }
          #d { width: 200px; animation: grow 1s linear 500ms 2.25 alternate-reverse both; }
        </style>"#,
    );
    let ms = |ms| std::time::Duration::from_millis(ms);
    window.pump();
    window.scene();
    assert_eq!(box_width(&mut window, "d"), 120.0, "backwards fill");

    window.advance_time(ms(750));
    window.scene();
    assert_width_near(&mut window, 100.0);

    window.advance_time(ms(1000));
    window.scene();
    assert_width_near(&mut window, 60.0);

    window.advance_time(ms(1250));
    window.scene();
    assert_eq!(
        box_width(&mut window, "d"),
        100.0,
        "fractional final iteration"
    );
    assert!(!window.wants_frame(), "forwards fill needs no new frames");
}

#[test]
fn animation_pause_and_resume_preserve_the_current_time() {
    let mut window = Window::from_html(
        r#"<div id="d"></div>
        <style>
          @keyframes grow { from { width: 40px } to { width: 120px } }
          #d { width: 200px; animation: grow 1s linear; }
          #d.paused { animation-play-state: paused; }
        </style>"#,
    );
    let ms = |ms| std::time::Duration::from_millis(ms);
    window.pump();
    window.scene();
    window.advance_time(ms(250));
    window.scene();
    assert_width_near(&mut window, 60.0);

    let d = window.document().by_id("d").unwrap();
    window.document().add_class(d, "paused");
    window.scene();
    assert!(
        !window.wants_frame(),
        "paused animation needs no new frames"
    );

    window.advance_time(ms(2000));
    window.scene();
    assert_width_near(&mut window, 60.0);

    window.document().remove_class(d, "paused");
    window.scene();
    assert_width_near(&mut window, 60.0);
    window.advance_time(ms(250));
    window.scene();
    assert_width_near(&mut window, 80.0);

    window.advance_time(ms(500));
    window.scene();
    assert_eq!(box_width(&mut window, "d"), 200.0, "no forwards fill");
}

#[test]
fn keyframe_timing_applies_to_the_following_segment() {
    let mut window = Window::from_html(
        r#"<div id="d"></div>
        <style>
          @keyframes grow {
            0% { width: 40px; animation-timing-function: linear; }
            50% { width: 120px; animation-timing-function: linear; }
          }
          #d { width: 200px; animation: grow 1s ease-in; }
        </style>"#,
    );
    window.pump();
    window.scene();
    window.advance_time(std::time::Duration::from_millis(250));
    window.scene();
    assert_width_near(&mut window, 80.0);

    window.advance_time(std::time::Duration::from_millis(500));
    window.scene();
    assert_width_near(&mut window, 160.0);
}
