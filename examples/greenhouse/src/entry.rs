use std::{cell::RefCell, collections::VecDeque, rc::Rc, time::Duration};

use ui::{Canvas2d, Component, Event, NodeId, Window};

const HISTORY: usize = 30;
const SAMPLE_EVERY: Duration = Duration::from_secs(1);

#[derive(Clone, Copy)]
struct Climate {
    temperature: f32,
    humidity: f32,
}

const PRESETS: [(&str, Climate); 3] = [
    (
        "cool",
        Climate {
            temperature: 18.0,
            humidity: 52.0,
        },
    ),
    (
        "temperate",
        Climate {
            temperature: 24.0,
            humidity: 65.0,
        },
    ),
    (
        "warm",
        Climate {
            temperature: 31.0,
            humidity: 82.0,
        },
    ),
];

struct Simulation {
    reading: Climate,
    target: Climate,
    history: VecDeque<f32>,
    sample: u64,
}

impl Simulation {
    fn new() -> Self {
        let target = PRESETS[1].1;
        let mut simulation = Self {
            reading: Climate {
                temperature: 20.0,
                humidity: 58.0,
            },
            target,
            history: VecDeque::with_capacity(HISTORY),
            sample: 0,
        };
        // Open with a full history so the plot is useful immediately.
        for _ in 0..HISTORY {
            simulation.advance();
        }
        simulation
    }

    fn advance(&mut self) {
        self.sample += 1;
        let phase = self.sample as f32 * 0.47;
        let temperature = self.target.temperature + phase.sin() * 1.6;
        let humidity = self.target.humidity + (phase * 0.7).cos() * 3.0;
        self.reading.temperature += (temperature - self.reading.temperature) * 0.23;
        self.reading.humidity += (humidity - self.reading.humidity) * 0.23;
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(self.reading.temperature);
    }
}

struct HistoryChart(Rc<RefCell<Simulation>>);

impl Component for HistoryChart {
    fn paint(&self, ctx: &mut Canvas2d, width: f32, height: f32) -> bool {
        const LEFT: f32 = 38.0;
        const TOP: f32 = 10.0;
        let bottom = height - 8.0;
        let plot_width = width - LEFT;
        if plot_width <= 0.0 || bottom <= TOP {
            return true;
        }

        let simulation = self.0.borrow();
        let y = |temperature| bottom - (temperature - 15.0) / 20.0 * (bottom - TOP);
        let step = plot_width / HISTORY as f32;
        let axis = [0.32, 0.42, 0.36, 1.0];
        let grid = [0.84, 0.89, 0.84, 1.0];

        for temperature in [15.0, 20.0, 25.0, 30.0, 35.0] {
            let line_y = y(temperature);
            ctx.fill_text(0.0, line_y - 7.0, &format!("{temperature:.0}°"), 11.0, axis);
            ctx.fill_rect(LEFT, line_y, plot_width, 1.0, grid);
        }

        for (index, temperature) in simulation.history.iter().enumerate() {
            let bar_y = y(*temperature);
            let color = if index + 1 == HISTORY {
                [0.13, 0.39, 0.28, 1.0]
            } else {
                [0.59, 0.76, 0.58, 1.0]
            };
            ctx.fill_rect(
                LEFT + step * (index as f32 + 0.15),
                bar_y,
                step * 0.7,
                bottom - bar_y,
                color,
            );
        }

        let target_y = y(simulation.target.temperature);
        let mut x = LEFT;
        while x < width {
            ctx.fill_rect(x, target_y, (width - x).min(5.0), 1.0, axis);
            x += 9.0;
        }
        true
    }
}

#[derive(Clone, Copy)]
struct Readouts {
    temperature: NodeId,
    humidity: NodeId,
    plot: NodeId,
}

impl Readouts {
    fn update(self, window: &mut Window, simulation: &Simulation) {
        let temperature = simulation.reading.temperature;
        let humidity = simulation.reading.humidity;
        let (low, high) = simulation
            .history
            .iter()
            .fold((temperature, temperature), |(low, high), &reading| {
                (low.min(reading), high.max(reading))
            });
        window
            .document()
            .set_text(self.temperature, format!("{temperature:.1} °C"));
        window
            .document()
            .set_text(self.humidity, format!("{humidity:.0}%"));
        window.set_attribute(
            self.plot,
            "aria-label",
            &format!(
                "Temperature history, {low:.1} to {high:.1} degrees Celsius. Latest {temperature:.1}."
            ),
        );
        window.request_repaint();
    }
}

pub fn main(window: &mut Window) {
    let document = window.document();
    let by_id = |id| document.by_id(id).expect("greenhouse element");
    let readouts = Readouts {
        temperature: by_id("temperature"),
        humidity: by_id("humidity"),
        plot: by_id("plot"),
    };
    let pause = by_id("pause");
    let status = by_id("status");
    let target = by_id("target");
    let target_note = by_id("target-note");
    let preset_buttons = PRESETS.map(|(id, _)| by_id(id));

    let simulation = Rc::new(RefCell::new(Simulation::new()));
    let chart_data = Rc::clone(&simulation);
    window.register_component("climate-chart", move |_, _| {
        Box::new(HistoryChart(Rc::clone(&chart_data)))
    });
    readouts.update(window, &simulation.borrow());
    show_target(window, target, target_note, simulation.borrow().target);

    for (index, button) in preset_buttons.into_iter().enumerate() {
        let simulation = Rc::clone(&simulation);
        let climate = PRESETS[index].1;
        window.add_event_listener(button, move |window, event| {
            if matches!(event.event, Event::Click(_)) {
                simulation.borrow_mut().target = climate;
                for preset in preset_buttons {
                    let pressed = if preset == button { "true" } else { "false" };
                    window.set_attribute(preset, "aria-pressed", pressed);
                }
                show_target(window, target, target_note, climate);
                window.request_repaint();
            }
        });
    }

    let start_sampling = move |window: &mut Window| {
        let simulation = Rc::clone(&simulation);
        window.set_interval(
            move |window| {
                let mut simulation = simulation.borrow_mut();
                simulation.advance();
                readouts.update(window, &simulation);
            },
            SAMPLE_EVERY,
        )
    };
    let mut timer = Some(start_sampling(window));
    window.add_event_listener(pause, move |window, event| {
        if matches!(event.event, Event::Click(_)) {
            if let Some(active) = timer.take() {
                window.clear_timer(active);
                window.document().set_text(pause, "Resume sampling");
                window.document().set_text(status, "Paused");
                window.set_attribute(status, "data-paused", "true");
            } else {
                timer = Some(start_sampling(window));
                window.document().set_text(pause, "Pause sampling");
                window.document().set_text(status, "Live");
                window.set_attribute(status, "data-paused", "false");
            }
        }
    });
}

fn show_target(window: &mut Window, target: NodeId, note: NodeId, climate: Climate) {
    window
        .document()
        .set_text(target, format!("{:.0} °C", climate.temperature));
    window
        .document()
        .set_text(note, format!("Humidity target · {:.0}%", climate.humidity));
}
