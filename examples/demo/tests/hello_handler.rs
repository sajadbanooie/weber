//! The compiled `hello` component: clicking its button runs the Rust
//! handler compiled from `<script>` (which also `println!`s).

use ui::{Event, Window};

include!(concat!(env!("OUT_DIR"), "/hello.rs"));

#[test]
fn compiled_button_click_runs_rust_handler() {
    let mut window = Window::from_html(r#"<hello></hello>"#);
    hello::register(&mut window);
    window.pump();
    window.scene();

    let host = window.document().query_selector("hello").unwrap();
    // Find the button inside the component's shadow tree.
    let shadow = window.document().dom().shadow_root(host).unwrap();
    let kids = window.document().dom().children(shadow).to_vec();
    let button = kids
        .iter()
        .copied()
        .find(|&c| {
            window
                .document()
                .dom()
                .element(c)
                .is_some_and(|el| el.tag == "button")
        })
        .unwrap();

    // The REAL path: hit-test a point on the button (inside the
    // shadow tree), dispatch a click addressed at whatever
    // hit-testing returns. This is exactly what the wint mapper does.
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    fn find_box(
        lb: &ui::layout::LayoutBox,
        node: ui::dom::NodeId,
    ) -> Option<ui::layout::LayoutBox> {
        if lb.node == Some(node) {
            return Some(lb.clone());
        }
        lb.children.iter().find_map(|c| find_box(c, node))
    }
    let btn_box = find_box(&layout, button).unwrap();
    let point = (btn_box.x + 4.0, btn_box.y + 4.0);
    let target = window.hit_test(point).expect("hit the button");

    let mut click = || {
        window.dispatch(Event::Click(ui::MouseData {
            target: Some(target),
            x: point.0,
            y: point.1,
            button: ui::MouseButton::Left,
            buttons: 0,
            modifiers: ui::Modifiers::NONE,
            detail: 1,
            related_target: None,
        }));
        window.pump();
        window
            .document()
            .dom()
            .element(host)
            .unwrap()
            .attr("data-clicks")
            .map(str::to_string)
    };
    assert_eq!(click().as_deref(), Some("1"), "rust handler ran once");
    assert_eq!(click().as_deref(), Some("2"), "rust handler ran twice");
}
