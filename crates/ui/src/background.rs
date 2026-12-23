//! Resolve background layers against layout and emit one textured quad per layer.
use super::{ImagesMap, LayoutBox, Scene, box_radii, color_u8, fade, intersect_clip, xf_clip};
use style_core::values::*;

pub(super) struct Context<'a> {
    pub images: &'a ImagesMap,
    pub scroll: &'a layout::ScrollState,
    pub viewport: (f32, f32),
}

fn cycle<T>(v: &[T], i: usize) -> Option<&T> {
    v.get(i % v.len().max(1))
}

#[derive(Clone, Copy)]
struct Area {
    pos: [f32; 2],
    size: [f32; 2],
    rx: [f32; 4],
    ry: Option<[f32; 4]>,
}
fn area(lb: &LayoutBox, st: &ComputedStyle, b: BackgroundBox, canvas: bool) -> Area {
    let (rx, ry) = box_radii(st, lb.width, lb.height);
    let mut a = Area {
        pos: [lb.x, lb.y],
        size: [lb.width, lb.height],
        rx,
        ry,
    };
    if canvas {
        a.rx = [0.; 4];
        a.ry = None;
        return a;
    }
    if b == BackgroundBox::Border {
        return a;
    }
    let w = st.border_width;
    let p = &st.padding;
    let inset = |w: f32, p: &Length| {
        w + if b == BackgroundBox::Content {
            p.resolve(lb.width, st.font_size, 0.)
        } else {
            0.
        }
    };
    let (l, r, t, d) = (
        inset(w.left, &p.left),
        inset(w.right, &p.right),
        inset(w.top, &p.top),
        inset(w.bottom, &p.bottom),
    );
    a.pos = [lb.x + l, lb.y + t];
    a.size = [(lb.width - l - r).max(0.), (lb.height - t - d).max(0.)];
    a.rx = std::array::from_fn(|i| (rx[i] - [l, r, r, l][i]).max(0.));
    let y = std::array::from_fn(|i| (ry.unwrap_or(rx)[i] - [t, t, d, d][i]).max(0.));
    a.ry = (y != a.rx).then_some(y);
    a
}

fn tile(
    cx: &Context,
    st: &ComputedStyle,
    i: usize,
    origin: Area,
    mask: Area,
    intrinsic: Option<[f32; 2]>,
) -> Option<paint::Tile> {
    let bg = &st.backgrounds;
    let avail = origin.size;
    let natural = intrinsic.unwrap_or(avail);
    let resolve = |l: &Length, n: f32| l.resolve_viewport(n, st.font_size, 0., cx.viewport);
    let mut auto = [true; 2];
    let mut size = match cycle(&bg.sizes, i) {
        None => natural,
        Some(BackgroundSize::Explicit(v)) => {
            auto = [matches!(v[0], Length::Auto), matches!(v[1], Length::Auto)];
            let mut dims = natural;
            for j in 0..2 {
                if !auto[j] {
                    dims[j] = resolve(&v[j], avail[j]);
                }
            }
            if intrinsic.is_some() && auto[0] != auto[1] {
                let j = usize::from(auto[1]);
                dims[j] = dims[1 - j] * natural[j] / natural[1 - j];
            }
            dims
        }
        Some(mode) => {
            let x = avail[0] / natural[0];
            let y = avail[1] / natural[1];
            let k = if matches!(mode, BackgroundSize::Cover) {
                x.max(y)
            } else {
                x.min(y)
            };
            natural.map(|v| v * k)
        }
    };
    let repeat = cycle(&bg.repeats, i)
        .copied()
        .unwrap_or([Repeat::Repeat; 2]);
    for j in 0..2 {
        if repeat[j] == Repeat::Round {
            size[j] = avail[j] / (avail[j] / size[j]).round().max(1.);
            if intrinsic.is_some() && auto[1 - j] && repeat[1 - j] != Repeat::Round {
                size[1 - j] = size[j] * natural[1 - j] / natural[j];
            }
        }
    }
    if !size.iter().all(|v| v.is_finite() && *v > 0.) {
        return None;
    }
    let mut stride = [0.; 2];
    let mut offset = [0.; 2];
    for j in 0..2 {
        let free = avail[j] - size[j];
        let mut shift = cycle(&bg.positions[j], i).map_or(0., |p| {
            let n = resolve(&p.1, free);
            if p.0 { free - n } else { n }
        });
        let count = (avail[j] / size[j]).floor();
        stride[j] = match repeat[j] {
            Repeat::Repeat | Repeat::Round => size[j],
            Repeat::Space if count >= 2. => {
                shift = 0.;
                free / (count - 1.)
            }
            _ => 0.,
        };
        offset[j] = origin.pos[j] + shift - mask.pos[j];
    }
    Some(paint::Tile {
        offset,
        size,
        stride,
    })
}

fn gradient(g: &Gradient, [w, h]: [f32; 2]) -> (paint::GradientKind, Vec<paint::GradientStop>) {
    use paint::GradientKind as K;
    let kind = match g.kind {
        GradientKind::Linear { angle_deg } => K::Linear { angle_deg },
        GradientKind::Corner { right, bottom } => K::Linear {
            angle_deg: (if right { h } else { -h })
                .atan2(if bottom { -w } else { w })
                .to_degrees()
                .rem_euclid(360.),
        },
        GradientKind::Radial { center } => K::Radial { center },
        GradientKind::Ellipse { center } => K::Ellipse { center },
        GradientKind::Conic { center, angle_deg } => K::Conic { center, angle_deg },
    };
    let length = match kind {
        K::Linear { angle_deg } => {
            let (s, c) = angle_deg.to_radians().sin_cos();
            w * s.abs() + h * c.abs()
        }
        K::Radial { center } => {
            let [x, y] = center.map(|v| v.max(1. - v));
            (x * w).hypot(y * h)
        }
        K::Ellipse { center } => center[0].max(1. - center[0]) * w * std::f32::consts::SQRT_2,
        K::Conic { .. } => 1.,
    };
    let stops = g
        .stops
        .iter()
        .zip(g.offsets(length))
        .map(|(s, offset)| {
            let c = s.color;
            paint::GradientStop {
                offset,
                color: color_u8(c.r, c.g, c.b, c.a),
            }
        })
        .collect();
    (kind, stops)
}

