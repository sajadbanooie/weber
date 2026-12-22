//! Media queries, viewport units, and resize responsiveness.

use ui::{Event, Window};

fn click(target: ui::dom::NodeId) -> Event {
    Event::Click(ui::MouseData {
        target: Some(target),
        x: 0.0,
        y: 0.0,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    })
}

#[test]
fn media_query_applies_and_flips_on_resize() {
    let mut window = Window::from_html(
        r#"<div id="box"></div>
        <style>
          #box { width: 100px; height: 20px; background: red; }
          @media (min-width: 600px) { #box { background: blue; } }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    let bg = scene
        .rects
        .iter()
        .find(|r| (r.width - 100.0).abs() < 0.5)
        .unwrap()
        .color;
    assert_eq!(bg, [0.0, 0.0, 1.0, 1.0], "wide viewport: blue applies");

    // Shrink below the breakpoint: media rule drops on restyle.
    window.set_viewport(400.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    let bg = scene
        .rects
        .iter()
        .find(|r| (r.width - 100.0).abs() < 0.5)
        .unwrap()
        .color;
    assert_eq!(bg, [1.0, 0.0, 0.0, 1.0], "narrow viewport: back to red");
}

#[test]
fn dispatched_resize_adopts_the_viewport() {
    // The winit-mapper path: an Event::Resize is dispatched and nobody
    // calls set_viewport. The engine's default action must adopt the
    // new size — media queries flip and geometry reflows.
    let mut window = Window::from_html(
        r#"<div id="box"></div>
        <style>
          #box { width: 50%; height: 20px; background: red; }
          @media (min-width: 600px) { #box { background: blue; } }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    let bx = scene
        .rects
        .iter()
        .find(|r| (r.height - 20.0).abs() < 0.5)
        .unwrap();
    assert_eq!(bx.color, [0.0, 0.0, 1.0, 1.0], "800px wide: blue applies");
    assert_eq!(bx.width, 392.0, "50% of 800 - 2x8 body margins");

    window.dispatch(Event::Resize {
        width: 400.0,
        height: 600.0,
    });
    window.pump();
    let scene = window.scene().clone();
    let bx = scene
        .rects
        .iter()
        .find(|r| (r.height - 20.0).abs() < 0.5)
        .unwrap();
    assert_eq!(
        bx.color,
        [1.0, 0.0, 0.0, 1.0],
        "400px wide: media rule dropped"
    );
    assert_eq!(bx.width, 192.0, "50% of 400 - 2x8 body margins");
}

#[test]
fn dispatched_resize_fires_exactly_once() {
    // The default action adopts the size without queueing an echo, so
    // listeners see one Resize per actual change.
    let mut window = Window::from_html("<div></div>");
    window.set_viewport(800.0, 600.0);
    window.pump();
    let resizes = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    {
        let resizes = resizes.clone();
        let root = window.document().root();
        window.add_event_listener(root, move |_w, ev| {
            if let Event::Resize { width, .. } = &ev.event {
                resizes.borrow_mut().push(*width);
            }
        });
    }
    window.dispatch(Event::Resize {
        width: 400.0,
        height: 600.0,
    });
    window.pump();
    window.pump(); // any echo would arrive here
    assert_eq!(&*resizes.borrow(), &[400.0], "one Resize, no echo");
    // A redundant dispatch of the current size still delivers (it is an
    // input event), but does not change the viewport.
    window.dispatch(Event::Resize {
        width: 400.0,
        height: 600.0,
    });
    window.pump();
    assert_eq!(window.viewport(), (400.0, 600.0));
}

#[test]
fn resize_adoption_is_not_cancelable() {
    // Per CSSOM View §13.1, resize is a non-cancelable notification:
    // neither prevent_default nor stop_propagation can veto the
    // viewport adoption, and listeners observe the new size.
    let mut window = Window::from_html("<div></div>");
    window.set_viewport(800.0, 600.0);
    window.pump();
    let seen = std::rc::Rc::new(std::cell::RefCell::new(None));
    {
        let seen = seen.clone();
        let root = window.document().root();
        window.add_event_listener(root, move |w, ev| {
            if matches!(ev.event, Event::Resize { .. }) {
                *seen.borrow_mut() = Some(w.viewport());
                ev.prevent_default();
                ev.stop_propagation();
            }
        });
    }
    window.dispatch(Event::Resize {
        width: 400.0,
        height: 300.0,
    });
    window.pump();
    assert_eq!(
        window.viewport(),
        (400.0, 300.0),
        "adopted despite prevent_default"
    );
    assert_eq!(
        *seen.borrow(),
        Some((400.0, 300.0)),
        "listener saw the new size"
    );
}

#[test]
fn media_query_conjunction() {
    let mut window = Window::from_html(
        r#"<div id="box"></div>
        <style>
          @media (min-width: 300px) and (max-width: 500px) {
            #box { background: green; }
          }
        </style>"#,
    );
    window.set_viewport(400.0, 600.0);
    window.pump();
    let has_green = |w: &mut Window| {
        let scene = w.scene().clone();
        scene.rects.iter().any(|r| {
            r.color == [0.0, 0.5, 0.0, 1.0]
                || (r.color[1] > 0.4 && r.color[0] < 0.2 && r.color[2] < 0.2)
        })
    };
    assert!(has_green(&mut window), "inside the range");
    window.set_viewport(600.0, 600.0);
    window.pump();
    assert!(!has_green(&mut window), "above the range");
}

#[test]
fn orientation_matches_the_viewport_shape() {
    let mut window = Window::from_html(
        r#"<div id="box"></div>
        <style>
          @media (orientation: landscape) { #box { background: red; } }
          @media (orientation: portrait) { #box { border-color: blue; } }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    assert!(
        scene.rects.iter().any(|r| r.color == [1.0, 0.0, 0.0, 1.0]),
        "800x600 is landscape"
    );
    window.set_viewport(500.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    assert!(
        !scene.rects.iter().any(|r| r.color == [1.0, 0.0, 0.0, 1.0]),
        "500x600 is portrait: landscape rule dropped"
    );
}

#[test]
fn media_query_lists_not_and_types() {
    let mut window = Window::from_html(
        r#"<div id="box"></div>
        <style>
          #box { width: 100px; height: 20px; border-width: 2px; border-color: black; }
          @media (max-width: 300px), (min-width: 700px) { #box { background: red; } }
          @media not (min-width: 500px) { #box { border-color: green; } }
          @media print { #box { color: white; } }
        </style>"#,
    );
    let has = |w: &mut Window, color: [f32; 4]| {
        let scene = w.scene().clone();
        scene.rects.iter().any(|r| r.color == color)
    };
    window.set_viewport(800.0, 600.0);
    window.pump();
    assert!(
        has(&mut window, [1.0, 0.0, 0.0, 1.0]),
        "list: min-width branch"
    );
    window.set_viewport(400.0, 600.0);
    window.pump();
    assert!(
        !has(&mut window, [1.0, 0.0, 0.0, 1.0]),
        "list: neither branch"
    );
    window.set_viewport(250.0, 600.0);
    window.pump();
    assert!(
        has(&mut window, [1.0, 0.0, 0.0, 1.0]),
        "list: max-width branch"
    );
    // `not` flips at the 500px boundary; print never matches.
    window.set_viewport(400.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    assert!(
        scene.rects.iter().any(|r| r.border_color[0][1] > 0.4),
        "not-block applies below 500px"
    );
    assert!(
        !scene.rects.iter().any(|r| r.color == [1.0, 1.0, 1.0, 1.0]),
        "print never matches a screen UA"
    );
    window.set_viewport(600.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    assert!(
        !scene
            .rects
            .iter()
            .any(|r| r.border_color[0][1] > 0.4 && r.border_color[0][0] < 0.2),
        "not-block off above 500px"
    );
}

#[test]
fn media_feature_units() {
    let mut window = Window::from_html(
        r#"<div id="box"></div>
        <style>
          @media (min-width: 40em) { #box { background: red; } }
          @media (min-height: 50vh) { #box { border-color: blue; } }
        </style>"#,
    );
    window.set_viewport(639.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    assert!(
        !scene.rects.iter().any(|r| r.color == [1.0, 0.0, 0.0, 1.0]),
        "40em = 640px: 639 is below"
    );
    window.set_viewport(641.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    assert!(
        scene.rects.iter().any(|r| r.color == [1.0, 0.0, 0.0, 1.0]),
        "641 is above 40em"
    );
    assert!(
        scene.rects.iter().any(|r| r.border_color[0][2] > 0.4),
        "min-height 50vh: 600 >= 300"
    );
}

#[test]
fn media_vh_compares_across_dimensions() {
    // (min-width: 150vh): width vs 1.5x the height — flips when the
    // viewport crosses the ratio.
    let mut window = Window::from_html(
        r#"<div id="box"></div>
        <style>
          @media (min-width: 150vh) { #box { background: red; } }
        </style>"#,
    );
    let has_red = |w: &mut Window| {
        let scene = w.scene().clone();
        scene.rects.iter().any(|r| r.color == [1.0, 0.0, 0.0, 1.0])
    };
    window.set_viewport(800.0, 600.0);
    window.pump();
    assert!(!has_red(&mut window), "800 < 150vh of 600 = 900");
    window.set_viewport(1000.0, 600.0);
    window.pump();
    assert!(has_red(&mut window), "1000 >= 900");
}

#[test]
fn unsupported_media_features_drop_the_block() {
    let mut window = Window::from_html(
        r#"<div id="box"></div>
        <style>
          @media (prefers-color-scheme: dark) { #box { background: red; } }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    assert!(
        !scene.rects.iter().any(|r| r.color == [1.0, 0.0, 0.0, 1.0]),
        "unsupported feature: block dropped, nothing painted"
    );
}

#[test]
fn viewport_units_size_against_the_viewport() {
    let mut window = Window::from_html(
        r#"<div id="half"></div><div id="tall"></div><div id="min"></div>
        <style>
          #half { width: 50vw; height: 10px; background: red; }
          #tall { width: 10px; height: 25vh; background: green; }
          #min  { width: 10vmin; height: 10px; background: blue; }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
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
    let half = window.document().by_id("half").unwrap();
    let tall = window.document().by_id("tall").unwrap();
    let min = window.document().by_id("min").unwrap();
    assert_eq!(find(&layout, half).unwrap().width, 400.0, "50vw");
    assert_eq!(find(&layout, tall).unwrap().height, 150.0, "25vh");
    assert_eq!(
        find(&layout, min).unwrap().width,
        60.0,
        "10vmin = 10% of min(800,600)"
    );

    // Resizing re-resolves viewport units.
    window.set_viewport(1000.0, 400.0);
    window.pump();
    let layout = window.document().layout_tree((1000.0, 400.0)).clone();
    assert_eq!(
        find(&layout, half).unwrap().width,
        500.0,
        "50vw after resize"
    );
    assert_eq!(
        find(&layout, min).unwrap().width,
        40.0,
        "10vmin after resize"
    );
}

#[test]
fn resize_event_and_full_reflow() {
    let mut window = Window::from_html(
        r#"<div id="pct" style="width: 50%; height: 20px; background: red;"></div>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump(); // set_viewport(800,600) matches the default viewport: no initial Resize
    let resizes = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    {
        let resizes = resizes.clone();
        let root = window.document().root();
        window.add_event_listener_opts(
            root,
            ui::ListenerOpts {
                capture: true,
                once: true,
            },
            move |_w, ev| {
                if let Event::Resize { width, .. } = &ev.event {
                    resizes.borrow_mut().push(*width);
                }
            },
        );
    }
    window.set_viewport(400.0, 600.0);
    window.pump();
    let layout = window.document().layout_tree((400.0, 600.0)).clone();
    fn find<'a>(
        lb: &'a ui::layout::LayoutBox,
        node: ui::dom::NodeId,
    ) -> Option<&'a ui::layout::LayoutBox> {
        if lb.node == Some(node) {
            return Some(lb);
        }
        lb.children.iter().find_map(|c| find(c, node))
    }
    let pct = window.document().by_id("pct").unwrap();
    assert_eq!(
        find(&layout, pct).unwrap().width,
        192.0,
        "50% of the content width (400 - body margins)"
    );
    assert_eq!(&*resizes.borrow(), &[400.0], "Resize event delivered");
}

#[test]
fn prefers_color_scheme_flips_with_the_ua_flag() {
    let mut window = Window::from_html(
        r#"<div id="box"></div>
        <style>
          #box { width: 10px; height: 10px; background: white; }
          @media (prefers-color-scheme: dark) { #box { background: black; } }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    assert!(
        scene.rects.iter().any(|r| r.color == [1.0, 1.0, 1.0, 1.0]),
        "light by default"
    );
    window.document().set_color_scheme(true);
    window.pump();
    let scene = window.scene().clone();
    assert!(
        scene.rects.iter().any(|r| r.color == [0.0, 0.0, 0.0, 1.0]),
        "dark applies"
    );
}

#[test]
fn media_range_syntax_end_to_end() {
    let mut window = Window::from_html(
        r#"<div id="box"></div>
        <style>
          @media (400px <= width < 900px) { #box { background: red; } }
        </style>"#,
    );
    let has_red = |w: &mut Window| {
        let scene = w.scene().clone();
        scene.rects.iter().any(|r| r.color == [1.0, 0.0, 0.0, 1.0])
    };
    window.set_viewport(500.0, 600.0);
    window.pump();
    assert!(has_red(&mut window), "inside the range");
    window.set_viewport(900.0, 600.0);
    window.pump();
    assert!(!has_red(&mut window), "at the strict upper bound");
}

#[test]
fn calc_min_max_clamp_in_box_geometry() {
    let mut window = Window::from_html(
        r#"<div id="a"></div><div id="b"></div><div id="c"></div>
        <style>
          #a { width: calc(min(400px, 600px)); height: 10px; }
          #b { width: calc(max(400px, 600px)); height: 10px; }
          #c { width: clamp(100px, 700px, 300px); height: 10px; }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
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
    let (a, b, c) = (
        window.document().by_id("a").unwrap(),
        window.document().by_id("b").unwrap(),
        window.document().by_id("c").unwrap(),
    );
    assert_eq!(find(&layout, a).unwrap().width, 400.0, "min");
    assert_eq!(find(&layout, b).unwrap().width, 600.0, "max");
    assert_eq!(find(&layout, c).unwrap().width, 300.0, "clamp");
}

#[test]
fn supports_end_to_end_and_nesting() {
    let mut window = Window::from_html(
        r#"<div id="box"></div>
        <style>
          #box { width: 10px; height: 10px; background: white; }
          @supports (display: grid) and (color: black) { #box { background: blue; } }
          @media (min-width: 600px) {
            @supports (backface-visibility: hidden) { #box { background: red; } }
          }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    assert!(
        scene.rects.iter().any(|r| r.color == [0.0, 0.0, 1.0, 1.0]),
        "supported block applies"
    );
    assert!(
        !scene.rects.iter().any(|r| r.color == [1.0, 0.0, 0.0, 1.0]),
        "unsupported nested block dropped"
    );
}

#[test]
fn resize_reuse_matches_full_cascade_in_both_directions() {
    let html = r#"<style>
        body { color: red }
        @media (min-width: 768px) { body { color: blue } }
        div { width: 50%; height: 10vh; background: green }
        p { width: 10vw; height: 10vmin; background: purple }
        .changed { width: 25% }
    </style><div id="box">inherited</div><p></p>"#;
    for platform in [false, true] {
        let mut fast = Window::from_html(html);
        let mut reference = Window::from_html(html);
        for window in [&mut fast, &mut reference] {
            let root = window.document().root();
            let node = window.document().by_id("box").unwrap();
            window.add_event_listener(root, move |w, ev| {
                if let Event::Resize { width, height } = ev.event {
                    assert_eq!(w.viewport(), (width, height));
                    if width == 950.0 {
                        w.set_attribute(node, "class", "changed");
                    }
                }
            });
            window.pump();
            window.scene();
        }
        for (width, cascade) in [
            (1200.0, false),
            (900.0, false),
            (700.0, true),
            (500.0, false),
            (768.0, true),
            (950.0, true),
            (1000.0, false),
        ] {
            let passes = fast.document().style_pass_count();
            let layouts = fast.document().relayout_count();
            // Mutable DOM access forces the reference through a full cascade.
            reference.document().dom_mut();
            let height = width * 0.6;
            for window in [&mut fast, &mut reference] {
                if platform {
                    window.dispatch(Event::Resize { width, height });
                } else {
                    window.set_viewport(width, height);
                }
                window.pump();
            }
            let actual = fast.scene();
            let expected = reference.scene();
            assert!(!actual.texts.is_empty());
            assert!(actual.rects.len() >= 2);
            assert!(
                actual
                    .rects
                    .iter()
                    .map(|r| (r.x, r.y, r.width, r.height, r.color))
                    .eq(expected
                        .rects
                        .iter()
                        .map(|r| (r.x, r.y, r.width, r.height, r.color)))
            );
            assert!(
                actual
                    .texts
                    .iter()
                    .map(|t| (t.x, t.y, t.color))
                    .eq(expected.texts.iter().map(|t| (t.x, t.y, t.color)))
            );
            assert_eq!(
                fast.document().style_pass_count(),
                passes + u64::from(cascade),
                "width {width}"
            );
            assert_eq!(fast.document().relayout_count(), layouts + 1);
        }
    }
}

#[test]
fn resize_preserves_pending_restyle_and_unchanged_scene() {
    let mut w = Window::from_html("<div>hello</div>");
    w.pump();
    w.scene();
    let builds = w.document().scene_build_count();
    let passes = w.document().style_pass_count();
    let (width, height) = w.viewport();
    w.dispatch(Event::Resize { width, height });
    w.scene();
    assert_eq!(w.document().scene_build_count(), builds);
    w.document().set_color_scheme(true);
    w.set_viewport(width + 10.0, height);
    w.pump();
    w.scene();
    assert_eq!(w.document().style_pass_count(), passes + 1);
}

#[test]
fn resize_resamples_animated_viewport_lengths() {
    let mut w = Window::from_html(
        "<style>@keyframes grow { from { width: 10vw } to { width: 30vw } }
        div { height: 20px; background: red; animation: grow 1s linear }</style><div></div>",
    );
    w.advance_time(std::time::Duration::ZERO);
    w.pump();
    w.scene();
    w.advance_time(std::time::Duration::from_millis(500));
    w.pump();
    let before = w
        .scene()
        .rects
        .iter()
        .find(|r| r.height == 20.)
        .unwrap()
        .width;
    let passes = w.document().style_pass_count();
    let (width, height) = w.viewport();
    w.set_viewport(width / 2., height);
    w.pump();
    let after = w
        .scene()
        .rects
        .iter()
        .find(|r| r.height == 20.)
        .unwrap()
        .width;
    assert!(
        before > 0. && (after - before / 2.).abs() < 0.5,
        "{before} -> {after}"
    );
    assert_eq!(w.document().style_pass_count(), passes + 1);
}
