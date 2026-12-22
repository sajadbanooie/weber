//! Widget suite set 2: choice controls — checkbox, radio groups,
//! and select with a popup.

use std::cell::RefCell;
use std::rc::Rc;

use ui::{Event, Window};
use widgets::{register_input, register_select};

fn fixture(html: &str) -> Window {
    let mut window = Window::from_html(html);
    register_input(&mut window);
    register_select(&mut window);
    window.pump();
    window.scene();
    window
}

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
}

fn key(window: &mut Window, k: &str) {
    window.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(window.active_element()),
        key: k.into(),
        code: String::new(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers::NONE,
        repeat: false,
    }));
    window.pump();
}

/// The REAL embedder path: resolve a point on the host's box through
/// hit-testing (which returns the internal shadow-tree node), then
/// click whatever it returns — exactly what the winit mapper does.
fn hit_test_click(window: &mut Window, host: ui::dom::NodeId) {
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    fn find(lb: &ui::layout::LayoutBox, node: ui::dom::NodeId) -> Option<ui::layout::LayoutBox> {
        if lb.node == Some(node) {
            return Some(lb.clone());
        }
        lb.children.iter().find_map(|c| find(c, node))
    }
    let bbox = find(&layout, host).expect("host has a box");
    let point = (bbox.x + 5.0, bbox.y + 5.0);
    let target = window.hit_test(point).expect("hit inside the host");
    click(window, target);
}

fn checked(window: &mut Window, node: ui::dom::NodeId) -> bool {
    window
        .document()
        .dom()
        .element(node)
        .and_then(|el| el.attr("checked"))
        .is_some_and(|v| v != "false")
}

