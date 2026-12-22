//! Custom-paint components: `Component::paint` draws the host's
//! content box with the 2D context, replacing content rendering;
//! `on_text_changed` delivers the tag's text as input.

use std::cell::RefCell;
use std::rc::Rc;

use ui::{Canvas2d, Window};

/// A `<bar-chart>` component: parses comma-separated numbers from its
/// text content and paints one bar per number.
struct BarChart {
    host: ui::dom::NodeId,
    values: Rc<RefCell<Vec<f32>>>,
    repaints: Rc<RefCell<u32>>,
}

impl BarChart {
    fn sync_text(&mut self, window: &mut Window) {
        let text = window.document().text_content(self.host);
        *self.values.borrow_mut() = text
            .split(',')
            .filter_map(|t| t.trim().parse().ok())
            .collect();
    }
}

impl ui::Component for BarChart {
    fn paint(&self, ctx: &mut Canvas2d, width: f32, height: f32) -> bool {
        let values = self.values.borrow();
        *self.repaints.borrow_mut() += 1;
        let n = values.len().max(1) as f32;
        for (i, v) in values.iter().enumerate() {
            let bw = width / n;
            let h = height * v / 10.0;
            ctx.fill_rect(i as f32 * bw, height - h, bw - 2.0, h, [0.2, 0.5, 0.9, 1.0]);
        }
        true
    }

    fn on_text_changed(&mut self, window: &mut Window) {
        self.sync_text(window);
        window.request_repaint();
    }
}

fn fixture() -> (
    Window,
    ui::dom::NodeId,
    Rc<RefCell<Vec<f32>>>,
    Rc<RefCell<u32>>,
) {
    let mut window = Window::from_html(
        r#"<div style="margin: 10px"><bar-chart>3,7</bar-chart></div>
        <style>bar-chart { display: block; width: 100px; height: 50px; }</style>"#,
    );
    let values = Rc::new(RefCell::new(Vec::new()));
    let repaints = Rc::new(RefCell::new(0u32));
    {
        let values = values.clone();
        let repaints = repaints.clone();
        window.register_component("bar-chart", move |host, window| {
            let mut c = BarChart {
                host,
                values: values.clone(),
                repaints: repaints.clone(),
            };
            c.sync_text(window);
            Box::new(c)
        });
    }
    window.pump();
    let host = window.document().query_selector("bar-chart").unwrap();
    (window, host, values, repaints)
}

#[test]
fn paint_hook_draws_the_fragment_and_hides_the_input_text() {
    let (mut window, _host, _values, repaints) = fixture();
    let scene = window.scene();
    let bars: Vec<_> = scene
        .rects
        .iter()
        .filter(|r| r.color == [0.2, 0.5, 0.9, 1.0])
        .collect();
    assert_eq!(bars.len(), 2, "one bar per value");
    // Box at body margin 8 + div margin 10 → content at (18, 18).
    assert!(
        (bars[0].x - 18.0).abs() < 0.01,
        "fragment offset to the box"
    );
    assert!(bars[1].x > bars[0].x, "bars left to right");
    // The input text is NOT painted.
    assert!(
        scene.texts.iter().all(|t| t.content != "3,7"),
        "the tag's text is input, not rendered"
    );
    assert!(*repaints.borrow() > 0, "paint ran");
}

#[test]
fn text_changes_reach_the_component_and_repaint() {
    let (mut window, host, values, repaints) = fixture();
    let before = *repaints.borrow();
    window.document().set_text_content(host, "1,2,3,4");
    window.pump();
    assert_eq!(values.borrow().len(), 4, "the new text parsed");
    let scene = window.scene();
    let bars = scene
        .rects
        .iter()
        .filter(|r| r.color == [0.2, 0.5, 0.9, 1.0])
        .count();
    assert_eq!(bars, 4, "four bars after the change");
    assert!(*repaints.borrow() > before, "repainted");
}

#[test]
fn without_a_paint_hook_children_render_normally() {
    let mut window = Window::from_html(r#"<x-plain>visible text</x-plain>"#);
    struct Plain;
    impl ui::Component for Plain {}
    window.register_component("x-plain", |_host, _window| Box::new(Plain));
    window.pump();
    let scene = window.scene();
    assert!(
        scene.texts.iter().any(|t| t.content == "visible text"),
        "no paint hook: children render"
    );
}
