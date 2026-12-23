//! A [`PaintBackend`] built on wgpu: instanced SDF rects (rounded
//! corners, borders), bitmap images from a decode cache, and text
//! drawn from a glyph cache (cosmic-text shapes and rasterizes, we
//! blit coverage bitmaps as textured quads).
//!
//! This crate is the *only* place wgpu appears, and the only place
//! shaping/rasterization appears. To switch the framework to vello,
//! write `paint-vello` implementing the same trait; vello does its
//! own text and the caches stay behind with this backend.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use cosmic_text::{
    Attrs, Buffer as TextBuffer, CacheKey, Family, FontSystem, Metrics, Shaping, SwashCache, Weight,
};
use paint::{PaintBackend, Scene, TextItem};

mod damage;
use damage::{History, Region};

enum DrawOp {
    BeginBlur,
    EndBlur {
        offset: u32,
        clip: Option<paint::Clip>,
    },
    Backdrop {
        offset: u32,
        clip: Option<paint::Clip>,
    },
    /// A rect run: instance range + rect indices (clips).
    Rects {
        start: u32,
        rects: Vec<u32>,
    },
    /// One image: instance offset + image index.
    Image {
        offset: u32,
        image: u32,
    },
    /// One gradient: instance offset + gradient index.
    Gradient {
        offset: u32,
        gradient: u32,
    },
    /// A text run: shaped glyphs starting at `start`.
    Text {
        start: u32,
        glyphs: Vec<(Instance, CacheKey)>,
    },
}

const MAX_INSTANCES: u64 = 4096;

/// One instanced quad: rects, images, and text glyphs all use it;
/// shaders read the fields they care about.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Instance {
    pos: [f32; 2],
    size: [f32; 2],
    color: [f32; 4],
    border_width: [f32; 4],
    pattern: [f32; 4],
    /// top, right, bottom, left
    border_color: [[f32; 4]; 4],
    /// top_left, top_right, bottom_right, bottom_left
    radius: [f32; 4],
    /// The item's affine transform: [a, b, c, d] and [e, f]
    /// (x' = a·x + c·y + e, y' = b·x + d·y + f). Identity = none.
    /// NOTE: the vertex-attribute order must match the field order —
    /// the transform fields come before the clip fields.
    xf0: [f32; 4],
    xf1: [f32; 2],
    radius_y: [f32; 4],
    /// Box-shadow radius or physical filter sigma.
    blur: f32,
    /// 1.0 for inset shadows (band inside the edge).
    inset: f32,
    /// CSS filter color matrix (row-major 4x4). Identity = no filter.
    filter_matrix: [[f32; 4]; 4],
    /// CSS filter translation vector (added after the matrix).
    filter_translation: [f32; 4],
    /// Clip rect carried per-instance so per-glyph scissor works.
    /// (Not a vertex attribute; scissor is applied CPU-side.)
    clip: [f32; 4],
    _clip_on: f32,
    _pad2: [f32; 3],
}

// CSS scales all eight radii together when neighboring corners overlap.
fn fit_radii(x: [f32; 4], y: Option<[f32; 4]>, width: f32, height: f32) -> ([f32; 4], [f32; 4]) {
    let y = y.unwrap_or(x).map(|v| v.max(0.));
    let x = x.map(|v| v.max(0.));
    let w = (x[0] + x[1]).max(x[2] + x[3]);
    let h = (y[0] + y[3]).max(y[1] + y[2]);
    let scale = 1.0_f32.min(width / w).min(height / h).max(0.);
    (x.map(|v| v * scale), y.map(|v| v * scale))
}

impl Instance {
    fn plain(pos: [f32; 2], size: [f32; 2], color: [f32; 4]) -> Self {
        Instance {
            pos,
            size,
            color,
            border_width: [0.0; 4],
            pattern: [0.0; 4],
            border_color: [[0.0; 4]; 4],
            radius: [0.0; 4],
            xf0: [1.0, 0.0, 0.0, 1.0],
            xf1: [0.0, 0.0],
            radius_y: [0.0; 4],
            blur: 0.0,
            inset: 0.0,
            clip: [0.0; 4],
            _clip_on: 0.0,
            _pad2: [0.0; 3],
            filter_matrix: paint::FILTER_MATRIX_IDENTITY,
            filter_translation: [0.0, 0.0, 0.0, 0.0],
        }
    }

