//! Keyboard text selection in `<input>` and `<textarea>`:
//! shift+arrows/Home/End extend, Ctrl+A selects all, edits replace
//! the selection, `Select` events fire on the host, and the highlight
//! is painted via the document selection machinery.

use std::cell::RefCell;
use std::rc::Rc;

use ui::{Event, Window};
use widgets::{register_input, register_textarea};

fn key_mod(window: &mut Window, k: &str, shift: bool, ctrl: bool) {
    window.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(window.active_element()),
        key: k.into(),
        code: String::new(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers {
            shift,
            ctrl,
            alt: false,
            meta: false,
        },
        repeat: false,
    }));
    window.pump();
    window.pump(); // Select/Input events queue behind the KeyDown
}

fn key(window: &mut Window, k: &str) {
    key_mod(window, k, false, false);
}

fn shift(window: &mut Window, k: &str) {
    key_mod(window, k, true, false);
}

fn ctrl(window: &mut Window, k: &str) {
    key_mod(window, k, false, true);
}

fn type_str(window: &mut Window, s: &str) {
    for c in s.chars() {
        key(window, &c.to_string());
    }
}

fn value(window: &mut Window, host: ui::dom::NodeId) -> String {
    window
        .document()
        .dom()
        .element(host)
        .and_then(|el| el.attr("value"))
        .unwrap_or("")
        .to_string()
}

/// Selection-highlight rects in the current scene.
fn highlights(window: &mut Window) -> usize {
    window
        .scene()
        .rects
        .iter()
        .filter(|r| (r.color[3] - 0.35).abs() < 0.01 && r.color[2] == 1.0)
        .count()
}

