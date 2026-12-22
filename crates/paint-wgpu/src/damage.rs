//! Compare ordered, raster-ready quads. This sees glyph bearings, shadows,
//! outlines and filter expansion exactly as emitted, regardless of widget.
use super::{CacheKey, DrawOp, Instance, Scene, gradient_key};
use std::hash::{Hash, Hasher};

#[derive(PartialEq)]
enum Source {
    Solid,
    Glyph(CacheKey),
    Image(u64),
    Gradient(u64),
}

#[derive(PartialEq)]
struct Quad(Instance, Source);

/// Half-open physical pixel bounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Region(pub u32, pub u32, pub u32, pub u32);

impl Region {
    pub fn area(self) -> u64 {
        u64::from(self.2 - self.0) * u64::from(self.3 - self.1)
    }
}

#[derive(Default)]
pub(super) struct History {
    last: Option<Vec<Quad>>,
}

impl History {
    /// None requires a full clear. A zero-area region preserves the frame.
    pub fn update(
        &mut self,
        scene: &Scene,
        ops: &[DrawOp],
        rects: &[Instance],
        textures: &[Instance],
        scale: f32,
        size: (u32, u32),
    ) -> Option<Region> {
        let mut next = Vec::with_capacity(rects.len() + textures.len());
        for op in ops {
            match *op {
                DrawOp::BeginBlur | DrawOp::EndBlur { .. } | DrawOp::Backdrop { .. } => {
                    // Sampling neighboring pixels creates nonlocal dependencies.
                    self.last = None;
                    return None;
                }
                DrawOp::Rects {
                    start,
                    rects: ref indices,
                } => {
                    next.extend(
                        rects[start as usize..][..indices.len()]
                            .iter()
                            .map(|&r| Quad(r, Source::Solid)),
                    );
                }
                DrawOp::Text { ref glyphs, .. } => {
                    next.extend(glyphs.iter().map(|&(g, key)| Quad(g, Source::Glyph(key))));
                }
                DrawOp::Image { offset, image } => {
                    let img = &scene.images[image as usize];
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    img.bytes.hash(&mut h);
                    next.push(Quad(
                        textures[offset as usize].with_clip(img.clip),
                        Source::Image(h.finish()),
                    ));
                }
                DrawOp::Gradient { offset, gradient } => {
                    let g = &scene.gradients[gradient as usize];
                    next.push(Quad(
                        textures[offset as usize].with_clip(g.clip),
                        Source::Gradient(gradient_key(g)),
                    ));
                }
            }
        }
        let old = self.last.replace(next)?;
        let new = self.last.as_ref().unwrap();
        // Trim both ends so insertion/removal doesn't dirty the entire suffix.
        let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        let (old, new) = (&old[prefix..], &new[prefix..]);
        let suffix = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let (w, h) = size;
        let mut bounds = Region(w, h, 0, 0);
        for Quad(i, _) in old[..old.len() - suffix]
            .iter()
            .chain(&new[..new.len() - suffix])
        {
            let [a, b, c, d] = i.xf0;
            let [e, f] = i.xf1;
            for x in [i.pos[0], i.pos[0] + i.size[0]] {
                for y in [i.pos[1], i.pos[1] + i.size[1]] {
                    // Bound rounding error even under cancellation in the shader.
                    let magnitude = (a * x).abs()
                        + (c * y).abs()
                        + e.abs()
                        + (b * x).abs()
                        + (d * y).abs()
                        + f.abs();
                    if !(0.0..1_000_000.).contains(&(magnitude * scale)) {
                        return None;
                    }
                    let px = (a * x + c * y + e) * scale;
                    let py = (b * x + d * y + f) * scale;
                    bounds.0 = bounds.0.min((px.floor() - 1.) as u32);
                    bounds.1 = bounds.1.min((py.floor() - 1.) as u32);
                    bounds.2 = bounds.2.max(((px.ceil() + 1.) as u32).min(w));
                    bounds.3 = bounds.3.max(((py.ceil() + 1.) as u32).min(h));
                }
            }
        }
        if bounds.0 >= bounds.2 || bounds.1 >= bounds.3 {
            return Some(Region(0, 0, 0, 0));
        }
        (bounds.area() < u64::from(w) * u64::from(h) / 2).then_some(bounds)
    }
}