    fn with_transform(mut self, xf: paint::Transform) -> Self {
        self.xf0 = [xf[0], xf[1], xf[2], xf[3]];
        self.xf1 = [xf[4], xf[5]];
        self
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    viewport: [f32; 2],
    _pad: [f32; 2],
}

const SHADER: &str = r#"
struct Uniforms {
    viewport: vec2f,
    _pad: vec2f,
};
@group(0) @binding(0) var<uniform> uniforms: Uniforms;

struct Instance {
    @location(0) pos: vec2f,
    @location(1) size: vec2f,
    @location(2) color: vec4f,
    @location(3) border_width: vec4f,
    @location(4) pattern: vec4f,
    @location(5) border_top: vec4f,
    @location(6) border_right: vec4f,
    @location(7) border_bottom: vec4f,
    @location(8) border_left: vec4f,
    @location(9) radius: vec4f,  // tl, tr, br, bl
    @location(10) xf0: vec4f,    // transform a, b, c, d
    @location(11) xf1: vec2f,    // transform e, f
    @location(12) radius_y: vec4f,
    @location(13) blur: f32,     // shadow radius or filter sigma
    @location(14) inset: f32,    // 1.0 = band falls inside the edge
    @location(15) filter_m0: vec4f,
    @location(16) filter_m1: vec4f,
    @location(17) filter_m2: vec4f,
    @location(18) filter_m3: vec4f,
    @location(19) filter_t: vec4f,
};

struct VOut {
    @builtin(position) position: vec4f,
    @location(0) color: vec4f,
    @location(1) local: vec2f,   // pixel position within the quad
    @location(2) size: vec2f,
    @location(3) border_width: vec4f,
    @location(4) border_top: vec4f,
    @location(5) border_right: vec4f,
    @location(6) border_bottom: vec4f,
    @location(7) border_left: vec4f,
    @location(8) radius: vec4f,
    @location(9) blur: f32,
    @location(10) inset: f32,
    @location(11) filter_m0: vec4f,
    @location(12) filter_m1: vec4f,
    @location(13) filter_m2: vec4f,
    @location(14) filter_m3: vec4f,
    @location(15) filter_t: vec4f,
    @location(16) @interpolate(flat) pattern: u32,
    @location(18) @interpolate(flat) radius_y: vec4f,
    @location(17) @interpolate(flat) angled: u32,
};

fn clip_space(pixel: vec2f) -> vec2f {
    return vec2f(
        pixel.x / uniforms.viewport.x * 2.0 - 1.0,
        1.0 - pixel.y / uniforms.viewport.y * 2.0,
    );
}

fn quad_corner(vi: u32) -> vec2f {
    var corners = array<vec2f, 6>(
        vec2f(0.0, 0.0), vec2f(1.0, 0.0), vec2f(0.0, 1.0),
        vec2f(0.0, 1.0), vec2f(1.0, 0.0), vec2f(1.0, 1.0),
    );
    return corners[vi];
}

// ---- rect pipeline (SDF rounded box + border ring) -----------------------

@vertex
fn vs_rect(@builtin(vertex_index) vi: u32, inst: Instance) -> VOut {
    return quad(vi, inst, true);
}

@vertex
fn vs_text(@builtin(vertex_index) vi: u32, inst: Instance) -> VOut {
    return quad(vi, inst, false);
}

@vertex
fn vs_full(@builtin(vertex_index) vi: u32, inst: Instance) -> VOut {
    var out = quad(vi, inst, false);
    out.position = vec4f(quad_corner(vi) * 2.0 - 1.0, 0.0, 1.0);
    return out;
}

// Only compute horizontal samples the vertical pass can reach. Include
// the vertical kernel halo around the transformed box, even beyond its clip.
@vertex
fn vs_horizontal(@builtin(vertex_index) vi: u32, inst: Instance) -> VOut {
    var out = quad(vi, inst, false);
    let x = inst.xf0.xy;
    let y = inst.xf0.zw;
    let c = inst.pos + inst.size * 0.5;
    let center = x * c.x + y * c.y + inst.xf1;
    let extent = (abs(x) * inst.size.x + abs(y) * inst.size.y) * 0.5
               + vec2f(1.0, ceil(3.0 * inst.blur) + 1.0);
    let pos = center + (quad_corner(vi) * 2.0 - 1.0) * extent;
    out.position = vec4f(clip_space(pos), 0.0, 1.0);
    return out;
}

fn quad(vi: u32, inst: Instance, box_edges: bool) -> VOut {
    let corner = quad_corner(vi);
    var out: VOut;
    // Give fragments centered just outside a sloping edge a chance to
    // contribute. Map a device pixel's half-extents through the inverse
    // linear transform, keeping the original box for the SDF and UVs.
    let m = inst.xf0;
    let det = abs(m.x * m.w - m.y * m.z);
    let aligned = all(abs(m.yz) < vec2f(1e-6)) || all(abs(m.xw) < vec2f(1e-6));
    var local = corner * inst.size;
    out.angled = 0u;
    if box_edges && !aligned && det > 1e-8 {
        let pad = 0.5 * (abs(m.wy) + abs(m.zx)) / det;
        local += (2.0 * corner - 1.0) * pad;
        out.angled = 1u;
    }
    // The item's affine transform (CSS transform), identity by default.
    let p = inst.pos + local;
    let tp = vec2f(
        inst.xf0.x * p.x + inst.xf0.z * p.y + inst.xf1.x,
        inst.xf0.y * p.x + inst.xf0.w * p.y + inst.xf1.y,
    );
    out.position = vec4f(clip_space(tp), 0.0, 1.0);
    out.color = inst.color;
    out.local = local;
    out.size = inst.size;
    out.border_width = inst.border_width;
    out.pattern = pack4xU8(vec4u(inst.pattern));
    out.radius_y = inst.radius_y;
    out.border_top = inst.border_top;
    out.border_right = inst.border_right;
    out.border_bottom = inst.border_bottom;
    out.border_left = inst.border_left;
    out.radius = inst.radius;
    out.blur = inst.blur;
    out.inset = inst.inset;
    out.filter_m0 = inst.filter_m0;
    out.filter_m1 = inst.filter_m1;
    out.filter_m2 = inst.filter_m2;
    out.filter_m3 = inst.filter_m3;
    out.filter_t = inst.filter_t;
    return out;
}

// Signed distance to the inset box. Corner centers stay fixed while
// each radius shrinks by the width of its adjoining side.
fn box_distance(edges: vec4f, rx: vec4f, ry: vec4f, inset: vec4f) -> f32 {
    let e = edges - inset;
    var d = -min(min(e.x, e.y), min(e.z, e.w));
    let qx = rx - edges.wyyw;
    let qy = ry - edges.xxzz;
    if !any((qx > vec4f(0.0)) & (qy > vec4f(0.0))) { return d; }
    let ax = rx - inset.wyyw;
    let ay = ry - inset.xxzz;
    for (var i = 0u; i < 4u; i++) {
        if min(min(qx[i], qy[i]), min(ax[i], ay[i])) > 0.0 {
            let axes = vec2f(ax[i], ay[i]);
            let unit = vec2f(qx[i], qy[i]) / axes;
            let len = length(unit);
            d = max(d, (len - 1.0) * len / max(length(unit / axes), 1e-8));
        }
    }
    return d;
}

fn box_edges(p: vec2f, half: vec2f) -> vec4f {
    return vec4f(half.y + p.y, half.x - p.x, half.y - p.y, half.x + p.x);
}

fn edge_coverage(d: f32) -> f32 {
    let aa = max(0.5 * fwidth(d), 0.0001);
    return 1.0 - smoothstep(-aa, aa, d);
}

// Standard normal CDF (Abramowitz and Stegun 26.2.17).
fn normal_cdf(x: f32) -> f32 {
    let t = 1.0 / (1.0 + 0.2316419 * abs(x));
    let poly = t * (0.31938153 + t * (-0.356563782 + t *
               (1.781477937 + t * (-1.821255978 + t * 1.330274429))));
    let tail = 0.39894228 * exp(-0.5 * x * x) * poly;
    return select(tail, 1.0 - tail, x >= 0.0);
}

// Integrate the Gaussian over the box in local space. Square corners
// factor exactly. For arcs, integrate horizontal spans in narrow strips.
fn shadow_alpha(p: vec2f, half: vec2f, radii: vec4f, ry: vec4f, sigma: f32) -> f32 {
    if any(half <= vec2f(0.0)) { return 0.0; }
    let lo = (-half - p) / sigma;
    let hi = (half - p) / sigma;
    if all(radii <= vec4f(0.0)) {
        return (normal_cdf(hi.x) - normal_cdf(lo.x))
             * (normal_cdf(hi.y) - normal_cdf(lo.y));
    }
    let start = max(lo.y, -4.0);
    let end = min(hi.y, 4.0);
    if end <= start { return 0.0; }
    let step = (end - start) / 32.0;
    var prev = normal_cdf(start);
    var alpha = 0.0;
    for (var i = 1; i <= 32; i++) {
        let v = start + f32(i) * step;
        let y = p.y + (v - 0.5 * step) * sigma;
        let dy = max(ry - vec4f(half.y + y, half.y + y, half.y - y, half.y - y), vec4f(0.0));
        let t = dy / max(ry, vec4f(1e-6));
        let cuts = radii * (1.0 - sqrt(max(1.0 - t * t, vec4f(0.0))));
        let inset = max(cuts.xy, cuts.wz);
        let next = normal_cdf(v);
        alpha += (next - prev) * (normal_cdf(hi.x - inset.y / sigma)
                                - normal_cdf(lo.x + inset.x / sigma));
        prev = next;
    }
    return alpha;
}

// Fit the repeat to each side, including half of each adjoining arc.
// Approximate ellipse arc length by its mean radius times the angle.
fn pattern_mask(kind: u32, width: f32, along: f32, across: f32,
                extent: f32, rx: vec2f, ry: vec2f) -> f32 {
    let radii = select(vec2f(0.0), rx, ry > vec2f(0.0));
    let mean = select(vec2f(0.0), max((rx + ry - width) * 0.5, vec2f(0.0)), radii > vec2f(0.0));
    let arc = mean * 0.78539816;
    let span = max(extent - radii.x - radii.y + arc.x + arc.y, 0.001);
    var pos = along - radii.x + arc.x;
    if along < radii.x && mean.x > 0.0 {
        pos = arc.x - mean.x * atan2((rx.x - along) * ry.x, (ry.x - across) * rx.x);
    } else if extent - along < radii.y && mean.y > 0.0 {
        pos = span - arc.y + mean.y * atan2((rx.y - extent + along) * ry.y, (ry.y - across) * rx.y);
    }
    if kind == 2u {
        // Keep full circles at square ends, including on short sides.
        let start = select(0.0, width * 0.5, arc.x == 0.0);
        let end = span - select(0.0, width * 0.5, arc.y == 0.0);
        let count = round((end - start) / (2.0 * width));
        var center = span * 0.5;
        if count > 0.0 {
            let step = (end - start) / count;
            center = start + round((pos - start) / step) * step;
        }
        // Map the repeat back to box coordinates so an elliptical
        // corner changes dot placement without stretching the dot.
        let radius = width * 0.5;
        var dot_center = vec2f(center + radii.x - arc.x, radius);
        if center < arc.x && mean.x > 0.0 {
            let angle = (arc.x - center) / mean.x;
            let axes = vec2f(rx.x, ry.x);
            dot_center = axes - max(axes - radius, vec2f(0.0)) * vec2f(sin(angle), cos(angle));
        } else if center > span - arc.y && mean.y > 0.0 {
            let angle = (center - span + arc.y) / mean.y;
            let axes = vec2f(rx.y, ry.y);
            dot_center = axes - max(axes - radius, vec2f(0.0)) * vec2f(sin(angle), cos(angle));
            dot_center.x = extent - dot_center.x;
        }
        let d = length(vec2f(along, across) - dot_center) - radius;
        return 1.0 - smoothstep(-0.5, 0.5, d);
    }
    let count = round(span / (5.0 * width));
    return select(0.0, 1.0, abs(fract(pos * count / span + 0.5) - 0.5) <= 0.3);
}

@fragment
fn fs_rect(in: VOut) -> @location(0) vec4f {
    // Apply CSS filter color matrix to the item's color.
    let c = apply_filter_matrix(in.color, in.filter_m0, in.filter_m1, in.filter_m2, in.filter_m3, in.filter_t);
    let p = in.local - in.size * 0.5;
    let half = in.size * 0.5 - vec2f(select(1.5 * in.blur, 0.0, in.inset > 0.5));
    let radii = in.radius;
    let edges = box_edges(p, half);
    let d = box_distance(edges, radii, in.radius_y, vec4f(0.0));
    if in.blur > 0.0 {
        let alpha = shadow_alpha(p, half, radii, in.radius_y, 0.5 * in.blur);
        if in.inset > 0.5 {
            let inside = 1.0 - smoothstep(-0.5, 0.5, d);
            return vec4f(c.rgb, c.a * (1.0 - alpha) * inside);
        }
        return vec4f(c.rgb, c.a * alpha);
    }
    if in.inset > 0.5 { return vec4f(0.0); }

    let corner = any((radii > edges.wyyw) & (in.radius_y > edges.xxzz));
    let w = max(fwidth(d), 0.0001);
    let rounded = 1.0 - smoothstep(-w, w, d);
    let cov = select(select(1.0, rounded, corner), edge_coverage(d), in.angled != 0u);

    let bw = in.border_width;
    if all(bw <= vec4f(0.0)) {
        return vec4f(c.rgb, c.a * cov);
    }

    let inner_d = box_distance(edges, radii, in.radius_y, bw);
    // Match rasterization's half-open pixel bounds on straight edges.
    let inner = edges - bw;
    let inside = inner.w >= 0.0 && inner.x >= 0.0 && inner.y > 0.0 && inner.z > 0.0;
    let curved = any((radii > max(edges.wyyw, bw.wyyw)) & (in.radius_y > max(edges.xxzz, bw.xxzz)));
    let aligned_cov = select(select(0.0, 1.0, inside), 1.0 - smoothstep(-0.5, 0.5, inner_d), curved);
    let inner_cov = select(aligned_cov, edge_coverage(inner_d), in.angled != 0u);

    // Bisect joins in proportion to the adjacent widths.
    let dist = select(vec4f(1e30), edges / max(bw, vec4f(0.00001)), bw > vec4f(0.0));
    var side = 0u;
    for (var i = 1u; i < 4u; i++) {
        if dist[i] < dist[side] { side = i; }
    }
    let colors = array<vec4f, 4>(in.border_top, in.border_right, in.border_bottom, in.border_left);
    let horizontal = side == 0u || side == 2u;
    let starts = vec4f(edges.w, edges.x, edges.y, edges.z);
    let kind = unpack4xU8(in.pattern)[side];
    var mask = 1.0;
    var color = colors[side];
    let width = bw[side];
    if kind == 1u || kind == 2u {
        let next = (side + 1u) % 4u;
        let x = vec2f(radii[side], radii[next]);
        let y = vec2f(in.radius_y[side], in.radius_y[next]);
        mask = pattern_mask(kind, width, starts[side], edges[side],
            2.0 * select(half.y, half.x, horizontal), select(y, x, horizontal), select(x, y, horizontal));
    } else if kind == 3u && width >= 3.0 {
        let outer = box_distance(edges, radii, in.radius_y, bw / 3.0);
        let inner = box_distance(edges, radii, in.radius_y, bw * (2.0 / 3.0));
        mask = 1.0 + smoothstep(-0.5, 0.5, outer) - smoothstep(-0.5, 0.5, inner);
    } else if kind >= 4u {
        // Groove and ridge reverse the inset/outset lighting halfway in.
        let leading = side == 0u || side == 3u;
        var dark = leading == (kind == 4u || kind == 6u);
        if kind <= 5u && box_distance(edges, radii, in.radius_y, bw * 0.5) < 0.0 {
            dark = !dark;
        }
        color = vec4f(select(color.rgb * 0.65 + 0.35, color.rgb * 0.6, dark), color.a);
    }
    let border_c = apply_filter_matrix(color,
        in.filter_m0, in.filter_m1, in.filter_m2, in.filter_m3, in.filter_t);
    // The background extends under translucent borders and through gaps.
    let ba = border_c.a * max(cov - inner_cov, 0.0) * mask;
    let fa = c.a * (cov - ba);
    let a = fa + ba;
    if a <= 0.0 { return vec4f(0.0); }
    return vec4f((c.rgb * fa + border_c.rgb * ba) / a, a);
}

/// Apply a 4x4 color matrix + translation to an RGBA color.
fn apply_filter_matrix(
    c: vec4f,
    m0: vec4f,
    m1: vec4f,
    m2: vec4f,
    m3: vec4f,
    t: vec4f,
) -> vec4f {
    return vec4f(
        dot(c, m0) + t.x,
        dot(c, m1) + t.y,
        dot(c, m2) + t.z,
        dot(c, m3) + t.w,
    );
}

// ---- textured pipeline (text glyphs + bitmap images) ---------------------

@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var src_sampler: sampler;

// Accumulate premultiplied RGBA at every texel through three sigma.
// Backdrops extend the frame edge. Isolated groups fade to transparent.
fn tap(p: vec2i, dims: vec2i, transparent: bool) -> vec4f {
    let q = clamp(p, vec2i(0), dims - 1);
    if transparent && any(p != q) { return vec4f(0.0); }
    return textureLoad(src_tex, q, 0);
}

fn gaussian(pos: vec2i, axis: vec2i, sigma: f32, transparent: bool) -> vec4f {
    let dims = vec2i(textureDimensions(src_tex));
    let count = i32(min(ceil(3.0 * sigma), 4096.0));
    var sum = textureLoad(src_tex, pos, 0);
    var total = 1.0;
    for (var i = 1; i <= count; i++) {
        let t = f32(i) / sigma;
        let weight = exp(-0.5 * t * t);
        sum += weight * (tap(pos + axis * i, dims, transparent)
                       + tap(pos - axis * i, dims, transparent));
        total += 2.0 * weight;
    }
    return sum / total;
}

@fragment
fn fs_horizontal(in: VOut) -> @location(0) vec4f {
    return gaussian(vec2i(in.position.xy), vec2i(1, 0), in.blur, false);
}

@fragment
fn fs_group_horizontal(in: VOut) -> @location(0) vec4f {
    return gaussian(vec2i(in.position.xy), vec2i(1, 0), in.blur, true);
}

@fragment
fn fs_group_vertical(in: VOut) -> @location(0) vec4f {
    return gaussian(vec2i(in.position.xy), vec2i(0, 1), in.blur, true);
}

@fragment
fn fs_vertical(in: VOut) -> @location(0) vec4f {
    let half = in.size * 0.5;
    let p = in.local - half;
    let d = box_distance(box_edges(p, half), in.radius, in.radius_y, vec4f(0.0));
    let coverage = 1.0 - smoothstep(-0.5, 0.5, d);
    return gaussian(vec2i(in.position.xy), vec2i(0, 1), in.blur, false) * (coverage * in.color.a);
}

@fragment
fn fs_copy(in: VOut) -> @location(0) vec4f {
    return textureLoad(src_tex, vec2i(in.position.xy), 0);
}

@fragment
fn fs_text(in: VOut) -> @location(0) vec4f {
    // Glyph bitmaps are single-channel coverage in .r.
    let coverage_val = textureSample(src_tex, src_sampler, in.local / in.size).r;
    // Apply CSS filter color matrix to the text color.
    let c = apply_filter_matrix(
        in.color, in.filter_m0, in.filter_m1, in.filter_m2, in.filter_m3, in.filter_t,
    );
    return vec4f(c.rgb, c.a * coverage_val);
}

@fragment
fn fs_image(in: VOut) -> @location(0) vec4f {
    // Interpolate premultiplied texels, then restore straight RGB for
    // CSS filters and the pipeline's source-alpha blend.
    // Textured quads reuse the unused border attributes for tile geometry.
    let tile = in.border_top;
    let stride = in.border_right.xy;
    var uv = in.local / in.size;
    if all(tile.zw > vec2f(0.0)) {
        let delta = in.local - tile.xy;
        let period = select(vec2f(1.0), stride, stride > vec2f(0.0));
        uv = (delta - floor(delta / period) * stride) / tile.zw;
    }
    let sample_color = textureSample(src_tex, src_sampler, uv);
    if any(uv < vec2f(0.0)) || any(uv >= vec2f(1.0)) { discard; }
    let c = vec4f(sample_color.rgb / max(sample_color.a, 1e-8), sample_color.a);
    // Rounded-rectangle mask (border-radius) + element opacity.
    let half = in.size * 0.5;
    let p = in.local - half;
    let d = box_distance(box_edges(p, half), in.radius, in.radius_y, vec4f(0.0));
    let cov = select(1.0, edge_coverage(d), any(in.radius > vec4f(0.0)) || in.angled != 0u);
    // Apply CSS filter color matrix to the image color.
    let f = apply_filter_matrix(
        vec4f(c.rgb * in.color.rgb, c.a * in.color.a),
        in.filter_m0, in.filter_m1, in.filter_m2, in.filter_m3, in.filter_t,
    );
    return vec4f(f.rgb, f.a * cov);
}
"#;

/// A rasterized glyph: texture + its prebuilt bind group.
struct GlyphTexture {
    bind_group: wgpu::BindGroup,
    width: u32,
    height: u32,
}

/// Shaping state and glyph cache, kept across frames so glyphs are
/// rasterized once per (font, size, glyph) rather than per frame.
struct TextRenderer {
    font_system: FontSystem,
    swash_cache: SwashCache,
    glyphs: HashMap<CacheKey, Option<GlyphTexture>>,
    /// Shaped glyph runs per text content: most frames redraw the
    /// same strings (hover repaints, caret blinks), so shaping is
    /// cached too — keyed by (content, font, size, line height).
    shapes: HashMap<u64, Vec<RelGlyph>>,
    /// Registered @font-face byte hashes (idempotent registration).
    registered_fonts: std::collections::HashSet<u64>,
    pipeline: wgpu::RenderPipeline,
}

/// A shaped glyph's draw data, relative to its `TextItem`'s origin
/// (placement baked in; whitespace glyphs absent).
#[derive(Clone, Copy)]
struct RelGlyph {
    dx: f32,
    dy: f32,
    key: CacheKey,
}

/// Bound the shape cache: clear wholesale rather than tracking
/// recency.
const SHAPE_CACHE_CAP: usize = 4096;

/// A decoded bitmap: texture + its prebuilt bind group.
struct ImageTexture {
    bind_group: wgpu::BindGroup,
}

struct ImageRenderer {
    pipeline: wgpu::RenderPipeline,
    cache: HashMap<u64, Option<ImageTexture>>,
}

/// Bound the actual transformed quads, including glyph bearings,
/// overflowing descendants and already expanded nested filters.
fn blur_bounds<'a>(items: impl Iterator<Item = &'a Instance>, sigma: f32, scale: f32) -> Instance {
    let mut lo = [f32::INFINITY; 2];
    let mut hi = [f32::NEG_INFINITY; 2];
    for item in items {
        for axis in 0..2 {
            let a = item.xf0[axis];
            let b = item.xf0[axis + 2];
            let origin = item.xf1[axis] + a * item.pos[0] + b * item.pos[1];
            let x = a * item.size[0];
            let y = b * item.size[1];
            lo[axis] = lo[axis].min(origin + x.min(0.) + y.min(0.));
            hi[axis] = hi[axis].max(origin + x.max(0.) + y.max(0.));
        }
    }
    let mut mask = Instance::plain([0.; 2], [0.; 2], [0.; 4]);
    mask.blur = sigma * scale;
    let halo = ((3. * mask.blur).ceil().min(4096.) + 1.) / scale;
    if lo[0].is_finite() {
        for axis in 0..2 {
            mask.pos[axis] = lo[axis] - halo;
            mask.size[axis] = hi[axis] - lo[axis] + 2. * halo;
        }
    }
    mask
}