#[test]
fn checkbox_toggles_by_click_and_space() {
    let mut window = fixture(r#"<input id="c" type="checkbox">agree</input>"#);
    let c = window.document().by_id("c").unwrap();
    let inputs = Rc::new(RefCell::new(0u32));
    {
        let inputs = inputs.clone();
        window.add_event_listener(c, move |_w, ev| {
            if matches!(&ev.event, Event::Input(_)) {
                *inputs.borrow_mut() += 1;
            }
        });
    }
    click(&mut window, c);
    assert!(checked(&mut window, c), "click toggles on");
    click(&mut window, c);
    assert!(!checked(&mut window, c), "click toggles off");

    window.focus(c);
    window.pump();
    key(&mut window, " ");
    assert!(checked(&mut window, c), "Space toggles when focused");
    window.pump(); // the last Input delivers on the following pump
    assert_eq!(*inputs.borrow(), 3, "one Input event per toggle");
}

#[test]
fn checkbox_checked_attribute_initializes() {
    let mut window = fixture(r#"<input id="c" type="checkbox" checked>"#);
    let c = window.document().by_id("c").unwrap();
    assert!(checked(&mut window, c));
}

#[test]
fn switch_appearance_keeps_checkbox_activation_and_reset() {
    let mut window =
        fixture(r#"<form id="form"><input id="c" type="checkbox" switch checked></form>"#);
    let c = window.document().by_id("c").unwrap();
    let form = window.document().by_id("form").unwrap();
    let shadow = window.document().dom().shadow_root(c).unwrap();
    assert!(!window.document().text_content(shadow).contains('✓'));
    hit_test_click(&mut window, c);
    assert!(!checked(&mut window, c));
    window.focus(c);
    key(&mut window, " ");
    assert!(checked(&mut window, c));
    hit_test_click(&mut window, c);
    window.request_reset(form);
    window.pump();
    assert!(checked(&mut window, c));
    window.remove_attribute(c, "switch");
    assert!(window.document().text_content(shadow).contains('✓'));
}

#[test]
fn radio_group_is_exclusive_by_name() {
    let mut window = fixture(
        r#"<input id="r1" type="radio" name="g" checked>
           <input id="r2" type="radio" name="g">
           <input id="other" type="radio" name="h">"#,
    );
    let r1 = window.document().by_id("r1").unwrap();
    let r2 = window.document().by_id("r2").unwrap();
    let other = window.document().by_id("other").unwrap();

    assert!(checked(&mut window, r1));
    click(&mut window, r2);
    assert!(checked(&mut window, r2), "r2 checked");
    assert!(!checked(&mut window, r1), "r1 unchecked by the group");
    assert!(!checked(&mut window, other), "different name untouched");
}

#[test]
fn radio_does_not_uncheck_itself() {
    let mut window = fixture(r#"<input id="r" type="radio" name="g" checked>"#);
    let r = window.document().by_id("r").unwrap();
    click(&mut window, r);
    assert!(checked(&mut window, r), "radio stays checked");
}

#[test]
fn select_shows_first_option_and_selects_via_popup() {
    let mut window = fixture(
        r#"<select id="s">
             <option>red</option>
             <option>green</option>
             <option>blue</option>
           </select>"#,
    );
    let s = window.document().by_id("s").unwrap();
    // Initial: first option shown.
    let value = window
        .document()
        .dom()
        .element(s)
        .and_then(|el| el.attr("value"));
    assert_eq!(value, Some("red"), "first option is the default");

    // Open the popup.
    click(&mut window, s);
    let shadow = window.document().dom().shadow_root(s).unwrap();
    let popup_rows: Vec<ui::dom::NodeId> = {
        let kids = window.document().dom().children(shadow).to_vec();
        let popup = *kids.last().unwrap();
        window.document().dom().children(popup).to_vec()
    };
    assert_eq!(popup_rows.len(), 3, "popup lists all options");

    // Click "green" (row 1).
    let selected = Rc::new(RefCell::new(None));
    {
        let selected2 = selected.clone();
        window.add_event_listener(s, move |_w, ev| {
            if let Event::Input(d) = &ev.event {
                *selected2.borrow_mut() = d.data.clone();
            }
        });
    }
    click(&mut window, popup_rows[1]);
    window.pump(); // the Input event delivers on the following pump
    let selected = selected.borrow().clone();
    assert_eq!(
        selected.as_deref(),
        Some("green"),
        "Input carried the value"
    );
    let value = window
        .document()
        .dom()
        .element(s)
        .and_then(|el| el.attr("value"));
    assert_eq!(value, Some("green"));
    // Popup closed after selection.
    let shadow = window.document().dom().shadow_root(s).unwrap();
    let popup_open = window.document().dom().children(shadow).len() > 1;
    assert!(!popup_open, "popup closed");
}

#[test]
fn select_keyboard_navigation() {
    let mut window = fixture(
        r#"<select id="s"><option>a</option><option>b</option><option>c</option></select>"#,
    );
    let s = window.document().by_id("s").unwrap();
    window.focus(s);
    window.pump();
    key(&mut window, "ArrowDown");
    let value = |w: &mut Window| {
        w.document()
            .dom()
            .element(s)
            .and_then(|el| el.attr("value"))
            .map(str::to_string)
    };
    assert_eq!(value(&mut window).as_deref(), Some("b"));
    key(&mut window, "ArrowDown");
    assert_eq!(value(&mut window).as_deref(), Some("c"));
    key(&mut window, "ArrowUp");
    assert_eq!(value(&mut window).as_deref(), Some("b"));

    // Enter opens, Escape closes.
    key(&mut window, "Enter");
    let shadow = window.document().dom().shadow_root(s).unwrap();
    assert!(window.document().dom().children(shadow).len() > 1, "open");
    key(&mut window, "Escape");
    assert_eq!(window.document().dom().children(shadow).len(), 1, "closed");

    key(&mut window, "Enter");
    window.blur();
    window.pump();
    assert_eq!(
        window.document().dom().children(shadow).len(),
        1,
        "closed on blur"
    );
}

#[test]
fn checkbox_toggles_via_hit_tested_click() {
    // Regression: hit-testing hands the component the internal
    // shadow-tree node, not the host — the widget must treat chrome
    // clicks as its own.
    let mut window = fixture(r#"<input id="c" type="checkbox">agree</input>"#);
    let c = window.document().by_id("c").unwrap();
    hit_test_click(&mut window, c);
    assert!(checked(&mut window, c), "hit-tested click toggles on");
    hit_test_click(&mut window, c);
    assert!(!checked(&mut window, c), "and off again");
}

#[test]
fn radio_checks_via_hit_tested_click() {
    let mut window = fixture(r#"<input id="r" type="radio" name="g">"#);
    let r = window.document().by_id("r").unwrap();
    hit_test_click(&mut window, r);
    assert!(checked(&mut window, r));
}

#[test]
fn select_opens_via_hit_tested_click() {
    let mut window = fixture(r#"<select id="s"><option>a</option><option>b</option></select>"#);
    let s = window.document().by_id("s").unwrap();
    let kids_before = {
        let doc = window.document();
        doc.dom().children(doc.dom().shadow_root(s).unwrap()).len()
    };
    hit_test_click(&mut window, s);
    let shadow = window.document().dom().shadow_root(s).unwrap();
    let kids = window.document().dom().children(shadow).len();
    assert!(kids > kids_before, "popup opened on a hit-tested click");
}

#[test]
fn checkbox_flex_row_lays_out() {
    // The widget's row is `display: flex` — the box paints at the
    // row's left, one line tall (a block stack would look the same,
    // but this guards the flex style landing).
    let mut window = fixture(r#"<input id="c" type="checkbox">"#);
    let host = window.document().by_id("c").unwrap();
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let shadow = window.document().dom().shadow_root(host).unwrap();
    let row = window.document().dom().children(shadow)[0];
    let box_el = window.document().dom().children(row)[0];
    fn find(lb: &ui::layout::LayoutBox, node: ui::dom::NodeId) -> Option<ui::layout::LayoutBox> {
        if lb.node == Some(node) {
            return Some(lb.clone());
        }
        lb.children.iter().find_map(|c| find(c, node))
    }
    let row_box = find(&layout, row).expect("row box");
    let box_box = find(&layout, box_el).expect("box box");
    assert_eq!(box_box.x, row_box.x, "box at the row's left");
    assert_eq!(box_box.y, row_box.y);
    assert!(
        row_box.height <= 20.0,
        "single-line row: {}",
        row_box.height
    );
}

#[test]
fn select_popup_clicks_do_not_fall_through_to_content_below() {
    let mut window = Window::from_html(
        r#"<select id="s"><option>red</option><option>green</option><option>blue</option></select><textarea id="t"></textarea>"#,
    );
    widgets::register_textarea(&mut window);
    register_input(&mut window);
    register_select(&mut window);
    window.pump();
    window.scene();
    let s = window.document().by_id("s").unwrap();
    let t = window.document().by_id("t").unwrap();

    // Open the popup.
    click(&mut window, s);
    let shadow = window.document().dom().shadow_root(s).unwrap();
    let popup = window.document().dom().children(shadow)[1];
    let popup_rows = window.document().dom().children(popup).to_vec();

    // A point on row 1 ("green"): the popup extends down over the
    // textarea — verify the overlap is real, then click through
    // hit-testing, like the winit mapper does.
    let (row_box, ta_box) = {
        let layout = window.document().layout_tree((800.0, 600.0)).clone();
        fn find(
            lb: &ui::layout::LayoutBox,
            node: ui::dom::NodeId,
        ) -> Option<ui::layout::LayoutBox> {
            if lb.node == Some(node) {
                return Some(lb.clone());
            }
            lb.children.iter().find_map(|c| find(c, node))
        }
        let host_box = find(&layout, s).expect("select box");
        let popup_box = find(&layout, popup).expect("popup box");
        assert!((popup_box.y - host_box.y - host_box.height).abs() < 1.0);
        assert!(popup_box.width >= host_box.width);
        (
            find(&layout, popup_rows[1]).expect("row has a box"),
            find(&layout, t).expect("textarea box"),
        )
    };
    let point = (row_box.x + 5.0, row_box.y + row_box.height / 2.0);
    assert!(
        point.0 >= ta_box.x
            && point.0 < ta_box.x + ta_box.width
            && point.1 >= ta_box.y
            && point.1 < ta_box.y + ta_box.height,
        "the clicked point is over the textarea (popup row {row_box:?} vs textarea {ta_box:?})"
    );
    let hit = window.hit_test(point).expect("something hit");
    assert_eq!(
        window.retargeted_target(hit),
        s,
        "the popup (positioned) paints above the textarea, so the click is the select's"
    );
    click(&mut window, hit);
    window.pump();
    assert_ne!(
        window.active_element(),
        t,
        "textarea did not receive the click"
    );
    let value = window
        .document()
        .dom()
        .element(s)
        .and_then(|el| el.attr("value"));
    assert_eq!(value, Some("green"), "the row was chosen");
}

#[test]
fn popup_uses_shared_theme_and_host_scoped_parts() {
    let mut window = fixture(
        r#"<style>
        :root { --popup-background: #ff00ff; --popup-color: #00ff00; --accent: #0000ff; }
        select#s::part(selected) { color: var(--accent); }
        select#other::part(option) { color: red; }
        select::part(control) { background: #00ffff; }
    </style>
    <select id="s" style="font-size: 15px"><option>one</option><option>two</option></select>"#,
    );
    let host = window.document().by_id("s").unwrap();
    click(&mut window, host);
    let scene = window.scene();
    assert!(scene.rects.iter().any(|r| r.color == [1., 0., 1., 1.]));
    assert!(scene.rects.iter().any(|r| r.color == [0., 1., 1., 1.]));
    assert!(
        scene
            .texts
            .iter()
            .any(|t| t.content == "one" && t.color == [0., 0., 1., 1.])
    );
    assert!(
        scene
            .texts
            .iter()
            .any(|t| t.content == "two" && t.color == [0., 1., 0., 1.])
    );
    assert_eq!(
        window.document().dom().element(host).unwrap().attr("style"),
        Some("font-size: 15px")
    );
}

#[test]
fn select_displays_labels_but_syncs_values() {
    let mut window = fixture(
        r#"<style>
            #s { --select-background: #f0f; --select-color: #00f;
                 --select-selected-background: #0f0; --select-padding: 7px 8px; }
        </style>
        <form id="f"><select id="s" name="language">
            <option value="en">English</option><option value="fr">Français</option>
        </select></form>"#,
    );
    let form = window.document().by_id("f").unwrap();
    let host = window.document().by_id("s").unwrap();
    let root = window.document().dom().shadow_root(host).unwrap();
    let control = window.document().dom().children(root)[0];
    let display = window.document().dom().children(control)[0];
    assert_eq!(window.document().dom().text_content(display), "English");

    window.set_attribute(host, "value", "fr");
    window.pump();
    assert_eq!(window.document().dom().text_content(display), "Français");
    assert_eq!(window.form_data(form).get("language"), Some("fr"));

    click(&mut window, host);
    let scene = window.scene();
    assert!(
        scene
            .rects
            .iter()
            .filter(|r| r.color == [1., 0., 1., 1.])
            .count()
            >= 2
    );
    assert!(scene.rects.iter().any(|r| r.color == [0., 1., 0., 1.]));
    assert!(
        scene
            .texts
            .iter()
            .any(|t| t.content == "English" && t.color == [0., 0., 1., 1.])
    );
    let popup = window.document().dom().children(root)[1];
    let row = window.document().dom().children(popup)[0];
    assert_eq!(window.document().dom().text_content(row), "English");
    click(&mut window, row);
    assert_eq!(
        window.document().dom().element(host).unwrap().attr("value"),
        Some("en")
    );
    assert_eq!(window.document().dom().text_content(display), "English");
    assert_eq!(window.form_data(form).get("language"), Some("en"));
}
