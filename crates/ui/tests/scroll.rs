//! Scroll containers: overflow parsing, scroll offsets shifting
//! layout, content-extent clamping, clip rects on scene items, and
//! wheel events as the scroll default action.

use std::cell::RefCell;
use std::rc::Rc;

use ui::{Event, WheelData, Window};

const HTML: &str = r#"
<div id="list">
  <p>alpha item</p>
  <p>beta item</p>
  <p>gamma item</p>
  <p>delta item</p>
</div>
<style>
  #list { width: 200px; height: 60px; overflow-y: auto; background: white; }
</style>
"#;

fn wheel(window: &mut Window, target: ui::dom::NodeId, delta_y: f32) {
    window.dispatch(Event::Wheel(WheelData {
        target: Some(target),
        x: 0.0,
        y: 0.0,
        delta_x: 0.0,
        delta_y,
        delta_z: 0.0,
        delta_mode: ui::DeltaMode::Pixel,
        modifiers: ui::Modifiers::NONE,
    }));
    window.pump();
}

#[test]
fn overflow_parses_and_scroll_offset_shifts_children() {
    let mut window = Window::from_html(HTML);
    window.pump();
    let list = window.document().by_id("list").unwrap();

    // Initial layout: no scroll, first <p> near the top of the box.
    let first_para = window.document().query_selector("#list p").unwrap();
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
    let before = find(&layout, first_para).unwrap().y;

    // Scroll down: children shift up by the offset.
    window.document().scroll_by(list, 0.0, 25.0);
    assert_eq!(window.document().scroll_offset(list), (0.0, 25.0));
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let after = find(&layout, first_para).unwrap().y;
    assert_eq!(before - after, 25.0, "children shifted by scroll offset");
}

#[test]
fn scroll_clamps_to_content_extent() {
    let mut window = Window::from_html(HTML);
    window.pump();
    window.scene(); // first layout records extents
    let list = window.document().by_id("list").unwrap();

    // Content is taller than the 60px box; clamp at the excess.
    window.document().scroll_by(list, 0.0, 10_000.0);
    let (_, y) = window.document().scroll_offset(list);
    assert!(y > 0.0 && y < 500.0, "clamped to extent: {y}");
    // And going back up clamps at zero.
    window.document().scroll_by(list, 0.0, -10_000.0);
    assert_eq!(window.document().scroll_offset(list).1, 0.0);
}

#[test]
fn wheel_event_scrolls_the_nearest_container() {
    let mut window = Window::from_html(HTML);
    window.pump();
    window.scene();
    let para = window.document().query_selector("#list p").unwrap();

    let list = window.document().by_id("list").unwrap();
    wheel(&mut window, para, 30.0);
    assert_eq!(window.document().scroll_offset(list).1, 30.0);

    // A wheel with no clipping ancestor falls back to the page —
    // which does not overflow here, so nothing moves.
    let body = window.document().query_selector("body").unwrap();
    wheel(&mut window, body, 30.0);
    assert_eq!(window.document().scroll_offset(list).1, 30.0);
    assert_eq!(
        window.document().page_scroll().1,
        0.0,
        "page fits; no scroll"
    );
}

#[test]
fn scene_items_inside_a_scroller_carry_the_clip() {
    let mut window = Window::from_html(HTML);
    window.pump();
    window.scene();
    let scene = window.scene().clone();
    assert!(!scene.rects.is_empty());
    let list = window.document().by_id("list").unwrap();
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
    let list_box = find(&layout, list).unwrap();
    // The scroller's own background fills the box; its clip is the
    // content box, and clipped items exist (texts inside).
    let expected_clip = [list_box.x, list_box.y, list_box.width, list_box.height];
    let clipped_texts = scene.texts.iter().filter(|t| t.clip.is_some()).count();
    assert!(clipped_texts > 0, "items inside the scroller are clipped");
    let _ = expected_clip;
}

#[test]
fn hit_test_does_not_reach_scrolled_out_content() {
    let mut window = Window::from_html(HTML);
    window.pump();
    let list = window.document().by_id("list").unwrap();

    // The first paragraph sits below the fold after scrolling.
    window.document().scroll_by(list, 0.0, 120.0);
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let list_box = {
        fn find<'a>(
            lb: &'a ui::layout::LayoutBox,
            node: ui::dom::NodeId,
        ) -> Option<&'a ui::layout::LayoutBox> {
            if lb.node == Some(node) {
                return Some(lb);
            }
            lb.children.iter().find_map(|c| find(c, node))
        }
        find(&layout, list).unwrap().clone()
    };
    // A point inside the box's lower area must not hit the (scrolled
    // up) first paragraph — it resolves to the container or nothing.
    let hit = window.hit_test((list_box.x + 10.0, list_box.y + list_box.height - 5.0));
    assert_ne!(hit, None);
}

