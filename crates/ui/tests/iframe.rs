//! `<iframe>` as an external surface: replaced-element layout,
//! scene placeholders, layout notifications, and hit-testing.

use std::cell::RefCell;
use std::rc::Rc;

use ui::{IframeLayout, IframeSurface, Window};

fn fixture(html: &str) -> Window {
    let mut window = Window::from_html(html);
    window.set_viewport(800.0, 600.0);
    window.pump();
    window
}

fn find_box(window: &mut Window, node: ui::dom::NodeId) -> Option<ui::layout::LayoutBox> {
    fn go(lb: &ui::layout::LayoutBox, node: ui::dom::NodeId) -> Option<ui::layout::LayoutBox> {
        if lb.node == Some(node) {
            return Some(lb.clone());
        }
        lb.children.iter().find_map(|c| go(c, node))
    }
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    go(&layout, node)
}

struct Recorder {
    layouts: Rc<RefCell<Vec<IframeLayout>>>,
    detached: Rc<RefCell<u32>>,
}

impl Recorder {
    fn new() -> (Self, Rc<RefCell<Vec<IframeLayout>>>, Rc<RefCell<u32>>) {
        let layouts = Rc::new(RefCell::new(Vec::new()));
        let detached = Rc::new(RefCell::new(0));
        (
            Recorder {
                layouts: layouts.clone(),
                detached: detached.clone(),
            },
            layouts,
            detached,
        )
    }
}

impl IframeSurface for Recorder {
    fn layout_changed(&mut self, layout: &IframeLayout) {
        self.layouts.borrow_mut().push(layout.clone());
    }

    fn detached(&mut self) {
        *self.detached.borrow_mut() += 1;
    }
}

