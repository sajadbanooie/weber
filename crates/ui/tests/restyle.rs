//! Paint-only restyles keep the cached layout tree; geometry-moving
//! restyles force a relayout.

use std::{cell::Cell, rc::Rc};
use ui::style::{StyleEngine, StyleMap, StyleState};
use ui::{Event, Window};

struct CountingEngine {
    inner: style_stylo::StyloEngine,
    calls: Rc<Cell<usize>>,
}

impl StyleEngine for CountingEngine {
    fn hover_updates<'a>(
        &self,
        doc: &dom::Document,
        state: &StyleState,
        old_hover: Option<dom::NodeId>,
        styles: &StyleMap,
        base: &dyn Fn(dom::NodeId) -> Option<&'a ui::style::ComputedStyle>,
    ) -> Option<Vec<(dom::NodeId, ui::style::ElementStyle)>> {
        self.inner
            .hover_updates(doc, state, old_hover, styles, base)
    }

    fn keyframes(&self) -> &ui::style::KeyframesMap {
        self.inner.keyframes()
    }

    fn compute_styles_with(&self, doc: &dom::Document, state: &StyleState) -> StyleMap {
        self.calls.set(self.calls.get() + 1);
        self.inner.compute_styles_with(doc, state)
    }
}

fn mouse_move(target: Option<ui::dom::NodeId>, x: f32, y: f32) -> Event {
    Event::MouseMove(mouse_data(target, x, y))
}

fn mouse_data(target: Option<ui::dom::NodeId>, x: f32, y: f32) -> ui::MouseData {
    ui::MouseData {
        target,
        x,
        y,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 0,
        related_target: None,
    }
}

