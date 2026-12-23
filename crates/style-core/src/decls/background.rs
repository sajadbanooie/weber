//! Background lists, shorthand and gradient syntax.
use super::{
    parse_angle_deg, parse_gradient_center, parse_gradient_direction, parse_length, split_commas,
    split_top_level, strip_function,
};
use crate::values::*;

pub fn parse_gradient(value: &str) -> Option<Gradient> {
    let v = value.trim().to_ascii_lowercase();
    let base = v.strip_prefix("repeating-").unwrap_or(&v);
    let conic = base.starts_with("conic-");
    let radial = base.starts_with("radial-");
    let body = strip_function(
        base,
        if conic {
            "conic-gradient"
        } else if radial {
            "radial-gradient"
        } else {
            "linear-gradient"
        },
    )?;
    let args = split_commas(body);
    let mut words = split_top_level(args[0]);
    let mut start = 0;
    let mut interpolation = Interpolation::Srgb;
    if let Some(i) = words.iter().position(|w| w == "in") {
        interpolation = match words.get(i + 1)?.as_str() {
            "srgb" => Interpolation::Srgb,
            "srgb-linear" => Interpolation::Linear,
            "oklab" => Interpolation::Oklab,
            _ => return None,
        };
        words.drain(i..i + 2);
        start = 1;
    }
    let prelude = words.join(" ");
    let center = parse_gradient_center(&prelude).unwrap_or([0.5; 2]);
    let kind = if conic {
        let mut angle_deg = 0.;
        if let Some(a) = prelude.strip_prefix("from ") {
            angle_deg = parse_angle_deg(a.split_whitespace().next()?)?;
            start = 1
        }
        if prelude.starts_with("at ") {
            start = 1
        }
        GradientKind::Conic { center, angle_deg }
    } else if radial {
        if matches!(
            prelude.split_whitespace().next(),
            Some(
                "at" | "circle"
                    | "ellipse"
                    | "closest-side"
                    | "closest-corner"
                    | "farthest-side"
                    | "farthest-corner"
                    | "contain"
                    | "cover"
            )
        ) {
            start = 1
        }
        if prelude.starts_with("circle") {
            GradientKind::Radial { center }
        } else {
            GradientKind::Ellipse { center }
        }
    } else if let Some(k) = parse_gradient_direction(&prelude) {
        start = 1;
        k
    } else {
        GradientKind::Linear { angle_deg: 180. }
    };
    if args.len() < start + 2 {
        return None;
    }
    let mut stops = Vec::new();
    for arg in &args[start..] {
        let tokens = split_top_level(arg);
        let color = Color::parse(tokens.first()?)?;
        if tokens.len() > 3 {
            return None;
        }
        if tokens.len() == 1 {
            stops.push(GradientStop {
                color,
                offset: 0.,
                px: 0.,
                implicit: true,
            });
        }
        for pos in &tokens[1..] {
            let (offset, px) = if let Some(p) = pos.strip_suffix('%') {
                (p.parse::<f32>().ok()? / 100., 0.)
            } else if conic {
                (parse_angle_deg(pos)? / 360., 0.)
            } else if pos == "0" {
                (0., 0.)
            } else {
                (0., pos.strip_suffix("px")?.parse().ok()?)
            };
            stops.push(GradientStop {
                color,
                offset,
                px,
                implicit: false,
            });
        }
    }
    let last = stops.last_mut()?;
    if last.implicit {
        last.offset = 1.;
    }
    let mut g = Gradient {
        kind,
        stops,
        repeating: base != v,
        interpolation,
    };
    if g.stops.iter().all(|s| s.px == 0.) {
        let offsets = g.offsets(1.);
        for (s, o) in g.stops.iter_mut().zip(offsets) {
            s.offset = o;
        }
    }
    Some(g)
}

