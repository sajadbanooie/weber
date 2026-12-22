//! font-family stacks: first available family wins.

use layout::shaper::resolve_family;

#[test]
fn first_available_family_wins() {
    let mut fs = cosmic_text::FontSystem::new();
    // A bogus first entry falls through to the generic.
    match resolve_family(&mut fs, "Definitely Not A Font, serif") {
        cosmic_text::Family::Serif => {}
        other => panic!("expected Serif, got {other:?}"),
    }
    // A real family name is picked when present (query the db for
    // any installed family to stay machine-independent).
    let real = fs
        .db()
        .faces()
        .next()
        .and_then(|f| f.families.first().map(|(n, _)| n.clone()))
        .expect("at least one font installed");
    let stack = format!("Bogus Family, \"{real}\", sans-serif");
    match resolve_family(&mut fs, &stack) {
        cosmic_text::Family::Name(n) => assert_eq!(n, real.as_str()),
        other => panic!("expected Name({real}), got {other:?}"),
    }
    // Unknown stack → sans default.
    match resolve_family(&mut fs, "Nope, AlsNo") {
        cosmic_text::Family::SansSerif => {}
        other => panic!("expected SansSerif, got {other:?}"),
    }
}