#[test]
fn hover_color_restyle_keeps_the_layout() {
    let mut window = Window::from_html(
        r#"<div id="box"></div>
        <style>
          #box { width: 100px; height: 40px; background: white; }
          #box:hover { background: red; }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let _ = window.scene();
    let layouts = window.document().relayout_count();
    assert_eq!(layouts, 1);

    // Hover the box: only the background changes.
    let target = window.hit_test((20.0, 20.0));
    window.dispatch(mouse_move(target, 20.0, 20.0));
    window.pump();
    let scene = window.scene().clone();
    assert!(
        scene.rects.iter().any(|r| r.color == [1.0, 0.0, 0.0, 1.0]),
        "hover style applied"
    );
    assert_eq!(
        window.document().relayout_count(),
        layouts,
        "paint-only restyle reused the layout tree"
    );
}

#[test]
fn hover_geometry_restyle_relayouts() {
    let calls = Rc::new(Cell::new(0));
    let mut window = Window::from_html_with_engine(
        r#"<div id="box"></div>
        <style>
          #box { width: 100px; height: 40px; background: white; }
          #box:hover { width: 200px; }
        </style>"#,
        |css| {
            Box::new(CountingEngine {
                inner: style_stylo::StyloEngine::new(css),
                calls: calls.clone(),
            })
        },
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let _ = window.scene();
    assert_eq!(calls.get(), 1);
    let target = window.hit_test((20.0, 20.0));
    window.dispatch(mouse_move(target, 20.0, 20.0));
    window.pump();
    let scene = window.scene().clone();
    assert_eq!(calls.get(), 1, "hover avoided a full cascade");
    assert!(
        scene.rects.iter().any(|r| r.width == 200.0),
        "geometry change applied"
    );
    assert_eq!(
        window.document().relayout_count(),
        2,
        "geometry moved: relayout"
    );

    // A pending DOM mutation must supersede the hover-only path.
    window.dispatch(mouse_move(None, 400.0, 400.0));
    window
        .document()
        .set_attribute(target.unwrap(), "style", "width: 125px");
    window.pump();
    assert!(window.scene().rects.iter().any(|r| r.width == 125.0));
    assert_eq!(calls.get(), 2);
}

#[test]
fn selection_and_caret_repaints_keep_the_layout() {
    let mut window = Window::from_html(
        r#"<p id="t">some selectable text here</p>
        <style>p { width: 300px; }</style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let _ = window.scene();
    // Select programmatically: a full-document selection.
    let t = window.document().by_id("t").unwrap();
    let text = window.document().dom().children(t)[0];
    window.document().set_selection(Some((
        ui::TextPoint {
            node: text,
            offset: 0,
        },
        ui::TextPoint {
            node: text,
            offset: 5,
        },
    )));
    let _ = window.scene();
    assert_eq!(
        window.document().relayout_count(),
        1,
        "selection repaint reused the layout tree"
    );
}

#[test]
fn animation_ticks_reuse_base_styles_until_hover_changes_them() {
    let calls = Rc::new(Cell::new(0));
    let mut window = Window::from_html_with_engine(
        r#"<div id="box"></div>
        <style>
          @keyframes grow { to { width: 300px; } }
          #box { width: 100px; height: 40px; background: red;
                 animation: grow 1s linear; transition: height 500ms linear; }
          #box:hover { height: 80px; width: 200px; }
        </style>"#,
        |css| {
            Box::new(CountingEngine {
                inner: style_stylo::StyloEngine::new(css),
                calls: calls.clone(),
            })
        },
    );
    window.advance_time(std::time::Duration::ZERO);
    window.set_viewport(800.0, 600.0);
    window.pump();
    let size = |window: &mut Window| {
        let rect = window
            .scene()
            .rects
            .iter()
            .find(|r| r.color == [1., 0., 0., 1.])
            .unwrap();
        (rect.width, rect.height)
    };
    let step = std::time::Duration::from_millis(250);
    assert_eq!(size(&mut window), (100., 40.));
    window.advance_time(step);
    assert_eq!(size(&mut window), (150., 40.));
    assert_eq!(calls.get(), 1);

    let target = window.hit_test((20., 20.));
    window.dispatch(mouse_move(target, 20., 20.));
    window.pump();
    // The implicit starting keyframe follows the new base width.
    assert_eq!(size(&mut window), (225., 40.));
    assert_eq!(calls.get(), 1);
    window.advance_time(step);
    assert_eq!(size(&mut window), (250., 60.));
    window.advance_time(step);
    assert_eq!(size(&mut window), (275., 80.));
    window.advance_time(step);
    assert_eq!(size(&mut window), (200., 80.));
    assert!(!window.wants_frame());
    assert_eq!(calls.get(), 1);
}

#[test]
fn dragging_an_animated_panel_only_repaints() {
    let calls = Rc::new(Cell::new(0));
    let mut w = Window::from_html_with_engine(
        r#"<style>
        @keyframes spin { from { transform: rotate(0deg) } to { transform: rotate(180deg) } }
        #panel { width:100px; height:20px; margin:50px; background:red; animation:spin 2s linear infinite }
        .wide { padding:10px }
        </style><div id="host"><div id="panel"></div></div>"#,
        |css| {
            Box::new(CountingEngine {
                inner: style_stylo::StyloEngine::new(css),
                calls: calls.clone(),
            })
        },
    );
    let panel = w.document().by_id("panel").unwrap();
    let host = w.document().by_id("host").unwrap();
    w.pump();
    w.scene();
    w.advance_time(std::time::Duration::from_secs(1));
    let red = |w: &mut Window| {
        w.scene()
            .rects
            .iter()
            .find(|r| r.color == [1., 0., 0., 1.])
            .unwrap()
            .clone()
    };
    let initial = red(&mut w);
    assert!((initial.transform[1] - 1.).abs() < 0.01);
    let point = (initial.x + 50., initial.y + 35.);
    assert_eq!(w.hit_test(point), Some(panel));
    let counts = (calls.get(), w.document().relayout_count());
    for dx in [120., 160., 200.] {
        w.visual(panel).translate(dx, 15.);
        let moved = red(&mut w);
        assert!((moved.transform[4] - initial.transform[4] - dx).abs() < 0.01);
        assert!((moved.transform[5] - initial.transform[5] - 15.).abs() < 0.01);
        assert_eq!(w.hit_test((point.0 + dx, point.1 + 15.)), Some(panel));
        assert_ne!(w.hit_test(point), Some(panel));
    }
    assert_eq!(counts, (calls.get(), w.document().relayout_count()));
    w.visual(panel).clear();
    assert_eq!(w.hit_test(point), Some(panel));
    assert_ne!(w.hit_test((point.0 + 200., point.1 + 15.)), Some(panel));

    w.document().add_class(host, "wide");
    w.visual(panel).translate(100., 0.);
    w.advance_time(std::time::Duration::from_millis(500));
    let preview = red(&mut w);
    assert!(calls.get() > counts.0 && w.document().relayout_count() > counts.1);
    w.visual(panel).clear();
    let current = red(&mut w);
    assert!((current.transform[0] + std::f32::consts::FRAC_1_SQRT_2).abs() < 0.01);
    assert!((preview.transform[4] - current.transform[4] - 100.).abs() < 0.01);

    w.visual(panel).translate(200., 0.);
    w.document().remove(panel);
    assert!(w.scene().rects.iter().all(|r| r.color != [1., 0., 0., 1.]));
    w.document().append(host, panel);
    let restored = red(&mut w);
    assert_eq!(
        w.hit_test((restored.x + 50., restored.y + 10.)),
        Some(panel)
    );
}

#[test]
fn unchanged_previews_reuse_the_scene() {
    let mut w = Window::from_html(r#"<canvas id="surface"></canvas>"#);
    let surface = w.document().by_id("surface").unwrap();
    let paints = Rc::new(Cell::new(0));
    let count = paints.clone();
    w.document()
        .set_canvas_painter(surface, move |_| count.set(count.get() + 1));
    w.pump();
    w.scene();
    let initial = paints.get();
    w.visual(surface).translate(10., 20.);
    w.scene();
    assert_eq!(paints.get(), initial + 1);
    w.visual(surface).translate(10., 20.);
    w.scene();
    assert_eq!(paints.get(), initial + 1);
    w.visual(surface).clear();
    w.scene();
    w.visual(surface).clear();
    w.scene();
    assert_eq!(paints.get(), initial + 2);
}

#[test]
fn sizing_reflows_without_matching_and_preserves_pending_style_changes() {
    let calls = Rc::new(Cell::new(0));
    let mut w = Window::from_html_with_engine(
        "<style>#pane {width:200px;height:40px} #pane:hover {color:red}</style><div id=pane></div>",
        |css| {
            Box::new(CountingEngine {
                inner: style_stylo::StyloEngine::new(css),
                calls: calls.clone(),
            })
        },
    );
    let pane = w.document().by_id("pane").unwrap();
    w.pump();
    w.scene();
    let before = calls.get();
    let layouts = w.document().relayout_count();
    w.layout_override(pane).width_px(80.);
    w.layout_override(pane).height_px(70.);
    w.scene();
    assert_eq!(calls.get(), before);
    assert_eq!(w.document().relayout_count(), layouts + 1);
    w.layout_override(pane).width_px(80.);
    w.layout_override(pane).height_px(f32::NAN);
    w.layout_override(pane).width_px(-1.);
    w.scene();
    assert_eq!(w.document().relayout_count(), layouts + 1);
    w.dispatch(mouse_move(Some(pane), 10., 10.));
    w.layout_override(pane).width_px(90.);
    w.scene();
    assert_eq!(w.document().relayout_count(), layouts + 2);
    w.set_attribute(pane, "style", "width:30px");
    w.layout_override(pane).height_px(60.);
    w.scene();
    assert!(calls.get() > before);
    assert_eq!(w.hit_test((70., 30.)), Some(pane));
    let before = calls.get();
    w.layout_override(pane).clear();
    assert_ne!(w.hit_test((70., 30.)), Some(pane));
    assert_eq!(calls.get(), before);
}

#[test]
fn sizing_matches_css_for_wrapping_constraints_and_siblings() {
    fn snapshot(w: &mut Window) -> Vec<(f32, f32, f32, f32, Option<String>)> {
        type Bounds = (f32, f32, f32, f32, Option<String>);
        fn collect(b: &ui::layout::LayoutBox, out: &mut Vec<Bounds>) {
            out.push((
                b.x,
                b.y,
                b.width,
                b.height,
                b.text.as_ref().map(|t| t.content.clone()),
            ));
            for child in &b.children {
                collect(child, out);
            }
        }
        let mut out = vec![];
        let viewport = w.viewport();
        collect(w.document().layout_tree(viewport), &mut out);
        out
    }
    for flex in [false, true] {
        let html = format!(
            "<div style='width:400px;display:{}'><div id=p style='box-sizing:content-box;padding:5px;min-width:80px;max-width:230px;max-height:140px'>one two three four five six seven eight</div><div style='flex:1'>sibling</div></div>",
            if flex { "flex" } else { "block" }
        );
        let mut w = Window::from_html(&html);
        let mut css = Window::from_html(&html);
        let pane = w.document().by_id("p").unwrap();
        let other = css.document().by_id("p").unwrap();
        let base = css
            .document()
            .dom()
            .element(other)
            .unwrap()
            .attr("style")
            .unwrap()
            .to_owned();
        let original = snapshot(&mut w);
        for size in [20., 120., 280.] {
            let property = if flex {
                w.layout_override(pane).flex_basis_px(size);
                "flex-basis"
            } else {
                w.layout_override(pane).width_px(size);
                "width"
            };
            w.layout_override(pane).height_px(200.);
            css.set_attribute(
                other,
                "style",
                &format!("{base};{property}:{size}px;height:200px"),
            );
            assert_eq!(snapshot(&mut w), snapshot(&mut css));
        }
        w.layout_override(pane).clear();
        assert_eq!(snapshot(&mut w), original);
    }
}

#[test]
fn input_turns_share_one_layout_and_scene_until_a_read() {
    let mut w = Window::from_html(
        "<style>body{margin:0} #pane{background:red;width:20px;height:40px}</style><div id=pane></div>",
    );
    let pane = w.document().by_id("pane").unwrap();
    w.pump();
    w.dispatch(mouse_move(Some(pane), 1., 10.));
    w.pump();
    w.scene();
    let layouts = w.document().relayout_count();
    let builds = w.document().scene_build_count();
    let moves = Rc::new(Cell::new(0));
    let seen = moves.clone();
    w.add_event_listener(pane, move |w, ev| match &ev.event {
        Event::MouseMove(d) => {
            seen.set(seen.get() + 1);
            w.layout_override(pane).width_px(d.x);
        }
        Event::MouseUp(_) => w.layout_override(pane).clear(),
        _ => {}
    });

    for i in 1..=100 {
        w.dispatch(mouse_move(Some(pane), i as f32, 10.));
        w.pump();
        assert_eq!(moves.get(), i);
    }
    assert_eq!(w.document().relayout_count(), layouts);
    assert_eq!(w.document().scene_build_count(), builds);
    assert!(w.scene().rects.iter().any(|r| r.width == 100.));
    w.scene();
    assert_eq!(w.document().relayout_count(), layouts + 1);
    assert_eq!(w.document().scene_build_count(), builds + 1);

    for i in 1..=100 {
        w.dispatch(mouse_move(Some(pane), i as f32, 10.));
        w.pump();
        if i == 50 {
            assert_eq!(w.hit_test((49., 10.)), Some(pane));
            assert_ne!(w.hit_test((51., 10.)), Some(pane));
            assert_eq!(w.document().relayout_count(), layouts + 2);
            assert_eq!(w.document().scene_build_count(), builds + 1);
        }
    }
    w.dispatch(Event::MouseUp(mouse_data(Some(pane), 100., 10.)));
    w.pump();
    assert!(w.scene().rects.iter().any(|r| r.width == 20.));
    assert_ne!(w.hit_test((49., 10.)), Some(pane));
    assert_eq!(w.document().relayout_count(), layouts + 3);
    assert_eq!(w.document().scene_build_count(), builds + 2);
}

#[test]
fn resize_falls_back_for_engines_without_viewport_reuse() {
    let calls = Rc::new(Cell::new(0));
    let mut window = Window::from_html_with_engine("<div>alternate</div>", |css| {
        Box::new(CountingEngine {
            inner: style_stylo::StyloEngine::new(css),
            calls: calls.clone(),
        })
    });
    window.pump();
    window.scene();
    let before = calls.get();
    window.set_viewport(900., 600.);
    window.pump();
    window.scene();
    assert_eq!(calls.get(), before + 1);
}

#[test]
fn component_data_writes_preserve_mutations_and_invalidate_css_dependencies() {
    let mut window = Window::from_html(
        r#"<style>
            #pane { width:80px; }
            #pane[data-mode=wide] { width:160px; }
            #pane::after { content:attr(data-caption); }
        </style>
        <div id=pane data-mode=small></div>"#,
    );
    let pane = window.document().by_id("pane").unwrap();
    let mutations = Rc::new(Cell::new(0));
    let observed = mutations.clone();
    window.observe_mutations(
        pane,
        ui::MutationObserverOpts {
            attributes: true,
            ..Default::default()
        },
        move |_, records| observed.set(observed.get() + records.len()),
    );
    window.scene();
    let styles = window.document().style_pass_count();
    let layouts = window.document().relayout_count();
    let scenes = window.document().scene_build_count();
    window.set_component_attribute(pane, "aria-valuenow", "40");
    window.pump();
    window.scene();
    assert_eq!(mutations.get(), 1);
    assert_eq!(window.document().style_pass_count(), styles);
    assert_eq!(window.document().relayout_count(), layouts);
    assert_eq!(window.document().scene_build_count(), scenes);

    window.set_component_attribute(pane, "data-mode", "wide");
    window.scene();
    assert_eq!(window.document().style_pass_count(), styles + 1);
    assert_eq!(window.document().relayout_count(), layouts + 1);

    window.set_component_attribute(pane, "data-caption", "Live width");
    window.pump();
    let viewport = window.viewport();
    let layout = window.document().layout_tree(viewport);
    fn width(layout: &ui::layout::LayoutBox, node: dom::NodeId) -> Option<f32> {
        if layout.node == Some(node) {
            Some(layout.width)
        } else {
            layout.children.iter().find_map(|child| width(child, node))
        }
    }
    assert_eq!(width(layout, pane), Some(160.));
    assert!(
        window
            .scene()
            .texts
            .iter()
            .any(|text| text.content.contains("Live"))
    );
    assert_eq!(mutations.get(), 3);
}
