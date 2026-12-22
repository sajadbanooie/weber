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
    Event::MouseMove(ui::MouseData {
        target,
        x,
        y,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 0,
        related_target: None,
    })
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
