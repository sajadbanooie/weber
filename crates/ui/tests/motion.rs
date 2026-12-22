//! Virtual-clock coverage for post-CSS motion and scroll releases.
use std::time::Duration;
use ui::{Easing, NodeId, Window};

fn panel() -> (Window, NodeId) {
    let mut w = Window::from_html(
        r#"<div id="p" style="position:absolute;left:20px;top:20px;width:40px;height:20px;background:red"></div>"#,
    );
    w.advance_time(Duration::ZERO);
    let p = w.document().by_id("p").unwrap();
    w.scene();
    (w, p)
}

fn step(w: &mut Window, ms: u64) {
    w.advance_time(Duration::from_millis(ms));
    w.scene();
}

#[test]
fn interrupt_and_retarget_from_displayed_sample() {
    let (mut w, p) = panel();
    let counts = |w: &mut Window| {
        (
            w.document().style_pass_count(),
            w.document().relayout_count(),
        )
    };
    let initial = counts(&mut w);
    w.motion(p)
        .translate(100., 0.)
        .animate()
        .translate(0., 0.)
        .duration(Duration::from_millis(200))
        .ease(Easing::Linear);
    assert!(w.wants_frame());
    step(&mut w, 100);
    assert_eq!(w.hit_test((75., 25.)), Some(p));
    w.advance_time(Duration::from_millis(20));
    let (x, y) = w.motion(p).translation();
    assert_eq!(x, 50.);
    w.motion(p).translate(x, y);
    assert!(!w.wants_frame());
    w.motion(p).translate(x + 10., y);
    step(&mut w, 200);
    assert_eq!(w.motion(p).translation(), (60., 0.));
    w.motion(p)
        .animate()
        .translate(100., 0.)
        .ease(Easing::Linear);
    step(&mut w, 125);
    assert_eq!(w.motion(p).translation(), (80., 0.));
    w.motion(p).animate().translate(0., 0.).ease(Easing::Linear);
    step(&mut w, 125);
    assert_eq!(w.motion(p).translation(), (40., 0.));
    step(&mut w, 125);
    assert!(!w.wants_frame());
    assert_eq!(w.hit_test((25., 25.)), Some(p));
    assert_eq!(counts(&mut w), initial);
}

#[test]
fn independent_drivers_cancel_clear_and_detach() {
    let (mut w, p) = panel();
    w.motion(p)
        .animate()
        .translate(100., 0.)
        .scale(3.)
        .opacity(0.)
        .ease(Easing::Linear);
    step(&mut w, 125);
    w.motion(p).translate(0., 0.);
    assert!(w.wants_frame());
    assert_eq!(w.scene().rects.last().unwrap().color[3], 0.5);
    w.motion(p).cancel();
    assert!(!w.wants_frame());
    step(&mut w, 300);
    assert_eq!(w.motion(p).scale_factor(), 2.);
    w.motion(p).clear();
    assert_eq!(w.motion(p).scale_factor(), 1.);
    w.motion(p).animate().rotate(90.).duration(Duration::ZERO);
    assert_eq!(w.motion(p).rotation(), 90.);
    assert!(!w.wants_frame());
    w.motion(p).animate().rotate(180.);
    w.document().remove(p);
    assert!(!w.wants_frame());
    step(&mut w, 100);
    assert_eq!(w.motion(p).rotation(), 0.);
}

#[test]
fn pinch_and_rotation_pin_the_content_point_and_move_hits() {
    let (mut w, p) = panel();
    w.motion(p)
        .translate(10., 0.)
        .anchor(40., 30.)
        .scale(2.)
        .rotate(90.);
    let m = w.scene().rects.last().unwrap().transform;
    let map = |x: f32, y: f32| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
    let (x, y) = map(30., 30.);
    assert!((x - 40.).abs() < 0.001 && (y - 30.).abs() < 0.001);
    assert_eq!(w.hit_test((40., 80.)), Some(p));
    assert_ne!(w.hit_test((65., 30.)), Some(p));
    w.motion(p).anchor(40., 80.).scale(0.5);
    assert_eq!(w.hit_test((40., 80.)), Some(p));
    assert_ne!(w.hit_test((40., 30.)), Some(p));
}

#[test]
fn spring_and_momentum_settle_and_scroll_respects_limits() {
    let (mut w, p) = panel();
    w.motion(p).animate().translate(100., 0.).spring();
    step(&mut w, 100);
    assert!((0. ..100.).contains(&w.motion(p).translation().0));
    step(&mut w, 800);
    assert_eq!(w.motion(p).translation().0, 100.);
    assert!(!w.wants_frame());
    w.motion(p).momentum(-500., 0.);
    step(&mut w, 2000);
    assert_eq!(w.motion(p).translation().0, 0.);
    assert!(!w.wants_frame());

    let mut w = Window::from_html(
        r#"<div id="s" style="overflow:auto;height:50px"><div style="height:150px"></div></div>"#,
    );
    w.advance_time(Duration::ZERO);
    w.scene();
    let s = w.document().by_id("s").unwrap();
    let layouts = w.document().relayout_count();
    let events = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = events.clone();
    w.add_event_listener(s, move |_, ev| {
        if matches!(ev.event, ui::Event::Scroll { target } if target == s) {
            count.set(count.get() + 1);
        }
    });
    w.motion(s).scroll_momentum(0., 1000.);
    step(&mut w, 50);
    assert!((1. ..100.).contains(&w.document().scroll_offset(s).1));
    step(&mut w, 200);
    assert_eq!(w.document().scroll_offset(s).1, 100.);
    assert_eq!(events.get(), 2);
    assert!(!w.wants_frame());
    assert_eq!(w.document().relayout_count(), layouts);
    w.motion(s).scroll_momentum(0., -200.);
    w.document().scroll_by(s, 0., -10.);
    assert!(!w.wants_frame());
}
