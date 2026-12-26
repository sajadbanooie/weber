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

#[test]
fn assigned_elements_keep_their_scope_and_match_their_actual_slot() {
    use style_core::Color;
    let mut doc = dom::Document::new();
    let host = doc.create_element("x-card");
    doc.append_child(doc.root(), host);
    let root = doc.attach_shadow(host);
    let slot = doc.create_element("slot");
    doc.set_attribute(slot, "name", "header");
    doc.append_child(root, slot);
    let title = doc.create_element("h2");
    doc.set_attribute(title, "slot", "header");
    doc.set_attribute(title, "class", "title");
    doc.append_child(host, title);
    let nested = doc.create_element("h2");
    doc.append_child(title, nested);
    let mut engine = style_stylo::StyloEngine::new("x-card > h2 { color: blue }");
    engine.set_scoped_styles(
        root,
        r#"
        slot { --ink: #00ff00; }
        slot[name="header"]::slotted(.title) { background: var(--ink); color: red }
        slot[name="footer"]::slotted(.title) { background: red }
        ::slotted(h2) { background: red; --assigned: true }
    "#,
    );
    let map = engine.compute_styles(&doc);
    assert_eq!(map.get(title).unwrap().color, Color::rgb(0, 0, 255));
    assert_eq!(map.get(title).unwrap().background, Color::rgb(0, 255, 0));
    assert!(map.get(title).unwrap().custom.contains_key("--assigned"));
    assert_ne!(map.get(nested).unwrap().background, Color::rgb(255, 0, 0));
    doc.set_attribute(title, "slot", "missing");
    let map = engine.compute_styles(&doc);
    assert!(!map.get(title).unwrap().custom.contains_key("--assigned"));
    assert_ne!(map.get(title).unwrap().background, Color::rgb(0, 255, 0));
}

#[test]
fn context_order_precedes_specificity_and_inline_and_reverses_for_important() {
    use style_core::{Color, Length};
    let mut doc = dom::Document::new();
    let host = doc.create_element("x-card");
    doc.set_attribute(host, "compact", "");
    doc.append_child(doc.root(), host);
    let root = doc.attach_shadow(host);
    let footer = doc.create_element("footer");
    doc.set_attribute(footer, "part", "footer");
    doc.append_child(root, footer);
    let slot = doc.create_element("slot");
    doc.append_child(root, slot);
    let child = doc.create_element("p");
    doc.append_child(host, child);
    for node in [host, footer, child] {
        doc.set_attribute(node, "style", "color: red !important; background: red");
    }
    let mut engine = style_stylo::StyloEngine::new(
        "
        x-card { --pad: 12px; }
        x-card, x-card::part(footer), p { color: blue !important; background: blue }
    ",
    );
    engine.set_scoped_styles(
        root,
        "
        :host([compact]) { --pad: 2px; }
        :host([compact]) footer { padding: var(--pad, 8px); }
        :host, footer, ::slotted(p) { color: #00ff00 !important; background: #00ff00 }
    ",
    );
    let map = engine.compute_styles(&doc);
    for node in [host, child] {
        assert_eq!(map.get(node).unwrap().color, Color::rgb(0, 255, 0));
        assert_eq!(map.get(node).unwrap().background, Color::rgb(255, 0, 0));
    }
    let part = map.get(footer).unwrap();
    assert_eq!(part.color, Color::rgb(255, 0, 0));
    assert_eq!(part.background, Color::rgb(0, 0, 255));
    assert_eq!(part.padding.top, Length::Px(12.));
    for node in [host, footer, child] {
        doc.remove_attribute(node, "style");
    }
    let map = engine.compute_styles(&doc);
    for node in [host, footer, child] {
        assert_eq!(map.get(node).unwrap().color, Color::rgb(0, 255, 0));
        assert_eq!(map.get(node).unwrap().background, Color::rgb(0, 0, 255));
    }
}

#[test]
fn slot_state_and_variable_inheritance_follow_composed_ancestors() {
    use style_core::{Color, StyleState};
    let mut doc = dom::Document::new();
    let host = doc.create_element("x-card");
    doc.append_child(doc.root(), host);
    let root = doc.attach_shadow(host);
    let slot = doc.create_element("slot");
    doc.append_child(root, slot);
    let child = doc.create_element("input");
    doc.append_child(host, child);
    let mut engine = style_stylo::StyloEngine::new("input { background: var(--surface, red) }");
    engine.set_scoped_styles(
        root,
        "
        slot:hover { --surface: blue }
        slot:focus-within { color: #00ff00 }
    ",
    );
    let old = engine.compute_styles(&doc);
    let state = StyleState {
        hovered: Some(child),
        ..Default::default()
    };
    let changes = engine
        .hover_updates(&doc, &state, None, &old, &|n| old.get(n))
        .unwrap();
    let (_, update) = changes.iter().find(|(node, _)| *node == child).unwrap();
    assert_eq!(update.style.background, Color::rgb(0, 0, 255));
    let styles = engine.compute_styles_with(
        &doc,
        &StyleState {
            focused: Some(child),
            ..state
        },
    );
    assert_eq!(styles.get(slot).unwrap().color, Color::rgb(0, 255, 0));
    assert_eq!(
        styles.get(child).unwrap().background,
        update.style.background
    );
}

#[test]
fn control_decorations_follow_host_hover_through_a_shadow_row() {
    use style_core::{Color, StyleState};
    let mut doc = dom::Document::new();
    let host = doc.create_element("input");
    doc.append_child(doc.root(), host);
    let root = doc.attach_shadow(host);
    let row = doc.create_element("div");
    doc.append_child(root, row);
    let control = doc.create_element("div");
    doc.append_child(row, control);
    doc.set_control_box(host, control);
    doc.set_default_style(control, "background:white; --surface:red");
    let engine = style_stylo::StyloEngine::new(
        "input { --surface:blue } input:hover { background:var(--surface) }",
    );
    let old = engine.compute_styles(&doc);
    let state = StyleState {
        hovered: Some(control),
        ..Default::default()
    };
    let changes = engine
        .hover_updates(&doc, &state, None, &old, &|n| old.get(n))
        .unwrap();
    let style = |node| &changes.iter().find(|(n, _)| *n == node).unwrap().1.style;
    assert_eq!(style(host).background, Color::TRANSPARENT);
    assert_eq!(style(row).background, Color::TRANSPARENT);
    assert_eq!(style(control).background, Color::rgb(0, 0, 255));
}
