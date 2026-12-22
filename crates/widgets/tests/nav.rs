//! The `<a href>` component: `navigate` events on activation, clicks
//! inside the link's subtree, keyboard activation, fragment scrolling.

use std::cell::RefCell;
use std::rc::Rc;

use ui::{Event, Window};
use widgets::register_link;

const HTML: &str = r##"
<div id="scroll" style="display: block; height: 60px; overflow-y: auto;">
  <a id="lnk" href="#tgt">go to target</a>
  <div style="height: 300px;"></div>
  <p id="tgt">target</p>
</div>
<a id="ext" href="other-page">external</a>
<a id="nested" href="#tgt"><span id="sp">inner span</span></a>
"##;

fn fixture() -> (Window, Rc<RefCell<Vec<(String, Option<String>)>>>) {
    let mut window = Window::from_html(HTML);
    register_link(&mut window);
    let navigations = Rc::new(RefCell::new(Vec::new()));
    {
        let navigations = navigations.clone();
        let root = window.document().root();
        window.add_event_listener(root, move |_w, ev| {
            if let Event::Custom { name, detail, .. } = &ev.event {
                if name == "navigate" {
                    navigations
                        .borrow_mut()
                        .push((name.clone(), detail.clone()));
                }
            }
        });
    }
    window.pump();
    window.scene();
    (window, navigations)
}

fn click(window: &mut Window, target: ui::dom::NodeId) {
    window.dispatch(Event::Click(ui::MouseData {
        target: Some(target),
        x: 0.0,
        y: 0.0,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
    window.pump(); // custom events emitted mid-pump land next pump
}

#[test]
fn click_emits_navigate_and_scrolls_to_fragment() {
    let (mut window, navigations) = fixture();
    let lnk = window.document().by_id("lnk").unwrap();
    let scroll = window.document().by_id("scroll").unwrap();

    assert_eq!(window.document().scroll_offset(scroll), (0.0, 0.0));
    click(&mut window, lnk);

    assert_eq!(
        &*navigations.borrow(),
        &[("navigate".to_string(), Some("#tgt".to_string()))],
        "navigate event with the href as detail"
    );
    let (_, oy) = window.document().scroll_offset(scroll);
    assert!(oy > 0.0, "fragment scroll moved the container: {oy}");
}

#[test]
fn non_fragment_href_navigates_without_scrolling() {
    let (mut window, navigations) = fixture();
    let ext = window.document().by_id("ext").unwrap();
    click(&mut window, ext);
    assert_eq!(
        &*navigations.borrow(),
        &[("navigate".to_string(), Some("other-page".to_string()))]
    );
}

#[test]
fn click_inside_link_subtree_activates() {
    let (mut window, navigations) = fixture();
    let sp = window.document().by_id("sp").unwrap();
    click(&mut window, sp);
    assert_eq!(
        navigations.borrow().len(),
        1,
        "click on child span activates the link"
    );
}

#[test]
fn enter_on_focused_link_activates() {
    let (mut window, navigations) = fixture();
    let lnk = window.document().by_id("lnk").unwrap();
    assert!(window.focus(lnk), "a[href] is natively focusable");
    window.pump();
    window.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(lnk),
        key: "Enter".into(),
        code: "Enter".into(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers::NONE,
        repeat: false,
    }));
    window.pump();
    window.pump();
    assert_eq!(navigations.borrow().len(), 1, "Enter activates");
}

#[test]
fn link_defaults_yield_to_stylesheets_and_inline_color() {
    let mut window = Window::from_html(
        r#"<style>a { color: #ff0000; }</style>
        <a href="x">styled</a><a href="y" style="color:#00ff00">inline</a>"#,
    );
    widgets::register_link(&mut window);
    window.pump();
    let scene = window.scene();
    assert!(
        scene
            .texts
            .iter()
            .any(|t| t.content == "styled" && t.color == [1., 0., 0., 1.])
    );
    assert!(
        scene
            .texts
            .iter()
            .any(|t| t.content == "inline" && t.color == [0., 1., 0., 1.])
    );
}
