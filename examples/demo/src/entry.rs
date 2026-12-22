// The demo's entry point — app logic as listeners on the window,
// running at boot (see `Builder::entry`).

use ui::{Event, Window};

pub fn main(window: &mut Window) {
    let count = std::rc::Rc::new(std::cell::RefCell::new(0u32));
    let (label, swatch, name, save) = {
        let doc = window.document();
        let ids = (
            doc.by_id("counter"),
            doc.by_id("swatch"),
            doc.by_id("name"),
            doc.by_id("save"),
        );
        if let Some(label) = ids.0 {
            doc.set_text(label, "clicks: 0");
        }
        ids
    };

    if let (Some(label), Some(swatch)) = (label, swatch) {
        {
            let count = count.clone();
            window.add_event_listener(label, move |window, event| {
                let Event::Click(_) = &event.event else { return };
                *count.borrow_mut() += 1;
                window
                    .document()
                    .set_text(label, format!("clicks: {}", count.borrow()));
            });
        }
        window.add_event_listener(swatch, move |window, event| {
            let Event::Click(_) = &event.event else { return };
            let hot = window
                .document()
                .dom()
                .element(swatch)
                .expect("swatch element")
                .classes
                .iter()
                .any(|c| c == "hot");
            if hot {
                window.document().remove_class(swatch, "hot");
            } else {
                window.document().add_class(swatch, "hot");
            }
        });
    }
    if let (Some(save), Some(name)) = (save, name) {
        window.add_event_listener(save, move |window, event| {
            let Event::Click(_) = &event.event else { return };
            let value = window
                .document()
                .dom()
                .element(name)
                .and_then(|el| el.attr("value"))
                .unwrap_or("")
                .to_string();
            println!("[save] clicked; name = {value:?}");
        });
    }
    if let (Some(name), Some(label)) = (name, label) {
        window.add_event_listener(name, move |window, event| {
            let Event::Input(_) = &event.event else { return };
            let value = window
                .document()
                .dom()
                .element(name)
                .and_then(|el| el.attr("value"))
                .unwrap_or("")
                .to_string();
            window.document().set_text(label, format!("value: {value}"));
        });
    }

    // A custom-paint component: the tag's text is the chart's data.
    window.register_component("bar-chart", |host, window| {
        struct Bars { host: ui::dom::NodeId, values: Vec<f32> }
        impl Bars {
            fn sync(&mut self, window: &mut ui::Window) {
                self.values = window
                    .document()
                    .text_content(self.host)
                    .split(',')
                    .filter_map(|t| t.trim().parse().ok())
                    .collect();
            }
        }
        impl ui::Component for Bars {
            fn paint(&self, ctx: &mut ui::Canvas2d, width: f32, height: f32) -> bool {
                let n = self.values.len().max(1) as f32;
                for (i, v) in self.values.iter().enumerate() {
                    let bw = width / n;
                    let h = height * v / 10.0;
                    ctx.fill_rect(i as f32 * bw + 1.0, height - h, bw - 2.0, h, [0.2, 0.5, 0.9, 1.0]);
                }
                true
            }
            fn on_text_changed(&mut self, window: &mut ui::Window) {
                self.sync(window);
                window.request_repaint();
            }
        }
        let mut c = Bars { host, values: Vec::new() };
        c.sync(window);
        Box::new(c)
    });

    // The <canvas> painter: a tiny bar chart, repainted with the scene.
    if let Some(chart) = window.document().by_id("chart") {
        window.document().set_canvas_painter(chart, |ctx| {
            ctx.fill_rect(0.0, 0.0, 240.0, 80.0, [0.97, 0.97, 1.0, 1.0]);
            for (i, h) in [30.0f32, 55.0, 20.0, 70.0, 45.0].iter().enumerate() {
                ctx.fill_rect(
                    10.0 + i as f32 * 46.0,
                    80.0 - h,
                    36.0,
                    *h,
                    [0.2, 0.5, 0.9, 1.0],
                );
            }
            ctx.stroke_rect(0.5, 0.5, 239.0, 79.0, [0.3, 0.3, 0.3, 1.0], 1.0);
        });
    }
}
