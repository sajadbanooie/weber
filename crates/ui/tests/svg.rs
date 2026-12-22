//! `<svg>`: replaced-element rendering of shape children into an
//! image item at the box.

use ui::Window;

fn scene_images(window: &mut Window) -> Vec<(f32, f32, f32, f32)> {
    window
        .scene()
        .images
        .iter()
        .map(|i| (i.x, i.y, i.width, i.height))
        .collect()
}

#[test]
fn svg_renders_as_an_image_at_its_box() {
    let mut window = Window::from_html(
        r##"<svg width="120" height="60"><rect x="10" y="10" width="40" height="30" fill="red" /></svg>"##,
    );
    window.pump();
    let imgs = scene_images(&mut window);
    assert_eq!(imgs.len(), 1, "one image for the svg");
    let (_, _, w, h) = imgs[0];
    assert_eq!((w, h), (120.0, 60.0), "attribute size");
}

#[test]
fn empty_svg_emits_no_image() {
    let mut window = Window::from_html(r#"<svg width="10" height="10"></svg>"#);
    window.pump();
    assert!(scene_images(&mut window).is_empty());
}

#[test]
fn svg_is_inline_and_css_sizes_it() {
    let mut window = Window::from_html(
        r##"<p>before <svg style="width: 40px; height: 20px;"><circle cx="10" cy="10" r="8" fill="blue" /></svg> after</p>"##,
    );
    window.pump();
    let texts: Vec<_> = window
        .scene()
        .texts
        .iter()
        .map(|t| (t.content.clone(), t.x, t.y))
        .collect();
    assert!(!texts.is_empty(), "text flows around the inline svg");
    let imgs = scene_images(&mut window);
    assert_eq!(imgs.len(), 1);
    assert_eq!((imgs[0].2, imgs[0].3), (40.0, 20.0), "CSS overrides");
}

#[test]
fn svg_bitmap_caches_and_invalidates_on_real_changes() {
    let mut window = Window::from_html(
        r##"<div id="wrap" style="height: 50px; overflow: hidden;">
             <svg id="s" width="100" height="50"><circle cx="25" cy="25" r="20" fill="red" /></svg>
           </div>
           <div style="height: 600px;"></div>"##,
    );
    window.pump();
    let arc1 = window.scene().images[0].bytes.clone();

    // Scroll: rebuilds the scene but re-renders nothing (same bitmap).
    window.document().scroll_page_by(0.0, 20.0);
    window.pump();
    let arc2 = window.scene().images[0].bytes.clone();
    assert!(
        std::sync::Arc::ptr_eq(&arc1, &arc2),
        "scroll reuses the cached bitmap (no re-render)"
    );

    // A real change to the svg subtree re-rasterizes.
    let circle = window.document().query_selector("circle").unwrap();
    window.document().set_attribute(circle, "fill", "blue");
    window.pump();
    let arc3 = window.scene().images[0].bytes.clone();
    assert!(
        !std::sync::Arc::ptr_eq(&arc1, &arc3),
        "a DOM change re-rasterizes"
    );

    // A resize (box size changes) re-rasterizes too.
    window.set_viewport(500.0, 500.0);
    window.pump();
    let svg = window.document().by_id("s").unwrap();
    window.set_attribute(svg, "width", "200");
    window.pump();
    let arc4 = window.scene().images[0].bytes.clone();
    assert!(
        !std::sync::Arc::ptr_eq(&arc3, &arc4),
        "a size change re-rasterizes"
    );
}
