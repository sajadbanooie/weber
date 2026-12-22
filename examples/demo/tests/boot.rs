//! The generated boot module (build.rs → app builder): the page
//! parses, widgets and compiled components are registered, the entry
//! point ran.

include!(concat!(env!("OUT_DIR"), "/app.rs"));

#[test]
fn generated_boot_builds_the_app() {
    let mut window = window();
    window.pump();
    window.scene();

    // The page parsed.
    assert!(window.document().by_id("main").is_some(), "page parsed");

    // The entry point ran: it initialized the counter label.
    let counter = window.document().by_id("counter").unwrap();
    let text_child = window.document().dom().children(counter)[0];
    assert_eq!(
        window.document().dom().text(text_child),
        Some("clicks: 0"),
        "entry point ran"
    );

    // Widgets registered by boot: the <input> has a shadow tree.
    let input = window.document().by_id("name").unwrap();
    assert!(window.document().dom().shadow_root(input).is_some());

    // Compiled components registered: <hello> and <todo> have shadow
    // trees.
    for tag in ["hello", "todo"] {
        let host = window.document().query_selector(tag).unwrap();
        assert!(
            window.document().dom().shadow_root(host).is_some(),
            "{tag} component upgraded"
        );
    }
}
