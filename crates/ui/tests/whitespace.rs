//! white-space: collapse/wrap modes.

use ui::Window;

fn line_boxes(window: &mut Window) -> Vec<(String, f32, f32)> {
    // (content, x, y) per painted text run.
    window
        .scene()
        .texts
        .iter()
        .map(|t| (t.content.clone(), t.x, t.y))
        .collect()
}

#[test]
fn pre_preserves_spaces_and_breaks_lines() {
    let mut window = Window::from_html(
        r#"<pre id="pre">a   b
c</pre>
        <style>pre { width: 60px; margin: 0; }</style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let lines = line_boxes(&mut window);
    assert_eq!(lines.len(), 2, "two lines from the newline: {lines:?}");
    assert_eq!(lines[0].0, "a   b", "spaces preserved");
    assert_eq!(lines[1].0, "c");
    assert!(lines[1].2 > lines[0].2, "second line below the first");
}

#[test]
fn nowrap_overflows_instead_of_wrapping() {
    let mut window = Window::from_html(
        r#"<div id="nw">one two three four five six seven eight nine</div>
        <style>#nw { width: 80px; white-space: nowrap; margin: 0; }</style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let lines = line_boxes(&mut window);
    assert_eq!(lines.len(), 1, "no wrapping: {lines:?}");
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
    let nw = window.document().by_id("nw").unwrap();
    let b = find(&layout, nw).unwrap();
    assert!(b.height < 25.0, "one line tall, got {}", b.height);
}

#[test]
fn pre_line_collapses_spaces_but_keeps_newlines() {
    let mut window = Window::from_html(
        r#"<div id="pl">a   b
c   d</div>
        <style>#pl { white-space: pre-line; margin: 0; }</style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let lines = line_boxes(&mut window);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0].0, "a b", "spaces collapsed");
    assert_eq!(lines[1].0, "c d");
}