impl Context<'_> {
    pub fn paint(
        &self,
        scene: &mut Scene,
        lb: &LayoutBox,
        st: &ComputedStyle,
        clip: Option<paint::Clip>,
        xf: Transform2D,
        opacity: f32,
        canvas: bool,
    ) {
        let bg = &st.backgrounds;
        let (filter_matrix, filter_translation) = if canvas {
            (paint::FILTER_MATRIX_IDENTITY, [0.; 4])
        } else {
            paint::filter_matrix(&st.filter)
        };
        let bounds = |i| {
            area(
                lb,
                st,
                cycle(&bg.clips, i)
                    .copied()
                    .unwrap_or(BackgroundBox::Border),
                canvas,
            )
        };
        let c = st.background;
        if c.a > 0 {
            let a = bounds(bg.images.len().saturating_sub(1));
            let mut r = paint::RectItem::filled(
                a.pos[0],
                a.pos[1],
                a.size[0],
                a.size[1],
                fade(color_u8(c.r, c.g, c.b, c.a), opacity),
            );
            r.radius = a.rx;
            r.radius_y = a.ry;
            r.clip = clip;
            r.transform = xf;
            r.filter_matrix = filter_matrix;
            r.filter_translation = filter_translation;
            scene.push_rect(r);
        }
        let fallback;
        let images = if bg.images.is_empty()
            && let Some(g) = &st.background_image
        {
            fallback = [BackgroundImage::Gradient(g.clone())];
            &fallback[..]
        } else {
            &bg.images[..]
        };
        for (i, image) in images.iter().enumerate().rev() {
            let source = match image {
                BackgroundImage::None => continue,
                BackgroundImage::Url(key) => {
                    let Some((bytes, (w, h))) = self.images.get(key) else {
                        continue;
                    };
                    if *w <= 0. || *h <= 0. {
                        continue;
                    }
                    Some((bytes, [*w, *h]))
                }
                BackgroundImage::Gradient(_) => None,
            };
            let mut mask = bounds(i);
            let mut origin = area(
                lb,
                st,
                cycle(&bg.origins, i)
                    .copied()
                    .unwrap_or(BackgroundBox::Padding),
                canvas,
            );
            let mut clip = clip;
            if let Some(f) = &lb.inline
                && (!f.left || !f.right)
            {
                clip = intersect_clip(clip, xf_clip(Some([lb.x, lb.y, lb.width, lb.height]), &xf));
                for a in [&mut mask, &mut origin] {
                    a.pos[0] -= f.offset;
                    a.size[0] += f.total_width - lb.width;
                }
            }
            match cycle(&bg.attachments, i)
                .copied()
                .unwrap_or(Attachment::Scroll)
            {
                Attachment::Fixed => {
                    origin.pos = [0.; 2];
                    origin.size = [self.viewport.0, self.viewport.1];
                }
                _ if canvas => {
                    let (x, y) = self.scroll.viewport_offset;
                    origin.pos = [-x, -y];
                }
                Attachment::Local => {
                    if let Some(id) = lb.node {
                        let (x, y) = self.scroll.offsets.get(&id).copied().unwrap_or_default();
                        origin.pos[0] -= x;
                        origin.pos[1] -= y;
                        if let Some(&(w, h)) = self.scroll.extents.get(&id) {
                            origin.size[0] += (w - lb.width).max(0.);
                            origin.size[1] += (h - lb.height).max(0.);
                        }
                    }
                }
                _ => {}
            }
            let Some(tile) = tile(self, st, i, origin, mask, source.map(|v| v.1)) else {
                continue;
            };
            let Area {
                pos: [x, y],
                size: [width, height],
                rx: radius,
                ry: radius_y,
            } = mask;
            if width <= 0. || height <= 0. {
                continue;
            }
            if let Some((bytes, _)) = source {
                scene.push_image(paint::ImageItem {
                    x,
                    y,
                    width,
                    height,
                    radius,
                    radius_y,
                    bytes: bytes.clone(),
                    tile: Some(tile),
                    clip,
                    transform: xf,
                    opacity,
                    filter_matrix,
                    filter_translation,
                });
            } else if let BackgroundImage::Gradient(g) = image {
                let (kind, stops) = gradient(g, tile.size);
                let interpolation = match g.interpolation {
                    Interpolation::Srgb => paint::Interpolation::Srgb,
                    Interpolation::Linear => paint::Interpolation::Linear,
                    Interpolation::Oklab => paint::Interpolation::Oklab,
                };
                scene.push_gradient(paint::GradientItem {
                    x,
                    y,
                    width,
                    height,
                    radius,
                    radius_y,
                    kind,
                    stops,
                    tile: Some(tile),
                    repeating: g.repeating,
                    interpolation,
                    clip,
                    transform: xf,
                    opacity,
                    filter_matrix,
                    filter_translation,
                });
            }
        }
    }
}
