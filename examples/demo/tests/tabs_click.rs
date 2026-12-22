include!(concat!(env!("OUT_DIR"), "/app.rs"));

#[test]
fn clicking_a_tab_header_switches_the_panel() {
    let mut window = window();
    window.pump();
    window.scene();
    let tabs = window.document().by_id("demotabs").unwrap();
    // Find the "Second" header text and click it.
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    fn find_text(
        lb: &ui::layout::LayoutBox,
        needle: &str,
        out: &mut Option<ui::layout::LayoutBox>,
    ) {
        if lb.text.as_ref().is_some_and(|t| t.content == needle) {
            *out = Some(lb.clone());
        }
        for c in &lb.children {
            find_text(c, needle, out);
        }
    }
    let mut hit = None;
    find_text(&layout, "Second", &mut hit);
    let b = hit.expect("Second header in layout");
    let point = (b.x + 2.0, b.y + b.height / 2.0);
    let target = window.hit_test(point).expect("header hit");
    println!(
        "hit target: {target:?} kind={:?}",
        window.document().dom().kind(target)
    );
    // The full winit sequence: down, up, click.
    for ev in [
        ui::Event::MouseDown(ui::MouseData {
            target: Some(target),
            x: point.0,
            y: point.1,
            button: ui::MouseButton::Left,
            buttons: 1,
            modifiers: ui::Modifiers::NONE,
            detail: 1,
            related_target: None,
        }),
        ui::Event::MouseUp(ui::MouseData {
            target: Some(target),
            x: point.0,
            y: point.1,
            button: ui::MouseButton::Left,
            buttons: 0,
            modifiers: ui::Modifiers::NONE,
            detail: 1,
            related_target: None,
        }),
        ui::Event::Click(ui::MouseData {
            target: Some(target),
            x: point.0,
            y: point.1,
            button: ui::MouseButton::Left,
            buttons: 0,
            modifiers: ui::Modifiers::NONE,
            detail: 1,
            related_target: None,
        }),
    ] {
        window.dispatch(ev);
        window.pump();
        let sel = window
            .document()
            .dom()
            .element(tabs)
            .and_then(|el| el.attr("selected"))
            .map(str::to_string);
        println!("after event: selected={sel:?}");
    }
    let selected = window
        .document()
        .dom()
        .element(tabs)
        .and_then(|el| el.attr("selected"))
        .map(str::to_string);
    assert_eq!(selected.as_deref(), Some("1"), "the second panel selected");

    // And the panel actually switches on screen.
    let texts: Vec<_> = window
        .scene()
        .texts
        .iter()
        .map(|t| t.content.clone())
        .collect();
    println!("scene texts: {texts:?}");
    assert!(
        texts.iter().any(|t| t.contains("second panel")),
        "second panel now visible"
    );
    assert!(
        !texts.iter().any(|t| t.contains("first panel")),
        "first panel now hidden"
    );
}
