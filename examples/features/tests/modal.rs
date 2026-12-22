//! Modal `<dialog>` flow: opening must reveal the dialog (the widget
//! observes `open`/`modal`), and closing must release focus trapping
//! so the page is interactive again.

include!(concat!(env!("OUT_DIR"), "/app.rs"));

fn click(w: &mut ui::Window, target: ui::NodeId) {
    w.dispatch(ui::Event::Click(ui::MouseData {
        target: Some(target),
        x: 0.0,
        y: 0.0,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    w.pump();
}

fn style_of(w: &mut ui::Window, node: ui::NodeId) -> String {
    w.document()
        .dom()
        .element(node)
        .and_then(|e| e.attr("style").map(str::to_string))
        .unwrap_or_default()
}

#[test]
fn opening_shows_the_dialog_and_closing_releases_it() {
    let mut w = window();
    w.set_viewport(800.0, 600.0);
    w.pump();

    let open = w.document().by_id("open-modal").expect("open button");
    let close = w.document().by_id("close-modal").expect("close button");
    let modal = w.document().by_id("modal").expect("dialog");

    assert!(
        style_of(&mut w, modal).contains("display: none"),
        "dialog starts hidden: {}",
        style_of(&mut w, modal)
    );

    click(&mut w, open);
    let opened_style = style_of(&mut w, modal);
    assert!(
        !opened_style.contains("display: none"),
        "opening revealed the dialog: {opened_style:?}"
    );
    assert!(w.is_modal(modal), "dialog is modal");

    // It is actually painted (not just styled visible).
    let scene = w.scene().clone();
    assert!(
        scene
            .texts
            .iter()
            .any(|t| t.content.contains("Modal focus trapped")),
        "dialog content is painted"
    );
    // The blur precedes the translucent full-viewport tint.
    let blur = scene
        .order
        .iter()
        .position(|&(kind, i)| {
            kind == ui::paint::ORDER_BACKDROP && scene.rects[i as usize].blur == 6.0
        })
        .expect("modal backdrop blur");
    assert_eq!(scene.order[blur + 1].0, ui::paint::ORDER_RECT);
    assert!(
        {
            let r = &scene.rects[scene.order[blur + 1].1 as usize];
            r.color[3] > 0.1 && r.color[0] < 0.1 && r.width >= 800.0 && r.height >= 600.0
        },
        "::backdrop layer is painted: {:?}",
        scene
            .rects
            .iter()
            .map(|r| (r.x, r.y, r.width, r.height, r.color))
            .collect::<Vec<_>>()
    );

    // The close button inside the modal must still receive clicks.
    click(&mut w, close);
    assert!(!w.is_modal(modal), "closing released the modal trap");
    assert!(
        style_of(&mut w, modal).contains("display: none"),
        "closing hid the dialog: {}",
        style_of(&mut w, modal)
    );

    // And the page is interactive again: reopen it.
    click(&mut w, open);
    assert!(w.is_modal(modal), "reopened after close");
}

/// Center of a node's layout box, if it has one.
fn box_center(lb: &ui::layout::LayoutBox, node: ui::NodeId) -> Option<(f32, f32)> {
    if lb.node == Some(node) {
        return Some((lb.x + lb.width / 2.0, lb.y + lb.height / 2.0));
    }
    for c in &lb.children {
        if let Some(p) = box_center(c, node) {
            return Some(p);
        }
    }
    None
}

/// Center-ish point of a layout box containing text matching `needle`.
fn text_point(lb: &ui::layout::LayoutBox, needle: &str) -> Option<(f32, f32)> {
    if let Some(t) = &lb.text {
        if t.content.contains(needle) {
            return Some((lb.x + 2.0, lb.y + lb.height / 2.0));
        }
    }
    for c in &lb.children {
        if let Some(p) = text_point(c, needle) {
            return Some(p);
        }
    }
    None
}

#[test]
fn modal_blocks_text_selection_behind_the_backdrop() {
    let mut w = window();
    w.set_viewport(800.0, 600.0);
    w.pump();

    let open = w.document().by_id("open-modal").expect("open button");
    let modal = w.document().by_id("modal").expect("dialog");
    click(&mut w, open);
    assert!(w.is_modal(modal));
    w.document().set_selection(None);

    // Find text on the page behind the backdrop.
    let viewport = (800.0, 600.0);
    let point = {
        let lb = w.document().layout_tree(viewport);
        text_point(lb, "Recently added features").expect("hero text laid out")
    };

    // A press + drag over that text must not start a selection while
    // the modal is open.
    w.dispatch(ui::Event::MouseDown(ui::MouseData {
        target: None,
        x: point.0,
        y: point.1,
        button: ui::MouseButton::Left,
        buttons: 1,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    w.dispatch(ui::Event::MouseMove(ui::MouseData {
        target: None,
        x: point.0 + 30.0,
        y: point.1,
        button: ui::MouseButton::Left,
        buttons: 1,
        modifiers: ui::Modifiers::NONE,
        detail: 0,
        related_target: None,
    }));
    w.pump();

    assert!(
        w.document().selection().is_none(),
        "no text selection behind the modal"
    );
}

#[test]
fn real_pointer_click_on_close_inside_modal_works() {
    let mut w = window();
    w.set_viewport(800.0, 600.0);
    w.pump();

    let open = w.document().by_id("open-modal").expect("open button");
    let close = w.document().by_id("close-modal").expect("close button");
    let modal = w.document().by_id("modal").expect("dialog");

    click(&mut w, open);
    assert!(w.is_modal(modal));

    let viewport = (800.0, 600.0);
    let point = {
        let lb = w.document().layout_tree(viewport);
        // The Close button has no widget shadow; match its inner text.
        text_point(lb, "Close").expect("Close laid out")
    };
    let target = w.hit_test(point).expect("hit Close");
    w.dispatch(ui::Event::Click(ui::MouseData {
        target: Some(target),
        x: point.0,
        y: point.1,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    w.pump();

    assert!(
        !w.is_modal(modal),
        "clicking Close inside the modal closed it"
    );
    let _ = close;
}