struct Layer {
    view: wgpu::TextureView,
    group: wgpu::BindGroup,
}

struct Backdrop {
    layers: Vec<Layer>,
    group_horizontal: wgpu::RenderPipeline,
    group_vertical: wgpu::RenderPipeline,
    frame: wgpu::TextureView,
    scratch: wgpu::TextureView,
    frame_group: wgpu::BindGroup,
    scratch_group: wgpu::BindGroup,
    horizontal: wgpu::RenderPipeline,
    vertical: wgpu::RenderPipeline,
    copy: wgpu::RenderPipeline,
}

fn color_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("frame"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
    })
}

enum Target {
    Surface(wgpu::Surface<'static>),
    Headless {
        texture: wgpu::Texture,
        width: u32,
        height: u32,
    },
}

pub struct WgpuBackend {
    history: Option<History>,
    #[cfg(test)]
    damage: Option<Region>,
    #[cfg(test)]
    simulate_surface: bool,
    target: Target,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    rect_pipeline: wgpu::RenderPipeline,
    rect_bind_group: wgpu::BindGroup,
    uniform_buffer: wgpu::Buffer,
    rect_instance_buffer: wgpu::Buffer,
    /// Shared by textured quads (images first, then text glyphs).
    textured_instance_buffer: wgpu::Buffer,
    text: Option<TextRenderer>,
    images: Option<ImageRenderer>,
    /// Gradient textures (CPU-rasterized, drawn through the image
    /// pipeline). Keyed by gradient geometry + stops.
    gradients: Option<ImageRenderer>,
    backdrop: Option<Backdrop>,
    sampler: wgpu::Sampler,
    /// Nearest-neighbor sampler for glyph coverage bitmaps; linear
    /// filtering blurs fractionally-positioned text.
    text_sampler: wgpu::Sampler,
    /// CSS→physical pixel scale for projection, clips and rasterization.
    scale: f32,
}

fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn texture_entries(start: u32) -> [wgpu::BindGroupLayoutEntry; 3] {
    [
        uniform_entry(start),
        wgpu::BindGroupLayoutEntry {
            binding: start + 1,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: start + 2,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
    ]
}

fn instance_attrs() -> [wgpu::VertexAttribute; 20] {
    wgpu::vertex_attr_array![
        0 => Float32x2,
        1 => Float32x2,
        2 => Float32x4,
        3 => Float32x4,
        4 => Float32x4,
        5 => Float32x4,
        6 => Float32x4,
        7 => Float32x4,
        8 => Float32x4,
        9 => Float32x4,
        10 => Float32x4,
        11 => Float32x2,
        12 => Float32x4,
        13 => Float32,
        14 => Float32,
        15 => Float32x4,
        16 => Float32x4,
        17 => Float32x4,
        18 => Float32x4,
        19 => Float32x4,
    ]
}

fn instance_layout(attrs: &[wgpu::VertexAttribute]) -> wgpu::VertexBufferLayout<'_> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<Instance>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: attrs,
    }
}

