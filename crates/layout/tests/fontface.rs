//! @font-face registration: bytes registered under a descriptor
//! alias resolve as that family, and the style metadata round-trips.

#[test]
fn registered_alias_resolves() {
    let bytes = include_bytes!("../../../tests/fonts/Regular.ttf");
    layout::shaper::provide_font(bytes, Some("ff-ZZZTest-w400-i0"));
    let mut fs = cosmic_text::FontSystem::new();
    match layout::shaper::resolve_family_styled(&mut fs, "ZZZTest", 400, false) {
        cosmic_text::Family::Name(n) => assert_eq!(n, "ff-ZZZTest-w400-i0"),
        other => panic!("expected the alias, got {other:?}"),
    }
    // A plain (unaliased) name never claims the alias.
    match layout::shaper::resolve_family_styled(&mut fs, "Definitely Not A Font, serif", 400, false)
    {
        cosmic_text::Family::Serif => {}
        other => panic!("expected Serif fallback, got {other:?}"),
    }
}
