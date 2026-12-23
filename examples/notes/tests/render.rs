//! Real-GPU smoke test: the booted app renders to actual pixels, in
//! both themes, via the headless wgpu backend.

mod common;

include!(concat!(env!("OUT_DIR"), "/app.rs"));

use ui::paint::PaintBackend;

const W: u32 = 1000;
const H: u32 = 700;

fn render(window: &mut ui::Window) -> Vec<u8> {
    window.pump();
    let scene = window.scene().clone();
    let mut backend = paint_wgpu::WgpuBackend::new_headless(W, H);
    backend.set_scale_factor(1.0);
    backend.present(&scene);
    backend.read_pixels()
}

fn at(px: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * W + x) * 4) as usize;
    [px[i], px[i + 1], px[i + 2], px[i + 3]]
}

fn click_exact(window: &mut ui::Window, needle: &str) {
    let layout = window.document().layout_tree((W as f32, H as f32)).clone();
    fn find(lb: &ui::layout::LayoutBox, needle: &str, out: &mut Option<ui::layout::LayoutBox>) {
        if out.is_none() && lb.text.as_ref().is_some_and(|t| t.content == needle) {
            *out = Some(lb.clone());
        }
        for c in &lb.children {
            if out.is_none() {
                find(c, needle, out);
            }
        }
    }
    let mut hit = None;
    find(&layout, needle, &mut hit);
    let b = hit.unwrap_or_else(|| panic!("no layout box {needle:?}"));
    let point = (b.x + 4.0, b.y + b.height / 2.0);
    let target = window.hit_test(point).unwrap();
    let data = |buttons: u16| ui::MouseData {
        target: Some(target),
        x: point.0,
        y: point.1,
        button: ui::MouseButton::Left,
        buttons,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    };
    for ev in [
        ui::Event::MouseDown(data(1)),
        ui::Event::MouseUp(data(0)),
        ui::Event::Click(data(0)),
    ] {
        window.dispatch(ev);
        window.pump();
    }
}

#[test]
fn renders_pixels_in_both_themes() {
    let dir = tempfile::tempdir().unwrap();
    let mut window = common::boot(&dir.path().join("notes.json"));
    window.set_viewport(W as f32, H as f32);
    let px = render(&mut window);

    // The topbar band is the brand blue; the body outside the app is
    // the default page white.
    assert_eq!(at(&px, 600, 24), [43, 58, 103, 255], "topbar #2b3a67");
    assert_eq!(at(&px, 2, 2), [255, 255, 255, 255], "page background");

    // The editor card is white; the sidebar strip below the list is
    // the sidebar gray.
    assert_eq!(at(&px, 600, 400), [255, 255, 255, 255], "editor card");
    assert_eq!(at(&px, 30, 660), [247, 248, 250, 255], "sidebar #f7f8fa");

    // Dark theme: the editor and sidebar repaint.
    click_exact(&mut window, "dark");
    let px = render(&mut window);
    assert_eq!(at(&px, 600, 24), [43, 58, 103, 255], "topbar unthemed");
    assert_eq!(at(&px, 600, 400), [36, 38, 46, 255], "dark editor #24262e");
    assert_eq!(at(&px, 30, 660), [29, 31, 38, 255], "dark sidebar #1d1f26");
}
