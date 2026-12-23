//! Convert straight sRGB stops to the interpolation space before premultiplication.
use paint::Interpolation;

pub fn decode(rgb: [f32; 3], space: Interpolation) -> [f32; 3] {
    if space == Interpolation::Srgb {
        return rgb;
    }
    let [r, g, b] = rgb.map(|v| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    if space == Interpolation::Linear {
        return [r, g, b];
    }
    let l = (0.41222147 * r + 0.53633255 * g + 0.051445995 * b).cbrt();
    let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
    let s = (0.08830246 * r + 0.28171885 * g + 0.6299787 * b).cbrt();
    [
        0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
        1.9779985 * l - 2.4285922 * m + 0.4505937 * s,
        0.025904037 * l + 0.78277177 * m - 0.80867577 * s,
    ]
}
pub fn encode(rgb: [f32; 3], space: Interpolation) -> [f32; 3] {
    let linear = if space == Interpolation::Oklab {
        let [light, a, b] = rgb;
        let l = (light + 0.39633778 * a + 0.21580376 * b).powi(3);
        let m = (light - 0.105561346 * a - 0.06385417 * b).powi(3);
        let s = (light - 0.08948418 * a - 1.2914855 * b).powi(3);
        [
            4.0767417 * l - 3.3077116 * m + 0.23096994 * s,
            -1.268438 * l + 2.6097574 * m - 0.3413194 * s,
            -0.0041960863 * l - 0.7034186 * m + 1.7076147 * s,
        ]
    } else {
        rgb
    };
    linear.map(|v| {
        if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * v.powf(1. / 2.4) - 0.055
        }
    })
}