#[test]
fn iframe_is_a_replaced_leaf_with_the_300x150_default() {
    // `<iframe>` content is raw text (HTML parsing), so the fallback
    // never becomes an element subtree; even so, it must not lay out.
    let mut window = fixture(r#"<p>a<iframe id="f">nope</iframe>b</p>"#);
    let f = window.document().by_id("f").unwrap();
    let has_text_child = {
        let doc = window.document();
        let dom = doc.dom();
        dom.children(f)
            .iter()
            .any(|&child| dom.text(child).is_some())
    };
    assert!(has_text_child, "the fallback text is a child node");

    let b = find_box(&mut window, f).expect("iframe box");
    assert_eq!((b.width, b.height), (300.0, 150.0), "intrinsic default");
    assert!(b.children.is_empty(), "a replaced leaf has no child boxes");
}

#[test]
fn iframe_width_and_height_attributes_size_it_and_css_overrides() {
    let mut window = fixture(r#"<iframe id="f" width="200" height="100"></iframe>"#);
    let f = window.document().by_id("f").unwrap();
    let b = find_box(&mut window, f).unwrap();
    assert_eq!((b.width, b.height), (200.0, 100.0));

    let mut window = fixture(
        r#"<iframe id="f" width="200" height="100" style="width: 420px; height: 50px"></iframe>"#,
    );
    let f = window.document().by_id("f").unwrap();
    let b = find_box(&mut window, f).unwrap();
    assert_eq!(
        (b.width, b.height),
        (420.0, 50.0),
        "CSS beats the attributes"
    );
}

#[test]
fn scene_carries_a_surface_placeholder_for_the_content_box() {
    let mut window = fixture(
        r#"<iframe id="f" width="200" height="100"
                  style="border: 10px solid black; padding: 5px"></iframe>"#,
    );
    let f = window.document().by_id("f").unwrap();

    let (surface, content, border) = {
        let scene = window.scene();
        assert_eq!(scene.surfaces.len(), 1, "one iframe surface");
        let item = &scene.surfaces[0];
        (item.id, item.content, item.border)
    };
    assert_eq!((border.width, border.height), (200.0, 100.0), "border box");
    assert_eq!(content.x, border.x + 15.0, "inside border + padding");
    assert_eq!(content.y, border.y + 15.0);
    assert_eq!((content.width, content.height), (170.0, 70.0));

    let layout = window.iframe_layout(f).expect("reported layout");
    assert_eq!(
        layout.surface, surface,
        "the scene id matches the notification id"
    );
    assert_eq!(layout.content, content);
    assert!(layout.visible);
}

#[test]
fn registering_a_surface_reports_the_initial_layout() {
    let mut window = fixture(r#"<iframe id="f" src="game.html" name="game"></iframe>"#);
    let f = window.document().by_id("f").unwrap();
    let (recorder, layouts, _detached) = Recorder::new();
    window.set_iframe_surface(f, recorder);

    let _ = window.scene();

    let layouts = layouts.borrow();
    assert_eq!(layouts.len(), 1, "the first scene reports the layout");
    assert_eq!(layouts[0].node, f);
    assert_eq!(layouts[0].src.as_deref(), Some("game.html"));
    assert_eq!(layouts[0].name.as_deref(), Some("game"));
    assert_eq!(
        (layouts[0].content.width, layouts[0].content.height),
        (300.0, 150.0)
    );
    assert!(layouts[0].visible);
}

#[test]
fn layout_changes_are_reported_once_each() {
    let mut window = fixture(r#"<iframe id="f" width="200" height="100"></iframe>"#);
    let f = window.document().by_id("f").unwrap();
    let (recorder, layouts, _detached) = Recorder::new();
    window.set_iframe_surface(f, recorder);
    let _ = window.scene();
    assert_eq!(layouts.borrow().len(), 1);

    // An unrelated repaint with the same geometry does not repeat.
    window.request_repaint();
    let _ = window.scene();
    assert_eq!(layouts.borrow().len(), 1, "unchanged layout is not re-sent");

    window.document().set_attribute(f, "width", "420");
    let _ = window.scene();
    assert_eq!(layouts.borrow().len(), 2, "resize reports a new layout");
    assert_eq!(layouts.borrow()[1].content.width, 420.0);
}

#[test]
fn hiding_an_iframe_reports_visible_false_and_removal_detaches() {
    let mut window = fixture(r#"<iframe id="f"></iframe>"#);
    let f = window.document().by_id("f").unwrap();
    let (recorder, layouts, detached) = Recorder::new();
    window.set_iframe_surface(f, recorder);
    let _ = window.scene();
    assert!(layouts.borrow().last().unwrap().visible);

    window.document().set_attribute(f, "style", "display: none");
    let _ = window.scene();
    let hidden = layouts.borrow().last().cloned().unwrap();
    assert!(!hidden.visible, "display:none hides the surface");
    assert_eq!(hidden.content.width, 300.0, "last geometry is retained");

    window.document().remove(f);
    let _ = window.scene();
    assert_eq!(*detached.borrow(), 1, "removal detaches the surface");
    assert!(window.iframe_layout(f).is_none());
}

#[test]
fn overflow_clips_the_surface_and_transforms_are_reported() {
    let mut window = fixture(
        r#"<div style="width: 100px; height: 100px; overflow: hidden">
             <iframe id="f" width="300" height="150"
                     style="transform: translateX(10px)"></iframe>
           </div>"#,
    );
    let f = window.document().by_id("f").unwrap();
    let layout = window.iframe_layout(f).unwrap();

    assert_eq!(
        layout.content.width, 300.0,
        "content box is the element's size"
    );
    let clip = layout.clip.expect("clipped by the overflow container");
    assert!(
        clip[2] <= 100.0 + 0.5,
        "clip is limited by the container: {clip:?}"
    );
    assert!(layout.transform[4].abs() > 1.0, "translation is reported");
}

#[test]
fn unregistering_a_surface_detaches_immediately_and_stops_notifications() {
    let mut window = fixture(r#"<iframe id="f"></iframe>"#);
    let f = window.document().by_id("f").unwrap();
    let (recorder, layouts, detached) = Recorder::new();
    window.set_iframe_surface(f, recorder);
    let _ = window.scene();
    assert_eq!(layouts.borrow().len(), 1);

    window.remove_iframe_surface(f);
    assert_eq!(*detached.borrow(), 1, "removal detaches right away");

    window.document().set_attribute(f, "width", "420");
    let _ = window.scene();
    assert_eq!(layouts.borrow().len(), 1, "no notifications after removal");
}

#[test]
fn changing_src_reports_the_new_metadata() {
    let mut window = fixture(r#"<iframe id="f" src="a.html"></iframe>"#);
    let f = window.document().by_id("f").unwrap();
    let (recorder, layouts, _detached) = Recorder::new();
    window.set_iframe_surface(f, recorder);
    let _ = window.scene();
    assert_eq!(
        layouts.borrow().last().unwrap().src.as_deref(),
        Some("a.html")
    );

    window.document().set_attribute(f, "src", "b.html");
    let _ = window.scene();
    assert_eq!(layouts.borrow().len(), 2, "a src change is reported");
    assert_eq!(
        layouts.borrow().last().unwrap().src.as_deref(),
        Some("b.html")
    );
}

#[test]
fn iframe_at_hit_tests_into_the_surface() {
    let mut window = fixture(
        r#"<div style="width: 400px; height: 300px">
             <iframe id="f" width="200" height="100"></iframe>
           </div>"#,
    );
    let f = window.document().by_id("f").unwrap();
    let layout = window.iframe_layout(f).unwrap();
    let inside = (layout.content.x + 10.0, layout.content.y + 10.0);
    assert_eq!(window.iframe_at(inside), Some(f));
    assert_eq!(window.iframe_at((799.0, 599.0)), None);
}

#[test]
fn iframe_surface_radius_is_masked() {
    let mut window =
        fixture(r#"<iframe id="f" width="200" height="100" style="border-radius: 12px"></iframe>"#);
    let _f = window.document().by_id("f").unwrap();
    let radius = window.scene().surfaces[0].radius;
    assert_eq!(radius, [12.0, 12.0, 12.0, 12.0]);
    // iframe layout reports the same rounded mask to compositors.
    assert_eq!(window.iframe_layouts()[0].radius, radius);
}