fn target_state(format: wgpu::TextureFormat) -> wgpu::ColorTargetState {
    wgpu::ColorTargetState {
        format,
        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
        write_mask: wgpu::ColorWrites::ALL,
    }
}

mod gradient_color;

/// Cache key for a CPU-rasterized gradient (geometry + stops).
fn gradient_key(g: &paint::GradientItem) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let [width, height] = g.tile.map_or([g.width, g.height], |t| t.size);
    g.repeating.hash(&mut h);
    g.interpolation.hash(&mut h);
    width.to_bits().hash(&mut h);
    height.to_bits().hash(&mut h);
    match g.kind {
        paint::GradientKind::Conic { center, angle_deg } => {
            2u8.hash(&mut h);
            center.map(f32::to_bits).hash(&mut h);
            angle_deg.to_bits().hash(&mut h);
        }
        paint::GradientKind::Linear { angle_deg } => {
            0u8.hash(&mut h);
            angle_deg.to_bits().hash(&mut h);
        }
        paint::GradientKind::Radial { center } | paint::GradientKind::Ellipse { center } => {
            1u8.hash(&mut h);
            matches!(g.kind, paint::GradientKind::Ellipse { .. }).hash(&mut h);
            center[0].to_bits().hash(&mut h);
            center[1].to_bits().hash(&mut h);
        }
    }
    g.stops.len().hash(&mut h);
    for s in &g.stops {
        s.offset.to_bits().hash(&mut h);
        for c in s.color {
            c.to_bits().hash(&mut h);
        }
    }
    h.finish()
}

/// Sample a gradient stop list at `t` (premultiplied interpolation).
fn sample_stops(stops: &[paint::GradientStop], t: f32) -> [f32; 4] {
    if t < stops[0].offset {
        return stops[0].color;
    }
    let last = stops.len() - 1;
    if t >= stops[last].offset {
        return stops[last].color;
    }
    let mut i = 0;
    while i + 1 < stops.len() && stops[i + 1].offset <= t {
        i += 1;
    }
    let (a, b) = (stops[i], stops[i + 1]);
    let span = (b.offset - a.offset).max(f32::EPSILON);
    let f = ((t - a.offset) / span).clamp(0.0, 1.0);
    let alpha = a.color[3] + (b.color[3] - a.color[3]) * f;
    if alpha <= 0.0 {
        return [0.0; 4];
    }
    let mut out = [0.0f32; 4];
    for k in 0..3 {
        out[k] = (a.color[k] * a.color[3] * (1.0 - f) + b.color[k] * b.color[3] * f) / alpha;
    }
    out[3] = alpha;
    out
}

/// Rasterize a gradient into tightly-packed RGBA8 pixels. Linear
/// gradients use the box's aspect for the CSS angle; radial gradients
/// reach the farthest corner.
fn render_gradient_texture(g: &paint::GradientItem) -> Option<(u32, u32, Vec<u8>)> {
    let [width, height] = g.tile.map_or([g.width, g.height], |t| t.size);
    if width <= 0.0 || height <= 0.0 || g.stops.len() < 2 {
        return None;
    }
    // CSS pixels, capped so a huge box doesn't allocate a huge texture.
    let scale = (512.0 / width.max(height)).min(1.0);
    let w = ((width * scale).round() as u32).max(1);
    let h = ((height * scale).round() as u32).max(1);
    // Work in box-relative coordinates. For an ellipse, start with the
    // farthest-side radii and scale both by sqrt(2) to reach the corner.
    let (center, weights, radial) = match g.kind {
        paint::GradientKind::Conic { center, .. } => (center, [width, height], false),
        paint::GradientKind::Linear { angle_deg } => {
            let (sin, cos) = angle_deg.to_radians().sin_cos();
            let dx = width * sin;
            let dy = -height * cos;
            let len = dx.abs() + dy.abs();
            ([0.5, 0.5], [dx / len, dy / len], false)
        }
        paint::GradientKind::Radial { center } | paint::GradientKind::Ellipse { center } => {
            let [rx, ry] = center.map(|c| c.max(1.0 - c));
            let weights = if matches!(g.kind, paint::GradientKind::Ellipse { .. }) {
                let k = std::f32::consts::FRAC_1_SQRT_2;
                [k / rx, k / ry]
            } else {
                let radius = (rx * width).hypot(ry * height);
                [width / radius, height / radius]
            };
            (center, weights, true)
        }
    };
    let mut stops = g.stops.clone();
    for stop in &mut stops {
        let [r, green, b, _] = stop.color;
        stop.color[..3].copy_from_slice(&gradient_color::decode([r, green, b], g.interpolation));
    }
    let first = stops[0].offset;
    let period = stops.last()?.offset - first;
    let sample = |px: f32, py: f32| {
        let dx = (px - center[0]) * weights[0];
        let dy = (py - center[1]) * weights[1];
        let t = if let paint::GradientKind::Conic { angle_deg, .. } = g.kind {
            ((dx.atan2(-dy) - angle_deg.to_radians()) / std::f32::consts::TAU).rem_euclid(1.)
        } else if radial {
            (dx * dx + dy * dy).sqrt()
        } else {
            0.5 + dx + dy
        };
        let t = if g.repeating {
            if period > 0. {
                first + (t - first).rem_euclid(period)
            } else {
                f32::INFINITY
            }
        } else {
            t
        };
        let mut c = sample_stops(&stops, t);
        if g.interpolation != paint::Interpolation::Srgb {
            let rgb = gradient_color::encode([c[0], c[1], c[2]], g.interpolation);
            c[..3].copy_from_slice(&rgb);
        }
        c
    };

    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let at = |u: f32, v: f32| sample((x as f32 + u) / w as f32, (y as f32 + v) / h as f32);
            let color = if g.repeating {
                // Integrate across hard stops and repeat seams in premultiplied
                // sRGB. rgba_texture expects straight alpha on upload.
                let mut sum = [0.; 4];
                for j in 0..4 {
                    for i in 0..4 {
                        let c = at((i as f32 + 0.5) / 4., (j as f32 + 0.5) / 4.);
                        for k in 0..3 {
                            sum[k] += c[k].clamp(0., 1.) * c[3];
                        }
                        sum[3] += c[3];
                    }
                }
                let alpha = sum[3];
                if alpha > 0. {
                    for channel in &mut sum[..3] {
                        *channel /= alpha;
                    }
                }
                sum[3] /= 16.;
                sum
            } else {
                at(0.5, 0.5)
            };
            data.extend(color.map(|c| (c.clamp(0., 1.) * 255.).round() as u8));
        }
    }
    Some((w, h, data))
}

