//! HTML canvas background propagation.
use ui::Window;

#[test]
fn body_color_covers_viewport_once_even_with_margins() {
    let mut window = Window::from_html(
        "<style>body { margin: 32px; background: rgba(0,0,0,.5) }</style><div style='height:40px'></div>",
    );
    for (width, height) in [(400., 300.), (500., 420.)] {
        window.set_viewport(width, height);
        let rects = &window.scene().rects;
        assert_eq!(rects.len(), 1);
        let fill = &rects[0];
        assert_eq!(
            (fill.x, fill.y, fill.width, fill.height),
            (0., 0., width, height)
        );
        assert!((fill.color[3] - 0.5).abs() < 0.01);
    }
}

#[test]
fn root_color_keeps_body_background_local() {
    let mut window = Window::from_html(
        "<style>html { background: blue } body { margin: 32px; background: red; height: 40px }</style>",
    );
    window.set_viewport(400., 300.);
    let rects = &window.scene().rects;
    assert_eq!(rects.len(), 2);
    assert_eq!((rects[0].width, rects[0].height), (400., 300.));
    assert_eq!((rects[1].x, rects[1].height), (32., 40.));
}

#[test]
fn root_gradient_blocks_body_color_propagation() {
    let mut window = Window::from_html(
        "<style>html { background: linear-gradient(red, blue) } body { margin: 32px; background: green; height: 40px }</style>",
    );
    window.set_viewport(400., 300.);
    let scene = window.scene();
    assert_eq!(scene.gradients.len(), 1);
    assert_eq!(scene.rects.len(), 1);
    assert_eq!((scene.rects[0].x, scene.rects[0].height), (32., 40.));
}
