use ui::{Event, KeyData, KeyLocation, Modifiers, MouseButton, MouseData, NodeId, Window};

fn fixture(orientation: &str) -> (Window, NodeId, NodeId) {
    let mut window = Window::from_html(&format!(
        r#"<ui-splitter id="split" orientation="{orientation}" min="20" max="80" value="40"
                       aria-label="Primary pane" aria-controls="primary"
                       style="display:block; width:400px; height:200px">
             <div id="primary" slot="primary">First pane</div>
             <div slot="secondary">Second pane</div>
           </ui-splitter><div id="outside">Outside</div>"#
    ));
    widgets::register_all(&mut window);
    window.pump();
    window.scene();
    let host = window.document().by_id("split").unwrap();
    let dom = window.document().dom();
    let row = dom.children(dom.shadow_root(host).unwrap())[0];
    let divider = dom.children(row)[1];
    (window, host, divider)
}

fn key(window: &mut Window, key: &str) {
    window.dispatch(Event::KeyDown(KeyData {
        target: Some(window.active_element()),
        key: key.into(),
        code: String::new(),
        location: KeyLocation::Standard,
        modifiers: Modifiers::NONE,
        repeat: false,
    }));
    window.pump();
}

fn value(window: &mut Window, host: NodeId) -> i32 {
    window
        .document()
        .dom()
        .element(host)
        .unwrap()
        .attr("value")
        .unwrap()
        .parse()
        .unwrap()
}

fn bounds(window: &mut Window, node: NodeId) -> (f32, f32, f32, f32) {
    fn find(layout: &ui::layout::LayoutBox, node: NodeId) -> Option<&ui::layout::LayoutBox> {
        if layout.node == Some(node) {
            return Some(layout);
        }
        layout.children.iter().find_map(|child| find(child, node))
    }
    let viewport = window.viewport();
    let layout = find(window.document().layout_tree(viewport), node).unwrap();
    (layout.x, layout.y, layout.width, layout.height)
}

#[test]
fn keyboard_resizes_the_panes_and_updates_separator_semantics() {
    let (mut window, host, divider) = fixture("horizontal");
    let original_y = bounds(&mut window, divider).1;
    key(&mut window, "Tab");
    assert_eq!(window.active_element(), divider);
    key(&mut window, "ArrowRight");
    assert_eq!(value(&mut window, host), 40);
    key(&mut window, "ArrowDown");
    assert_eq!(value(&mut window, host), 45);
    assert!(bounds(&mut window, divider).1 > original_y);
    key(&mut window, "Enter");
    assert_eq!(value(&mut window, host), 20);
    key(&mut window, "Enter");
    assert_eq!(value(&mut window, host), 45);
    key(&mut window, "End");
    assert_eq!(value(&mut window, host), 80);
    key(&mut window, "Home");
    assert_eq!(value(&mut window, host), 20);
    let divider = window.document().dom().element(divider).unwrap();
    assert_eq!(divider.attr("role"), Some("separator"));
    assert_eq!(divider.attr("aria-orientation"), Some("horizontal"));
    assert_eq!(divider.attr("aria-controls"), Some("primary"));
    assert_eq!(divider.attr("aria-valuenow"), Some("20"));
}

#[test]
fn mouse_drag_continues_outside_the_divider_and_ends_on_release() {
    let (mut window, host, divider) = fixture("vertical");
    let (x, y, width, height) = bounds(&mut window, divider);
    let (x, y) = (x + width / 2., y + height / 2.);
    let thumb = window.document().dom().children(divider)[1];
    assert_eq!(window.hit_test((x, y)), Some(thumb));
    let outside = window.document().by_id("outside").unwrap();
    let mouse = |target, x, buttons| MouseData {
        target: Some(target),
        x,
        y,
        button: MouseButton::Left,
        buttons,
        modifiers: Modifiers::NONE,
        detail: 0,
        related_target: None,
    };
    let inputs = std::rc::Rc::new(std::cell::Cell::new(0));
    let observed = inputs.clone();
    window.add_event_listener(host, move |window, dispatch| {
        if let Event::Input(input) = &dispatch.event {
            assert_eq!(input.data.as_deref(), Some("71"));
            assert_eq!(value(window, host), 71);
            assert_eq!(
                window
                    .document()
                    .dom()
                    .element(divider)
                    .unwrap()
                    .attr("aria-valuenow"),
                Some("71")
            );
            observed.set(observed.get() + 1);
            window.set_attribute(host, "style", "display:block;width:500px;height:200px");
        }
    });
    window.dispatch(Event::MouseDown(mouse(thumb, x, 1)));
    window.pump();
    assert_eq!(window.active_element(), divider);
    window.scene();
    let passes = window.document().style_pass_count();
    window.dispatch(Event::MouseMove(mouse(outside, x + 120., 1)));
    window.pump();
    assert_eq!(value(&mut window, host), 71);
    assert_eq!(inputs.get(), 1);
    let live = bounds(&mut window, divider);
    assert!(live.0 > x + 160.);
    // The listener's CSS change requires a cascade.
    assert_eq!(window.document().style_pass_count(), passes + 1);
    window.dispatch(Event::MouseUp(mouse(outside, x + 120., 0)));
    window.dispatch(Event::MouseMove(mouse(outside, x - 100., 1)));
    window.pump();
    assert_eq!(value(&mut window, host), 71);
    assert_eq!(bounds(&mut window, divider), live);
    window.set_attribute(host, "value", "30");
    assert!(bounds(&mut window, divider).0 < x);
}

#[test]
fn primary_pointer_drag_stops_on_cancel() {
    let (mut window, host, divider) = fixture("horizontal");
    let (_, y, _, _) = bounds(&mut window, divider);
    let outside = window.document().by_id("outside").unwrap();
    let pointer = |target, y| ui::PointerData {
        target: Some(target),
        pointer_id: 1,
        pointer_type: ui::PointerType::Pen,
        is_primary: true,
        x: 20.,
        y,
        button: MouseButton::Left,
        buttons: 1,
        pressure: 0.5,
        width: 1.,
        height: 1.,
        modifiers: Modifiers::NONE,
    };
    window.dispatch(Event::PointerDown(pointer(divider, y)));
    window.dispatch(Event::PointerMove(pointer(outside, y + 100.)));
    window.pump();
    assert_eq!(value(&mut window, host), 80);
    let live = bounds(&mut window, divider);
    window.dispatch(Event::PointerCancel(pointer(outside, y + 100.)));
    window.dispatch(Event::PointerMove(pointer(outside, y - 100.)));
    window.pump();
    assert_eq!(value(&mut window, host), 80);
    assert_eq!(bounds(&mut window, divider), live);
    window.set_attribute(host, "value", "40");
    assert_eq!(bounds(&mut window, divider).1, y);
}
