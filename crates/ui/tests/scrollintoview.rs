//! scrollIntoView: nearest-edge reveal in containers and the page.

use ui::Window;

#[test]
fn scroll_into_view_reveals_in_container_and_page() {
    let mut window = Window::from_html(
        r#"<div id="feed">
          <p>one</p><p>two</p><p>three</p><p>four</p>
          <p>five</p><p>six</p><p id="seven">seven</p>
        </div>
        <div id="below"><p id="deep">deep</p></div>
        <style>
          #feed { width: 200px; height: 60px; overflow-y: auto; }
          p { margin: 0; height: 30px; }
          #below { height: 1200px; }
          #deep { margin-top: 1100px; }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let feed = window.document().by_id("feed").unwrap();
    let seven = window.document().by_id("seven").unwrap();
    let below = window.document().by_id("below").unwrap();

    // Inside the scroller: p seven is below the visible 60px.
    assert_eq!(window.document().scroll_offset(feed), (0.0, 0.0));
    window.document().scroll_into_view(seven, (800.0, 600.0));
    let (_, sy) = window.document().scroll_offset(feed);
    assert!(sy > 0.0, "container scrolled to reveal the item");

    // The revealed box is inside the container's viewport now.
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    fn find<'a>(
        lb: &'a ui::layout::LayoutBox,
        node: ui::dom::NodeId,
    ) -> Option<&'a ui::layout::LayoutBox> {
        if lb.node == Some(node) {
            return Some(lb);
        }
        lb.children.iter().find_map(|c| find(c, node))
    }
    let tb = find(&layout, seven).unwrap();
    let cb = find(&layout, feed).unwrap();
    assert!(
        tb.y >= cb.y - 0.01 && tb.y + tb.height <= cb.y + cb.height + 0.01,
        "item visible: {:?} in {:?}",
        (tb.y, tb.height),
        (cb.y, cb.height)
    );

    // Page level: #deep is 1100px down, past the 600px viewport.
    let deep = window.document().by_id("deep").unwrap();
    window.document().scroll_into_view(deep, (800.0, 600.0));
    let (_, page_y) = window.document().page_scroll();
    assert!(page_y > 0.0, "page scrolled to reveal the deep item");
    let layout = window.document().layout_tree((800.0, 600.0)).clone();
    let db = find(&layout, deep).unwrap();
    assert!(
        db.y >= -0.01 && db.y + db.height <= 600.01,
        "deep item visible after page scroll: y={}",
        db.y
    );
    let _ = below;
}

#[test]
fn reveal_delta_semantics() {
    // Reveal an already-visible box: no scrolling happens.
    let mut window = Window::from_html(
        r#"<div id="feed"><p id="item">visible</p></div>
        <style>#feed { width: 200px; height: 100px; overflow-y: auto; } p { margin: 0; height: 30px; }</style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let feed = window.document().by_id("feed").unwrap();
    let item = window.document().by_id("item").unwrap();
    window.document().scroll_into_view(item, (800.0, 600.0));
    assert_eq!(
        window.document().scroll_offset(feed),
        (0.0, 0.0),
        "no scroll when visible"
    );
}