impl Instance {
    fn with_clip(mut self, clip: Option<paint::Clip>) -> Self {
        if let Some(c) = clip {
            self.clip = c;
            self._clip_on = 1.;
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WgpuBackend;
    use paint::{PaintBackend, RectItem};

    fn overlays() -> Vec<Scene> {
        let mut window = ui::Window::from_html(
            r#"<style>
            body {margin:0}
            p {margin:0; width:240px; background:#aad}
            #under {position:absolute;left:55px;top:10px;width:80px;height:60px;background:rgba(220,0,0,.4)}
            #tip {position:absolute;left:18px;top:12px;width:56px;height:24px;
                background:#eee;outline:2px solid blue;box-shadow:4px 5px 6px black}
        </style><p id="t">select some text here</p><div id="under"></div><div id="tip">Tip</div>"#,
        );
        window.set_viewport(320., 160.);
        window.pump();
        let t = window.document().by_id("t").unwrap();
        let node = window.document().dom().children(t)[0];
        let point = |offset| ui::TextPoint { node, offset };
        let tip = window.document().by_id("tip").unwrap();
        let mut frames = vec![window.scene().clone()];
        assert!(frames[0].rects.iter().any(|r| r.blur > 0.));
        for visible in [true, false, true, false] {
            window
                .document()
                .set_caret(visible.then_some((point(1), [0., 0., 0., 1.])));
            frames.push(window.scene().clone());
        }
        for end in [2, 6, 14, 4, 0] {
            window
                .document()
                .set_selection((end > 0).then_some((point(0), point(end))));
            frames.push(window.scene().clone());
        }
        assert_eq!(window.document().relayout_count(), 1);
        for x in [16.5, 50., 94., 135.] {
            window.motion(tip).translate(x, 9.);
            frames.push(window.scene().clone());
        }
        window.document().remove(tip);
        frames.push(window.scene().clone());
        frames
    }

    #[test]
    fn overlays_match_full_redraw() {
        check_frames(false);
        check_frames(true);
    }

    fn check_frames(simulate_surface: bool) {
        let frames = overlays();
        let mut gpu = WgpuBackend::new_headless(400, 200);
        let mut reference = WgpuBackend::new_headless(400, 200);
        reference.history = None;
        gpu.simulate_surface = simulate_surface;
        gpu.history = Some(History::default());
        for backend in [&mut gpu, &mut reference] {
            backend.set_scale_factor(1.25);
        }
        for (index, scene) in frames.iter().enumerate() {
            gpu.present(scene);
            reference.present(scene);
            assert!(
                gpu.read_pixels() == reference.read_pixels(),
                "frame {index}"
            );
            if index == 0 {
                assert_eq!(gpu.damage, None);
            } else {
                assert!(
                    gpu.damage.is_some_and(|r| r.area() > 0),
                    "frame {index}: {:?}",
                    gpu.damage
                );
            }
        }
        let scene = frames.last().unwrap();
        gpu.present(scene);
        assert_eq!(gpu.damage.unwrap().area(), 0);
        assert!(gpu.read_pixels() == reference.read_pixels());

        // A clip change alone must restore the exposed background, even
        // when the transformed quad extends beyond the viewport.
        let mut clipped = scene.clone();
        let mut rect = RectItem::filled(0., 0., 48., 34., [0., 0., 1., 0.6]);
        rect.transform = [0.8, 0.6, -0.6, 0.8, 8., 28.];
        clipped.push_rect(rect);
        for clip in [None, Some([5., 30., 18., 22.])] {
            clipped.rects.last_mut().unwrap().clip = clip;
            gpu.present(&clipped);
            reference.present(&clipped);
            assert!(gpu.damage.unwrap().area() > 0);
            assert!(gpu.read_pixels() == reference.read_pixels());
        }
        for backend in [&mut gpu, &mut reference] {
            backend.set_scale_factor(1.5);
            backend.present(scene);
        }
        assert_eq!(gpu.damage, None);
        assert!(gpu.read_pixels() == reference.read_pixels());
        for backend in [&mut gpu, &mut reference] {
            backend.set_viewport(420, 220);
            backend.present(scene);
        }
        assert_eq!(gpu.damage, None);
        assert!(gpu.read_pixels() == reference.read_pixels());
        let mut blur = scene.clone();
        let mut mask = RectItem::filled(20., 20., 40., 40., [1.; 4]);
        mask.blur = 3.;
        blur.push_backdrop(mask);
        let mut widespread = Scene::new();
        widespread.push_rect(RectItem::filled(0., 0., 340., 180., [0., 0., 0., 1.]));
        for frame in [&blur, scene, &widespread] {
            gpu.present(frame);
            reference.present(frame);
            assert_eq!(gpu.damage, None);
            assert!(gpu.read_pixels() == reference.read_pixels());
        }
    }

    #[test]
    #[ignore = "release headless timing, includes GPU completion"]
    fn measure_overlays() {
        let frames = overlays();
        let mut gpu = WgpuBackend::new_headless(960, 480);
        gpu.set_scale_factor(3.);
        for (enabled, copy) in [(false, false), (true, false), (true, true)] {
            gpu.simulate_surface = copy;
            gpu.history = enabled.then(History::default);
            let mut times = Vec::new();
            let mut pixels = 0;
            let area = 960 * 480;
            for round in 0..11 {
                for scene in &frames {
                    let start = std::time::Instant::now();
                    gpu.present(scene);
                    gpu.device.poll(wgpu::PollType::Wait).unwrap();
                    if round > 0 {
                        times.push(start.elapsed());
                        pixels += gpu.damage.map_or(area, Region::area);
                    }
                }
            }
            times.sort();
            eprintln!(
                "damage={enabled} copy={copy} median {:?} p95 {:?} area {:.2}%",
                times[times.len() / 2],
                times[times.len() * 95 / 100],
                100. * pixels as f64 / (times.len() as u64 * area) as f64
            );
        }
    }
}
