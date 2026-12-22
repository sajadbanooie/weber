//! @font-face end-to-end: provided bytes render as the declared
//! family, with descriptor-exact selection.

use paint::PaintBackend;
use paint_wgpu::WgpuBackend;

fn a_system_font() -> (String, Vec<u8>) {
    let fs = cosmic_text::FontSystem::new();
    let info = fs
        .db()
        .faces()
        .find(|f| {
            matches!(&f.source, fontdb::Source::File(_)) && f.weight == fontdb::Weight::NORMAL
        })
        .expect("a normal-weight file-backed system font");
    let fontdb::Source::File(path) = &info.source else {
        unreachable!()
    };
    let family = info
        .families
        .first()
        .map(|(name, _)| name.clone())
        .expect("a family name");
    (family, std::fs::read(path).expect("read font file"))
}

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

fn bogus_render() -> Vec<u8> {
    let mut window = ui::Window::from_html(
        r#"<p id="t" style="font-size: 40px; margin: 0; font-family: 'Definitely Not A Font';">Hello world</p>"#,
    );
    window.set_viewport(300.0, 80.0);
    window.pump();
    let scene = window.scene().clone();
    let mut backend = WgpuBackend::new_headless(300, 80);
    backend.set_scale_factor(1.0);
    backend.present(&scene);
    backend.read_pixels()
}

#[test]
fn provided_fonts_render_as_the_declared_family() {
    let (real_family, bytes) = a_system_font();
    println!("fixture family: {real_family}");

    let aliased = render("ZZZ Test Family", bytes);
    let dark = |px: &[u8]| (0..px.len()).step_by(4).filter(|&i| px[i] < 128).count();
    assert!(dark(&aliased) > 50, "declared family glyphs render");

    // A bogus family falls back to the platform default — which must
    // differ from the provided custom face (else the bytes were not
    // actually used).
    let bogus = bogus_render();
    assert_ne!(
        aliased, bogus,
        "the declared family renders the provided bytes, not the default fallback"
    );
}
