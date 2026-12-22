//! The group widget: `<ui-tabs>` with `<ui-tab>`/`<ui-panel>` items —
//! containment and pair association, selection, change events.

use std::cell::RefCell;
use std::rc::Rc;

use ui::{Event, Window};
use widgets::register_tabs;

/// All scene text, runs joined per line and lines by newlines
/// (shaping may split text into runs).
fn scene_text(window: &mut Window) -> String {
    let scene = window.scene();
    let mut out = String::new();
    let mut last_y: Option<f32> = None;
    for t in &scene.texts {
        match last_y {
            Some(y) if (t.y - y).abs() <= 8.0 => out.push_str(&t.content),
            _ => {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&t.content);
            }
        }
        last_y = Some(t.y);
    }
    out
}

fn contains(s: &str, needle: &str) -> bool {
    s.contains(needle)
}

fn click_at_text(window: &mut Window, needle: &str) {
    // Hit-test at the header text's position and click what it returns.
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
    find_text(&layout, needle, &mut hit);
    let b = hit.unwrap_or_else(|| panic!("text {needle:?} in layout"));
    let point = (b.x + 2.0, b.y + b.height / 2.0);
    let target = window.hit_test(point).expect("header hit");
    for ev in [
        Event::MouseDown(ui::MouseData {
            target: Some(target),
            x: point.0,
            y: point.1,
            button: ui::MouseButton::Left,
            buttons: 1,
            modifiers: ui::Modifiers::NONE,
            detail: 1,
            related_target: None,
        }),
        Event::MouseUp(ui::MouseData {
            target: Some(target),
            x: point.0,
            y: point.1,
            button: ui::MouseButton::Left,
            buttons: 0,
            modifiers: ui::Modifiers::NONE,
            detail: 1,
            related_target: None,
        }),
        Event::Click(ui::MouseData {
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
    }
}

fn changes(window: &mut Window, host: ui::dom::NodeId) -> Rc<RefCell<Vec<String>>> {
    let log = Rc::new(RefCell::new(Vec::new()));
    let l = log.clone();
    window.add_event_listener(host, move |_w, ev| {
        if let Event::Custom { name, detail, .. } = &ev.event {
            if name == "change" {
                l.borrow_mut().push(detail.clone().unwrap_or_default());
            }
        }
    });
    log
}

#[test]
fn containment_group_renders_and_selects() {
    let mut window = Window::from_html(
        r#"<ui-tabs id="tabs">
             <ui-tab title="One">first content</ui-tab>
             <ui-tab title="Two">second content</ui-tab>
           </ui-tabs>"#,
    );
    register_tabs(&mut window);
    window.pump();
    let host = window.document().by_id("tabs").unwrap();
    let log = changes(&mut window, host);

    // Both headers, first panel visible, second hidden.
    let text = scene_text(&mut window);
    assert!(contains(&text, "One"), "header One: {text}");
    assert!(contains(&text, "Two"), "header Two: {text}");
    assert!(contains(&text, "first content"));
    assert!(!contains(&text, "second content"), "panel 2 hidden");

    // Click header "Two": selection flips, change fires (composed).
    click_at_text(&mut window, "Two");
    let text = scene_text(&mut window);
    assert!(!contains(&text, "first content"), "panel 1 hidden");
    assert!(contains(&text, "second content"), "panel 2 shown");
    assert_eq!(&*log.borrow(), &["1".to_string()], "change with the index");
    let selected = window
        .document()
        .dom()
        .element(host)
        .and_then(|el| el.attr("selected"))
        .map(str::to_string);
    assert_eq!(
        selected.as_deref(),
        Some("1"),
        "attribute is the state of record"
    );
}

#[test]
fn pair_group_links_header_and_panel_by_id() {
    let mut window = Window::from_html(
        r#"<ui-tabs id="tabs">
             <ui-tab for="p1">General</ui-tab>
             <ui-tab for="p2">Advanced</ui-tab>
             <ui-panel id="p1">general content</ui-panel>
             <ui-panel id="p2">advanced content</ui-panel>
           </ui-tabs>"#,
    );
    register_tabs(&mut window);
    window.pump();
    let text = scene_text(&mut window);
    assert!(contains(&text, "General"), "header from the tab text");
    assert!(contains(&text, "Advanced"));
    assert!(contains(&text, "general content"), "paired panel shown");
    assert!(!contains(&text, "advanced content"), "other panel hidden");
    // The header-only tab itself is not rendered.
    // The header-only tab itself is not rendered (its label is a
    // shadow header div, not the tab's own text box).
}

#[test]
fn attribute_driven_selection() {
    let mut window = Window::from_html(
        r#"<ui-tabs id="tabs" selected="1">
             <ui-tab title="A">content a</ui-tab>
             <ui-tab title="B">content b</ui-tab>
           </ui-tabs>"#,
    );
    register_tabs(&mut window);
    window.pump();
    let text = scene_text(&mut window);
    assert!(
        contains(&text, "content b"),
        "initial selected attr honored"
    );

    // A module drives the group via the attribute.
    let host = window.document().by_id("tabs").unwrap();
    window.set_attribute(host, "selected", "0");
    window.pump();
    let text = scene_text(&mut window);
    assert!(contains(&text, "content a"), "external selection works");
}

#[test]
fn dynamically_added_items_rebuild() {
    let mut window =
        Window::from_html(r#"<ui-tabs id="tabs"><ui-tab title="A">content a</ui-tab></ui-tabs>"#);
    register_tabs(&mut window);
    window.pump();
    let host = window.document().by_id("tabs").unwrap();
    let new = window.document().create_element("ui-tab");
    window.document().set_attribute(new, "title", "B");
    let text = window.document().dom_mut().create_text("content b");
    window.document().append(new, text);
    window.document().append(host, new);
    window.pump(); // SlotChange → rebuild
    let text = scene_text(&mut window);
    assert!(contains(&text, "B"), "new header appears: {text}");
}
