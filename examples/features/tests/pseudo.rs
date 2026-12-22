//! The example page's `::part` (outer scope) and `::slotted` (shadow
//! scope) rules actually reach the shadow/light nodes they target.

include!(concat!(env!("OUT_DIR"), "/app.rs"));

fn close(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() < 0.01)
}

#[test]
fn part_and_slotted_rules_are_applied() {
    let mut w = window();
    w.set_viewport(800.0, 600.0);
    w.pump();
    let scene = w.scene().clone();

    // `feature-card::part(title)` from the page sets the title color to
    // #1d4ed8 (the page is the outer scope of a top-level component).
    let blue = [29.0 / 255.0, 78.0 / 255.0, 216.0 / 255.0, 1.0];
    assert!(
        scene
            .texts
            .iter()
            .any(|t| t.content.contains("Card") && close(t.color, blue)),
        "::part(title) colored the shadow title: {:?}",
        scene
            .texts
            .iter()
            .filter(|t| t.content.contains("Card"))
            .map(|t| (t.content.clone(), t.color))
            .collect::<Vec<_>>()
    );

    // `::slotted(.highlight)` inside the component's <style> paints the
    // DIRECT light child assigned to the default slot #fef9c3.
    let yellow = [254.0 / 255.0, 249.0 / 255.0, 195.0 / 255.0, 1.0];
    assert!(
        scene.rects.iter().any(|r| close(r.color, yellow)),
        "::slotted(.highlight) painted the direct slotted child"
    );
}
