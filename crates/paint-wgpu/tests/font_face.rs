//! @font-face end-to-end: provided bytes render as the declared
//! family, with descriptor-exact selection.

use paint::PaintBackend;
use paint_wgpu::WgpuBackend;

fn render(family: &str, bytes: Vec<u8>) -> Vec<u8> {
    let mut window = ui::Window::from_html(&format!(
        r#"<p id="t" style="font-size: 40px; margin: 0;">Hello world</p>
        <style>
          @font-face {{ font-family: "{family}"; src: url("custom"); }}
          p {{ font-family: "{family}"; }}
        </style>"#
    ));
    window.set_viewport(300.0, 80.0);
    window.document().provide_font("custom", bytes);
    window.pump();
    let scene = window.scene().clone();
    let mut backend = WgpuBackend::new_headless(300, 80);
    backend.set_scale_factor(1.0);
    backend.present(&scene);
    backend.read_pixels()
}

#[test]
fn provided_fonts_render_as_the_declared_family() {
    let regular = render(
        "Test Regular",
        include_bytes!("../../../tests/fonts/Regular.ttf").to_vec(),
    );
    let bold = render(
        "Test Bold",
        include_bytes!("../../../tests/fonts/Bold.ttf").to_vec(),
    );
    for pixels in [&regular, &bold] {
        assert!(pixels.chunks_exact(4).filter(|px| px[0] < 128).count() > 50);
    }
    // Ignoring the provided faces would render both aliases with the same fallback.
    assert!(
        regular != bold,
        "the two supplied faces must render differently"
    );
}
