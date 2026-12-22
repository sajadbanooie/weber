//! The `<input>` component: typing, caret movement, value attribute
//! as state, BeforeInput/Input events, placeholder rendering.

use std::cell::RefCell;
use std::rc::Rc;

use ui::{Event, InputKind, Window};
use widgets::register_input;

/// A window with the input component registered and one `<input>`.
fn fixture(attr: &str) -> (Window, ui::dom::NodeId) {
    let mut window = Window::from_html(&format!(r#"<input id="field" {attr}>"#));
    register_input(&mut window);
    window.pump();
    let host = window.document().query_selector("input").unwrap();
    (window, host)
}

/// The painted caret's char offset (the document machinery paints
/// the caret; it is not a character in the field's text).
fn caret_offset(window: &mut Window) -> Option<usize> {
    window.document().caret().map(|(p, _)| p.offset)
}

fn field_text(window: &mut Window, host: ui::dom::NodeId) -> String {
    let shadow = window.document().dom().shadow_root(host).unwrap();
    let field = window.document().dom().children(shadow)[0];
    let span = window.document().dom().children(field)[0];
    let text_node = window.document().dom().children(span)[0];
    window
        .document()
        .dom()
        .text(text_node)
        .unwrap_or("")
        .to_string()
}

fn value_of(window: &mut Window, host: ui::dom::NodeId) -> String {
    window
        .document()
        .dom()
        .element(host)
        .and_then(|el| el.attr("value"))
        .unwrap_or("")
        .to_string()
}

fn type_key(window: &mut Window, key: &str) {
    window.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(window.active_element()),
        key: key.to_string(),
        code: String::new(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers::NONE,
        repeat: false,
    }));
    window.pump();
}

