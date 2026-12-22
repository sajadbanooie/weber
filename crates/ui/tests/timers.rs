//! Task scheduling: setTimeout/setInterval/clearTimer,
//! requestAnimationFrame, queueMicrotask — the HTML event loop in
//! Rust shape. Virtual time via `advance_time` keeps these
//! deterministic.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use ui::Window;

const MS: Duration = Duration::from_millis(1);

fn log_window() -> (Window, Rc<RefCell<Vec<String>>>) {
    let window = Window::from_html("<p>timers</p>");
    (window, Rc::new(RefCell::new(Vec::new())))
}

fn push(log: &Rc<RefCell<Vec<String>>>, s: &str) -> impl FnMut(&mut Window) + 'static {
    let log = log.clone();
    let s = s.to_string();
    move |_| log.borrow_mut().push(s.clone())
}

#[test]
fn timeout_fires_at_its_deadline_not_before() {
    let (mut window, log) = log_window();
    window.set_timeout(push(&log, "fired"), 100 * MS);
    window.advance_time(50 * MS);
    window.pump();
    assert!(log.borrow().is_empty(), "not before the deadline");
    window.advance_time(50 * MS);
    window.pump();
    assert_eq!(&*log.borrow(), &["fired".to_string()]);
}

#[test]
fn timers_fire_in_deadline_order() {
    let (mut window, log) = log_window();
    window.set_timeout(push(&log, "late"), 200 * MS);
    window.set_timeout(push(&log, "early"), 100 * MS);
    window.advance_time(300 * MS);
    window.pump();
    assert_eq!(&*log.borrow(), &["early".to_string(), "late".to_string()]);
}

#[test]
fn interval_repeats_and_clear_stops_it() {
    let (mut window, log) = log_window();
    let id = window.set_interval(push(&log, "tick"), 100 * MS);
    window.advance_time(100 * MS);
    window.pump();
    window.advance_time(100 * MS);
    window.pump();
    assert_eq!(&*log.borrow(), &["tick".to_string(), "tick".to_string()]);
    window.clear_timer(id);
    window.advance_time(500 * MS);
    window.pump();
    assert_eq!(log.borrow().len(), 2, "cleared: no more ticks");
}

#[test]
fn clear_timeout_prevents_firing() {
    let (mut window, log) = log_window();
    let id = window.set_timeout(push(&log, "nope"), 10 * MS);
    window.clear_timer(id);
    window.advance_time(100 * MS);
    window.pump();
    assert!(log.borrow().is_empty());
}

#[test]
fn a_timeout_set_from_a_timer_runs_later_not_synchronously() {
    let (mut window, log) = log_window();
    let log2 = log.clone();
    window.set_timeout(
        move |w| {
            log2.borrow_mut().push("outer".to_string());
            w.set_timeout(push(&log2, "inner"), Duration::ZERO);
        },
        Duration::ZERO,
    );
    window.pump();
    // The inner zero-delay timer fires in the same pump's fixed
    // point, AFTER the outer — never synchronously.
    assert_eq!(&*log.borrow(), &["outer".to_string(), "inner".to_string()]);
}

#[test]
fn deeply_nested_timeouts_clamp_to_4ms() {
    // HTML spec: after five levels of nesting, the minimum delay is
    // 4ms.
    let (mut window, log) = log_window();
    fn nest(w: &mut Window, depth: u32, log: Rc<RefCell<Vec<String>>>) {
        w.set_timeout(
            move |w| {
                log.borrow_mut().push(format!("depth {depth}"));
                nest(w, depth + 1, log.clone());
            },
            Duration::ZERO,
        );
    }
    let log0 = log.clone();
    window.set_timeout(move |w| nest(w, 1, log0.clone()), Duration::ZERO);
    for _ in 0..10 {
        window.pump();
        window.advance_time(MS);
    }
    let fired = log.borrow().len();
    assert!(fired >= 5, "chain runs: {fired}");
    assert!(
        fired < 9,
        "clamped to 4ms past depth 5, one per 1ms step: {fired}"
    );
}

#[test]
fn microtasks_run_before_the_next_task() {
    let (mut window, log) = log_window();
    window.set_timeout(push(&log, "timer"), Duration::ZERO);
    window.queue_microtask(push(&log, "microtask"));
    window.pump();
    assert_eq!(
        &*log.borrow(),
        &["microtask".to_string(), "timer".to_string()]
    );
}

#[test]
fn raf_runs_before_the_frame_with_a_timestamp() {
    let (mut window, log) = log_window();
    {
        let log = log.clone();
        window.request_animation_frame(move |_w, ts| {
            log.borrow_mut()
                .push(format!("frame at {}ms", ts.as_millis()));
        });
    }
    window.advance_time(16 * MS);
    window.scene();
    assert_eq!(&*log.borrow(), &["frame at 16ms".to_string()]);
    // One-shot: the next frame without a new RAF paints nothing.
    window.advance_time(16 * MS);
    window.scene();
    assert_eq!(log.borrow().len(), 1, "RAF does not repeat");
}

#[test]
fn raf_registered_during_raf_runs_next_frame() {
    let (mut window, log) = log_window();
    let log2 = log.clone();
    window.request_animation_frame(move |w, _ts| {
        log2.borrow_mut().push("first".to_string());
        let log3 = log2.clone();
        w.request_animation_frame(move |_w, _ts| {
            log3.borrow_mut().push("second".to_string());
        });
    });
    window.scene();
    assert_eq!(&*log.borrow(), &["first".to_string()]);
    window.scene();
    assert_eq!(&*log.borrow(), &["first".to_string(), "second".to_string()]);
}

#[test]
fn timers_can_dispatch_events() {
    let mut window = Window::from_html("<div id=\"t\"></div>");
    let hits = Rc::new(RefCell::new(0u32));
    {
        let hits = hits.clone();
        let div = window.document().by_id("t").unwrap();
        window.add_event_listener(div, move |_w, ev| {
            if matches!(&ev.event, ui::Event::Click(_)) {
                *hits.borrow_mut() += 1;
            }
        });
    }
    window.set_timeout(
        move |w| {
            let t = w.document().by_id("t").unwrap();
            w.dispatch(ui::Event::Click(ui::MouseData {
                target: Some(t),
                x: 0.0,
                y: 0.0,
                button: ui::MouseButton::Left,
                buttons: 0,
                modifiers: ui::Modifiers::NONE,
                detail: 1,
                related_target: None,
            }));
        },
        10 * MS,
    );
    window.advance_time(20 * MS);
    window.pump();
    assert_eq!(*hits.borrow(), 1, "the timer's click was delivered");
}

#[test]
fn next_deadline_is_none_under_virtual_time() {
    let (mut window, _log) = log_window();
    window.set_timeout(push(&_log, "x"), 100 * MS);
    window.advance_time(MS); // switch to virtual time
    assert!(window.next_deadline().is_none());
}