impl WgpuBackend {
    fn device_and_queue() -> (wgpu::Instance, wgpu::Adapter, wgpu::Device, wgpu::Queue) {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::default(),
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .expect("no suitable GPU adapter");
        let (device, queue) = {
            // Request the adapter's full supported limits: the per-instance
            // filter matrix pushes vertex-attribute count past wgpu's default
            // cap of 16 (most GPUs support 32). Falls back to defaults where
            // the adapter is more limited.
            let limits = adapter.limits();
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                required_limits: limits,
                ..Default::default()
            }))
            .expect("request device")
        };
        // Surface wgpu validation problems instead of silently
        // dropping the poisoned frame (a blank window otherwise).
        device.on_uncaptured_error(Box::new(|e| {
            eprintln!("[wgpu validation] {e}");
        }));
        (instance, adapter, device, queue)
    }

    fn base_config(
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> wgpu::SurfaceConfiguration {
        wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: width.max(1),
            height: height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            // Scene colors are already sRGB encoded. An sRGB attachment would
            // encode them again and blend in a different space from headless.
            view_formats: if format.is_srgb() {
                vec![format.remove_srgb_suffix()]
            } else {
                vec![]
            },
        }
    }

    /// Create a backend rendering into `target` (anything winit gives you).
    pub fn new(target: impl Into<wgpu::SurfaceTarget<'static>>, width: u32, height: u32) -> Self {
        let (instance, _, device, queue) = Self::device_and_queue();
        let surface = instance.create_surface(target).expect("create surface");
        // Re-request with the surface for compatibility.
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::default(),
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .expect("no suitable GPU adapter");
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| {
                matches!(
                    f,
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
                )
            })
            .unwrap_or(caps.formats[0]);
        let config = Self::base_config(format, width, height);
        surface.configure(&device, &config);

        Self::assemble(Target::Surface(surface), device, queue, config)
    }

    fn assemble(
        target: Target,
        device: wgpu::Device,
        queue: wgpu::Queue,
        config: wgpu::SurfaceConfiguration,
    ) -> Self {
        let format = config.format.remove_srgb_suffix();
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shader"),
            source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(SHADER)),
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        // Glyphs are coverage bitmaps; nearest sampling keeps crisp
        // edges, including transformed or fractionally-positioned
        // text. Images keep `sampler`.
        let text_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let rect_instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rect-instances"),
            size: std::mem::size_of::<Instance>() as u64 * MAX_INSTANCES,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let rect_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rect-layout"),
            bind_group_layouts: &[&device.create_bind_group_layout(
                &wgpu::BindGroupLayoutDescriptor {
                    label: Some("rect-uniforms-layout"),
                    entries: &[uniform_entry(0)],
                },
            )],
            push_constant_ranges: &[],
        });

        let attrs = instance_attrs();
        let rect_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("rect-pipeline"),
            layout: Some(&rect_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_rect"),
                compilation_options: Default::default(),
                buffers: &[instance_layout(&attrs)],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_rect"),
                compilation_options: Default::default(),
                targets: &[Some(target_state(format))],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let rect_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rect-uniforms-group"),
            layout: &rect_pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let textured_instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("textured-instances"),
            size: std::mem::size_of::<Instance>() as u64 * MAX_INSTANCES,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        WgpuBackend {
            target,
            device,
            queue,
            config,
            rect_pipeline,
            rect_bind_group,
            uniform_buffer,
            rect_instance_buffer,
            textured_instance_buffer,
            text: None,
            images: None,
            gradients: None,
            backdrop: None,
            sampler,
            text_sampler,
            scale: 1.0,
            history: (std::env::var_os("WEBER_DAMAGE").as_deref() == Some("1".as_ref()))
                .then(History::default),
            #[cfg(test)]
            damage: None,
            #[cfg(test)]
            simulate_surface: false,
        }
    }

    /// CSS→physical pixel scale. Scene geometry stays in CSS pixels.
    pub fn set_scale_factor(&mut self, scale: f32) {
        let scale = scale.max(0.01);
        if self.scale != scale {
            self.reset_history();
            self.scale = scale;
        }
    }

    fn reset_history(&mut self) {
        if let Some(history) = &mut self.history {
            *history = History::default();
        }
    }

    /// A backend that renders into an offscreen texture — for tests
    /// and screenshots. Read pixels with [`WgpuBackend::read_pixels`].
    pub fn new_headless(width: u32, height: u32) -> Self {
        Self::headless_with_format(width, height, wgpu::TextureFormat::Rgba8Unorm)
    }

    fn headless_with_format(width: u32, height: u32, format: wgpu::TextureFormat) -> Self {
        let (_, _, device, queue) = Self::device_and_queue();
        let config = Self::base_config(format, width, height);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("headless-target"),
            size: wgpu::Extent3d {
                width: config.width,
                height: config.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &config.view_formats,
        });
        Self::assemble(
            Target::Headless {
                texture,
                width: config.width,
                height: config.height,
            },
            device,
            queue,
            config,
        )
    }

    /// Read the headless target back as RGBA8 pixels (row pitch is
    /// `width * 4`, tightly packed).
    pub fn read_pixels(&self) -> Vec<u8> {
        let Target::Headless {
            texture,
            width,
            height,
        } = &self.target
        else {
            panic!("read_pixels is only valid on headless backends");
        };
        let pitch = ((*width * 4) + 255) & !255;
        let out = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (pitch * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &out,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pitch),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: *width,
                height: *height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([enc.finish()]);
        let slice = out.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::Wait);
        let data = slice.get_mapped_range().to_vec();
        // Unpack to tight rows.
        let mut packed = Vec::with_capacity((width * height * 4) as usize);
        for row in 0..*height {
            let start = (row * pitch) as usize;
            packed.extend_from_slice(&data[start..start + (*width * 4) as usize]);
        }
        packed
    }

    fn shader(&self) -> wgpu::ShaderModule {
        self.device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("textured-shader"),
                source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(SHADER)),
            })
    }

    fn blur_target(&self, label: &str) -> wgpu::TextureView {
        self.device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: self.config.width,
                    height: self.config.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.config.format.remove_srgb_suffix(),
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default())
    }

    fn backdrop(&self) -> Backdrop {
        let frame = self.blur_target("backdrop-frame");
        let scratch = self.blur_target("backdrop-scratch");
        let layout = self.textured_layout();
        Backdrop {
            layers: Vec::new(),
            group_horizontal: self.textured_pipeline("fs_group_horizontal"),
            group_vertical: self.textured_pipeline("fs_group_vertical"),
            frame_group: self.textured_bind_group(&frame, &layout),
            scratch_group: self.textured_bind_group(&scratch, &layout),
            frame,
            scratch,
            horizontal: self.quad_pipeline("vs_horizontal", "fs_horizontal"),
            vertical: self.textured_pipeline("fs_vertical"),
            copy: self.quad_pipeline("vs_full", "fs_copy"),
        }
    }

    fn textured_pipeline(&self, fs_entry: &str) -> wgpu::RenderPipeline {
        self.quad_pipeline("vs_rect", fs_entry)
    }

    fn quad_pipeline(&self, vs_entry: &str, fs_entry: &str) -> wgpu::RenderPipeline {
        let layout = self
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("textured-layout"),
                bind_group_layouts: &[&self.device.create_bind_group_layout(
                    &wgpu::BindGroupLayoutDescriptor {
                        label: Some("textured-bindings-layout"),
                        entries: &texture_entries(0),
                    },
                )],
                push_constant_ranges: &[],
            });
        let mut target = target_state(self.config.format.remove_srgb_suffix());
        match fs_entry {
            "fs_group_horizontal" | "fs_horizontal" => target.blend = None,
            "fs_group_vertical" | "fs_vertical" => {
                target.blend = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
            }
            _ => {}
        }
        let module = self.shader();
        let attrs = instance_attrs();
        self.device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("textured-pipeline"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vs_entry),
                    compilation_options: Default::default(),
                    buffers: &[instance_layout(&attrs)],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs_entry),
                    compilation_options: Default::default(),
                    targets: &[Some(target)],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
    }

    /// Lazily spin up text rendering (loads system fonts).
    fn text_renderer(&mut self) -> &mut TextRenderer {
        if self.text.is_none() {
            let pipeline = self.quad_pipeline("vs_text", "fs_text");
            self.text = Some(TextRenderer {
                font_system: FontSystem::new(),
                swash_cache: SwashCache::new(),
                glyphs: HashMap::new(),
                shapes: HashMap::new(),
                registered_fonts: std::collections::HashSet::new(),
                pipeline,
            });
        }
        self.text.as_mut().unwrap()
    }

    fn image_renderer(&mut self) -> &mut ImageRenderer {
        if self.images.is_none() {
            let pipeline = self.textured_pipeline("fs_image");
            self.images = Some(ImageRenderer {
                pipeline,
                cache: HashMap::new(),
            });
        }
        self.images.as_mut().unwrap()
    }

    fn gradient_renderer(&mut self) -> &mut ImageRenderer {
        if self.gradients.is_none() {
            let pipeline = self.textured_pipeline("fs_image");
            self.gradients = Some(ImageRenderer {
                pipeline,
                cache: HashMap::new(),
            });
        }
        self.gradients.as_mut().unwrap()
    }

    /// Rasterize one gradient into an RGBA texture if needed.
    fn gradient(&mut self, g: &paint::GradientItem) -> Option<&ImageTexture> {
        let key = gradient_key(g);
        if !self.gradient_renderer().cache.contains_key(&key) {
            let entry = render_gradient_texture(g).map(|(w, h, data)| {
                let (_texture, view) = self.rgba_texture(w, h, data);
                let bind_group = self.textured_bind_group(&view, &self.textured_layout());
                ImageTexture { bind_group }
            });
            let cache = &mut self.gradients.as_mut().unwrap().cache;
            cache.insert(key, entry);
        }
        self.gradients.as_ref().unwrap().cache[&key].as_ref()
    }

    /// Bind group layout shared by glyph/image bind groups (uniform +
    /// texture + sampler at bindings 0/1/2).
    fn textured_layout(&self) -> wgpu::BindGroupLayout {
        self.device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("textured-group-layout"),
                entries: &texture_entries(0),
            })
    }

    /// Rasterize one glyph if needed; returns cached texture + size.
    fn glyph(&mut self, key: CacheKey) -> Option<&GlyphTexture> {
        if !self.text_renderer().glyphs.contains_key(&key) {
            let image = {
                let text = self.text.as_mut().unwrap();
                text.swash_cache
                    .get_image(&mut text.font_system, key)
                    .clone()
            };
            let entry = image
                .filter(|img| img.placement.width > 0 && img.placement.height > 0)
                .map(|img| {
                    let w = img.placement.width;
                    let h = img.placement.height;
                    let (_texture, view) = self.r8_texture(w, h, &img.data);
                    let bind_group = self.textured_bind_group(&view, &self.textured_layout());
                    GlyphTexture {
                        bind_group,
                        width: w,
                        height: h,
                    }
                });
            self.text.as_mut().unwrap().glyphs.insert(key, entry);
        }
        self.text.as_ref().unwrap().glyphs[&key].as_ref()
    }

    /// Decode + upload one image if needed; returns cached entry.
    fn image(&mut self, bytes: &Arc<Vec<u8>>) -> Option<&ImageTexture> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut hasher);
        let key = hasher.finish();

        if !self.image_renderer().cache.contains_key(&key) {
            let decoded = image::load_from_memory(bytes)
                .ok()
                .map(|img| img.into_rgba8());
            let entry = decoded
                .filter(|img| img.width() > 0 && img.height() > 0)
                .map(|img| {
                    let (w, h) = (img.width(), img.height());
                    let (_texture, view) = self.rgba_texture(w, h, img.into_raw());
                    let bind_group = self.textured_bind_group(&view, &self.textured_layout());
                    ImageTexture { bind_group }
                });
            self.images.as_mut().unwrap().cache.insert(key, entry);
        }
        self.images.as_ref().unwrap().cache[&key].as_ref()
    }

    /// Bind a glyph coverage texture with nearest sampling.
    fn glyph_bind_group(
        &self,
        view: &wgpu::TextureView,
        layout: &wgpu::BindGroupLayout,
    ) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("glyph-group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.text_sampler),
                },
            ],
        })
    }

    /// Single-channel coverage texture (glyphs).
    fn r8_texture(&self, w: u32, h: u32, data: &[u8]) -> (wgpu::Texture, wgpu::TextureView) {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("r8-texture"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let pitch = (w + 255) & !255;
        let mut padded = vec![0u8; (pitch * h) as usize];
        for row in 0..h as usize {
            padded[row * pitch as usize..row * pitch as usize + w as usize]
                .copy_from_slice(&data[row * w as usize..(row + 1) * w as usize]);
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &padded,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(pitch),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        (texture, view)
    }

    /// Premultiply images and rasterized gradients once before linear sampling.
    fn rgba_texture(
        &self,
        w: u32,
        h: u32,
        mut data: Vec<u8>,
    ) -> (wgpu::Texture, wgpu::TextureView) {
        for pixel in data.chunks_exact_mut(4) {
            let alpha = u16::from(pixel[3]);
            if alpha != 255 {
                for channel in &mut pixel[..3] {
                    *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
                }
            }
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rgba-texture"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        // Queue writes accept tightly packed rows, including odd widths.
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        (texture, view)
    }

    fn textured_bind_group(
        &self,
        view: &wgpu::TextureView,
        layout: &wgpu::BindGroupLayout,
    ) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("textured-group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }

    /// Shape every TextItem into glyph quads with bitmap placement.
    /// Returns (instance, cache key) per visible glyph.
    fn shape_texts(
        &mut self,
        texts: &[&TextItem],
        clips: &[Option<paint::Clip>],
    ) -> Vec<(Instance, CacheKey)> {
        let scale = self.scale;
        let mut draws: Vec<(Instance, CacheKey)> = Vec::new();
        for (item_i, item) in texts.iter().enumerate() {
            let item_clip = clips.get(item_i).copied().flatten();
            let line_height = item.font.line_height.unwrap_or(item.size * 1.2);
            let shape_key = {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                std::hash::Hash::hash(&item.content, &mut h);
                // Cached placements and glyph keys are in physical pixels.
                std::hash::Hash::hash(&scale.to_bits(), &mut h);
                std::hash::Hash::hash(&item.size.to_bits(), &mut h);
                std::hash::Hash::hash(&line_height.to_bits(), &mut h);
                std::hash::Hash::hash(&item.font.weight, &mut h);
                std::hash::Hash::hash(&item.font.family, &mut h);
                std::hash::Hasher::finish(&h)
            };
            // Shape once per distinct content; reuse across frames.
            let glyphs: Vec<RelGlyph> = {
                let text = match self.text.as_mut() {
                    Some(t) => t,
                    None => self.text_renderer(),
                };
                if !text.shapes.contains_key(&shape_key) {
                    let metrics = Metrics::new(item.size, line_height);
                    let mut attrs = Attrs::new().weight(Weight(item.font.weight));
                    if !item.font.family.is_empty() {
                        attrs = attrs.family(resolve_family(
                            &mut text.font_system,
                            &item.font.family,
                            item.font.weight,
                            item.font.italic,
                        ));
                    }
                    let mut buffer = TextBuffer::new(&mut text.font_system, metrics);
                    buffer.set_size(&mut text.font_system, None, None);
                    buffer.set_text(
                        &mut text.font_system,
                        &item.content,
                        attrs,
                        Shaping::Advanced,
                    );
                    buffer.shape_until_scroll(&mut text.font_system, false);
                    let mut shaped = Vec::new();
                    for line in buffer.layout_runs() {
                        for glyph in line.glyphs {
                            // Glyph origin relative to the item's (0,0):
                            // within-run spacing preserved, the item's
                            // absolute position re-applied per frame.
                            let physical = glyph.physical((0.0, line.line_y * scale), scale);
                            let placement = {
                                text.swash_cache
                                    .get_image(&mut text.font_system, physical.cache_key)
                                    .as_ref()
                                    .and_then(|img| {
                                        (img.placement.width > 0 && img.placement.height > 0)
                                            .then_some(img.placement)
                                    })
                            };
                            let Some(placement) = placement else { continue };
                            shaped.push(RelGlyph {
                                dx: physical.x as f32 + placement.left as f32,
                                dy: physical.y as f32 - placement.top as f32,
                                key: physical.cache_key,
                            });
                        }
                    }
                    if text.shapes.len() >= SHAPE_CACHE_CAP {
                        text.shapes.clear();
                    }
                    text.shapes.insert(shape_key, shaped);
                }
                text.shapes[&shape_key].clone()
            };
            let color = item.color;
            // Synthetic oblique: shear the glyph quads by tan(12°)
            // when the style asks for italic and no real italic face
            // was found (composes after the item's CSS transform).
            let xf = if item.font.italic {
                const SHEAR: f32 = 0.2126;
                let t = item.transform;
                [
                    t[0],
                    t[1],
                    t[0] * SHEAR + t[2],
                    t[1] * SHEAR + t[3],
                    t[4],
                    t[5],
                ]
            } else {
                item.transform
            };
            // Snap crisp (untransformed, unsheared) glyphs to whole
            // pixels. Fractional line/run positions sampled with
            // linear filtering are what makes individual lines look
            // blurred; subpixel rasterization can't help if the quad
            // itself is drawn at a half-pixel offset.
            let snap = xf == paint::TRANSFORM_IDENTITY;
            for g in glyphs {
                let mut pos = [item.x + g.dx / scale, item.y + g.dy / scale];
                if snap {
                    pos[0] = (pos[0] * scale).round() / scale;
                    pos[1] = (pos[1] * scale).round() / scale;
                }
                let mut inst = Instance::plain(pos, [0.0, 0.0], color).with_transform(xf);
                inst.filter_matrix = item.filter_matrix;
                inst.filter_translation = item.filter_translation;
                if let Some(c) = item_clip {
                    inst.clip = c;
                    inst._clip_on = 1.0;
                }
                draws.push((inst, g.key));
            }
        }
        // Wrap bitmaps in textures (cached) and resolve quad sizes.
        draws
            .into_iter()
            .filter_map(|(mut inst, key)| {
                let glyph = self.glyph(key)?;
                inst.size = [glyph.width as f32 / scale, glyph.height as f32 / scale];
                Some((inst, key))
            })
            .collect()
    }
}

impl PaintBackend for WgpuBackend {
    fn set_viewport(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        if (width, height) != (self.config.width, self.config.height) {
            self.backdrop = None;
        }
        self.reset_history();
        self.config.width = width;
        self.config.height = height;
        match &mut self.target {
            Target::Surface(surface) => surface.configure(&self.device, &self.config),
            Target::Headless {
                texture,
                width: w,
                height: h,
            } => {
                *texture = self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("headless-target"),
                    size: wgpu::Extent3d {
                        width: self.config.width,
                        height: self.config.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: self.config.format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &self.config.view_formats,
                });
                *w = self.config.width;
                *h = self.config.height;
            }
        }
    }

    fn present(&mut self, scene: &Scene) {
        // DrawOps look up their textures again during replay. Evict only
        // between frames, keeping the canvas and other live gradients.
        if let Some(renderer) = &mut self.gradients
            && renderer.cache.len() >= 256
        {
            let live: std::collections::HashSet<_> =
                scene.gradients.iter().map(gradient_key).collect();
            renderer.cache.retain(|key, _| live.contains(key));
        }

        // Register any new @font-face bytes shipped with the scene.
        if !scene.fonts.is_empty() {
            let text = self.text_renderer();
            for (alias, bytes) in &scene.fonts {
                let key = {
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    std::hash::Hash::hash(bytes, &mut h);
                    std::hash::Hasher::finish(&h)
                };
                if text.registered_fonts.insert(key) {
                    let ids = text
                        .font_system
                        .db_mut()
                        .load_font_source(fontdb::Source::Binary(std::sync::Arc::new(
                            bytes.as_ref().clone(),
                        )));
                    // The descriptor alias becomes a family of its
                    // own (clone of the real face).
                    for id in ids {
                        if let Some(info) = text.font_system.db().face(id).cloned() {
                            let mut aliased = info;
                            aliased
                                .families
                                .push((alias.clone(), fontdb::Language::English_UnitedStates));
                            text.font_system.db_mut().push_face_info(aliased);
                        }
                    }
                }
            }
        }
        self.queue.write_buffer(
            &self.uniform_buffer,
            0,
            bytemuck::bytes_of(&Uniforms {
                viewport: [
                    self.config.width as f32 / self.scale,
                    self.config.height as f32 / self.scale,
                ],
                _pad: [0.0; 2],
            }),
        );

        enum Frame {
            Surface(wgpu::SurfaceTexture),
            Headless,
        }
        let output_view = wgpu::TextureViewDescriptor {
            format: Some(self.config.format.remove_srgb_suffix()),
            ..Default::default()
        };
        let (view, frame) = match &self.target {
            Target::Surface(surface) => match surface.get_current_texture() {
                Ok(f) => {
                    let view = f.texture.create_view(&output_view);
                    (view, Frame::Surface(f))
                }
                Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                    surface.configure(&self.device, &self.config);
                    self.reset_history();
                    return;
                }
                Err(e) => panic!("surface error: {e}"),
            },
            Target::Headless { texture, .. } => {
                (texture.create_view(&output_view), Frame::Headless)
            }
        };

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        // Draw in the scene's GLOBAL paint order: CSS layering
        // interleaves rects, images, and text (a z-indexed box's
        // background covers text emitted before it). Runs of
        // consecutive same-kind items share a pipeline. All
        // instance data is built and written BEFORE the pass —
        // queue writes land before the encoder executes, so a
        // per-run write would be overwritten by the next run's.
        let mut rect_instances: Vec<Instance> = Vec::new();
        let mut textured_instances: Vec<Instance> = Vec::new();
        let mut ops = Vec::new();
        let mut groups = Vec::new();
        let mut max_depth = 0;
        let mut k = 0;
        while k < scene.order.len() {
            let kind = scene.order[k].0;
            let mut e = k + 1;
            while e < scene.order.len() && scene.order[e].0 == kind {
                e += 1;
            }
            let run = &scene.order[k..e];
            match kind {
                paint::ORDER_BLUR_START => {
                    for &(_, i) in run {
                        let offset = rect_instances.len();
                        let mask = &scene.rects[i as usize];
                        groups.push((offset, textured_instances.len(), mask));
                        if offset < MAX_INSTANCES as usize {
                            rect_instances.push(Instance::plain([0.; 2], [0.; 2], [0.; 4]));
                            ops.push(DrawOp::BeginBlur);
                            max_depth = max_depth.max(groups.len());
                        }
                    }
                }
                paint::ORDER_BLUR_END => {
                    for _ in run {
                        let Some((offset, first_texture, mask)) = groups.pop() else {
                            continue;
                        };
                        if offset >= MAX_INSTANCES as usize {
                            continue;
                        }
                        let items = rect_instances[offset + 1..]
                            .iter()
                            .chain(&textured_instances[first_texture..]);
                        rect_instances[offset] = blur_bounds(items, mask.blur, self.scale);
                        ops.push(DrawOp::EndBlur {
                            offset: offset as u32,
                            clip: mask.clip,
                        });
                    }
                }
                paint::ORDER_BACKDROP => {
                    for &(_, i) in run {
                        if rect_instances.len() >= MAX_INSTANCES as usize {
                            break;
                        }
                        let r = &scene.rects[i as usize];
                        let mut mask = Instance::plain([r.x, r.y], [r.width, r.height], r.color)
                            .with_transform(r.transform);
                        (mask.radius, mask.radius_y) =
                            fit_radii(r.radius, r.radius_y, r.width, r.height);
                        mask.blur = r.blur * self.scale;
                        ops.push(DrawOp::Backdrop {
                            offset: rect_instances.len() as u32,
                            clip: r.clip,
                        });
                        rect_instances.push(mask);
                    }
                }
                paint::ORDER_RECT => {
                    let start = rect_instances.len() as u32;
                    let mut idxs = Vec::with_capacity(run.len());
                    for &(_, i) in run {
                        if rect_instances.len() >= MAX_INSTANCES as usize {
                            break;
                        }
                        let r = &scene.rects[i as usize];
                        idxs.push(i);
                        let pad = if r.inset { 0. } else { 3. * r.blur };
                        let (radius, radius_y) =
                            fit_radii(r.radius, r.radius_y, r.width - pad, r.height - pad);
                        rect_instances.push(Instance {
                            pos: [r.x, r.y],
                            size: [r.width, r.height],
                            color: r.color,
                            border_width: r.border_widths.unwrap_or([r.border_width; 4]),
                            pattern: r.border_patterns.map(|pattern| match pattern {
                                paint::BorderPattern::Solid => 0.0,
                                paint::BorderPattern::Dashed => 1.0,
                                paint::BorderPattern::Dotted => 2.0,
                                paint::BorderPattern::Double => 3.0,
                                paint::BorderPattern::Groove => 4.0,
                                paint::BorderPattern::Ridge => 5.0,
                                paint::BorderPattern::Inset => 6.0,
                                paint::BorderPattern::Outset => 7.0,
                            }),
                            border_color: r.border_color,
                            radius,
                            xf0: [
                                r.transform[0],
                                r.transform[1],
                                r.transform[2],
                                r.transform[3],
                            ],
                            xf1: [r.transform[4], r.transform[5]],
                            radius_y,
                            blur: r.blur,
                            inset: if r.inset { 1.0 } else { 0.0 },
                            clip: r.clip.unwrap_or([0.0; 4]),
                            _clip_on: if r.clip.is_some() { 1.0 } else { 0.0 },
                            _pad2: [0.0; 3],
                            filter_matrix: r.filter_matrix,
                            filter_translation: r.filter_translation,
                        });
                    }
                    ops.push(DrawOp::Rects { start, rects: idxs });
                }
                paint::ORDER_IMAGE => {
                    for &(_, i) in run {
                        let img = &scene.images[i as usize];
                        if self.image(&img.bytes).is_none()
                            || textured_instances.len() >= MAX_INSTANCES as usize
                        {
                            continue;
                        }
                        let offset = textured_instances.len() as u32;
                        let mut inst = Instance::plain(
                            [img.x, img.y],
                            [img.width, img.height],
                            [1.0, 1.0, 1.0, img.opacity],
                        )
                        .with_transform(img.transform);
                        (inst.radius, inst.radius_y) =
                            fit_radii(img.radius, img.radius_y, img.width, img.height);
                        if let Some(tile) = img.tile {
                            inst.border_color[0] =
                                [tile.offset[0], tile.offset[1], tile.size[0], tile.size[1]];
                            inst.border_color[1][..2].copy_from_slice(&tile.stride);
                        }
                        inst.filter_matrix = img.filter_matrix;
                        inst.filter_translation = img.filter_translation;
                        textured_instances.push(inst);
                        ops.push(DrawOp::Image { offset, image: i });
                    }
                }
                paint::ORDER_GRADIENT => {
                    for &(_, i) in run {
                        let g = &scene.gradients[i as usize];
                        if self.gradient(g).is_none()
                            || textured_instances.len() >= MAX_INSTANCES as usize
                        {
                            continue;
                        }
                        let offset = textured_instances.len() as u32;
                        let mut inst = Instance::plain(
                            [g.x, g.y],
                            [g.width, g.height],
                            [1.0, 1.0, 1.0, g.opacity],
                        )
                        .with_transform(g.transform);
                        (inst.radius, inst.radius_y) =
                            fit_radii(g.radius, g.radius_y, g.width, g.height);
                        if let Some(tile) = g.tile {
                            inst.border_color[0] =
                                [tile.offset[0], tile.offset[1], tile.size[0], tile.size[1]];
                            inst.border_color[1][..2].copy_from_slice(&tile.stride);
                        }
                        inst.filter_matrix = g.filter_matrix;
                        inst.filter_translation = g.filter_translation;
                        textured_instances.push(inst);
                        ops.push(DrawOp::Gradient {
                            offset,
                            gradient: i,
                        });
                    }
                }
                paint::ORDER_TEXT => {
                    let items: Vec<&TextItem> =
                        run.iter().map(|&(_, i)| &scene.texts[i as usize]).collect();
                    let clips: Vec<Option<paint::Clip>> = items.iter().map(|t| t.clip).collect();
                    let glyphs = self.shape_texts(&items, &clips);
                    let start = textured_instances.len() as u32;
                    for (inst, ..) in &glyphs {
                        if textured_instances.len() >= MAX_INSTANCES as usize {
                            break;
                        }
                        textured_instances.push(*inst);
                    }
                    ops.push(DrawOp::Text { start, glyphs });
                }
                _ => {}
            }
            k = e;
        }
        let damage = self.history.as_mut().and_then(|history| {
            if rect_instances.len() >= MAX_INSTANCES as usize {
                *history = History::default();
                return None;
            }
            history.update(
                scene,
                &ops,
                &rect_instances,
                &textured_instances,
                self.scale,
                (self.config.width, self.config.height),
            )
        });
        #[cfg(test)]
        {
            self.damage = damage;
        }
        // Load preserves the rest of the attachment. An opaque white quad
        // inside the scissor restores the normal clear color before replay.
        let white = rect_instances.len() as u32;
        if damage.is_some() {
            rect_instances.push(Instance::plain(
                [-1., -1.],
                [
                    self.config.width as f32 / self.scale + 2.,
                    self.config.height as f32 / self.scale + 2.,
                ],
                [1.; 4],
            ));
        }
        if !rect_instances.is_empty() {
            self.queue.write_buffer(
                &self.rect_instance_buffer,
                0,
                bytemuck::cast_slice(&rect_instances),
            );
        }
        if !textured_instances.is_empty() {
            self.queue.write_buffer(
                &self.textured_instance_buffer,
                0,
                bytemuck::cast_slice(&textured_instances),
            );
        }

        // Swapchain contents are undefined on acquisition. Preserve our own
        // attachment and copy it to each new surface, even on unchanged frames.
        let preserve = self.history.is_some() && matches!(frame, Frame::Surface(_));
        #[cfg(test)]
        let preserve = preserve || self.simulate_surface;
        let needs_blur =
            max_depth > 0 || ops.iter().any(|op| matches!(op, DrawOp::Backdrop { .. }));
        if (preserve || needs_blur) && self.backdrop.is_none() {
            self.backdrop = Some(self.backdrop());
        }
        while self
            .backdrop
            .as_ref()
            .is_some_and(|b| b.layers.len() < max_depth)
        {
            let view = self.blur_target("filter-layer");
            let group = self.textured_bind_group(&view, &self.textured_layout());
            self.backdrop
                .as_mut()
                .unwrap()
                .layers
                .push(Layer { view, group });
        }
        let backdrop = self.backdrop.as_ref().filter(|_| preserve || needs_blur);
        let target = backdrop.map_or(&view, |b| &b.frame);
        let clear = wgpu::LoadOp::Clear(wgpu::Color::WHITE);
        if damage.is_none_or(|r| r.area() > 0) {
            let load = if damage.is_some() {
                wgpu::LoadOp::Load
            } else {
                clear
            };
            let mut pass = color_pass(&mut encoder, target, load);
            if let Some(Region(x, y, right, bottom)) = damage {
                pass.set_scissor_rect(x, y, right - x, bottom - y);
                pass.set_pipeline(&self.rect_pipeline);
                pass.set_bind_group(0, &self.rect_bind_group, &[]);
                pass.set_vertex_buffer(0, self.rect_instance_buffer.slice(..));
                pass.draw(0..6, white..white + 1);
            }
            let mut depth = 0;
            let transparent = wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
            for op in &ops {
                match op {
                    DrawOp::BeginBlur => {
                        drop(pass);
                        let layer = &backdrop.unwrap().layers[depth];
                        depth += 1;
                        pass = color_pass(&mut encoder, &layer.view, transparent);
                    }
                    DrawOp::EndBlur { offset, clip } | DrawOp::Backdrop { offset, clip } => {
                        let b = backdrop.unwrap();
                        let isolated = matches!(op, DrawOp::EndBlur { .. });
                        let source = if depth == 0 {
                            &b.frame_group
                        } else {
                            &b.layers[depth - 1].group
                        };
                        if isolated {
                            depth -= 1;
                        }
                        let destination = if depth == 0 {
                            target
                        } else {
                            &b.layers[depth - 1].view
                        };
                        drop(pass);
                        let mut horizontal = color_pass(&mut encoder, &b.scratch, transparent);
                        horizontal.set_pipeline(if isolated {
                            &b.group_horizontal
                        } else {
                            &b.horizontal
                        });
                        horizontal.set_bind_group(0, source, &[]);
                        horizontal.set_vertex_buffer(0, self.rect_instance_buffer.slice(..));
                        horizontal.draw(0..6, *offset..*offset + 1);
                        drop(horizontal);

                        pass = color_pass(&mut encoder, destination, wgpu::LoadOp::Load);
                        if apply_scissor(
                            &mut pass,
                            damage,
                            *clip,
                            self.scale,
                            self.config.width,
                            self.config.height,
                        ) {
                            pass.set_pipeline(if isolated {
                                &b.group_vertical
                            } else {
                                &b.vertical
                            });
                            pass.set_bind_group(0, &b.scratch_group, &[]);
                            pass.set_vertex_buffer(0, self.rect_instance_buffer.slice(..));
                            pass.draw(0..6, *offset..*offset + 1);
                        }
                    }
                    DrawOp::Rects { start, rects } => {
                        if rects.is_empty() {
                            continue;
                        }
                        pass.set_pipeline(&self.rect_pipeline);
                        pass.set_bind_group(0, &self.rect_bind_group, &[]);
                        pass.set_vertex_buffer(0, self.rect_instance_buffer.slice(..));
                        // Clip groups: consecutive equal clips draw
                        // together (scissor is per-draw).
                        let mut i = 0;
                        while i < rects.len() {
                            let clip = scene.rects[rects[i] as usize].clip;
                            let mut j = i + 1;
                            while j < rects.len() && scene.rects[rects[j] as usize].clip == clip {
                                j += 1;
                            }
                            if apply_scissor(
                                &mut pass,
                                damage,
                                clip,
                                self.scale,
                                self.config.width,
                                self.config.height,
                            ) {
                                pass.draw(0..6, start + i as u32..start + j as u32);
                            }
                            i = j;
                        }
                    }
                    DrawOp::Image { offset, image } => {
                        let img = &scene.images[*image as usize];
                        let images = self.images.as_ref().unwrap();
                        let Some(entry) = self.lookup_image(images, img) else {
                            continue;
                        };
                        if !apply_scissor(
                            &mut pass,
                            damage,
                            img.clip,
                            self.scale,
                            self.config.width,
                            self.config.height,
                        ) {
                            continue;
                        }
                        pass.set_pipeline(&images.pipeline);
                        pass.set_bind_group(0, &entry.bind_group, &[]);
                        let byte_offset =
                            (*offset as usize * std::mem::size_of::<Instance>()) as u64;
                        pass.set_vertex_buffer(
                            0,
                            self.textured_instance_buffer.slice(byte_offset..),
                        );
                        pass.draw(0..6, 0..1);
                    }
                    DrawOp::Gradient { offset, gradient } => {
                        let g = &scene.gradients[*gradient as usize];
                        let gradients = self.gradients.as_ref().unwrap();
                        let Some(entry) = gradients
                            .cache
                            .get(&gradient_key(g))
                            .and_then(|e| e.as_ref())
                        else {
                            continue;
                        };
                        if !apply_scissor(
                            &mut pass,
                            damage,
                            g.clip,
                            self.scale,
                            self.config.width,
                            self.config.height,
                        ) {
                            continue;
                        }
                        pass.set_pipeline(&gradients.pipeline);
                        pass.set_bind_group(0, &entry.bind_group, &[]);
                        let byte_offset =
                            (*offset as usize * std::mem::size_of::<Instance>()) as u64;
                        pass.set_vertex_buffer(
                            0,
                            self.textured_instance_buffer.slice(byte_offset..),
                        );
                        pass.draw(0..6, 0..1);
                    }
                    DrawOp::Text { start, glyphs } => {
                        if glyphs.is_empty() {
                            continue;
                        }
                        let Some(text) = &self.text else { continue };
                        pass.set_pipeline(&text.pipeline);
                        for (j, (inst, key)) in glyphs.iter().enumerate() {
                            let Some(entry) = &text.glyphs[key] else {
                                continue;
                            };
                            if !apply_scissor(
                                &mut pass,
                                damage,
                                if inst._clip_on > 0.5 {
                                    Some(inst.clip)
                                } else {
                                    None
                                },
                                self.scale,
                                self.config.width,
                                self.config.height,
                            ) {
                                continue;
                            }
                            pass.set_bind_group(0, &entry.bind_group, &[]);
                            let byte_offset =
                                ((*start as usize + j) * std::mem::size_of::<Instance>()) as u64;
                            pass.set_vertex_buffer(
                                0,
                                self.textured_instance_buffer.slice(byte_offset..),
                            );
                            pass.draw(0..6, 0..1);
                        }
                    }
                }
            }
        }
        if let Some(b) = backdrop {
            let mut pass = color_pass(&mut encoder, &view, clear);
            pass.set_pipeline(&b.copy);
            pass.set_bind_group(0, &b.frame_group, &[]);
            pass.set_vertex_buffer(0, self.rect_instance_buffer.slice(..));
            pass.draw(0..6, 0..1);
        }
        self.queue.submit([encoder.finish()]);
        if let Frame::Surface(f) = frame {
            f.present();
        }
    }
}

/// Resolve a CSS font-family stack to the first family the fontdb
/// actually has (generic families map directly). Same logic as the
/// layout shaper's resolver, duplicated over its own FontSystem.
fn resolve_family<'a>(
    fs: &mut FontSystem,
    stack: &'a str,
    weight: u16,
    italic: bool,
) -> Family<'a> {
    for part in stack.split(',') {
        let name = part.trim().trim_matches(|c| c == '"' || c == '\'');
        if name.is_empty() {
            continue;
        }
        let generic = match name.to_ascii_lowercase().as_str() {
            "serif" => Some(Family::Serif),
            "sans-serif" | "system-ui" => Some(Family::SansSerif),
            "monospace" => Some(Family::Monospace),
            "cursive" => Some(Family::Cursive),
            "fantasy" => Some(Family::Fantasy),
            _ => None,
        };
        if let Some(g) = generic {
            return g;
        }
        // Registered @font-face aliases, most specific first.
        for alias in [
            format!("ff-{name}-w{weight}-i{}", italic as u8),
            format!("ff-{name}-w400-i{}", italic as u8),
            format!("ff-{name}-w{weight}-i0"),
            format!("ff-{name}-w400-i0"),
        ] {
            let has = fs
                .db()
                .faces()
                .any(|f| f.families.iter().any(|(fam, _)| fam == &alias));
            if has {
                return Family::Name(leak_once(alias));
            }
        }
        let found = fs.db().faces().any(|f| {
            f.families
                .iter()
                .any(|(fam, _)| fam.eq_ignore_ascii_case(name))
        });
        if found {
            return Family::Name(name);
        }
    }
    Family::SansSerif
}

