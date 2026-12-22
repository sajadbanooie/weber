//! Pseudo-elements: ::before/::after generated content.

use ui::Window;

fn texts(window: &mut Window) -> Vec<String> {
    window
        .scene()
        .texts
        .iter()
        .map(|t| t.content.clone())
        .collect()
}

#[test]
fn before_and_after_generate_content() {
    let mut window = Window::from_html(
        r#"<p id="q">world</p>
        <style>
          p::before { content: "hello, "; color: red; }
          p::after { content: "!" ; color: blue; }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    let runs: Vec<(String, [f32; 4])> = scene
        .texts
        .iter()
        .map(|t| (t.content.clone(), t.color))
        .collect();
    let all: String = runs.iter().map(|(c, _)| c.as_str()).collect();
    assert!(all.contains("hello, "), "before content: {all:?}");
    assert!(all.contains("world"), "host text: {all:?}");
    assert!(all.contains("!"), "after content: {all:?}");
    // Styles come from the pseudo rule, not the host.
    let before = runs.iter().find(|(c, _)| c.contains("hello")).unwrap();
    assert!(
        before.1[0] > 0.9 && before.1[1] < 0.2,
        "before is red: {before:?}"
    );
    let bang = runs.iter().find(|(c, _)| c == "!").unwrap();
    assert!(bang.1[2] > 0.9, "after is blue: {bang:?}");
}

#[test]
fn before_joins_the_inline_flow_on_the_same_line() {
    let mut window = Window::from_html(
        r#"<p id="q">beta</p>
        <style>p { margin: 0; } p::before { content: "alpha "; }</style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    let alpha = scene
        .texts
        .iter()
        .find(|t| t.content.contains("alpha"))
        .unwrap();
    let beta = scene
        .texts
        .iter()
        .find(|t| t.content.contains("beta"))
        .unwrap();
    assert!(
        (alpha.y - beta.y).abs() < 2.0,
        "same line: {alpha:?} vs {beta:?}"
    );
    assert!(alpha.x < beta.x, "before precedes the host text");
}

#[test]
fn attr_content_resolves_against_the_host() {
    let mut window = Window::from_html(
        r#"<p id="q" data-label="LABEL-9">x</p>
        <style>p::before { content: attr(data-label) " "; }</style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let all = texts(&mut window).join("");
    assert!(all.contains("LABEL-9"), "attr() content: {all:?}");
}

#[test]
fn no_pseudo_without_a_rule() {
    let mut window = Window::from_html(r#"<p>plain</p>"#);
    window.set_viewport(800.0, 600.0);
    window.pump();
    assert_eq!(texts(&mut window), vec!["plain".to_string()]);
}

#[test]
fn has_relative_selectors_restyle_after_class_mutation() {
    let mut window = Window::from_html(
        r#"<section id="parent"><div><span id="item">text</span></div></section>
        <section id="empty"></section>
        <div id="previous"></div><div class="next"></div>
        <style>
          section, #previous { width: 40px; height: 20px; background: white; }
          section:has(> div .selected) { background: red; }
          #previous:has(+ .next) { background: blue; }
        </style>"#,
    );
    let count = |window: &mut Window, color| {
        window
            .scene()
            .rects
            .iter()
            .filter(|rect| rect.color == color)
            .count()
    };
    let red = [1.0, 0.0, 0.0, 1.0];
    let blue = [0.0, 0.0, 1.0, 1.0];
    window.pump();
    assert_eq!(count(&mut window, red), 0);
    assert_eq!(count(&mut window, blue), 1);

    let item = window.document().by_id("item").unwrap();
    window.document().add_class(item, "selected");
    assert_eq!(count(&mut window, red), 1);

    window.document().remove_class(item, "selected");
    assert_eq!(count(&mut window, red), 0);
}
