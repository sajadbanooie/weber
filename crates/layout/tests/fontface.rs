//! @font-face registration: bytes registered under a descriptor
//! alias resolve as that family, and the style metadata round-trips.

fn any_system_font_bytes() -> Vec<u8> {
    let fs = cosmic_text::FontSystem::new();
    let info = fs
        .db()
        .faces()
        .find(|f| matches!(&f.source, fontdb::Source::File(_)))
        .expect("at least one file-backed system font");
    let fontdb::Source::File(path) = &info.source else {
        unreachable!()
    };
    std::fs::read(path).expect("read font file")
}

#[test]
fn registered_alias_resolves() {
    let bytes = any_system_font_bytes();
    layout::shaper::provide_font(&bytes, Some("ff-ZZZTest-w400-i0"));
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
