//! text-decoration: underline/overline/line-through painting.

use ui::Window;

#[test]
fn underline_paints_a_line_under_the_text() {
    let mut window = Window::from_html(
        r#"<p id="t">underlined text</p>
        <style>p { margin: 0; font-size: 16px; text-decoration: underline; }</style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    let text = scene
        .texts
        .iter()
        .find(|t| t.content == "underlined text")
        .unwrap();
    let line = scene
        .rects
        .iter()
        .find(|r| r.height <= 2.0 && r.y > text.y + text.size * 0.7)
        .expect("an underline rect below the text");
    assert_eq!(line.x, text.x, "starts at the text origin");
    assert!(line.width > 50.0, "spans the text advance: {}", line.width);
}

#[test]
fn line_through_and_decoration_color() {
    let mut window = Window::from_html(
        r#"<p id="t">struck</p>
        <style>p { margin: 0; font-size: 16px; color: black; text-decoration: line-through red; }</style>"#,
    );
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    let line = scene
        .rects
        .iter()
        .find(|r| r.height <= 2.0 && r.color[0] > 0.9 && r.color[1] < 0.2)
        .expect("a red strike-through rect");
    let text = scene.texts.iter().find(|t| t.content == "struck").unwrap();
    let mid = line.y + line.height / 2.0;
    assert!(
        mid > text.y && mid < text.y + text.size,
        "through the text band"
    );
}

#[test]
fn no_decoration_by_default() {
    let mut window = Window::from_html(r#"<p style="margin: 0">plain</p>"#);
    window.set_viewport(800.0, 600.0);
    window.pump();
    let scene = window.scene().clone();
    assert!(
        !scene
            .rects
            .iter()
            .any(|r| r.height <= 2.0 && r.width > 20.0),
        "no decoration lines"
    );
}