/// Intern a string for cosmic's borrowed `Family::Name` (one leak
/// per unique alias name, a bounded set).
fn leak_once(s: String) -> &'static str {
    use std::cell::RefCell;
    use std::collections::HashSet;
    thread_local! {
        static LEAKED: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new());
    }
    LEAKED.with(|l| {
        let mut l = l.borrow_mut();
        if let Some(&existing) = l.get(s.as_str()) {
            return existing;
        }
        let leaked: &'static str = Box::leak(s.into_boxed_str());
        l.insert(leaked);
        leaked
    })
}

/// Set the scissor for a clip rect (physical pixels via `scale`),
/// intersected with the render target — wgpu validates that scissor
/// rects are contained in it. Returns false when the clip lies
/// entirely outside the target: the draw must be skipped (clamping
/// to a 1×1 corner would both fail validation and leak pixels).
fn apply_scissor(
    pass: &mut wgpu::RenderPass<'_>,
    damage: Option<Region>,
    clip: Option<paint::Clip>,
    scale: f32,
    surface_w: u32,
    surface_h: u32,
) -> bool {
    let Region(mut left, mut top, mut right, mut bottom) =
        damage.unwrap_or(Region(0, 0, surface_w, surface_h));
    if let Some([x, y, w, h]) = clip {
        left = left.max((x * scale) as u32);
        top = top.max((y * scale) as u32);
        right = right.min(((x + w) * scale) as u32);
        bottom = bottom.min(((y + h) * scale) as u32);
    }
    if left >= right || top >= bottom {
        return false;
    }
    pass.set_scissor_rect(left, top, right - left, bottom - top);
    true
}

