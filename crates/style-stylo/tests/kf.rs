//! `@keyframes` extraction from stylesheets.

use style_core::StyleEngine;

#[test]
fn keyframes_parse_into_stops() {
    let e = style_stylo::StyloEngine::new(
        "@keyframes spin { from { transform: rotate(0deg); } to { transform: rotate(180deg); } }          #d { animation: spin 2s linear infinite; }",
    );
    let stops = e.keyframes().get("spin").expect("spin parsed");
    assert_eq!(stops.len(), 2, "from/to stops");
    assert_eq!(stops[0].0, 0.0);
    assert_eq!(stops[1].0, 1.0);
    assert!(
        stops[0].1.iter().any(|(n, _)| n == "transform"),
        "stop carries its declarations: {:?}",
        stops[0].1
    );
}
