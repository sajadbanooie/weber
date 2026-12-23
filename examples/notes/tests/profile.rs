//! TEMPORARY profiling: where does per-mousemove time go?

mod common;

include!(concat!(env!("OUT_DIR"), "/app.rs"));

use std::time::Instant;

fn moves(window: &mut ui::Window, label: &str) {
    // Sweep the cursor across the window: hover transitions galore.
    let t0 = Instant::now();
    let (mut hit_t, mut disp_t, mut scene_t) = (
        std::time::Duration::ZERO,
        std::time::Duration::ZERO,
        std::time::Duration::ZERO,
    );
    for i in 0..60 {
        let x = 20.0 + (i as f32) * 16.0;
        let y = 100.0 + ((i * 37) % 500) as f32;
        let t1 = Instant::now();
        let target = window.hit_test((x, y));
        hit_t += t1.elapsed();
        let t2 = Instant::now();
        window.dispatch(ui::Event::MouseMove(ui::MouseData {
            target,
            x,
            y,
            button: ui::MouseButton::Left,
            buttons: 0,
            modifiers: ui::Modifiers::NONE,
            detail: 0,
            related_target: None,
        }));
        window.pump();
        disp_t += t2.elapsed();
        let t3 = Instant::now();
        let _ = window.scene();
        scene_t += t3.elapsed();
    }
    let total = t0.elapsed();
    println!(
        "{label}: total {total:?} = hit_test {hit_t:?} + dispatch/pump {disp_t:?} + scene {scene_t:?} (60 moves)"
    );
}

#[test]
fn profile_mousemove() {
    let dir = tempfile::tempdir().unwrap();
    let mut window = common::boot(&dir.path().join("notes.json"));
    window.set_viewport(1000.0, 700.0);
    window.pump();
    let _ = window.scene();
    moves(&mut window, "with svg");

    // The backend's share: presenting the SAME scene repeatedly (the
    // glyph cache is warm; only shaping repeats).
    use ui::paint::PaintBackend;
    let scene = window.scene().clone();
    let mut backend = paint_wgpu::WgpuBackend::new_headless(1000, 700);
    backend.set_scale_factor(1.0);
    backend.present(&scene); // warm-up
    let t0 = Instant::now();
    for _ in 0..30 {
        backend.present(&scene);
    }
    println!(
        "backend present (warm glyph cache): {:?} per frame",
        t0.elapsed() / 30
    );
}
