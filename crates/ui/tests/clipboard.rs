//! Clipboard: document-level copy/cut of the drag selection, paste
//! delivery to the focused element, and the component guard (widgets
//! handle their own clipboard keys).

use std::cell::RefCell;
use std::rc::Rc;

use ui::{Event, KeyData, KeyLocation, Modifiers, MouseButton, MouseData, Window};

const HTML: &str = r#"
<div id="p1"><p>hello world</p></div>
<div id="p2"><p>second paragraph</p></div>
"#;

fn text_box(window: &mut Window, content: &str) -> ui::layout::LayoutBox {
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    fn find(lb: &ui::layout::LayoutBox, content: &str) -> Option<ui::layout::LayoutBox> {
        if lb.text.as_ref().is_some_and(|t| t.content == content) {
            return Some(lb.clone());
        }
        lb.children.iter().find_map(|c| find(c, content))
    }
    find(&layout, content).expect("text run exists")
}

fn at_offset(lb: &ui::layout::LayoutBox, offset: usize) -> (f32, f32) {
    let run = lb.text.as_ref().unwrap();
    (lb.x + run.carets[offset] + 0.1, lb.y + lb.height / 2.0)
}

fn mouse(window: &mut Window, f: impl Fn(MouseData) -> Event, point: (f32, f32), buttons: u16) {
    window.dispatch(f(MouseData {
        target: None,
        x: point.0,
        y: point.1,
        button: MouseButton::Left,
        buttons,
        modifiers: Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
}

/// Drag-select from (box a, offset i) to (box b, offset j).
fn select(
    window: &mut Window,
    a: &ui::layout::LayoutBox,
    i: usize,
    b: &ui::layout::LayoutBox,
    j: usize,
) {
    mouse(window, Event::MouseDown, at_offset(a, i), 1);
    mouse(window, Event::MouseMove, at_offset(b, j), 1);
    mouse(window, Event::MouseUp, at_offset(b, j), 0);
}

fn ctrl(window: &mut Window, k: &str) {
    window.dispatch(Event::KeyDown(KeyData {
        target: Some(window.active_element()),
        key: k.into(),
        code: String::new(),
        location: KeyLocation::Standard,
        modifiers: Modifiers {
            shift: false,
            ctrl: true,
            alt: false,
            meta: false,
        },
        repeat: false,
    }));
    window.pump();
    window.pump(); // the Cut/Copy/Paste event follows the KeyDown
}

fn clipboard_events(window: &mut Window) -> Rc<RefCell<Vec<(String, String)>>> {
    let log = Rc::new(RefCell::new(Vec::new()));
    {
        let log = log.clone();
        let root = window.document().root();
        window.add_event_listener(root, move |_w, ev| match &ev.event {
            Event::Cut(d) => log.borrow_mut().push(("cut".into(), d.text.clone())),
            Event::Copy(d) => log.borrow_mut().push(("copy".into(), d.text.clone())),
            Event::Paste(d) => log.borrow_mut().push(("paste".into(), d.text.clone())),
            _ => {}
        });
    }
    log
}

#[test]
fn copy_drag_selection_to_clipboard() {
    let mut window = Window::from_html(HTML);
    window.pump();
    window.scene();
    let log = clipboard_events(&mut window);
    let hello = text_box(&mut window, "hello world");
    select(&mut window, &hello, 0, &hello, 5);

    ctrl(&mut window, "c");
    assert_eq!(window.clipboard_text().as_deref(), Some("hello"));
    assert_eq!(&*log.borrow(), &[("copy".to_string(), "hello".to_string())]);
}

#[test]
fn copy_across_paragraphs_joins_with_newline() {
    let mut window = Window::from_html(HTML);
    window.pump();
    window.scene();
    let hello = text_box(&mut window, "hello world");
    let second = text_box(&mut window, "second paragraph");
    select(&mut window, &hello, 6, &second, 6);

    ctrl(&mut window, "c");
    assert_eq!(
        window.clipboard_text().as_deref(),
        Some("world\nsecond"),
        "block boundary becomes a newline"
    );
}

#[test]
fn cut_copies_and_paste_delivers_to_the_focused_element() {
    let mut window = Window::from_html(HTML);
    window.pump();
    window.scene();
    let log = clipboard_events(&mut window);
    let hello = text_box(&mut window, "hello world");
    select(&mut window, &hello, 0, &hello, 5);

    // Cut copies but does not delete (document text is not editable).
    ctrl(&mut window, "x");
    assert_eq!(window.clipboard_text().as_deref(), Some("hello"));
    assert!(window.document().selection().is_some(), "selection kept");
    assert_eq!(&*log.borrow(), &[("cut".to_string(), "hello".to_string())]);

    // Paste delivers a Paste event to the focused element (the
    // document root here — clicking text focuses nothing).
    ctrl(&mut window, "v");
    assert_eq!(
        log.borrow().last().unwrap(),
        &("paste".to_string(), "hello".to_string()),
        "paste delivered with the clipboard text"
    );
}

#[test]
fn clipboard_keys_skip_components() {
    // A focused component handles its own clipboard keys — the
    // document-level default action must not also fire.
    struct Marker;
    impl ui::Component for Marker {}
    let mut window = Window::from_html(HTML);
    window.register_component("p", |host, window| {
        let doc = window.document();
        if doc
            .dom()
            .element(host)
            .and_then(|el| el.attr("tabindex"))
            .is_none()
        {
            doc.set_attribute(host, "tabindex", "0");
        }
        Box::new(Marker)
    });
    window.pump();
    window.scene();
    let log = clipboard_events(&mut window);
    let hello = text_box(&mut window, "hello world");
    select(&mut window, &hello, 0, &hello, 5);

    let p = window.document().query_selector("p").unwrap();
    assert!(window.focus(p));
    window.pump();
    ctrl(&mut window, "c");
    assert_eq!(window.clipboard_text(), None, "no document copy");
    assert!(log.borrow().is_empty(), "no Copy event");
}