impl WgpuBackend {
    /// Cache lookup for a scene image's decoded texture.
    fn lookup_image<'a>(
        &self,
        images: &'a ImageRenderer,
        img: &paint::ImageItem,
    ) -> Option<&'a ImageTexture> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        img.bytes.hash(&mut hasher);
        images.cache.get(&hasher.finish())?.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use paint::{RectItem, color_u8};

    #[test]
    fn css_colors_survive_both_surface_encodings() {
        let mut scene = Scene::new();
        scene.push_rect(RectItem::filled(
            0.,
            0.,
            16.,
            8.,
            color_u8(32, 128, 224, 255),
        ));
        scene.push_rect(RectItem::filled(8., 0., 8., 8., color_u8(224, 64, 32, 128)));

        for format in [
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        ] {
            let mut backend = WgpuBackend::headless_with_format(16, 8, format);
            backend.present(&scene);
            let pixels = backend.read_pixels();
            let pixel = |x: usize| &pixels[(64 + x) * 4..(65 + x) * 4];
            assert_eq!(pixel(4), [32, 128, 224, 255], "{format:?}");
            // Source-over in encoded sRGB, allowing one byte for blend rounding.
            for (&actual, expected) in pixel(12).iter().zip([128, 96, 128, 255]) {
                assert!(actual.abs_diff(expected) <= 1, "{format:?} {:?}", pixel(12));
            }
        }
    }
}