#[test]
fn host_becomes_focusable_and_shadow_renders() {
    let (mut window, host) = fixture(r#"value="hi" tabindex="5""#);
    // tabindex respected when present.
    assert_eq!(
        window
            .document()
            .dom()
            .element(host)
            .unwrap()
            .attr("tabindex"),
        Some("5")
    );

    let (mut window2, host2) = fixture("");
    // Added by the component when absent.
    assert_eq!(
        window2
            .document()
            .dom()
            .element(host2)
            .unwrap()
            .attr("tabindex"),
        Some("0")
    );
    // Initial render shows the value, no caret while blurred.
    assert_eq!(field_text(&mut window2, host2), "");
}

#[test]
fn typing_inserts_and_emits_input_events() {
    let (mut window, host) = fixture(r#"value="""#);
    let inputs = Rc::new(RefCell::new(Vec::new()));
    {
        let host_pre = window.document().query_selector("input").unwrap();
        let inputs = inputs.clone();
        window.add_event_listener(host_pre, move |_w, ev| {
            if let Event::Input(data) = &ev.event {
                inputs
                    .borrow_mut()
                    .push((data.kind.clone(), data.data.clone()));
            }
        });
    }

    window.focus(host);
    window.pump();
    type_key(&mut window, "h");
    type_key(&mut window, "i");
    // Events queued during a pump are delivered on the next one.
    window.pump();

    assert_eq!(value_of(&mut window, host), "hi");
    // Caret visible after the typed text.
    assert_eq!(field_text(&mut window, host), "hi");
    assert_eq!(caret_offset(&mut window), Some(2));
    // Input events were emitted on the host (delivered next pump).
    assert_eq!(
        &*inputs.borrow(),
        &[
            (InputKind::InsertText, Some("h".to_string())),
            (InputKind::InsertText, Some("hi".to_string())),
        ]
    );
}

#[test]
fn backspace_delete_and_arrows() {
    let (mut window, host) = fixture(r#"value="abc""#);
    window.focus(host);
    window.pump();

    type_key(&mut window, "Backspace"); // "ab", caret 2
    assert_eq!(value_of(&mut window, host), "ab");
    type_key(&mut window, "ArrowLeft"); // caret 1
    type_key(&mut window, "X"); // "aXb"
    assert_eq!(value_of(&mut window, host), "aXb");
    type_key(&mut window, "Delete"); // "aX": forward-delete removes 'b'
    assert_eq!(value_of(&mut window, host), "aX");
    type_key(&mut window, "Home");
    type_key(&mut window, "Z"); // "ZaX"
    assert_eq!(value_of(&mut window, host), "ZaX");
    type_key(&mut window, "End");
    type_key(&mut window, "!"); // "ZaX!"
    assert_eq!(value_of(&mut window, host), "ZaX!");
}

#[test]
fn keys_ignored_when_not_focused_and_with_ctrl() {
    let (mut window, host) = fixture(r#"value="keep""#);
    // Never focused: typing does nothing.
    type_key(&mut window, "x");
    assert_eq!(value_of(&mut window, host), "keep");

    window.focus(host);
    window.pump();
    window.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(host),
        key: "c".into(),
        code: "KeyC".into(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers {
            ctrl: true,
            ..ui::Modifiers::NONE
        },
        repeat: false,
    }));
    window.pump();
    assert_eq!(value_of(&mut window, host), "keep", "ctrl+c is not text");
}

#[test]
fn external_value_change_updates_render() {
    let (mut window, host) = fixture("");
    window.focus(host);
    window.pump();
    type_key(&mut window, "a");
    assert_eq!(field_text(&mut window, host), "a");
    assert_eq!(caret_offset(&mut window), Some(1));

    // The outside world writes the value attribute.
    window.set_attribute(host, "value", "reset");
    assert_eq!(field_text(&mut window, host), "reset");
    assert_eq!(
        caret_offset(&mut window),
        Some(5),
        "caret to end on external change"
    );
}

#[test]
fn placeholder_shows_only_when_empty_and_blurred() {
    let (mut window, host) = fixture(r#"placeholder="type here""#);
    assert_eq!(field_text(&mut window, host), "type here");

    window.focus(host);
    window.pump();
    assert_eq!(
        field_text(&mut window, host),
        " ",
        "a space keeps the line box"
    );
    assert_eq!(caret_offset(&mut window), Some(0));

    window.blur();
    window.pump();
    assert_eq!(field_text(&mut window, host), "type here");

    // Type something: placeholder never returns while there's text.
    window.focus(host);
    window.pump();
    type_key(&mut window, "x");
    window.blur();
    window.pump();
    assert_eq!(field_text(&mut window, host), "x");
}

#[test]
fn blur_moves_caret_to_end() {
    let (mut window, host) = fixture(r#"value="abc""#);
    window.focus(host);
    window.pump();
    type_key(&mut window, "Home");
    assert_eq!(field_text(&mut window, host), "abc");
    assert_eq!(caret_offset(&mut window), Some(0));
    window.blur();
    window.pump();
    assert_eq!(field_text(&mut window, host), "abc");
    // Refocus: caret at end again.
    window.focus(host);
    window.pump();
    assert_eq!(field_text(&mut window, host), "abc");
    assert_eq!(caret_offset(&mut window), Some(3));
}

#[test]
fn mousedown_focuses_the_input() {
    let (mut window, host) = fixture("");
    window.dispatch(Event::MouseDown(ui::MouseData {
        target: Some(host),
        x: 0.0,
        y: 0.0,
        button: ui::MouseButton::Left,
        buttons: 1,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
    assert_eq!(window.active_element(), host);
    type_key(&mut window, "q");
    assert_eq!(value_of(&mut window, host), "q");
}

#[test]
fn module_sees_value_via_input_events() {
    // Modules receive nothing by default: a module listens on the
    // nodes it cares about (here, directly via add_event_listener).
    let (mut window, host) = fixture("");
    let seen = Rc::new(RefCell::new(Vec::new()));
    {
        let seen = seen.clone();
        window.add_event_listener(host, move |window, event| {
            if let Event::Input(_) = &event.event {
                let v = window
                    .document()
                    .dom()
                    .element(host)
                    .and_then(|el| el.attr("value"))
                    .unwrap_or("")
                    .to_string();
                seen.borrow_mut().push(v);
            }
        });
    }

    window.focus(host);
    window.pump();
    for k in ["a", "b"] {
        window.dispatch(Event::KeyDown(ui::KeyData {
            target: Some(host),
            key: k.into(),
            code: String::new(),
            location: ui::KeyLocation::Standard,
            modifiers: ui::Modifiers::NONE,
            repeat: false,
        }));
        window.pump();
    }
    window.pump(); // flush the last queued Input
    assert_eq!(&*seen.borrow(), &["a".to_string(), "ab".to_string()]);
}

#[test]
fn the_caret_blinks_on_a_timer_while_focused() {
    let (mut window, host) = fixture("value=\"hi\"");
    window.focus(host);
    window.pump();
    assert!(
        caret_offset(&mut window).is_some(),
        "focused: caret visible"
    );

    // 500ms later the blink timer hides it; 500ms more shows it again.
    window.advance_time(std::time::Duration::from_millis(500));
    window.pump();
    assert!(caret_offset(&mut window).is_none(), "blinked off");
    window.advance_time(std::time::Duration::from_millis(500));
    window.pump();
    assert!(caret_offset(&mut window).is_some(), "blinked back on");

    // Blur stops the timer and unpaints the caret.
    window.blur();
    window.pump();
    assert!(caret_offset(&mut window).is_none(), "blurred: no caret");
    window.advance_time(std::time::Duration::from_secs(2));
    window.pump();
    assert!(
        caret_offset(&mut window).is_none(),
        "no blink while blurred"
    );
}

/// The caret rect painted into the scene (a 1.5px bar in the caret
/// color), if any.
fn painted_caret(window: &mut Window) -> Option<ui::paint::RectItem> {
    window
        .scene()
        .rects
        .iter()
        .find(|r| r.color == [0.1, 0.1, 0.1, 1.0])
        .cloned()
}

#[test]
fn the_caret_renders_in_an_empty_field() {
    let (mut window, host) = fixture("");
    window.focus(host);
    window.pump();
    let caret = painted_caret(&mut window).expect("caret in an empty field must paint");
    assert!(
        caret.height > 4.0,
        "caret should be line-height tall, got {}",
        caret.height
    );
}

#[test]
fn caret_after_a_trailing_space() {
    // A trailing space is significant: the caret past it advances by
    // the space's width instead of collapsing to the last glyph.
    let (mut window, host) = fixture(r#"value="ab ""#);
    window.focus(host);
    window.pump();
    let _ = window.scene();
    // End key moves the caret past the trailing space.
    for key in ["End"] {
        window.dispatch(Event::KeyDown(ui::KeyData {
            target: Some(window.active_element()),
            key: key.into(),
            code: String::new(),
            location: ui::KeyLocation::Standard,
            modifiers: ui::Modifiers::NONE,
            repeat: false,
        }));
        window.pump();
    }
    assert_eq!(caret_offset(&mut window), Some(3));
    // The painted caret sits after the space's advance: compare
    // against the x of a caret when the value had no trailing space.
    let scene = window.scene().clone();
    let caret_rect = scene
        .rects
        .iter()
        .find(|r| (r.width - 1.5).abs() < 0.01 && r.color[0] < 0.2 && r.color[1] < 0.2)
        .expect("caret rect");
    let space_x = caret_rect.x;
    let (mut window2, host2) = fixture(r#"value="ab""#);
    window2.focus(host2);
    window2.pump();
    window2.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(window2.active_element()),
        key: "End".into(),
        code: String::new(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers::NONE,
        repeat: false,
    }));
    window2.pump();
    let scene2 = window2.scene().clone();
    let caret_rect2 = scene2
        .rects
        .iter()
        .find(|r| (r.width - 1.5).abs() < 0.01 && r.color[0] < 0.2 && r.color[1] < 0.2)
        .expect("caret rect");
    assert!(
        space_x > caret_rect2.x + 2.0,
        "caret after the trailing space is further right: {space_x} vs {}",
        caret_rect2.x
    );
}

#[test]
fn focused_empty_input_keeps_full_height() {
    // Empty + focused must not collapse the field below its
    // with-text height.
    let height_of = |window: &mut Window, host: ui::dom::NodeId| -> f32 {
        let layout = window.document().layout_tree((800.0, 600.0)).clone();
        fn find_shadow_box(lb: &ui::layout::LayoutBox, out: &mut Option<(f32, f32)>) {
            if let Some(run) = &lb.text {
                let _ = run;
            }
            // The field box is the bordered white rect: find by
            // matching the input's host in the shadow tree.
            let _ = lb;
            *out = out.or(*out);
        }
        let _ = find_shadow_box;
        let host_box = {
            fn find<'a>(
                lb: &'a ui::layout::LayoutBox,
                node: ui::dom::NodeId,
            ) -> Option<&'a ui::layout::LayoutBox> {
                if lb.node == Some(node) {
                    return Some(lb);
                }
                lb.children.iter().find_map(|c| find(c, node))
            }
            find(&layout, host).unwrap().height
        };
        host_box
    };
    let (mut window, host) = fixture(r#"value="""#);
    window.focus(host);
    window.pump();
    let _ = window.scene();
    let empty_h = height_of(&mut window, host);
    let (mut window2, host2) = fixture(r#"value="x""#);
    window2.focus(host2);
    window2.pump();
    let _ = window2.scene();
    let text_h = height_of(&mut window2, host2);
    assert!(
        (empty_h - text_h).abs() < 1.0,
        "empty focused field keeps the with-text height: {empty_h} vs {text_h}"
    );
}

#[test]
fn ime_preedit_replaces_selection_visually_and_commits_once() {
    let (mut window, host) = fixture(r#"value="abc""#);
    window.focus(host);
    window.pump();
    type_key(&mut window, "Home");
    window.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(host),
        key: "ArrowRight".into(),
        code: String::new(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers {
            shift: true,
            ..ui::Modifiers::NONE
        },
        repeat: false,
    }));
    window.pump();

    for (text, cursor) in [("に", 1), ("日本", 1), ("日本語", 2)] {
        window.dispatch(Event::CompositionUpdate(ui::CompositionData {
            target: host,
            data: text.into(),
            cursor: Some((cursor, cursor)),
        }));
        window.pump();
        assert_eq!(field_text(&mut window, host), format!("{text}bc"));
        assert_eq!(value_of(&mut window, host), "abc");
        assert_eq!(caret_offset(&mut window), Some(cursor));
    }
    window.dispatch(Event::CompositionEnd(ui::CompositionData {
        target: host,
        data: "日本語".into(),
        cursor: None,
    }));
    window.pump();
    assert_eq!(value_of(&mut window, host), "日本語bc");
    assert_eq!(caret_offset(&mut window), Some(3));
    type_key(&mut window, "!");
    assert_eq!(value_of(&mut window, host), "日本語!bc");
}
