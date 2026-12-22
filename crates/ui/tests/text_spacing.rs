//! letter-spacing / word-spacing / text-align: justify.

use ui::Window;

fn all_runs(window: &mut Window) -> Vec<(String, f32, f32)> {
    // (content, y, advance) for every text run.
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let mut runs = Vec::new();
    fn walk(lb: &ui::layout::LayoutBox, out: &mut Vec<(String, f32, f32)>) {
        if let Some(run) = &lb.text {
            out.push((
                run.content.clone(),
                lb.y,
                run.carets.last().copied().unwrap_or(0.0),
            ));
        }
        for c in &lb.children {
            walk(c, out);
        }
    }
    walk(&layout, &mut runs);
    runs
}

fn first_line_runs(window: &mut Window) -> Vec<(String, f32)> {
    let runs = all_runs(window);
    let first_y = runs.first().map(|(_, y, _)| *y);
    runs.into_iter()
        .filter(|(_, y, _)| Some(*y) == first_y)
        .map(|(c, _, a)| (c, a))
        .collect()
}

#[test]
fn letter_spacing_widens_text_and_wraps_correctly() {
    let mut window = Window::from_html(
        r#"<div id="a">word word word</div><div id="b">word word word</div>
        <style>
          div { margin: 0; font-size: 16px; width: 400px; }
          #b { letter-spacing: 4px; }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let runs = all_runs(&mut window);
    // The plain div is one run; the spaced div routes through the
    // flow breaker (word pieces on its own line). Compare the line
    // totals.
    let plain_total = runs[0].2;
    let spaced_total: f32 = runs[1..].iter().map(|(_, _, a)| a).sum();
    let chars = "word word word".chars().count() as f32;
    assert!(
        (spaced_total - plain_total - chars * 4.0).abs() < 1.0,
        "letter-spacing adds 4px per char: {plain_total} vs {spaced_total} ({runs:?})"
    );
}

#[test]
fn word_spacing_widens_only_spaces() {
    let mut window = Window::from_html(
        r#"<div id="a">a b c</div><div id="b">a b c</div>
        <style>
          div { margin: 0; font-size: 16px; width: 400px; }
          #b { word-spacing: 10px; }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let runs = all_runs(&mut window);
    let plain_total = runs[0].2;
    let spaced_total: f32 = runs[1..].iter().map(|(_, _, a)| a).sum();
    assert!(
        (spaced_total - plain_total - 20.0).abs() < 1.0,
        "two spaces get +10px each: {plain_total} vs {spaced_total} ({runs:?})"
    );
}

#[test]
fn justify_fills_the_line() {
    let mut window = Window::from_html(
        r#"<div id="j">alpha beta gamma delta epsilon zeta eta theta iota kappa lambda</div>
        <style>#j { width: 400px; margin: 0; font-size: 16px; text-align: justify; }</style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let runs = all_runs(&mut window);
    assert!(runs.len() > 1, "wraps to at least two lines: {runs:?}");
    // Non-final lines are stretched to the full width (the last
    // line is start-aligned per css-text-3 §7.1).
    let last_y = runs.last().map(|(_, y, _)| *y).unwrap();
    let first_total: f32 = runs
        .iter()
        .filter(|(_, y, _)| *y != last_y)
        .map(|(_, _, a)| a)
        .sum();
    assert!(
        (first_total - 400.0).abs() < 2.0,
        "justified first line fills the width: {first_total} (runs: {runs:?})"
    );
}
