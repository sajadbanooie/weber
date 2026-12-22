//! Text selection: mouse drag over document text, shift+click
//! extension, clearing on outside clicks, Select events, and the
//! light-DOM boundary (shadow text is not mouse-selectable).

use ui::{Event, Modifiers, MouseButton, MouseData, Window};

const HTML: &str = r#"
<div id="p1"><p>hello world</p></div>
<div id="p2"><p>second paragraph</p></div>
"#;

fn fixture() -> Window {
    let mut window = Window::from_html(HTML);
    window.pump();
    window.scene();
    window
}

/// The layout box of the text run whose content is exactly `content`.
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

/// The point at char boundary `offset` in the run.
fn at_offset(lb: &ui::layout::LayoutBox, offset: usize) -> (f32, f32) {
    let run = lb.text.as_ref().unwrap();
    (lb.x + run.carets[offset] + 0.1, lb.y + lb.height / 2.0)
}

/// Just inside the last char of the run (the end boundary itself is
/// the box edge — outside it is not a text hit).
fn at_end(lb: &ui::layout::LayoutBox) -> (f32, f32) {
    let run = lb.text.as_ref().unwrap();
    (
        lb.x + run.carets[run.carets.len() - 1] - 0.4,
        lb.y + lb.height / 2.0,
    )
}

fn mouse_event(
    f: impl Fn(MouseData) -> Event,
    point: (f32, f32),
    buttons: u16,
    shift: bool,
) -> Event {
    f(MouseData {
        target: None,
        x: point.0,
        y: point.1,
        button: MouseButton::Left,
        buttons,
        modifiers: Modifiers {
            shift,
            ..Modifiers::NONE
        },
        detail: 1,
        related_target: None,
    })
}

fn down(window: &mut Window, point: (f32, f32), shift: bool) {
    window.dispatch(mouse_event(Event::MouseDown, point, 1, shift));
    window.pump();
}

fn drag(window: &mut Window, point: (f32, f32)) {
    window.dispatch(mouse_event(Event::MouseMove, point, 1, false));
    window.pump();
}

fn up(window: &mut Window, point: (f32, f32)) {
    window.dispatch(mouse_event(Event::MouseUp, point, 0, false));
    window.pump();
}

/// Highlight rects in the current scene (the selection color).
fn highlights(window: &mut Window) -> Vec<(f32, f32, f32, f32)> {
    window
        .scene()
        .rects
        .iter()
        .filter(|r| (r.color[3] - 0.35).abs() < 0.01 && r.color[2] == 1.0)
        .map(|r| (r.x, r.y, r.width, r.height))
        .collect()
}

fn selection(window: &mut Window) -> Option<(ui::TextPoint, ui::TextPoint)> {
    window.document().selection()
}

#[test]
fn drag_selects_text_and_paints_highlight() {
    let mut window = fixture();
    let selects = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    {
        let selects = selects.clone();
        let root = window.document().root();
        window.add_event_listener(root, move |_w, ev| {
            if let Event::Select { target } = &ev.event {
                selects.borrow_mut().push(*target);
            }
        });
    }
    let hello = text_box(&mut window, "hello world");

    down(&mut window, at_offset(&hello, 0), false);
    drag(&mut window, at_offset(&hello, 5));
    up(&mut window, at_offset(&hello, 5));

    let (a, f) = selection(&mut window).expect("selection exists");
    assert_eq!(a.offset, 0);
    assert_eq!(f.offset, 5, "anchor at 0, focus at 5");
    assert_eq!(a.node, f.node, "same text node");

    // The highlight covers exactly 'hello' (carets 0..5).
    let run = hello.text.as_ref().unwrap();
    let hl = highlights(&mut window);
    assert_eq!(hl.len(), 1, "one highlight rect");
    let (x, _y, w, _h) = hl[0];
    assert!((x - (hello.x + run.carets[0])).abs() < 0.6);
    assert!((w - (run.carets[5] - run.carets[0])).abs() < 0.6);

    assert!(!selects.borrow().is_empty(), "Select events fired");
}

#[test]
fn drag_across_paragraphs_highlights_both() {
    let mut window = fixture();
    let hello = text_box(&mut window, "hello world");
    let second = text_box(&mut window, "second paragraph");

    down(&mut window, at_offset(&hello, 6), false); // start of 'world'
    drag(&mut window, at_offset(&second, 6)); // into 'paragraph'
    up(&mut window, at_offset(&second, 6));

    let (a, f) = selection(&mut window).expect("selection exists");
    assert_ne!(a.node, f.node, "spans two text nodes");

    let hl = highlights(&mut window);
    assert_eq!(hl.len(), 2, "one highlight per line");
    // First highlight: 'world' to the end of line 1.
    let run = hello.text.as_ref().unwrap();
    let w = hl[0].2;
    assert!(
        (w - (run.carets[11] - run.carets[6])).abs() < 0.6,
        "'world' highlighted"
    );
}

#[test]
fn shift_click_extends_and_outside_click_clears() {
    let mut window = fixture();
    let hello = text_box(&mut window, "hello world");

    down(&mut window, at_offset(&hello, 0), false);
    up(&mut window, at_offset(&hello, 0));
    assert!(selection(&mut window).is_some(), "collapsed caret");

    down(&mut window, at_end(&hello), true); // shift+click near the end
    let (a, f) = selection(&mut window).unwrap();
    assert_eq!((a.offset, f.offset), (0, 11), "extended to the click point");
    up(&mut window, at_end(&hello));

    // Press on empty space (no text box there) clears the selection.
    down(&mut window, (700.0, 550.0), false);
    assert!(selection(&mut window).is_none(), "cleared");
    assert!(highlights(&mut window).is_empty(), "no highlight remains");
}

