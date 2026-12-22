//! Flex item placement and intrinsic button sizing through headless rendering.
use paint::PaintBackend;
use paint_wgpu::WgpuBackend;

const WIDTH: usize = 320;

fn render(html: &str) -> Vec<u8> {
    let mut window = ui::Window::from_html(html);
    window.set_viewport(WIDTH as f32, 80.0);
    window.pump();
    let mut gpu = WgpuBackend::new_headless(WIDTH as u32, 80);
    gpu.present(window.scene());
    gpu.read_pixels()
}

#[test]
fn inline_children_paint_as_separate_flex_items() {
    let pixels = render(
        r#"<style>
          body { margin: 0 }
          div { display: flex; width: 160px; height: 24px; gap: 8px; background: white }
          .left { width: 24px; background: red }
          .spacer { flex-grow: 1; background: #00ff00 }
          .right { width: 40px; background: blue }
        </style>
        <div><span class="left"></span><span class="spacer"></span><span class="right"></span></div>"#,
    );
    let row = &pixels[12 * WIDTH * 4..][..160 * 4];
    for (x, pixel) in row.chunks_exact(4).enumerate() {
        let expected = match x {
            0..24 => [255, 0, 0, 255],
            32..112 => [0, 255, 0, 255],
            120..160 => [0, 0, 255, 255],
            _ => [255; 4],
        };
        assert_eq!(pixel, expected, "flex row at x={x}");
    }
}

#[test]
fn auto_width_buttons_fit_their_labels_and_padding() {
    let pixels = render(
        r#"<style>
          body { margin: 0; background: white }
          div { display: flex; height: 40px }
          button { background: cyan; color: black; font-size: 20px;
                   margin: 0; border: none; border-radius: 0; padding: 0 12px }
        </style>
        <div><button>MM</button></div>
        <div><button>MMMMMMMM</button></div>"#,
    );

    // Measure the background and glyph ink independently of the installed font.
    let measure = |row: &[u8]| {
        let mut width = 0;
        let mut first = WIDTH;
        let mut last = 0;
        for (i, pixel) in row.chunks_exact(4).enumerate() {
            let x = i % WIDTH;
            if pixel == [0, 255, 255, 255] {
                width = width.max(x + 1);
            }
            if pixel[1] < 128 {
                first = first.min(x);
                last = last.max(x);
            }
        }
        assert!(first <= last, "missing button label");
        assert!((10..=18).contains(&first), "left inset {first}");
        assert!(
            (10..=18).contains(&(width as isize - last as isize - 1)),
            "button width {width}, last ink at {last}"
        );
        width
    };
    let (short, long) = pixels.split_at(40 * WIDTH * 4);
    let short = measure(short);
    let long = measure(long);
    assert!(
        (long as isize - 24 - 4 * (short as isize - 24)).abs() <= 4,
        "expected four times the content width, got buttons {short} and {long}"
    );
}

#[test]
fn button_svg_aligns_with_label_unless_baseline_is_requested() {
    let pixels = render(
        r#"<style>
          body { margin: 0; background: white }
          button { height: 40px; font-size: 20px; color: black;
                   background: white; border: 0; padding: 0 }
          #baseline { vertical-align: baseline }
        </style>
        <button><svg width="24" height="24"><rect width="24" height="24" fill="red"/></svg>xxx</button>
        <button><svg id="baseline" width="24" height="24"><rect width="24" height="24" fill="red"/></svg>xxx</button>"#,
    );

    // Lowercase x has no ascenders or descenders. Its ink approximates
    // the x-height used by vertical-align: middle.
    let bounds = |row: &[u8], icon: bool| {
        let mut ys = row
            .chunks_exact(4)
            .enumerate()
            .filter_map(|(i, p)| (p[1] < 100 && (p[0] > 128) == icon).then_some(i / WIDTH));
        let top = ys.next().expect("missing SVG or label");
        (top, ys.next_back().unwrap_or(top))
    };
    let (default, baseline) = pixels.split_at(40 * WIDTH * 4);
    let (top, bottom) = bounds(default, true);
    let (first, last) = bounds(default, false);
    assert_eq!(bottom - top + 1, 24);
    assert!(
        (top + bottom).abs_diff(first + last) <= 6,
        "icon {top}..{bottom} and label {first}..{last} centers differ by more than 3px"
    );
    let (_, bottom) = bounds(baseline, true);
    let (_, last) = bounds(baseline, false);
    assert!(
        bottom.abs_diff(last) <= 2,
        "baseline override: icon bottom {bottom}, label bottom {last}"
    );
}
