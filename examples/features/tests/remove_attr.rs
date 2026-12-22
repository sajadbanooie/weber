//! `remove-attr` removes `title` from the hero section.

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

#[test]
fn remove_attr_removes_title_from_hero() {
    let mut w = window();
    w.set_viewport(800.0, 600.0);
    w.pump();

    let btn = w
        .document()
        .by_id("remove-attr")
        .expect("remove-attr button");
    // Find the hero section (class="hero").
    let mut hero = None;
    w.document().dom().walk(&mut |doc, n| {
        if doc
            .element(n)
            .map(|e| e.tag == "section" && e.classes.iter().any(|c| c == "hero"))
            .unwrap_or(false)
        {
            hero = Some(n);
        }
    });
    let hero = hero.expect("hero section");

    assert!(
        w.document()
            .dom()
            .element(hero)
            .and_then(|e| e.attr("title"))
            .is_some(),
        "hero starts with a title attribute"
    );

    // Real hit-test click on the button's rendered label, not a
    // synthetic target on the host.
    let viewport = (800.0, 600.0);
    let point = {
        let lb = w.document().layout_tree(viewport);
        // find the button's box center
        fn find(lb: &ui::layout::LayoutBox, node: ui::NodeId) -> Option<(f32, f32)> {
            if lb.node == Some(node) {
                return Some((lb.x + lb.width / 2.0, lb.y + lb.height / 2.0));
            }
            for c in &lb.children {
                if let Some(p) = find(c, node) {
                    return Some(p);
                }
            }
            None
        }
        find(lb, btn).expect("remove-attr laid out")
    };
    let target = w.hit_test(point).expect("hit remove-attr");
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
        w.document()
            .dom()
            .element(hero)
            .and_then(|e| e.attr("title"))
            .is_none(),
        "title attribute removed from hero"
    );
}