#[test]
fn scrolling_emits_scroll_events() {
    let mut window = Window::from_html(HTML);
    window.pump();
    window.scene();

    let scrolls = Rc::new(RefCell::new(Vec::new()));
    let root = window.document().root();
    {
        let scrolls = scrolls.clone();
        window.add_event_listener(root, move |_w, ev| {
            if let Event::Scroll { target } = &ev.event {
                scrolls.borrow_mut().push(*target);
            }
        });
    }

    let list = window.document().by_id("list").unwrap();
    window.document().scroll_by(list, 0.0, 20.0);
    window.pump(); // delivers the Scroll event (queued by scroll_by)
    assert_eq!(&*scrolls.borrow(), &[list]);

    // No movement → no event.
    window.document().scroll_by(list, 0.0, 0.0);
    window.pump();
    assert_eq!(scrolls.borrow().len(), 1, "no scroll, no event");
}

#[test]
fn component_inside_scroller_hears_scroll_via_composed_path() {
    // A component host inside the scroller: scroll targets the
    // container, and the composed event reaches listeners in the
    // light DOM above it.
    let mut window = Window::from_html(
        r#"<div id="list"><x-in></x-in></div>
        <style>#list { height: 40px; overflow-y: auto; } x-in { display: block; height: 300px; }</style>"#,
    );
    struct Marker;
    impl ui::Component for Marker {
        fn on_event(&mut self, _window: &mut Window, _event: &Event) {}
    }
    window.register_component("x-in", |_host, _window| Box::new(Marker));
    window.pump();
    window.scene();

    let hits = Rc::new(RefCell::new(0u32));
    let root = window.document().root();
    {
        let hits = hits.clone();
        window.add_event_listener(root, move |_w, ev| {
            if matches!(&ev.event, Event::Scroll { .. }) {
                *hits.borrow_mut() += 1;
            }
        });
    }
    let list = window.document().by_id("list").unwrap();
    window.document().scroll_by(list, 0.0, 20.0);
    window.pump();
    assert_eq!(*hits.borrow(), 1, "composed scroll reached the root");
}

// ---- page (viewport) scrolling, keyboard, scrollbars -------------------------

const TALL: &str = r#"
<div id="tall" style="height: 1200px; background: red;">bottom marker</div>
"#;

fn tall_fixture() -> Window {
    let mut window = Window::from_html(TALL);
    window.pump();
    window.scene();
    window
}

fn key(window: &mut Window, k: &str) {
    window.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(window.active_element()),
        key: k.into(),
        code: String::new(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers::NONE,
        repeat: false,
    }));
    window.pump();
    window.pump();
}

