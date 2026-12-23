//! Register both faces on the current test thread before shaping.
pub fn fixture_fonts() {
    for bytes in [
        include_bytes!("../../../../tests/fonts/Regular.ttf").as_slice(),
        include_bytes!("../../../../tests/fonts/Bold.ttf").as_slice(),
    ] {
        ui::layout::shaper::provide_font(bytes, None);
    }
}