fn image(s: &str) -> Option<BackgroundImage> {
    if s.eq_ignore_ascii_case("none") {
        Some(BackgroundImage::None)
    } else if let Some(url) = strip_function(s, "url") {
        Some(BackgroundImage::Url(url.trim_matches(['\'', '"']).into()))
    } else {
        parse_gradient(s).map(BackgroundImage::Gradient)
    }
}
fn length(s: &str) -> Option<Length> {
    let l = parse_length(s);
    (!matches!(l, Length::Auto) || s == "auto").then_some(l)
}
fn position(s: &str) -> Option<[(bool, Length); 2]> {
    let mut t = split_top_level(s);
    let mut out = [(false, Length::Percent(50.)), (false, Length::Percent(50.))];
    if !(1..=4).contains(&t.len()) {
        return None;
    }
    if t.len() == 1 {
        t.push("center".into())
    }
    if t.len() == 2
        && (matches!(t[0].as_str(), "top" | "bottom") || matches!(t[1].as_str(), "left" | "right"))
    {
        t.swap(0, 1)
    }
    let mut i = 0;
    for axis in 0..2 {
        let w = t.get(i)?.as_str();
        i += 1;
        let a = match w {
            "left" | "right" => 0,
            "top" | "bottom" => 1,
            _ => axis,
        };
        if w == "center" {
            continue;
        }
        let end = matches!(w, "right" | "bottom");
        let offset = if matches!(w, "left" | "right" | "top" | "bottom") {
            if t.len() > 2
                && let Some(l) = t.get(i).and_then(|v| length(v))
            {
                i += 1;
                l
            } else {
                Length::Px(0.)
            }
        } else {
            length(w)?
        };
        out[a] = (end, offset);
    }
    (i == t.len()).then_some(out)
}
fn size(s: &str) -> Option<BackgroundSize> {
    Some(match s {
        "cover" => BackgroundSize::Cover,
        "contain" => BackgroundSize::Contain,
        _ => {
            let t = split_top_level(s);
            if t.len() > 2 {
                return None;
            }
            BackgroundSize::Explicit([
                length(t.first()?)?,
                length(t.get(1).map_or("auto", String::as_str))?,
            ])
        }
    })
}
fn repeat(s: &str) -> Option<[Repeat; 2]> {
    use Repeat::{NoRepeat, Round, Space};
    let one = |v| match v {
        "repeat" => Some(Repeat::Repeat),
        "no-repeat" => Some(NoRepeat),
        "space" => Some(Space),
        "round" => Some(Round),
        _ => None,
    };
    let t: Vec<_> = s.split_whitespace().collect();
    Some(match t.as_slice() {
        ["repeat-x"] => [Repeat::Repeat, NoRepeat],
        ["repeat-y"] => [NoRepeat, Repeat::Repeat],
        [x] => [one(*x)?; 2],
        [x, y] => [one(*x)?, one(*y)?],
        _ => return None,
    })
}
fn area(s: &str) -> Option<BackgroundBox> {
    match s {
        "border-box" => Some(BackgroundBox::Border),
        "padding-box" => Some(BackgroundBox::Padding),
        "content-box" => Some(BackgroundBox::Content),
        _ => None,
    }
}
fn attachment(s: &str) -> Option<Attachment> {
    match s {
        "scroll" => Some(Attachment::Scroll),
        "local" => Some(Attachment::Local),
        "fixed" => Some(Attachment::Fixed),
        _ => None,
    }
}

