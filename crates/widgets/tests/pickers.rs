//! Exercise the built-in dialogs through the same hit testing as a desktop shell.
use ui::{Event, Modifiers, MouseButton, MouseData, NodeId, Window};

fn fixture(attrs: &str) -> (Window, NodeId) {
    let mut w = Window::from_html(&format!(r#"<form><input name="value" {attrs}></form>"#));
    widgets::register_all(&mut w);
    w.set_viewport(720., 520.);
    w.pump();
    let host = w.document().query_selector("input").unwrap();
    (w, host)
}
fn click(w: &mut Window, target: NodeId) {
    w.dispatch(Event::Click(MouseData {
        target: Some(target),
        x: 0.,
        y: 0.,
        button: MouseButton::Left,
        buttons: 0,
        modifiers: Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    w.pump();
}
fn key(w: &mut Window, key: &str) {
    w.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(w.active_element()),
        key: key.into(),
        code: String::new(),
        location: ui::KeyLocation::Standard,
        modifiers: Modifiers::NONE,
        repeat: false,
    }));
    w.pump();
}
fn action(w: &mut Window, name: &str) -> Option<NodeId> {
    let doc = w.document();
    doc.query_selector_all("dialog div")
        .into_iter()
        .find(|&n| doc.dom().element(n).unwrap().attr("data-action") == Some(name))
}
fn pick(w: &mut Window, name: &str) {
    let n = action(w, name).unwrap_or_else(|| panic!("missing {name}"));
    fn find(b: &ui::layout::LayoutBox, n: NodeId) -> Option<(f32, f32)> {
        if b.node == Some(n) {
            assert!(b.width > 0. && b.height > 0.);
            return Some((b.x + b.width / 2., b.y + b.height / 2.));
        }
        b.children.iter().find_map(|c| find(c, n))
    }
    let vp = w.viewport();
    let point = find(w.document().layout_tree(vp), n).unwrap();
    assert!(
        point.0 > 0. && point.0 < vp.0 && point.1 > 0. && point.1 < vp.1,
        "{name}: {point:?}"
    );
    let hit = w.hit_test(point).unwrap();
    assert_eq!(hit, n, "{name}: {point:?}");
    click(w, hit);
}
fn value(w: &mut Window) -> String {
    let form = w.document().query_selector("form").unwrap();
    w.form_data(form).get("value").unwrap_or_default().into()
}

#[test]
fn date_navigates_leap_month_and_respects_limits() {
    let (mut w, h) = fixture("type=date value=2024-01-30 min=2024-01-25 max=2024-03-01");
    click(&mut w, h);
    assert!(w.modal_open());
    assert!(action(&mut w, "2024-01-24").is_none());
    pick(&mut w, "next-month");
    pick(&mut w, "2024-02-29");
    assert_eq!(value(&mut w), "2024-01-30");
    pick(&mut w, "apply");
    assert_eq!(value(&mut w), "2024-02-29");
    assert!(!w.modal_open());
    assert_eq!(w.active_element(), h);
}

#[test]
fn color_stages_swatch_and_fine_adjustments_until_apply() {
    let (mut w, h) = fixture("type=color value=#000000");
    w.focus(h);
    w.pump();
    key(&mut w, "F4");
    pick(&mut w, "#2563eb");
    key(&mut w, "Escape");
    assert!(!w.modal_open());
    assert_eq!(value(&mut w), "#000000");
    assert_eq!(w.active_element(), h);
    click(&mut w, h);
    pick(&mut w, "#2563eb");
    pick(&mut w, "rgb-0-1");
    pick(&mut w, "rgb-2--16");
    pick(&mut w, "apply");
    assert_eq!(value(&mut w), "#2663db");
}

#[test]
fn file_chooser_navigates_folders_and_submits_only_basename() {
    let (mut w, h) = fixture("type=file");
    click(&mut w, h);
    assert!(w.modal_open());
    fn choose(w: &mut Window, label: &str) {
        let doc = w.document();
        let id = doc
            .query_selector_all("dialog div")
            .into_iter()
            .find(|&n| {
                doc.text_content(n) == label
                    && doc.dom().element(n).unwrap().attr("data-action").is_some()
            })
            .unwrap();
        let name = doc
            .dom()
            .element(id)
            .unwrap()
            .attr("data-action")
            .unwrap()
            .to_owned();
        pick(w, &name)
    }
    choose(&mut w, "src/");
    pick(&mut w, "up");
    choose(&mut w, "Cargo.toml");
    assert_eq!(value(&mut w), "");
    pick(&mut w, "apply");
    assert_eq!(value(&mut w), "Cargo.toml");
    assert_eq!(w.active_element(), h);
}

#[test]
fn disabled_readonly_and_cancelled_controls_do_not_open() {
    for attrs in [
        "type=date readonly",
        "type=color disabled",
        "type=file disabled",
    ] {
        let (mut w, h) = fixture(attrs);
        click(&mut w, h);
        assert!(!w.modal_open());
    }
    let (mut w, h) = fixture("type=date");
    w.add_event_listener(h, |_, ev| ev.prevent_default());
    click(&mut w, h);
    assert!(!w.modal_open());
}

#[test]
fn date_picker_clears_the_editing_caret_and_compares_extended_years() {
    let (mut w, h) = fixture("type=date value=10000-01-02 min=9999-12-30 max=10000-01-03");
    w.focus(h);
    w.pump();
    assert!(w.document().caret().is_some());
    key(&mut w, "F4");
    assert!(w.document().caret().is_none());
    assert!(action(&mut w, "10000-01-04").is_none());
    pick(&mut w, "10000-01-03");
    pick(&mut w, "apply");
    assert_eq!(value(&mut w), "10000-01-03");
    assert_eq!(w.active_element(), h);
}

#[test]
fn picker_author_styles_survive_navigation() {
    let mut w = Window::from_html(
        r#"<style>
        :root { --popup-background: #ff00ff; --popup-color: red; }
        dialog[data-picker] { color: #00ff00; }
        dialog [data-action="apply"] { background: #0000ff; }
    </style><input type=date value=2024-01-30>"#,
    );
    widgets::register_all(&mut w);
    w.set_viewport(720., 520.);
    w.pump();
    let host = w.document().query_selector("input").unwrap();
    click(&mut w, host);
    for _ in 0..2 {
        let scene = w.scene();
        assert!(scene.rects.iter().any(|r| r.color == [1., 0., 1., 1.]));
        assert!(scene.rects.iter().any(|r| r.color == [0., 0., 1., 1.]));
        assert!(
            scene
                .texts
                .iter()
                .any(|t| t.content == "Cancel" && t.color == [0., 1., 0., 1.])
        );
        pick(&mut w, "next-month");
    }
}
