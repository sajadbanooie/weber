//! Widget clipboard: Ctrl+C/X/V in `<input>` and `<textarea>`, and
//! cross-widget roundtrips through the shared clipboard.

use std::cell::RefCell;
use std::rc::Rc;

use ui::{Event, Window};
use widgets::{register_input, register_textarea};

fn ctrl(window: &mut Window, k: &str) {
    window.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(window.active_element()),
        key: k.into(),
        code: String::new(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers {
            shift: false,
            ctrl: true,
            alt: false,
            meta: false,
        },
        repeat: false,
    }));
    window.pump();
    window.pump(); // events emitted mid-pump deliver on the next one
}

fn shift(window: &mut Window, k: &str) {
    window.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(window.active_element()),
        key: k.into(),
        code: String::new(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers {
            shift: true,
            ..ui::Modifiers::NONE
        },
        repeat: false,
    }));
    window.pump();
    window.pump();
}

fn type_str(window: &mut Window, s: &str) {
    for c in s.chars() {
        window.dispatch(Event::KeyDown(ui::KeyData {
            target: Some(window.active_element()),
            key: c.to_string(),
            code: String::new(),
            location: ui::KeyLocation::Standard,
            modifiers: ui::Modifiers::NONE,
            repeat: false,
        }));
        window.pump();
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

fn clipboard_events(window: &mut Window) -> Rc<RefCell<Vec<String>>> {
    let log = Rc::new(RefCell::new(Vec::new()));
    {
        let log = log.clone();
        let root = window.document().root();
        window.add_event_listener(root, move |_w, ev| match &ev.event {
            Event::Cut(_) => log.borrow_mut().push("cut".into()),
            Event::Copy(_) => log.borrow_mut().push("copy".into()),
            Event::Paste(_) => log.borrow_mut().push("paste".into()),
            _ => {}
        });
    }
    log
}

#[test]
fn input_copy_cut_paste_roundtrip() {
    let mut window = Window::from_html(r#"<input id="f">"#);
    register_input(&mut window);
    window.pump();
    let log = clipboard_events(&mut window);
    let host = window.document().query_selector("input").unwrap();
    window.focus(host);
    window.pump();
    type_str(&mut window, "hello");

    // Select all, copy.
    ctrl(&mut window, "a");
    ctrl(&mut window, "c");
    assert_eq!(window.clipboard_text().as_deref(), Some("hello"));
    assert_eq!(value(&mut window, host), "hello", "copy keeps the value");

    // Cut removes it.
    ctrl(&mut window, "a");
    ctrl(&mut window, "x");
    assert_eq!(value(&mut window, host), "");
    assert_eq!(window.clipboard_text().as_deref(), Some("hello"));

    // Paste it back.
    ctrl(&mut window, "v");
    assert_eq!(value(&mut window, host), "hello");
    assert_eq!(
        &*log.borrow(),
        &["copy".to_string(), "cut".to_string(), "paste".to_string()],
        "Cut/Copy/Paste events on the host"
    );
}

#[test]
fn input_paste_replaces_selection_and_flattens_newlines() {
    let mut window = Window::from_html(r#"<input id="f">"#);
    register_input(&mut window);
    window.pump();
    let host = window.document().query_selector("input").unwrap();
    window.clipboard_set_text("multi\nline".to_string());
    window.focus(host);
    window.pump();
    type_str(&mut window, "hello");
    shift(&mut window, "Home"); // select "hello"
    ctrl(&mut window, "v");
    assert_eq!(value(&mut window, host), "multi line", "single-line paste");
}

#[test]
fn textarea_multiline_copy_and_paste() {
    let mut window = Window::from_html(r#"<textarea id="t"></textarea><input id="i">"#);
    register_textarea(&mut window);
    register_input(&mut window);
    window.pump();
    let ta = window.document().query_selector("textarea").unwrap();
    let input = window.document().query_selector("input").unwrap();

    window.focus(ta);
    window.pump();
    type_str(&mut window, "ab");
    // Enter inserts a newline.
    window.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(ta),
        key: "Enter".into(),
        code: "Enter".into(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers::NONE,
        repeat: false,
    }));
    window.pump();
    type_str(&mut window, "cd");
    assert_eq!(value(&mut window, ta), "ab\ncd");

    // Copy everything; paste into the input (flattened).
    ctrl(&mut window, "a");
    ctrl(&mut window, "c");
    assert_eq!(window.clipboard_text().as_deref(), Some("ab\ncd"));

    window.focus(input);
    window.pump();
    ctrl(&mut window, "v");
    assert_eq!(value(&mut window, input), "ab cd");

    // And back: copy from the input, paste into the emptied textarea
    // (a real cross-widget roundtrip through the shared clipboard).
    // (Cut would re-copy the textarea's selection, so empty it with
    // Delete instead.)
    ctrl(&mut window, "a");
    ctrl(&mut window, "c");
    assert_eq!(window.clipboard_text().as_deref(), Some("ab cd"));
    window.focus(ta);
    window.pump();
    ctrl(&mut window, "a");
    window.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(ta),
        key: "Delete".into(),
        code: "Delete".into(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers::NONE,
        repeat: false,
    }));
    window.pump();
    assert_eq!(value(&mut window, ta), "");
    ctrl(&mut window, "v");
    assert_eq!(value(&mut window, ta), "ab cd");
}

#[test]
fn double_click_selects_a_word_in_the_field() {
    let mut window = Window::from_html(
        r#"<input id="f" value="alpha beta gamma" style="width: 300px; font-size: 16px;">"#,
    );
    widgets::register_all(&mut window);
    window.set_viewport(800.0, 600.0);
    window.pump();
    let _ = window.scene();
    let input = window.document().by_id("f").unwrap();
    window.focus(input);
    window.pump();
    // Double-click the middle of the field's text (widgets map the
    // point into their shadow text; the word around it selects).
    let point = {
        let layout = window.document().layout_tree((800.0, 600.0)).clone();
        fn find<'a>(
            lb: &'a ui::layout::LayoutBox,
            node: ui::dom::NodeId,
        ) -> Option<&'a ui::layout::LayoutBox> {
            if lb.node == Some(node) {
                return Some(lb);
            }
            lb.children.iter().find_map(|c| find(c, node))
        }
        let b = find(&layout, input).unwrap();
        (b.x + 60.0, b.y + b.height / 2.0)
    };
    let down = |buttons| {
        Event::MouseDown(ui::MouseData {
            target: Some(input),
            x: point.0,
            y: point.1,
            button: ui::MouseButton::Left,
            buttons,
            modifiers: ui::Modifiers::NONE,
            detail: 1,
            related_target: None,
        })
    };
    let up = || {
        Event::MouseUp(ui::MouseData {
            target: Some(input),
            x: point.0,
            y: point.1,
            button: ui::MouseButton::Left,
            buttons: 0,
            modifiers: ui::Modifiers::NONE,
            detail: 1,
            related_target: None,
        })
    };
    for _ in 0..2 {
        window.dispatch(down(1));
        window.dispatch(up());
        window.pump();
    }
    // The selection copies out.
    ctrl(&mut window, "c");
    let clip = window.clipboard_text().unwrap_or_default();
    assert!(
        ["alpha", "beta", "gamma"].contains(&clip.as_str()),
        "a word was selected and copied, got {clip:?}"
    );
}

#[test]
fn password_blocks_copy_and_cut_but_allows_paste() {
    let mut window = Window::from_html(r#"<input type="password" value="secret">"#);
    register_input(&mut window);
    window.pump();
    let host = window.document().query_selector("input").unwrap();
    window.focus(host);
    window.pump();
    let log = clipboard_events(&mut window);
    window.clipboard_set_text("replacement".into());
    ctrl(&mut window, "a");
    ctrl(&mut window, "c");
    ctrl(&mut window, "x");
    assert!(log.borrow().is_empty());
    assert_eq!(window.clipboard_text().as_deref(), Some("replacement"));
    assert_eq!(value(&mut window, host), "secret");
    ctrl(&mut window, "v");
    assert_eq!(value(&mut window, host), "replacement");
}
