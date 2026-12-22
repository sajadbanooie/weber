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

#[test]
fn widget_variables_resolve_before_author_and_inline_overrides() {
    use style_core::Color;
    let mut doc = dom::Document::new();
    let node = doc.create_element("a");
    doc.append_child(doc.root(), node);
    doc.set_default_style(
        node,
        "color:var(--ink, red);background:var(--surface, red);",
    );
    doc.set_attribute(node, "style", "color:blue;");
    let engine = style_stylo::StyloEngine::new("a { --surface:#00ff00; color:var(--ink, red); }");
    let styles = engine.compute_styles(&doc);
    let style = styles.get(node).unwrap();
    assert_eq!(style.color, Color::rgb(0, 0, 255));
    assert_eq!(style.background, Color::rgb(0, 255, 0));
    let engine = style_stylo::StyloEngine::new(
        "* { background:blue; color:var(--ink, #00ff00) !important; }",
    );
    let styles = engine.compute_styles(&doc);
    let style = styles.get(node).unwrap();
    assert_eq!(style.background, Color::rgb(0, 0, 255));
    assert_eq!(style.color, Color::rgb(0, 255, 0));
}

#[test]
fn nested_popup_parts_follow_host_scope_specificity_and_hover() {
    use style_core::{Color, StyleState};
    let mut doc = dom::Document::new();
    let panel = doc.create_element("app-panel");
    doc.append_child(doc.root(), panel);
    let outer = doc.attach_shadow(panel);
    let select = doc.create_element("select");
    doc.set_attribute(select, "class", "themed");
    doc.append_child(outer, select);
    let inner = doc.attach_shadow(select);
    let row = doc.create_element("div");
    doc.set_attribute(row, "part", "option");
    doc.append_child(inner, row);
    let mut engine = style_stylo::StyloEngine::new("select::part(option) { background: red; }");
    engine.set_scoped_styles(
        outer,
        "
        select.themed::part(option):hover { color: var(--highlight); }
        select { --highlight: #00ff00; }
        select::part(option) { color: blue; }
    ",
    );
    engine.set_scoped_styles(inner, "div { color: red; }");
    let styles = engine.compute_styles(&doc);
    assert_eq!(styles.get(row).unwrap().color, Color::rgb(0, 0, 255));
    assert_ne!(styles.get(row).unwrap().background, Color::rgb(255, 0, 0));
    let styles = engine.compute_styles_with(
        &doc,
        &StyleState {
            hovered: Some(row),
            ..Default::default()
        },
    );
    assert_eq!(styles.get(row).unwrap().color, Color::rgb(0, 255, 0));
}
