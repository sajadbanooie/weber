//! CSS gradient parsing (`linear-gradient`, `radial-gradient`).

use style_core::{ComputedStyle, GradientKind, apply_declarations};

fn parse(name: &str, value: &str) -> Option<style_core::Gradient> {
    let mut st = ComputedStyle::default();
    apply_declarations(&mut st, &[(name.to_string(), value.to_string())]);
    st.background_image
}

#[test]
fn linear_gradient_angle_and_stops() {
    let g = parse(
        "background-image",
        "linear-gradient(45deg, red, blue 50%, #00ff00)",
    )
    .unwrap();
    assert_eq!(g.kind, GradientKind::Linear { angle_deg: 45.0 });
    assert_eq!(g.stops.len(), 3);
    assert_eq!(g.stops[0].offset, 0.0);
    assert_eq!(g.stops[1].offset, 0.5);
    assert_eq!(g.stops[2].offset, 1.0);
    assert_eq!(g.stops[0].color.r, 255);
    assert_eq!(g.stops[1].color.b, 255);
    assert_eq!(g.stops[2].color.g, 255);
}

#[test]
fn linear_gradient_direction_keywords_and_default() {
    assert_eq!(
        parse("background-image", "linear-gradient(to right, red, blue)")
            .unwrap()
            .kind,
        GradientKind::Linear { angle_deg: 90.0 }
    );
    assert_eq!(
        parse(
            "background-image",
            "linear-gradient(to top left, red, blue)"
        )
        .unwrap()
        .kind,
        GradientKind::Corner {
            right: false,
            bottom: false
        }
    );
    // Default: `to bottom` (180deg).
    assert_eq!(
        parse("background-image", "linear-gradient(red, blue)")
            .unwrap()
            .kind,
        GradientKind::Linear { angle_deg: 180.0 }
    );
    // No explicit stop positions: evenly spaced.
    let g = parse("background-image", "linear-gradient(red, green, blue)").unwrap();
    assert_eq!(g.stops[1].offset, 0.5);
}

#[test]
fn angle_units_turn_rad_grad() {
    assert_eq!(
        parse("background-image", "linear-gradient(0.25turn, red, blue)")
            .unwrap()
            .kind,
        GradientKind::Linear { angle_deg: 90.0 }
    );
    let GradientKind::Linear { angle_deg } =
        parse("background-image", "linear-gradient(1rad, red, blue)")
            .unwrap()
            .kind
    else {
        panic!()
    };
    assert!((angle_deg - 57.295_779_5).abs() < 1e-4);
    assert_eq!(
        parse("background-image", "linear-gradient(100grad, red, blue)")
            .unwrap()
            .kind,
        GradientKind::Linear { angle_deg: 90.0 }
    );
}

#[test]
fn radial_gradient_center() {
    let g = parse(
        "background-image",
        "radial-gradient(circle at 25% 75%, white, black)",
    )
    .unwrap();
    assert_eq!(
        g.kind,
        GradientKind::Radial {
            center: [0.25, 0.75]
        }
    );
    assert_eq!(g.stops.len(), 2);
    // Default center 50% 50%.
    let g2 = parse("background-image", "radial-gradient(circle, white, black)").unwrap();
    assert_eq!(g2.kind, GradientKind::Radial { center: [0.5, 0.5] });
}

#[test]
fn background_shorthand_gradient() {
    let g = parse("background", "linear-gradient(to bottom, red, blue)").unwrap();
    assert_eq!(g.kind, GradientKind::Linear { angle_deg: 180.0 });
}

#[test]
fn rgb_color_stops_with_commas() {
    let g = parse(
        "background-image",
        "linear-gradient(rgb(255, 0, 0) 0%, rgba(0, 0, 255, 0.5) 100%)",
    )
    .unwrap();
    assert_eq!(g.stops.len(), 2);
    assert_eq!(g.stops[0].color.r, 255);
    assert_eq!(g.stops[1].color.a, 128);
    assert_eq!(g.stops[1].color.b, 255);
}

#[test]
fn none_and_invalid_clear_image() {
    assert!(parse("background-image", "none").is_none());
    assert!(parse("background-image", "url(foo.png)").is_none());
    // A plain color is not a gradient.
    assert!(parse("background-image", "red").is_none());
}