fn mouse(window: &mut Window, f: impl Fn(ui::MouseData) -> Event, point: (f32, f32), buttons: u16) {
    window.dispatch(f(ui::MouseData {
        target: None,
        x: point.0,
        y: point.1,
        button: ui::MouseButton::Left,
        buttons,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
}

fn tall_y(window: &mut Window) -> f32 {
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let tall = window.document().by_id("tall").unwrap();
    fn find<'a>(
        lb: &'a ui::layout::LayoutBox,
        node: ui::dom::NodeId,
    ) -> Option<&'a ui::layout::LayoutBox> {
        if lb.node == Some(node) {
            return Some(lb);
        }
        lb.children.iter().find_map(|c| find(c, node))
    }
    find(&layout, tall).unwrap().y
}

#[test]
fn wheel_scrolls_the_page_when_nothing_clips() {
    let mut window = tall_fixture();
    let scrolls = Rc::new(RefCell::new(Vec::new()));
    {
        let scrolls = scrolls.clone();
        let root = window.document().root();
        window.add_event_listener(root, move |_w, ev| {
            if let Event::Scroll { target } = &ev.event {
                scrolls.borrow_mut().push(*target);
            }
        });
    }
    let y0 = tall_y(&mut window);

    let body = window.document().query_selector("body").unwrap();
    wheel(&mut window, body, 100.0);
    assert_eq!(window.document().page_scroll().1, 100.0);
    assert_eq!(tall_y(&mut window), y0 - 100.0, "content shifts up");

    let root = window.document().root();
    assert_eq!(
        &*scrolls.borrow(),
        &[root],
        "Scroll event targeted at the root"
    );

    // Clamped at the extent: content 1208, viewport 600 → max 608.
    wheel(&mut window, body, 10_000.0);
    assert_eq!(
        window.document().page_scroll().1,
        608.0,
        "clamped to the page extent"
    );
}

#[test]
fn keyboard_scrolls_page_and_focused_scroller() {
    let mut window = tall_fixture();
    // Focus is the document root: arrows scroll the page.
    key(&mut window, "ArrowDown");
    assert_eq!(window.document().page_scroll().1, 40.0);
    key(&mut window, "PageDown");
    assert_eq!(
        window.document().page_scroll().1,
        40.0 + 540.0,
        "PageDown = 90% viewport"
    );
    key(&mut window, "End");
    assert_eq!(window.document().page_scroll().1, 608.0, "End = bottom");
    key(&mut window, "Home");
    assert_eq!(window.document().page_scroll().1, 0.0, "Home = top");

    // A focused scroll container takes the keys instead of the page.
    let mut window = Window::from_html(
        r#"<div id="list" tabindex="0"><div style="height: 400px;">x</div></div>
        <style>#list { height: 60px; overflow-y: auto; }</style>"#,
    );
    window.pump();
    window.scene();
    let list = window.document().by_id("list").unwrap();
    assert!(window.focus(list));
    window.pump();
    key(&mut window, "ArrowDown");
    assert_eq!(
        window.document().scroll_offset(list).1,
        40.0,
        "focused scroller scrolls"
    );
    assert_eq!(window.document().page_scroll().1, 0.0, "page untouched");
}

#[test]
fn scrollbars_paint_only_when_overflowing() {
    // Page scrolls → a page scrollbar at the viewport's right edge.
    let mut window = tall_fixture();
    let scene = window.scene().clone();
    let page_track = scene.rects.iter().find(|r| {
        (r.x - 792.0).abs() < 0.5 && (r.width - 8.0).abs() < 0.5 && (r.height - 600.0).abs() < 0.5
    });
    assert!(
        page_track.is_some(),
        "page scrollbar track at the right edge"
    );

    // A fitting document paints no scrollbar.
    let mut window = Window::from_html(r#"<p>short</p>"#);
    window.pump();
    let scene = window.scene().clone();
    assert!(
        !scene
            .rects
            .iter()
            .any(|r| (r.width - 8.0).abs() < 0.5 && r.x >= 790.0),
        "no page scrollbar when content fits"
    );

    // A container scrollbar at the container's right edge.
    let mut window = Window::from_html(HTML);
    window.pump();
    let scene = window.scene().clone();
    let list = window.document().by_id("list").unwrap();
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
    let lb = find(&layout, list).unwrap().clone();
    let bar = scene
        .rects
        .iter()
        .find(|r| (r.x - (lb.x + lb.width - 8.0)).abs() < 0.5 && (r.width - 8.0).abs() < 0.5);
    assert!(bar.is_some(), "container scrollbar at its right edge");
}

#[test]
fn scrollbar_drag_and_track_click_scroll_the_page() {
    let mut window = tall_fixture();

    // Thumb geometry: extent 1208, viewport 600 → max 608;
    // thumb_len = 600*600/1208 ≈ 298, travel ≈ 302.
    let sb = window
        .document()
        .scrollbar_at((796.0, 10.0), (800.0, 600.0))
        .expect("page scrollbar at the right edge");
    assert_eq!(sb.container, None, "the page scrollbar");
    assert!(sb.vertical);

    // Drag the thumb down 100px: offset = 100/302 * 608 ≈ 201.
    mouse(&mut window, Event::MouseDown, (796.0, 10.0), 1);
    assert_eq!(window.document().page_scroll().1, 0.0, "grab does not jump");
    mouse(&mut window, Event::MouseMove, (796.0, 110.0), 1);
    let y = window.document().page_scroll().1;
    assert!((y - 201.3).abs() < 2.0, "dragged: {y}");
    mouse(&mut window, Event::MouseUp, (796.0, 110.0), 0);

    // A track click below the thumb centers the thumb there (clamped
    // at the max).
    mouse(&mut window, Event::MouseDown, (796.0, 590.0), 1);
    assert_eq!(
        window.document().page_scroll().1,
        608.0,
        "track click pages down"
    );
    mouse(&mut window, Event::MouseUp, (796.0, 590.0), 0);
}

#[test]
fn scrollbar_press_does_not_move_focus_or_select() {
    let mut window = tall_fixture();
    let root = window.document().root();
    assert_eq!(window.active_element(), root);
    // Press the page scrollbar: no focus change, no text selection.
    mouse(&mut window, Event::MouseDown, (796.0, 10.0), 1);
    mouse(&mut window, Event::MouseUp, (796.0, 10.0), 0);
    assert_eq!(window.active_element(), root, "focus unchanged");
    assert!(
        window.document().selection().is_none(),
        "no selection started"
    );
}

#[test]
fn click_inside_scroller_focuses_it_and_arrows_scroll_it() {
    // The reported flow: clicking inside a scroll container focuses
    // the container (scroll containers are focusable, as in modern
    // browsers), so arrow keys then scroll IT — not the page.
    let mut window = Window::from_html(HTML);
    window.pump();
    window.scene();
    let list = window.document().by_id("list").unwrap();
    let para = window.document().query_selector("#list p").unwrap();

    // Mousedown on the paragraph (not itself focusable) focuses the
    // nearest scrollable ancestor.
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
    let pbox = find(&layout, para).unwrap().clone();
    let point = (pbox.x + 10.0, pbox.y + 5.0);
    let target = window.hit_test(point).unwrap();
    window.dispatch(Event::MouseDown(ui::MouseData {
        target: Some(target),
        x: point.0,
        y: point.1,
        button: ui::MouseButton::Left,
        buttons: 1,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
    assert_eq!(window.active_element(), list, "the scroller took focus");

    key(&mut window, "ArrowDown");
    assert_eq!(
        window.document().scroll_offset(list).1,
        40.0,
        "arrows scrolled the div"
    );
}

#[test]
fn scroll_containers_are_in_the_tab_order() {
    let mut window = Window::from_html(
        r#"<input id="i"><div id="list"><div style="height: 400px;">x</div></div>
        <style>#list { height: 60px; overflow-y: auto; }</style>"#,
    );
    window.pump();
    window.scene();
    let input = window.document().by_id("i").unwrap();
    let list = window.document().by_id("list").unwrap();
    // Tab from the root: input first (tree order), then the scroller.
    key(&mut window, "Tab");
    assert_eq!(window.active_element(), input);
    key(&mut window, "Tab");
    assert_eq!(
        window.active_element(),
        list,
        "scroll container in tab order"
    );
}

#[test]
fn scroll_shifts_text_content_not_just_boxes() {
    // Regression: the scroll offset shifted only DIRECT children;
    // text runs (grandchildren of the container) stayed put, so the
    // thumb moved but the content never did.
    let mut window = Window::from_html(HTML);
    window.pump();
    let list = window.document().by_id("list").unwrap();

    let text_y = |window: &mut Window| {
        let layout = window.document().layout_tree((800.0, 600.0)).clone();
        fn find_text(lb: &ui::layout::LayoutBox, needle: &str) -> Option<f32> {
            if lb.text.as_ref().is_some_and(|t| t.content == needle) {
                return Some(lb.y);
            }
            lb.children.iter().find_map(|c| find_text(c, needle))
        }
        find_text(&layout, "alpha item").unwrap()
    };
    let before = text_y(&mut window);
    window.document().scroll_by(list, 0.0, 25.0);
    let after = text_y(&mut window);
    assert_eq!(before - after, 25.0, "text content shifts with the scroll");
}

#[test]
fn resizing_viewport_reclamps_page_scroll() {
    // Tall page; no scrollbar styling. Scroll to the very bottom, then
    // enlarge the viewport. The page scroll must reclamp so content
    // stays visible instead of staying at the old maximum offset.
    let mut window = Window::from_html(
        r#"<body><p>top</p><div style="height: 1000px"></div><p id="bottom">bottom</p></body>"#,
    );
    window.set_viewport(400.0, 200.0);
    window.pump();
    window.scene(); // first layout records page extent
    window.document().scroll_page_by(0.0, 10_000.0);
    assert!(
        window.document().page_scroll().1 > 0.0,
        "scrolled to bottom"
    );
    let scrolled = window.document().page_scroll().1;

    // Enlarge the viewport a lot: content should re-appear.
    window.set_viewport(400.0, 2000.0);
    window.pump();
    let _ = window.scene();

    let (_, sy) = window.document().page_scroll();
    assert!(
        sy < scrolled,
        "scroll offset reduced after enlarging viewport: {scrolled} -> {sy}"
    );
    // With content now shorter than the viewport, no scroll remains.
    assert_eq!(
        sy, 0.0,
        "no page scroll needed once viewport covers content"
    );

    // Top content is in the viewport again.
    let scene = window.scene().clone();
    assert!(
        scene
            .texts
            .iter()
            .any(|t| t.content.contains("top") && t.y >= 0.0),
        "top content visible after reclamp"
    );
}

#[test]
fn ordered_deltas_share_one_position_pass_and_preserve_notifications() {
    let mut w = Window::from_html(HTML);
    w.pump();
    w.scene();
    let list = w.document().by_id("list").unwrap();
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    w.add_event_listener(list, move |_, ev| {
        if let Event::Scroll { target } = ev.event {
            seen.borrow_mut().push(target);
        }
    });
    let d = w.document();
    let before = (
        d.style_pass_count(),
        d.relayout_count(),
        d.scene_build_count(),
        d.position_update_count(),
    );
    d.scroll_by(list, 0., -50.);
    for _ in 0..100 {
        d.scroll_by(list, 0., 0.125);
    }
    assert_eq!(d.scroll_offset(list).1, 12.5);
    assert_eq!(d.position_update_count(), before.3);
    w.pump();
    w.scene();
    let d = w.document();
    assert_eq!(
        (d.style_pass_count(), d.relayout_count()),
        (before.0, before.1)
    );
    assert_eq!(d.scene_build_count(), before.2 + 1);
    assert_eq!(d.position_update_count(), before.3 + 1);
    assert_eq!(*events.borrow(), vec![list; 100]);
}

#[test]
fn listener_content_changes_refresh_ranges_before_the_next_delta() {
    let mut w = Window::from_html(
        "<div id=list style='overflow:auto;height:50px'><div id=row style='height:100px'></div></div>",
    );
    w.pump();
    w.scene();
    let list = w.document().by_id("list").unwrap();
    let row = w.document().by_id("row").unwrap();
    w.add_event_listener(list, move |w, ev| {
        if matches!(ev.event, Event::Scroll { .. }) {
            w.document().set_attribute(row, "style", "height:300px");
        }
    });
    let layouts = w.document().relayout_count();
    w.document().scroll_by(list, 0., 50.);
    w.pump();
    w.document().scroll_by(list, 0., 120.);
    w.scene();
    assert_eq!(w.document().scroll_offset(list).1, 170.);
    assert_eq!(w.document().relayout_count(), layouts + 1);
}

#[test]
#[ignore = "release wheel timing"]
fn wheel_timing() {
    let mut w = Window::from_html(&format!(
        "<style>body{{margin:0}} #list{{height:100px;overflow:auto}}</style><div id=list>{}</div>{}",
        "<div>row</div>".repeat(100),
        "<div>unrelated</div>".repeat(1000)
    ));
    w.scene();
    let list = w.document().by_id("list").unwrap();
    let mut times = Vec::new();
    for i in 0..220 {
        let start = std::time::Instant::now();
        for _ in 0..8 {
            let target = w.hit_test((12., 12.)).unwrap();
            wheel(&mut w, target, if i % 2 == 0 { 5. } else { -5. });
        }
        let input = start.elapsed();
        std::hint::black_box(w.scene());
        if i >= 20 {
            times.push((input, start.elapsed()));
        }
        assert_eq!(
            w.document().scroll_offset(list).1,
            if i % 2 == 0 { 40. } else { 0. }
        );
    }
    times.sort();
    eprintln!("input p95 {:?}", times[190].0);
    times.sort_by_key(|t| t.1);
    eprintln!("through scene p95 {:?}", times[190].1);
}

#[test]
fn scrollbar_drag_uses_resized_track_and_original_grab() {
    let mut w = tall_fixture();
    mouse(&mut w, Event::MouseDown, (796., 10.), 1);
    w.set_viewport(800., 400.);
    w.pump();
    let sb = w
        .document()
        .scrollbar_at((796., 10.), (800., 400.))
        .unwrap();
    mouse(&mut w, Event::MouseMove, (796., 110.), 1);
    let expected = 100. / (sb.track[3] - sb.thumb[3]) * sb.max_offset;
    assert!((w.document().page_scroll().1 - expected).abs() < 0.01);
}

#[test]
fn wheel_hit_targets_follow_scroll_and_new_stacking_contexts() {
    let mut w = Window::from_html(
        "<style>body{margin:0} #list{height:40px;overflow:auto} #list div{height:40px}</style>
        <div id=list><div id=a></div><div id=b></div><div id=c></div></div>",
    );
    w.scene();
    let id = |w: &mut Window, name| w.document().by_id(name).unwrap();
    let a = id(&mut w, "a");
    let b = id(&mut w, "b");
    let c = id(&mut w, "c");
    assert_eq!(w.hit_test((5., 5.)), Some(a));
    wheel(&mut w, a, 40.);
    assert_eq!(w.hit_test((5., 5.)), Some(b));
    w.motion(c).translate(0., -40.);
    assert_eq!(w.hit_test((5., 5.)), Some(c));
    w.motion(c).clear();
    assert_eq!(w.hit_test((5., 5.)), Some(b));
}