fn input_fixture() -> (Window, ui::dom::NodeId, Rc<RefCell<Vec<()>>>) {
    let mut window = Window::from_html(r#"<input id="f">"#);
    register_input(&mut window);
    window.pump();
    let host = window.document().query_selector("input").unwrap();
    let selects = Rc::new(RefCell::new(Vec::new()));
    {
        let selects = selects.clone();
        window.add_event_listener(host, move |_w, ev| {
            if matches!(&ev.event, Event::Select { .. }) {
                selects.borrow_mut().push(());
            }
        });
    }
    assert!(window.focus(host));
    window.pump();
    (window, host, selects)
}

#[test]
fn input_shift_selects_and_typing_replaces() {
    let (mut window, host, selects) = input_fixture();
    type_str(&mut window, "hello");

    shift(&mut window, "ArrowLeft");
    shift(&mut window, "ArrowLeft");
    let sel = window.document().selection().expect("selection set");
    assert_eq!(sel.0.node, sel.1.node);
    assert_eq!(sel.1.offset - sel.0.offset, 2, "two chars selected");
    assert_eq!(highlights(&mut window), 1, "highlight painted in the field");

    type_str(&mut window, "y");
    assert_eq!(value(&mut window, host), "hely", "selection replaced");
    assert_eq!(highlights(&mut window), 0, "selection collapsed after edit");
    assert!(
        !selects.borrow().is_empty(),
        "Select events fired on the host"
    );
}

#[test]
fn input_ctrl_a_and_backspace_clears() {
    let (mut window, host, _) = input_fixture();
    type_str(&mut window, "hello");
    key_mod(&mut window, "a", false, true);
    let sel = window.document().selection().unwrap();
    assert_eq!(sel.1.offset - sel.0.offset, 5, "all selected");
    key(&mut window, "Backspace");
    assert_eq!(value(&mut window, host), "");
}

#[test]
fn input_arrow_collapses_selection_to_edge() {
    let (mut window, host, _) = input_fixture();
    type_str(&mut window, "hello");
    shift(&mut window, "Home"); // select "hello", caret at 0
    let sel = window.document().selection().unwrap();
    assert_eq!(
        (sel.0.offset, sel.1.offset),
        (0, 5),
        "rendered range == value range (painted caret)"
    );
    key(&mut window, "ArrowRight"); // collapse to the right edge
    assert!(window.document().selection().is_none());
    type_str(&mut window, "!"); // appended at the end
    assert_eq!(value(&mut window, host), "hello!");
}

fn textarea_fixture() -> (Window, ui::dom::NodeId) {
    let mut window = Window::from_html(r#"<textarea id="t"></textarea>"#);
    register_textarea(&mut window);
    window.pump();
    let host = window.document().query_selector("textarea").unwrap();
    assert!(window.focus(host));
    window.pump();
    (window, host)
}

#[test]
fn textarea_shift_up_selects_across_lines() {
    let (mut window, host) = textarea_fixture();
    type_str(&mut window, "ab");
    key(&mut window, "Enter");
    type_str(&mut window, "cd");

    shift(&mut window, "ArrowUp"); // caret (0,2), anchor (1,2)
    let (a, f) = window.document().selection().expect("selection set");
    assert_ne!(a.node, f.node, "selection spans two line text nodes");
    // Value range: from line 0 col 2 to line 1 col 2 — "\ncd".
    assert_eq!(highlights(&mut window), 1, "line 1 'cd' highlighted");

    key(&mut window, "Backspace");
    assert_eq!(value(&mut window, host), "ab", "cross-line range deleted");
}

#[test]
fn textarea_ctrl_a_selects_everything() {
    let (mut window, host) = textarea_fixture();
    type_str(&mut window, "ab");
    key(&mut window, "Enter");
    type_str(&mut window, "cd");

    key_mod(&mut window, "a", false, true);
    assert_eq!(highlights(&mut window), 2, "both lines highlighted");
    key(&mut window, "Delete");
    assert_eq!(value(&mut window, host), "");
}

#[test]
fn blur_clears_the_field_selection() {
    let (mut window, host, _) = input_fixture();
    type_str(&mut window, "hello");
    shift(&mut window, "Home");
    assert_eq!(highlights(&mut window), 1);
    window.blur();
    window.pump();
    window.pump();
    assert!(window.document().selection().is_none(), "blur cleared it");
    assert_eq!(highlights(&mut window), 0);
    let _ = host;
}

// ---- mouse selection inside text fields -------------------------------------

/// Hit-test a point on the field's rendered text (the real embedder
/// path) and dispatch the mouse events with that target.
fn field_text_box(window: &mut Window, content: &str) -> ui::layout::LayoutBox {
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    fn find(lb: &ui::layout::LayoutBox, c: &str) -> Option<ui::layout::LayoutBox> {
        if lb.text.as_ref().is_some_and(|t| t.content == c) {
            return Some(lb.clone());
        }
        lb.children.iter().find_map(|c2| find(c2, c))
    }
    find(&layout, content).expect("text run exists")
}

fn mouse_at(
    window: &mut Window,
    f: impl Fn(ui::MouseData) -> Event,
    lb: &ui::layout::LayoutBox,
    offset: usize,
) {
    let run = lb.text.as_ref().unwrap();
    let point = (lb.x + run.carets[offset] + 0.1, lb.y + lb.height / 2.0);
    let target = window.hit_test(point);
    window.dispatch(f(ui::MouseData {
        target,
        x: point.0,
        y: point.1,
        button: ui::MouseButton::Left,
        buttons: 1,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
}

#[test]
fn input_mouse_click_positions_caret_and_drag_selects() {
    let (mut window, host, _) = input_fixture();
    type_str(&mut window, "hello");
    let tb = field_text_box(&mut window, "hello");

    // Click at offset 1: caret there, no selection.
    mouse_at(&mut window, Event::MouseDown, &tb, 1);
    mouse_at(&mut window, Event::MouseUp, &tb, 1);
    let (_, f) = window.document().selection().unwrap_or((
        ui::TextPoint {
            node: host,
            offset: 0,
        },
        ui::TextPoint {
            node: host,
            offset: 0,
        },
    ));
    let _ = f;
    // Type: inserts at the clicked position.
    type_str(&mut window, "X");
    assert_eq!(value(&mut window, host), "hXello", "caret where clicked");

    // Drag from offset 0 to offset 4: selects "hXel". (Re-fetch the
    // text box: typing changed the layout.)
    let tb = field_text_box(&mut window, "hXello");
    mouse_at(&mut window, Event::MouseDown, &tb, 0);
    mouse_at(&mut window, Event::MouseMove, &tb, 4);
    mouse_at(&mut window, Event::MouseUp, &tb, 4);
    let sel = window.document().selection().expect("selection");
    assert_eq!(sel.1.offset - sel.0.offset, 4, "drag selected 4 chars");
    // And the clipboard path sees exactly those chars.
    ctrl(&mut window, "c");
    assert_eq!(window.clipboard_text().as_deref(), Some("hXel"));
}

#[test]
fn textarea_mouse_drag_selects_across_lines() {
    let (mut window, host) = textarea_fixture();
    type_str(&mut window, "ab");
    key(&mut window, "Enter");
    type_str(&mut window, "cd");

    let l0 = field_text_box(&mut window, "ab");
    let l1 = field_text_box(&mut window, "cd");
    mouse_at(&mut window, Event::MouseDown, &l0, 1);
    mouse_at(&mut window, Event::MouseMove, &l1, 1);
    mouse_at(&mut window, Event::MouseMove, &l1, 1);
    mouse_at(&mut window, Event::MouseUp, &l1, 1);

    let (a, f) = window.document().selection().expect("selection");
    assert_ne!(a.node, f.node, "spans two lines");
    // Copy: value offsets — "b\nc".
    ctrl(&mut window, "c");
    assert_eq!(window.clipboard_text().as_deref(), Some("b\nc"));
}

#[test]
fn textarea_arrow_up_down_walk_visual_lines() {
    // Narrow field so one long logical line wraps into several
    // visual lines.
    let mut window = Window::from_html(r#"<textarea id="t" style="width: 60px;"></textarea>"#);
    register_textarea(&mut window);
    window.pump();
    let host = window.document().query_selector("textarea").unwrap();
    window.focus(host);
    window.pump();
    type_str(&mut window, "wwwwwwwwwwwwwwwwwwwwwwwwwwwwww"); // 30 wide chars

    // One logical line, caret at its end.
    assert_eq!(value(&mut window, host).len(), 30);
    let before = window.document().caret().unwrap().0.offset;
    assert_eq!(before, 30);

    // ArrowUp walks to the previous VISUAL line of the same logical
    // line (logical-line-only navigation would stay put).
    window.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(host),
        key: "ArrowUp".into(),
        code: "ArrowUp".into(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers::NONE,
        repeat: false,
    }));
    window.pump();
    let after_up = window.document().caret().unwrap().0.offset;
    assert!(after_up < 30, "moved to a previous visual line: {after_up}");

    window.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(host),
        key: "ArrowDown".into(),
        code: "ArrowDown".into(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers::NONE,
        repeat: false,
    }));
    window.pump();
    let after_down = window.document().caret().unwrap().0.offset;
    assert!(after_down > after_up, "moved back down: {after_down}");
}
