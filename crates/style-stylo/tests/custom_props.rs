use style_core::StyleEngine;

#[test]
fn custom_properties_and_var() {
    let mut doc = dom::Document::new();
    let div = doc.create_element("div");
    let child = doc.create_element("p");
    doc.append_child(doc.root(), div);
    doc.append_child(div, child);
    let engine = style_stylo::StyloEngine::new(
        ":root { --accent: #06c; --pad: 4px; --double: calc(var(--pad) * 2); } \
         div { color: var(--accent); } \
         p { color: var(--missing, #bada55); margin: var(--double, 2px); }",
    );
    let map = engine.compute_styles(&doc);
    let d = map.get(div).unwrap();
    assert_eq!(
        d.color,
        style_core::Color::rgb(0, 102, 204),
        "var(--accent)"
    );
    let p = map.get(child).unwrap();
    assert_eq!(
        p.color,
        style_core::Color::rgb(186, 218, 85),
        "fallback used"
    );
    assert!(p.custom.contains_key("--accent"), "custom props inherit");
}

#[test]
fn missing_without_fallback_behaves_as_unset() {
    // css-variables-1 §4.1: a declaration that is invalid at
    // computed-value time behaves as `unset` — the property falls to
    // its initial (or inherited) value, NOT to the cascade loser.
    let mut doc = dom::Document::new();
    let outer = doc.create_element("div");
    let inner = doc.create_element("p");
    doc.append_child(doc.root(), outer);
    doc.append_child(outer, inner);
    let engine =
        style_stylo::StyloEngine::new("div { color: blue; } p { color: red; color: var(--nope); }");
    let map = engine.compute_styles(&doc);
    assert_eq!(
        map.get(inner).unwrap().color,
        style_core::Color::rgb(0, 0, 255),
        "unset: the inherited blue wins, not the red loser"
    );
}

#[test]
fn supports_blocks_filter_by_property_support() {
    let mut doc = dom::Document::new();
    let div = doc.create_element("div");
    doc.append_child(doc.root(), div);
    let engine = style_stylo::StyloEngine::new(
        "div { background: white; } \
         @supports (display: grid) { div { background: blue; } } \
         @supports (backface-visibility: hidden) { div { background: red; } } \
         @supports not (backface-visibility: hidden) { div { border-color: green; } }",
    );
    let map = engine.compute_styles(&doc);
    let st = map.get(div).unwrap();
    assert_eq!(
        st.background,
        style_core::Color::rgb(0, 0, 255),
        "supported block applies"
    );
    assert_eq!(
        st.border_color.top,
        style_core::Color::rgb(0, 128, 0),
        "not-block applies"
    );
}
