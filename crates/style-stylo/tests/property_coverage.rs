//! Check the documented value-layer inventory against the linked Stylo build.
use dom::Document;
use style_core::{Length, StyleEngine};
use style_stylo::StyloEngine;

#[test]
fn inventory() {
    use style::properties::{NonCustomPropertyId, property_counts};
    let mut missing: Vec<_> = NonCustomPropertyId::iter()
        .take(property_counts::LONGHANDS)
        .map(|id| id.name())
        .filter(|name| !style_core::property_supported(name))
        .collect();
    missing.sort_unstable();
    let docs = include_str!("../../../docs/spec-coverage-css.md");
    let (_, table) = docs
        .split_once("<!-- unsupported-longhands -->\n```text\n")
        .unwrap();
    let (names, _) = table.split_once("```").unwrap();
    assert_eq!(missing, names.split_whitespace().collect::<Vec<_>>());
}

#[test]
fn stylesheet_maps_logical_edges_baselines_and_individual_transforms() {
    let mut doc = Document::new();
    let node = doc.create_element("div");
    doc.append_child(doc.root(), node);
    let engine = StyloEngine::new(
        "div { inline-size: 90pt; margin-inline: 2px 3px; margin-left: 4px;
               border-block-start: 5px solid red; scale: 2; translate: 50% 10px;
               rotate: 90deg; transform: translateX(2px); vertical-align: middle;
               aspect-ratio: 2 / 1; box-sizing: content-box; }",
    );
    let map = engine.compute_styles(&doc);
    let s = map.get(node).unwrap();
    assert_eq!(s.width, Length::Px(120.));
    assert_eq!(s.margin.left, Length::Px(4.));
    assert_eq!(s.margin.right, Length::Px(3.));
    assert_eq!(s.border_width.top, 5.);
    assert_eq!(s.vertical_align, style_core::VerticalAlign::Middle);
    assert_eq!(s.aspect_ratio, Some(2.));
    assert!(s.content_box);
    let matrix = s.transform_matrix(100., 50.).unwrap();
    for (actual, expected) in matrix.into_iter().zip([0., 2., -2., 0., 50., 14.]) {
        assert!((actual - expected).abs() < 0.0001);
    }
}

#[test]
fn report_collects_missing_properties_across_sources_once() {
    let mut doc = Document::new();
    let node = doc.create_element("div");
    doc.append_child(doc.root(), node);
    doc.set_attribute(
        node,
        "style",
        "--gap: 8px; padding-inline: var(--gap) 10px; border-inline: 2px solid red;
         border-start-end-radius: 4px; visibility: hidden; cursor: pointer",
    );
    let engine = StyloEngine::new("div { cursor: help; width: 10px; } p { pointer-events: none; }");
    assert_eq!(
        engine.unsupported_properties(&doc),
        ["cursor", "pointer-events", "visibility"]
    );
    let map = engine.compute_styles(&doc);
    let s = map.get(node).unwrap();
    assert_eq!(s.padding.left, Length::Px(8.));
    assert_eq!(s.padding.right, Length::Px(10.));
    assert_eq!(s.border_width.left, 2.);
    assert_eq!(s.border_width.right, 2.);
    assert_eq!(s.border_radius.top_right, 4.);
}

#[test]
fn inline_shorthands_and_transform_resets() {
    use style_core::{
        ComputedStyle, FlexDirection, FlexWrap, LinePlacement, apply_declarations,
        parse_declarations,
    };
    let mut style = ComputedStyle::default();
    apply_declarations(
        &mut style,
        &parse_declarations(
            "flex-flow: wrap column; grid-area: 2 / 3 / span 4 / 6; place-content: center end;
         rotate: 45deg; scale: 2; translate: 5px; rotate: none; translate: none; scale: none",
        ),
    );
    assert_eq!(style.flex_direction, FlexDirection::Column);
    assert_eq!(style.flex_wrap, FlexWrap::Wrap);
    assert_eq!(
        style.grid_row,
        (LinePlacement::Line(2), LinePlacement::Span(4))
    );
    assert_eq!(
        style.grid_column,
        (LinePlacement::Line(3), LinePlacement::Line(6))
    );
    assert_eq!(style.align_content, Some(style_core::ItemAlign::Center));
    assert_eq!(
        style.justify_content,
        Some(style_core::ContentDistribution::End)
    );
    assert!(!style.has_transform());
    for name in [
        "border-style",
        "background-image",
        "content",
        "float",
        "clear",
        "inset",
        "rotate",
    ] {
        assert!(style_core::property_supported(name), "{name}");
    }
    assert!(!style_core::property_supported("hover"));
}
