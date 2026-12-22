//! Set 5: `<details>` toggling (click/keyboard, `open` attribute,
//! `toggle` event) and `<dialog>` (open/close, Escape, `cancel`/`close`).

use std::cell::RefCell;
use std::rc::Rc;

use ui::{Event, Window};
use widgets::{register_details, register_dialog};

fn click(window: &mut Window, target: ui::dom::NodeId) {
    window.dispatch(Event::Click(ui::MouseData {
        target: Some(target),
        x: 0.0,
        y: 0.0,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
    window.pump(); // custom events emitted mid-pump land next pump
}

fn key(window: &mut Window, target: ui::dom::NodeId, k: &str) {
    window.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(target),
        key: k.into(),
        code: String::new(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers::NONE,
        repeat: false,
    }));
    window.pump();
    window.pump();
}

fn find_box(lb: &ui::layout::LayoutBox, node: ui::dom::NodeId) -> Option<ui::layout::LayoutBox> {
    if lb.node == Some(node) {
        return Some(lb.clone());
    }
    lb.children.iter().find_map(|c| find_box(c, node))
}

fn mouse(buttons: u16, target: ui::dom::NodeId, f: impl Fn(ui::MouseData) -> Event) -> Event {
    f(ui::MouseData {
        target: Some(target),
        x: 0.0,
        y: 0.0,
        button: ui::MouseButton::Left,
        buttons,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    })
}

fn customs(window: &mut Window) -> Rc<RefCell<Vec<String>>> {
    let log = Rc::new(RefCell::new(Vec::new()));
    let log2 = log.clone();
    let root = window.document().root();
    window.add_event_listener(root, move |_w, ev| {
        if let Event::Custom { name, .. } = &ev.event {
            log2.borrow_mut().push(name.clone());
        }
    });
    log
}

// ---- details ---------------------------------------------------------------

fn details_fixture() -> (Window, ui::dom::NodeId) {
    let mut window = Window::from_html(
        r#"<details id="d"><summary>more info</summary><p>hidden body</p></details>"#,
    );
    register_details(&mut window);
    window.pump();
    window.scene();
    let host = window.document().by_id("d").unwrap();
    (window, host)
}

/// The content wrapper's style, read from the shadow tree.
fn content_style(window: &mut Window, host: ui::dom::NodeId) -> String {
    let doc = window.document();
    let shadow = doc.dom().shadow_root(host).unwrap();
    let content = doc.dom().children(shadow)[1];
    doc.dom()
        .element(content)
        .and_then(|el| el.attr("style"))
        .unwrap_or("")
        .to_string()
}

fn is_open(window: &mut Window, host: ui::dom::NodeId) -> bool {
    window
        .document()
        .dom()
        .element(host)
        .and_then(|el| el.attr("open"))
        .is_some_and(|v| v != "false")
}

#[test]
fn details_click_summary_toggles_open_and_content() {
    let (mut window, host) = details_fixture();
    let log = customs(&mut window);
    let summary = window.document().query_selector("summary").unwrap();

    assert!(!is_open(&mut window, host));
    assert!(
        content_style(&mut window, host).contains("none"),
        "closed: content hidden"
    );

    click(&mut window, host); // on the host itself: no toggle
    assert!(
        !is_open(&mut window, host),
        "click outside the summary does not toggle"
    );

    click(&mut window, summary);
    assert!(is_open(&mut window, host), "open attribute set");
    assert!(
        content_style(&mut window, host).contains("block"),
        "open: content shown"
    );
    assert_eq!(
        &*log.borrow(),
        &["toggle".to_string()],
        "toggle event fired"
    );

    click(&mut window, summary);
    assert!(!is_open(&mut window, host), "second click closes");
    assert_eq!(log.borrow().len(), 2, "toggle fired again");
}

#[test]
fn details_keyboard_toggle_and_no_summary_fallback() {
    let (mut window, host) = details_fixture();
    let summary = window.document().query_selector("summary").unwrap();
    assert!(window.focus(summary), "summary is natively focusable");
    window.pump();
    key(&mut window, summary, " ");
    assert!(is_open(&mut window, host), "Space toggles");

    // Without a <summary>, the slot's fallback text renders and still toggles.
    let mut window = Window::from_html(r#"<details id="d2"><p>body</p></details>"#);
    register_details(&mut window);
    window.pump();
    let host = window.document().by_id("d2").unwrap();
    let slot = {
        let doc = window.document();
        let shadow = doc.dom().shadow_root(host).unwrap();
        doc.dom().children(shadow)[0]
    };
    let fallback = window.document().dom().children(slot)[0];
    let text = window.document().dom().text(fallback).unwrap_or("");
    assert_eq!(text, "Details");
    click(&mut window, slot); // clicking the fallback targets the slot
    assert!(is_open(&mut window, host), "fallback label toggles too");
}

// ---- dialog ----------------------------------------------------------------

fn dialog_fixture() -> (Window, ui::dom::NodeId) {
    let mut window = Window::from_html(
        r#"<style>body { margin: 0 }</style><dialog id="dlg"><p>dialog body</p></dialog>"#,
    );
    register_dialog(&mut window);
    window.pump();
    window.scene();
    let host = window.document().by_id("dlg").unwrap();
    (window, host)
}

fn dialog_box(window: &mut Window, host: ui::NodeId) -> Option<&ui::layout::LayoutBox> {
    fn find(lb: &ui::layout::LayoutBox, host: ui::NodeId) -> Option<&ui::layout::LayoutBox> {
        if lb.node == Some(host) {
            return Some(lb);
        }
        lb.children.iter().find_map(|child| find(child, host))
    }
    find(window.document().layout_tree((800.0, 600.0)), host)
}

#[test]
fn dialog_open_shows_overlay_and_focuses() {
    let (mut window, host) = dialog_fixture();
    assert!(dialog_box(&mut window, host).is_none());

    window.set_attribute(host, "open", "true");
    window.pump();
    let lb = dialog_box(&mut window, host).unwrap();
    assert_eq!((lb.x, lb.y, lb.width), (200.0, 90.0, 400.0));
    assert_eq!(lb.background, ui::style::Color::rgb(255, 255, 255));
    assert_eq!(window.active_element(), host, "dialog takes focus on open");

    window.set_attribute(host, "open", "false");
    assert!(dialog_box(&mut window, host).is_none());
}

#[test]
fn dialog_preserves_author_styles_across_modal_cycles() {
    let mut window = Window::from_html(
        r#"<style>dialog { display: flex; top: 32px; left: 48px; width: 300px;
                           height: 160px; background: #123456; }</style>
           <dialog id="dlg" style="width: 240px">custom</dialog>"#,
    );
    register_dialog(&mut window);
    window.pump();
    let host = window.document().by_id("dlg").unwrap();
    for _ in 0..2 {
        assert!(dialog_box(&mut window, host).is_none());
        window.show_modal(host);
        let lb = dialog_box(&mut window, host).unwrap();
        assert_eq!(
            (lb.x, lb.y, lb.width, lb.height),
            (48.0, 32.0, 240.0, 160.0)
        );
        assert_eq!(lb.background, ui::style::Color::rgb(18, 52, 86));
        window.close_modal(host);
        assert_eq!(
            window.document().dom().element(host).unwrap().attr("style"),
            Some("width: 240px")
        );
    }
}

#[test]
fn dialog_escape_cancels_then_closes() {
    let (mut window, host) = dialog_fixture();
    let log = customs(&mut window);
    window.set_attribute(host, "open", "true");
    window.pump();

    key(&mut window, host, "Escape");
    assert_eq!(
        window
            .document()
            .dom()
            .element(host)
            .and_then(|el| el.attr("open")),
        Some("false"),
        "Escape closed the dialog"
    );
    assert_eq!(
        &*log.borrow(),
        &["cancel".to_string(), "close".to_string()],
        "cancel first, then close"
    );
}

#[test]
fn details_toggles_via_hit_tested_summary_click() {
    // The real embedder path: hit-test a point on the rendered
    // (slotted) summary and click whatever it returns.
    let (mut window, host) = details_fixture();
    let summary = window.document().query_selector("summary").unwrap();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let sbox = find_box(&layout, summary).expect("summary has a box");
    let point = (sbox.x + 3.0, sbox.y + 3.0);
    let target = window.hit_test(point).expect("hit the summary");
    click(&mut window, target);
    assert!(is_open(&mut window, host), "hit-tested summary click opens");
}

#[test]
fn details_toggles_once_per_full_mouse_sequence() {
    // The complete stream the winit mapper produces for one click:
    // MouseDown (buttons=1, focuses the summary as a default action),
    // then MouseUp + synthesized Click (buttons=0), pumped per batch
    // like the demo's handle_winit. Exactly one toggle per click.
    let (mut window, host) = details_fixture();
    let summary = window.document().query_selector("summary").unwrap();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let sbox = find_box(&layout, summary).expect("summary has a box");
    let target = window
        .hit_test((sbox.x + 3.0, sbox.y + 3.0))
        .expect("hit the summary");

    let full_click = |window: &mut Window| {
        window.dispatch(mouse(1, target, Event::MouseDown));
        window.pump();
        window.dispatch(mouse(0, target, Event::MouseUp));
        window.dispatch(mouse(0, target, Event::Click));
        window.pump();
        window.pump(); // toggle event + attr notifications
    };

    full_click(&mut window);
    assert!(is_open(&mut window, host), "one full click opens");
    assert_eq!(
        window.active_element(),
        summary,
        "mousedown focused the summary"
    );
    full_click(&mut window);
    assert!(
        !is_open(&mut window, host),
        "second full click closes (no double toggle)"
    );
}
