//! Flex containers blockify inline children (css-flexbox-1 §4):
//! spans become real flex items — flex-grow and gaps apply — and
//! contiguous text wraps into an anonymous item rather than an IFC.

use ui::Window;

#[test]
fn spans_in_a_flex_container_are_real_items() {
    let mut window = Window::from_html(
        r#"<div id="bar">
          <span id="a">left</span><span id="spacer"></span><button id="b">right</button>
        </div>
        <style>
          #bar { display: flex; width: 400px; margin: 0; gap: 10px; }
          #spacer { flex-grow: 1; }
          #a { background: cyan; }
        </style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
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
    let a = window.document().by_id("a").unwrap();
    let spacer = window.document().by_id("spacer").unwrap();
    let b = window.document().by_id("b").unwrap();
    let (ab, sb, bb) = (
        find(&layout, a).unwrap(),
        find(&layout, spacer).unwrap(),
        find(&layout, b).unwrap(),
    );
    assert!(
        sb.width > 100.0,
        "flex-grow stretches the spacer item: {}",
        sb.width
    );
    assert!(
        bb.x > 300.0,
        "the button sits at the right edge: x={} (spacer {}..{})",
        bb.x,
        sb.x,
        sb.x + sb.width
    );
    let _ = ab;
}

#[test]
fn anonymous_text_item_in_flex() {
    let mut window = Window::from_html(
        r#"<div id="bar">just text<button id="b">b</button></div>
        <style>#bar { display: flex; width: 300px; margin: 0; }</style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    let text = scene
        .texts
        .iter()
        .find(|t| t.content == "just text")
        .expect("text");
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
    let b = window.document().by_id("b").unwrap();
    let bb = find(&layout, b).unwrap();
    assert!(bb.x > text.x, "text item precedes the button: {bb:?}");
}