fn shorthand(value: &str) -> Option<(Backgrounds, Color)> {
    let mut bg = Backgrounds::default();
    let mut color = None;
    let layers = split_commas(value);
    for (i, layer) in layers.iter().enumerate() {
        let mut depth = 0;
        let mut input = String::new();
        for c in layer.chars() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            if depth == 0 && c == '/' {
                input.push_str(" / ")
            } else {
                input.push(c)
            }
        }
        let (mut img, mut attach) = (None, None);
        let (mut pos, mut sz, mut rep, mut boxes) = (vec![], vec![], vec![], vec![]);
        let mut slash = false;
        for token in split_top_level(&input) {
            if let Some(v) = image(&token) {
                if img.replace(v).is_some() {
                    return None;
                }
                continue;
            }
            let w = token.to_ascii_lowercase();
            if w == "/" {
                if slash || pos.is_empty() {
                    return None;
                }
                slash = true
            } else if let Some(v) = area(&w) {
                boxes.push(v)
            } else if let Some(v) = attachment(&w) {
                if attach.replace(v).is_some() {
                    return None;
                }
            } else if repeat(&w).is_some() {
                rep.push(w)
            } else if let Some(v) = Color::parse(&w) {
                if i + 1 != layers.len() || color.replace(v).is_some() {
                    return None;
                }
            } else if slash {
                sz.push(w)
            } else {
                pos.push(w)
            }
        }
        if boxes.len() > 2 || (slash && sz.is_empty()) || layer.is_empty() {
            return None;
        }
        bg.images.push(img.unwrap_or(BackgroundImage::None));
        bg.attachments.push(attach.unwrap_or(Attachment::Scroll));
        bg.origins
            .push(boxes.first().copied().unwrap_or(BackgroundBox::Padding));
        bg.clips
            .push(boxes.last().copied().unwrap_or(BackgroundBox::Border));
        let xy = if pos.is_empty() {
            position("0 0")?
        } else {
            position(&pos.join(" "))?
        };
        for (axis, value) in bg.positions.iter_mut().zip(xy) {
            axis.push(value);
        }
        bg.sizes.push(if sz.is_empty() {
            size("auto")?
        } else {
            size(&sz.join(" "))?
        });
        bg.repeats.push(if rep.is_empty() {
            [Repeat::Repeat; 2]
        } else {
            repeat(&rep.join(" "))?
        });
    }
    Some((bg, color.unwrap_or(Color::TRANSPARENT)))
}

pub(super) fn apply(st: &mut ComputedStyle, name: &str, v: &str) -> Option<()> {
    if name == "background"
        && let Some(color) = Color::parse(v)
    {
        st.background = color;
        st.backgrounds = Backgrounds::default();
        st.background_image = None;
        return Some(());
    }
    let bg = &mut st.backgrounds;
    let lower = v.to_ascii_lowercase();
    let list = split_commas(&lower);
    match name {
        "background" => {
            let (layers, c) = shorthand(v)?;
            *bg = layers;
            st.background = c;
        }
        "background-image" => {
            bg.images = split_commas(v)
                .into_iter()
                .map(image)
                .collect::<Option<_>>()?
        }
        "background-position" => {
            let pairs = list.into_iter().map(position).collect::<Option<Vec<_>>>()?;
            let (x, y) = pairs.into_iter().map(|[x, y]| (x, y)).unzip();
            bg.positions = [x, y];
        }
        "background-position-x" | "background-position-y" => {
            let axis = usize::from(name.ends_with('y'));
            bg.positions[axis] = list
                .into_iter()
                .map(|s| {
                    let mut words = s.split_whitespace();
                    let first = words.next()?;
                    let end = matches!(first, "right" | "bottom");
                    let l = match first {
                        "center" => Length::Percent(50.),
                        "left" | "right" | "top" | "bottom" => length(words.next().unwrap_or("0"))?,
                        _ => length(s)?,
                    };
                    Some((end, l))
                })
                .collect::<Option<_>>()?;
        }
        "background-size" => bg.sizes = list.into_iter().map(size).collect::<Option<_>>()?,
        "background-repeat" => bg.repeats = list.into_iter().map(repeat).collect::<Option<_>>()?,
        "background-origin" => bg.origins = list.into_iter().map(area).collect::<Option<_>>()?,
        "background-clip" => bg.clips = list.into_iter().map(area).collect::<Option<_>>()?,
        "background-attachment" => {
            bg.attachments = list.into_iter().map(attachment).collect::<Option<_>>()?
        }
        _ => return None,
    }
    if matches!(name, "background" | "background-image") {
        st.background_image = match bg.images.first() {
            Some(BackgroundImage::Gradient(g)) => Some(g.clone()),
            _ => None,
        };
    }
    Some(())
}
