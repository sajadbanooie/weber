//! Scoped stylesheets: component stylesheets match only inside their
//! own shadow trees; document styles no longer pierce.

use ui::{Component, Window};

struct Styled(&'static str);
impl Component for Styled {
    fn stylesheet(&self) -> &'static str {
        self.0
    }
}

/// Register a component whose shadow tree holds one `tag` element.
fn register(window: &mut Window, name: &str, child_tag: &str, css: &'static str) {
    let child_tag = child_tag.to_string();
    window.register_component(name, move |host, window| {
        let root = window.document().dom_mut().attach_shadow(host);
        let child = window.document().create_element(&child_tag);
        window.document().append(root, child);
        Box::new(Styled(css))
    });
}

fn scene_has(window: &mut Window, color: [f32; 4]) -> usize {
    window.pump();
    let scene = window.scene().clone();
    scene.rects.iter().filter(|r| r.color == color).count()
}

#[test]
fn component_stylesheet_applies_inside_its_shadow_tree() {
    let mut window = Window::from_html(r#"<x-a></x-a>"#);
    register(&mut window, "x-a", "div", "div { background: #ff0000; }");
    assert!(scene_has(&mut window, [1.0, 0.0, 0.0, 1.0]) >= 1);
}

#[test]
fn document_styles_do_not_pierce_shadow_boundaries() {
    let mut window = Window::from_html(r#"<x-a></x-a><style>div { background: #ff0000; }</style>"#);
    register(&mut window, "x-a", "div", "/* no component styles */");
    assert_eq!(
        scene_has(&mut window, [1.0, 0.0, 0.0, 1.0]),
        0,
        "document rule did not pierce the shadow"
    );
}

#[test]
fn scoped_rules_do_not_leak_into_other_components() {
    let mut window = Window::from_html(r#"<x-a></x-a><x-b></x-b>"#);
    register(&mut window, "x-a", "div", "div { background: #ff0000; }");
    register(&mut window, "x-b", "div", "div { background: #0000ff; }");
    assert!(scene_has(&mut window, [1.0, 0.0, 0.0, 1.0]) >= 1);
    assert!(scene_has(&mut window, [0.0, 0.0, 1.0, 1.0]) >= 1);
}

#[test]
fn outer_scope_does_not_match_nested_component_shadow() {
    let mut window = Window::from_html(r#"<x-outer></x-outer>"#);
    window.register_component("x-outer", |host, window| {
        let root = window.document().dom_mut().attach_shadow(host);
        let inner = window.document().create_element("x-inner");
        window.document().append(root, inner);
        Box::new(Styled("p { background: #ff0000; }"))
    });
    window.register_component("x-inner", |host, window| {
        let root = window.document().dom_mut().attach_shadow(host);
        let p = window.document().create_element("p");
        window.document().append(root, p);
        Box::new(Styled(""))
    });
    window.pump();
    // Only the direct <p> child of x-outer's shadow can match the
    // outer scope; x-inner's <p> lives in its own scope.
    assert_eq!(scene_has(&mut window, [1.0, 0.0, 0.0, 1.0]), 0);
}

#[test]
fn host_attributes_restyle_only_the_owning_shadow_tree() {
    let mut window = Window::from_html("<x-card id='first' compact></x-card><x-card></x-card>");
    register(
        &mut window,
        "x-card",
        "section",
        "
        :host { display: block }
        :host([compact]) section { background: #00ff00 }
        x-card section { background: red }
    ",
    );
    assert_eq!(scene_has(&mut window, [0., 1., 0., 1.]), 1);
    let first = window.document().by_id("first").unwrap();
    window.document().remove_attribute(first, "compact");
    assert_eq!(scene_has(&mut window, [0., 1., 0., 1.]), 0);
    assert_eq!(scene_has(&mut window, [1., 0., 0., 1.]), 0);
}
