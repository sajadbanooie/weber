//! The `<textarea>` component: multi-line typing, line-aware caret
//! movement, Enter/Backspace line splits and merges, placeholder,
//! BeforeInput/Input events.

use std::cell::RefCell;
use std::rc::Rc;

use ui::{Event, InputKind, Window};
use widgets::register_textarea;

/// A window with the textarea component registered and one `<textarea>`.
fn fixture(attr: &str) -> (Window, ui::dom::NodeId) {
    let mut window = Window::from_html(&format!(r#"<textarea id="t" {attr}></textarea>"#));
    register_textarea(&mut window);
    window.pump();
    let host = window.document().query_selector("textarea").unwrap();
    (window, host)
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

/// The rendered line texts in the shadow field.
fn lines(window: &mut Window, host: ui::dom::NodeId) -> Vec<String> {
    let doc = window.document();
    let shadow = doc.dom().shadow_root(host).unwrap();
    let field = doc.dom().children(shadow)[0];
    doc.dom()
        .children(field)
        .iter()
        .map(|&span| {
            doc.dom()
                .children(span)
                .first()
                .and_then(|&t| doc.dom().text(t))
                .unwrap_or("")
                .to_string()
        })
        .collect()
}

/// The painted caret's (line, column): its text node looked up among
/// the field's line spans. (The caret is painted by the document,
/// not a character in the text.)
fn caret_pos(window: &mut Window, host: ui::dom::NodeId) -> (usize, usize) {
    let (p, _) = window.document().caret().expect("caret painted");
    let doc = window.document();
    let shadow = doc.dom().shadow_root(host).unwrap();
    let field = doc.dom().children(shadow)[0];
    let line = doc
        .dom()
        .children(field)
        .iter()
        .position(|&span| doc.dom().children(span).first().copied() == Some(p.node))
        .expect("caret on a line");
    (line, p.offset)
}

#[test]
fn multiline_typing_and_caret() {
    let (mut window, host) = fixture("");
    assert!(window.focus(host));
    window.pump();

    type_str(&mut window, "ab");
    key(&mut window, "Enter");
    type_str(&mut window, "c");

    assert_eq!(value(&mut window, host), "ab\nc");
    let ls = lines(&mut window, host);
    assert_eq!(ls, vec!["ab".to_string(), "c".to_string()]);
    assert_eq!(caret_pos(&mut window, host), (1, 1), "caret in line 2");

    // ArrowUp crosses to line 1, keeping (approximately) the column.
    key(&mut window, "ArrowUp");
    assert_eq!(caret_pos(&mut window, host), (0, 1));

    // To the end of line 1, then ArrowRight wraps to line 2 start.
    key(&mut window, "ArrowRight");
    key(&mut window, "ArrowRight");
    assert_eq!(caret_pos(&mut window, host), (1, 0));
}

#[test]
fn backspace_merges_lines() {
    let (mut window, host) = fixture("");
    window.focus(host);
    window.pump();
    type_str(&mut window, "ab");
    key(&mut window, "Enter");
    type_str(&mut window, "c");

    key(&mut window, "Backspace"); // delete 'c'
    assert_eq!(value(&mut window, host), "ab\n");
    key(&mut window, "Backspace"); // merge the empty line 2 into line 1
    assert_eq!(value(&mut window, host), "ab");
    let ls = lines(&mut window, host);
    assert_eq!(ls, vec!["ab".to_string()]);
    assert_eq!(
        caret_pos(&mut window, host),
        (0, 2),
        "caret at the merge point"
    );
}

#[test]
fn enter_emits_insert_line_break_events() {
    let (mut window, host) = fixture("");
    let events: Rc<RefCell<Vec<(InputKind, Option<String>)>>> = Rc::new(RefCell::new(Vec::new()));
    {
        let events = events.clone();
        window.add_event_listener(host, move |_w, ev| match &ev.event {
            Event::BeforeInput(d) | Event::Input(d) => {
                events.borrow_mut().push((d.kind.clone(), d.data.clone()));
            }
            _ => {}
        });
    }
    window.focus(host);
    window.pump();
    type_str(&mut window, "x");
    key(&mut window, "Enter");
    window.pump(); // flush the queued input events

    let evs = events.borrow();
    assert!(
        evs.iter()
            .any(|(k, d)| *k == InputKind::InsertText && d.as_deref() == Some("x")),
        "insert text event: {evs:?}"
    );
    assert!(
        evs.iter()
            .any(|(k, d)| *k == InputKind::Other("insertLineBreak".into())
                && d.as_deref() == Some("x\n")),
        "line break event with the full value: {evs:?}"
    );
}

#[test]
fn placeholder_and_initial_content() {
    // Placeholder shows when empty and blurred.
    let (mut window, host) = fixture(r#"placeholder="notes""#);
    let ls = lines(&mut window, host);
    assert_eq!(ls, vec!["notes".to_string()]);

    // Initial value falls back to the element's text content.
    let mut window = Window::from_html("<textarea>line one\nline two</textarea>");
    register_textarea(&mut window);
    window.pump();
    let host = window.document().query_selector("textarea").unwrap();
    assert_eq!(value(&mut window, host), "line one\nline two");
    assert_eq!(
        lines(&mut window, host),
        vec!["line one".to_string(), "line two".to_string()]
    );
}

/// The caret rect painted into the scene (a 1.5px bar in the caret
/// color), if any.
fn painted_caret(window: &mut Window) -> Option<ui::paint::RectItem> {
    let caret_color = [0.1, 0.1, 0.1, 1.0]; // the raw CARET color (not via color_u8)
    window
        .scene()
        .rects
        .iter()
        .find(|r| r.color == caret_color)
        .cloned()
}

#[test]
fn the_caret_renders_on_an_empty_line() {
    let (mut window, host) = fixture("");
    window.focus(host);
    window.pump();
    type_str(&mut window, "hi");
    key(&mut window, "Enter"); // caret at the start of an empty line
    let caret = painted_caret(&mut window);
    assert!(caret.is_some(), "caret on the empty second line must paint");
}

#[test]
fn caret_paints_at_the_right_spot_across_newlines() {
    let (mut window, host) = fixture("");
    window.focus(host);
    window.pump();
    type_str(&mut window, "ab");
    let line1 = painted_caret(&mut window).expect("caret on line 1");
    key(&mut window, "Enter");
    let empty = painted_caret(&mut window).expect("caret on empty line 2");
    assert!(empty.y > line1.y, "caret moved down a line");
    assert!(empty.x < line1.x, "caret back to the line start");
    type_str(&mut window, "c");
    let after_c = painted_caret(&mut window).expect("caret after 'c'");
    assert_eq!(after_c.y, empty.y, "still on line 2");
    assert!(after_c.x > empty.x, "advanced past 'c'");
    key(&mut window, "ArrowUp");
    assert_eq!(caret_pos(&mut window, host), (0, 1));
    key(&mut window, "ArrowDown");
    assert_eq!(caret_pos(&mut window, host), (1, 1));
}

#[test]
fn vertical_movement_crosses_empty_lines() {
    let (mut window, host) = fixture("");
    window.focus(host);
    window.pump();
    type_str(&mut window, "a");
    key(&mut window, "Enter");
    key(&mut window, "Enter");
    type_str(&mut window, "b");
    assert_eq!(value(&mut window, host), "a\n\nb");
    assert_eq!(caret_pos(&mut window, host), (2, 1));

    // Up onto the empty middle line, up again to line 1, and back.
    key(&mut window, "ArrowUp");
    assert_eq!(caret_pos(&mut window, host), (1, 0), "onto the empty line");
    assert!(painted_caret(&mut window).is_some(), "caret paints there");
    key(&mut window, "ArrowUp");
    assert_eq!(caret_pos(&mut window, host), (0, 0));
    key(&mut window, "ArrowDown");
    assert_eq!(
        caret_pos(&mut window, host),
        (1, 0),
        "down onto the empty line"
    );
    key(&mut window, "ArrowDown");
    assert_eq!(caret_pos(&mut window, host), (2, 0));
}

#[test]
fn enter_splits_midline_and_at_line_start() {
    let (mut window, host) = fixture("");
    window.focus(host);
    window.pump();
    type_str(&mut window, "ab");
    key(&mut window, "ArrowLeft");
    key(&mut window, "Enter");
    assert_eq!(value(&mut window, host), "a\nb");
    assert_eq!(caret_pos(&mut window, host), (1, 0));

    key(&mut window, "Home");
    key(&mut window, "Enter");
    assert_eq!(value(&mut window, host), "a\n\nb");
    assert_eq!(caret_pos(&mut window, host), (2, 0));
}

#[test]
fn caret_after_a_trailing_space_advances() {
    let mut window = Window::from_html(r#"<textarea id="t">ab </textarea>"#);
    widgets::register_textarea(&mut window);
    window.pump();
    let host = window.document().by_id("t").unwrap();
    window.focus(host);
    window.pump();
    window.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(host),
        key: "End".into(),
        code: String::new(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers::NONE,
        repeat: false,
    }));
    window.pump();
    let scene = window.scene().clone();
    let caret = scene
        .rects
        .iter()
        .find(|r| (r.width - 1.5).abs() < 0.01 && r.color[0] < 0.2 && r.color[1] < 0.2)
        .expect("caret rect");
    // The caret sits exactly at the run's caret PAST the trailing
    // space (offset 3), not at the 'b' advance.
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    fn first_text(lb: &ui::layout::LayoutBox, out: &mut Option<ui::layout::LayoutBox>) {
        if out.is_none()
            && lb
                .text
                .as_ref()
                .is_some_and(|t| t.content.starts_with("ab"))
        {
            *out = Some(lb.clone());
        }
        for c in &lb.children {
            first_text(c, out);
        }
    }
    let mut run = None;
    first_text(&layout, &mut run);
    let run = run.expect("the ab run");
    let expect = run.text.as_ref().unwrap().carets[3];
    assert!(
        (caret.x + 0.75 - (run.x + expect)).abs() < 0.5,
        "caret at the post-space caret: {} vs {}",
        caret.x,
        run.x + expect
    );
}

#[test]
fn ime_multiline_preedit_cancels_on_blur_and_commit_moves_caret() {
    let (mut window, host) = fixture(r#"value="base""#);
    window.focus(host);
    window.pump();
    let preedit = Event::CompositionUpdate(ui::CompositionData {
        target: host,
        data: "日\n本".into(),
        cursor: Some((3, 3)),
    });
    window.dispatch(preedit.clone());
    window.pump();
    assert_eq!(lines(&mut window, host), ["base日", "本"]);
    assert_eq!(value(&mut window, host), "base");
    assert_eq!(window.document().caret().unwrap().0.offset, 1);

    window.blur();
    window.pump();
    assert_eq!(lines(&mut window, host), ["base"]);
    window.dispatch(Event::CompositionEnd(ui::CompositionData {
        target: host,
        data: "ignored".into(),
        cursor: None,
    }));
    window.pump();
    assert_eq!(value(&mut window, host), "base");

    window.focus(host);
    window.pump();
    window.dispatch(preedit);
    window.dispatch(Event::CompositionEnd(ui::CompositionData {
        target: host,
        data: "日\r\n本".into(),
        cursor: None,
    }));
    window.pump();
    key(&mut window, "!");
    assert_eq!(value(&mut window, host), "base日\n本!");
}