#[test]
fn filter_and_backdrop_filter_parse_blur() {
    let mut style = style_core::ComputedStyle::default();
    style_core::apply_declarations(
        &mut style,
        &[
            ("filter".into(), "blur(8px)".into()),
            ("backdrop-filter".into(), "blur(4px)".into()),
        ],
    );
    assert_eq!(style.filter, vec![style_core::Filter::Blur(8.0)]);
    assert_eq!(style.backdrop_filter, vec![style_core::Filter::Blur(4.0)]);

    // `none` clears; `em` resolves against font-size.
    style.font_size = 16.0;
    style_core::apply_declarations(
        &mut style,
        &[
            ("filter".into(), "none".into()),
            ("backdrop-filter".into(), "blur(0.5em)".into()),
        ],
    );
    assert!(style.filter.is_empty());
    assert_eq!(style.backdrop_filter, vec![style_core::Filter::Blur(8.0)]);
}

#[test]
fn filter_functions_parse() {
    let mut style = style_core::ComputedStyle::default();
    style_core::apply_declarations(
        &mut style,
        &[
            ("filter".into(), "brightness(150%) contrast(0.5) grayscale(1) hue-rotate(90deg) invert(25%) opacity(0.3) saturate(2) sepia(100%)".into()),
        ],
    );
    assert_eq!(
        style.filter,
        vec![
            style_core::Filter::Brightness(1.5),
            style_core::Filter::Contrast(0.5),
            style_core::Filter::Grayscale(1.0),
            style_core::Filter::HueRotate(90.0),
            style_core::Filter::Invert(0.25),
            style_core::Filter::Opacity(0.3),
            style_core::Filter::Saturate(2.0),
            style_core::Filter::Sepia(1.0),
        ]
    );
}

#[test]
fn mixed_stops_are_fixed_up_after_sizing() {
    let gradient = parse(
        "background-image",
        "repeating-radial-gradient(circle, red 10px 20px, white, blue 60%)",
    )
    .unwrap();
    assert!(gradient.repeating);
    let offsets = gradient.offsets(100.);
    for (actual, expected) in offsets.iter().zip([0.1, 0.2, 0.4, 0.6]) {
        assert!((actual - expected).abs() < 1e-6);
    }
    assert_eq!(gradient.offsets(20.), vec![0.5, 1., 1., 1.]);
}

#[test]
fn shorthand_preserves_url_case_and_resets_lists() {
    use style_core::values::{Attachment, BackgroundBox, BackgroundImage, Repeat};
    let mut st = ComputedStyle::default();
    apply_declarations(&mut st,&[("background".into(),"url('Logo.png') right 5px bottom 7px / contain space round fixed content-box padding-box, repeating-conic-gradient(red 0 45deg, blue 45deg 90deg) green".into())]);
    assert_eq!(
        st.backgrounds.images[0],
        BackgroundImage::Url("Logo.png".into())
    );
    assert_eq!(st.backgrounds.origins[0], BackgroundBox::Content);
    assert_eq!(st.backgrounds.clips[0], BackgroundBox::Padding);
    assert_eq!(st.backgrounds.repeats[0], [Repeat::Space, Repeat::Round]);
    assert_eq!(st.backgrounds.attachments[0], Attachment::Fixed);
    assert_eq!(
        st.backgrounds.positions[1][0],
        (true, style_core::Length::Px(7.))
    );
    assert!(matches!(&st.backgrounds.images[1],BackgroundImage::Gradient(g) if g.repeating));
    apply_declarations(&mut st, &[("background".into(), "red".into())]);
    assert!(!st.has_image());
    assert!(st.backgrounds.attachments.is_empty());
}

#[test]
fn srgb_color_mix_normalizes_weights_and_preserves_alpha() {
    use style_core::Color;
    assert_eq!(
        Color::parse("color-mix(in srgb, rgb(255, 0, 0), blue)"),
        Some(Color::rgb(128, 0, 128))
    );
    assert_eq!(
        Color::parse("color-mix(in srgb, red 75%, blue 75%)"),
        Some(Color::rgb(128, 0, 128))
    );
    assert_eq!(
        Color::parse("color-mix(in srgb, red 25%, blue 25%)"),
        Some(Color {
            r: 128,
            g: 0,
            b: 128,
            a: 128
        })
    );
    assert_eq!(Color::parse("color-mix(in srgb, red 0%, blue 0%)"), None);
    assert_eq!(Color::parse("color-mix(in srgb, red 110%, blue)"), None);
}
