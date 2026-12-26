use ui::Window;

fn divider_demo() -> Window {
    let mut window = Window::from_html(include_str!("../../divider.html"));
    widgets::register_all(&mut window);
    window
}

fn main() {
    app::run(
        divider_demo(),
        app::RunConfig::default()
            .title("Weber Split Pane")
            .initial_size(960, 520),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use ui::{Event, Modifiers, MouseButton, MouseData, NodeId, layout::LayoutBox};

    fn find_box(layout: &LayoutBox, node: NodeId) -> Option<&LayoutBox> {
        if layout.node == Some(node) {
            return Some(layout);
        }
        layout
            .children
            .iter()
            .find_map(|child| find_box(child, node))
    }

    #[test]
    fn divider_reuses_paint_during_drag_and_resizes_on_release() {
        let mut window = divider_demo();
        window.set_viewport(960., 520.);
        window.pump();
        let host = window.document().by_id("split").unwrap();
        let dom = window.document().dom();
        let row = dom.children(dom.shadow_root(host).unwrap())[0];
        let divider = dom.children(row)[1];
        let thumb = dom.children(divider)[1];
        let viewport = window.viewport();
        let b = find_box(window.document().layout_tree(viewport), divider).unwrap();
        let (x, y) = (b.x + b.width / 2., b.y + b.height / 2.);
        let mouse = |target, x, buttons| MouseData {
            target,
            x,
            y,
            button: MouseButton::Left,
            buttons,
            modifiers: Modifiers::NONE,
            detail: 0,
            related_target: None,
        };
        assert_eq!(window.hit_test((x, y)), Some(thumb));
        window.dispatch(Event::MouseDown(mouse(Some(thumb), x, 1)));
        window.pump();
        window.scene();
        assert_eq!(window.mouse_capture_target(), Some(divider));
        let style_passes = window.document().style_pass_count();
        let layouts = window.document().relayout_count();
        let builds = window.document().scene_build_count();
        let reused = window.document().scene_reused_item_count();

        for offset in [10.25, 30.75, 110.5] {
            window.dispatch(Event::MouseMove(mouse(Some(host), x + offset, 1)));
            window.pump();
            assert_eq!(window.hit_test((x + offset, y)), Some(thumb));
        }
        window.scene();
        assert_eq!(window.document().style_pass_count(), style_passes);
        assert_eq!(window.document().relayout_count(), layouts);
        assert_eq!(window.document().scene_build_count(), builds);
        assert!(window.document().scene_reused_item_count() > reused);
        assert_eq!(
            window.document().dom().element(host).unwrap().attr("value"),
            Some("42")
        );

        window.cancel_drag();
        window.pump();
        assert_eq!(window.mouse_capture_target(), None);
        assert_eq!(window.hit_test((x, y)), Some(thumb));
        assert_eq!(
            window.document().dom().element(host).unwrap().attr("value"),
            Some("42")
        );

        window.dispatch(Event::MouseDown(mouse(Some(thumb), x, 1)));
        window.dispatch(Event::MouseMove(mouse(Some(host), 1000., 1)));
        window.dispatch(Event::MouseUp(mouse(None, 1000., 0)));
        window.pump();
        assert_eq!(window.mouse_capture_target(), None);
        assert_eq!(window.motion(divider).translation(), (0., 0.));
        assert_eq!(
            window.document().dom().element(host).unwrap().attr("value"),
            Some("85")
        );
        window.scene();
        assert!(window.document().relayout_count() > layouts);
    }
}