#[test]
fn shadow_tree_text_is_not_mouse_selectable() {
    struct Marker;
    impl ui::Component for Marker {}
    let mut window = Window::from_html(r#"<x-ro></x-ro><p>light text</p>"#);
    window.register_component("x-ro", |host, window| {
        let doc = window.document();
        let root = doc.dom_mut().attach_shadow(host);
        let span = doc.create_element("span");
        let t = doc.dom_mut().create_text("shadow text");
        doc.append(span, t);
        doc.append(root, span);
        Box::new(Marker)
    });
    window.pump();
    window.scene();

    let shadow_text = text_box(&mut window, "shadow text");
    down(&mut window, at_offset(&shadow_text, 2), false);
    up(&mut window, at_offset(&shadow_text, 2));
    assert!(
        selection(&mut window).is_none(),
        "shadow text not selectable by mouse"
    );

    // The light paragraph still selects.
    let light = text_box(&mut window, "light text");
    down(&mut window, at_offset(&light, 0), false);
    drag(&mut window, at_offset(&light, 5));
    up(&mut window, at_offset(&light, 5));
    assert!(selection(&mut window).is_some());
}

#[test]
fn drag_past_the_edge_autoscrolls_extends_and_clips() {
    // A 60px-tall scroll container with many lines.
    let items: String = (0..10).map(|i| format!("<p>item {i:02}</p>")).collect();
    let html = format!(
        r#"<div id="list">{items}</div>
        <style>#list {{ width: 200px; height: 60px; overflow-y: auto; }}</style>"#
    );
    let mut window = Window::from_html(&html);
    window.pump();
    window.scene();
    let list = window.document().by_id("list").unwrap();

    window.advance_time(std::time::Duration::ZERO);
    let first = text_box(&mut window, "item 00");
    // Start the drag on the first line.
    down(&mut window, at_offset(&first, 0), false);
    let (anchor, _) = selection(&mut window).unwrap();
    assert_eq!(anchor.offset, 0);

    // Drag BELOW the container: off the text → auto-scroll + extend.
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
    let lb = find(&layout, list).unwrap().clone();
    let below = (lb.x + 15.0, lb.y + lb.height + 30.0);
    drag(&mut window, below);
    assert_eq!(
        window.document().scroll_offset(list).1,
        30.0,
        "auto-scrolled"
    );

    let (a, f) = selection(&mut window).unwrap();
    assert_eq!(a, anchor, "anchor preserved (its text may be clipped away)");
    assert_ne!(f.node, a.node, "selection extended to newly revealed text");

    // Repeated samples do not accelerate the frame clock.
    let passes = window.document().relayout_count();
    drag(&mut window, below);
    assert_eq!(window.document().scroll_offset(list).1, 30.);
    window.advance_time(std::time::Duration::from_secs_f64(1. / 60.));
    window.scene();
    assert_eq!(window.document().relayout_count(), passes);
    assert_eq!(window.document().scroll_offset(list).1, 60.0);
    let focus = selection(&mut window).unwrap().1;
    let _ = window.document().dom_mut(); // Force the reference layout.
    let edge = (below.0, lb.y + lb.height - 1.);
    assert_eq!(window.document().hit_text(edge, (800., 600.)), Some(focus));
    let (a2, _) = selection(&mut window).unwrap();
    assert_eq!(
        a2, anchor,
        "anchor still preserved after scrolling out of view"
    );

    // The highlight rects respect clipping: each carries a clip rect.
    let hl = highlights(&mut window);
    assert!(!hl.is_empty());
    // (recompute with clips)
    let scene = window.scene().clone();
    let sel_rects: Vec<_> = scene
        .rects
        .iter()
        .filter(|r| (r.color[3] - 0.35).abs() < 0.01 && r.color[2] == 1.0)
        .collect();
    assert!(!sel_rects.is_empty());
    assert!(
        sel_rects.iter().all(|r| r.clip.is_some()),
        "highlights inside a scroller carry the clip"
    );
    let _ = hl;
    up(&mut window, below);
    assert!(!window.wants_frame());
}

#[test]
fn stationary_selection_is_frame_rate_independent_and_stops() {
    use std::time::Duration;
    fn trace(hz: u32) -> (f32, String) {
        let mut w = Window::from_html(&format!(
            "<style>body{{margin:0}} #list{{height:60px;overflow:auto}}</style><div id=list>{}</div>",
            (0..100)
                .map(|i| format!("<div>line {i}</div>"))
                .collect::<String>()
        ));
        w.advance_time(Duration::ZERO);
        w.scene();
        let list = w.document().by_id("list").unwrap();
        let first = text_box(&mut w, "line 0");
        down(&mut w, at_offset(&first, 0), false);
        drag(&mut w, (10., 65.));
        for _ in 0..hz {
            assert!(w.wants_frame());
            w.advance_time(Duration::from_secs_f64(1. / f64::from(hz)));
            w.scene();
        }
        let offset = w.document().scroll_offset(list).1;
        let text = w.document().selected_text((800., 600.)).unwrap();
        assert!((offset - 305.).abs() < 0.01);
        assert!(text.contains("line 10"));
        w.advance_time(Duration::from_secs(30));
        w.scene();
        w.advance_time(Duration::from_millis(17));
        w.scene();
        assert!(!w.wants_frame());
        drag(&mut w, (10., -5.));
        assert!(w.wants_frame());
        w.cancel_drag();
        assert!(!w.wants_frame());
        (offset, text)
    }
    let a = trace(60);
    let b = trace(120);
    assert!((a.0 - b.0).abs() < 0.01);
    assert_eq!(a.1, b.1);
}
