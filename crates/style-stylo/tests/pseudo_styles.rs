use style_core::StyleEngine;

#[test]
fn pseudo_styles_computed() {
    let mut doc = dom::Document::new();
    let p = doc.create_element("p");
    doc.append_child(doc.root(), p);
    let engine = style_stylo::StyloEngine::new("p::before { content: \"hello\"; color: red; }");
    let map = engine.compute_styles(&doc);
    let ps = map.pseudo(p);
    println!(
        "pseudo = {:?}",
        ps.map(|p| (p.before.is_some(), p.after.is_some()))
    );
    if let Some(ps) = ps {
        if let Some(b) = &ps.before {
            println!("before content = {:?} color = {:?}", b.content, b.color);
        }
    }
    assert!(ps.and_then(|p| p.before.clone()).is_some());
}

#[test]
fn dialog_backdrop_pseudo_computes() {
    let mut doc = dom::Document::new();
    let d = doc.create_element("dialog");
    doc.set_attribute(d, "open", "true");
    doc.set_attribute(d, "modal", "true");
    doc.append_child(doc.root(), d);
    let engine = style_stylo::StyloEngine::new(
        "#modal::backdrop { background: rgba(0, 0, 0, 0.45); backdrop-filter: blur(6px); }",
    );
    let _ = &doc;
    // Give the dialog the id the rule selects.
    doc.set_attribute(d, "id", "modal");
    let map = engine.compute_styles(&doc);
    let bd = map.pseudo(d).and_then(|p| p.backdrop.as_ref());
    println!("backdrop = {:?}", bd.map(|b| b.background));
    assert!(bd.is_some(), "::backdrop computed");
    assert_eq!(bd.unwrap().background.a, 115);
    assert_eq!(
        bd.unwrap().backdrop_filter,
        vec![style_core::Filter::Blur(6.0)]
    );
}

#[test]
fn filter_and_backdrop_filter_reach_style_core() {
    let mut doc = dom::Document::new();
    let d = doc.create_element("div");
    doc.append_child(doc.root(), d);
    let engine =
        style_stylo::StyloEngine::new("div { filter: blur(3px); backdrop-filter: blur(5px); }");
    let map = engine.compute_styles(&doc);
    let st = map.get(d).unwrap();
    assert_eq!(st.filter, vec![style_core::Filter::Blur(3.0)]);
    assert_eq!(st.backdrop_filter, vec![style_core::Filter::Blur(5.0)]);
}

#[test]
fn color_matrix_filters_reach_style_core() {
    let mut doc = dom::Document::new();
    let d = doc.create_element("div");
    doc.append_child(doc.root(), d);
    let engine = style_stylo::StyloEngine::new(
        "div { filter: grayscale(50%) hue-rotate(0.5turn) brightness(1.2); }",
    );
    let map = engine.compute_styles(&doc);
    let st = map.get(d).unwrap();
    assert_eq!(
        st.filter,
        vec![
            style_core::Filter::Grayscale(0.5),
            style_core::Filter::HueRotate(180.0),
            style_core::Filter::Brightness(1.2),
        ]
    );
}
