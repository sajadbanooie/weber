//! Scroll-only positions and rendering compared with a forced full layout.
use paint::PaintBackend;
use paint_wgpu::WgpuBackend;

#[test]
fn nested_scroll_matches_full_layout_in_both_directions() {
    let mut w = ui::Window::from_html(
        r#"<style>
        body { margin:0; height:600px }
        #outer { width:210px; height:150px; overflow:auto }
        #inner { width:170px; height:110px; overflow:auto }
        #header { position:sticky; top:4px; background:cyan; height:24px; z-index:2 }
        #popup { position:absolute; top:100%; left:90px; width:30px; height:12px; background:blue }
        #fixed { position:fixed; top:45px; left:140px; width:10px; height:10px; background:red; z-index:3 }
        .pad { height:300px; background:yellow }
    </style><div id=outer><div style="height:30px"></div><div id=inner>
    <div style="height:35px"></div><div id=header>sticky text<div id=popup></div></div>
    <div class=pad></div><div id=fixed></div></div><div class=pad></div></div>"#,
    );
    let vp = (240., 180.);
    w.set_viewport(vp.0, vp.1);
    w.pump();
    w.scene();
    let d = w.document();
    let outer = d.by_id("outer").unwrap();
    let inner = d.by_id("inner").unwrap();
    let header = d.by_id("header").unwrap();
    let popup = d.by_id("popup").unwrap();
    let fixed = d.by_id("fixed").unwrap();
    let mut gpu = WgpuBackend::new_headless(240, 180);
    for (i, delta) in [12.25, 45.5, 37., -50., -44.75].into_iter().enumerate() {
        let counts = (d.style_pass_count(), d.relayout_count());
        d.scroll_by(inner, 0., delta);
        // Alternate isolated inner scrolls with the mixed-root fallback.
        if i % 2 == 0 {
            d.scroll_by(outer, 0., delta / 5.);
            d.scroll_page_by(0., delta / 10.);
        }
        let y = 30. - d.scroll_offset(outer).1 - d.page_scroll().1;
        let point = (14., y + (35. - d.scroll_offset(inner).1).max(4.) + 9.);
        let snapshot = |d: &mut ui::Document| {
            let hit = d.hit_test(point, vp);
            assert_eq!(d.hit_test((100., point.1 + 20.), vp), Some(popup));
            assert_eq!(d.hit_test((145., 50.), vp), Some(fixed));
            let text = d.hit_text(point, vp);
            let bar = d.scrollbar_at((168., y + 40.), vp).unwrap();
            (hit, text, bar.track, bar.thumb)
        };
        let fast = snapshot(d);
        assert_eq!(fast.0, Some(header));
        assert!(fast.1.is_some());
        gpu.present(d.scene(vp));
        let pixels = gpu.read_pixels();
        assert_eq!((d.style_pass_count(), d.relayout_count()), counts);
        let _ = d.dom_mut();
        assert_eq!(snapshot(d), fast);
        assert_eq!(d.relayout_count(), counts.1 + 1);
        gpu.present(d.scene(vp));
        assert!(pixels == gpu.read_pixels(), "pixel mismatch after {delta}");
    }
}
