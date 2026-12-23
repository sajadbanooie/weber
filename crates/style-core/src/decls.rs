//! Declaration parsing and application, shared by the style engines:
//! `apply_declarations` maps `name: value` pairs onto
//! [`ComputedStyle`], `parse_declarations` splits a declaration block
//! (inline styles, `::slotted` payloads), and the rest are the value
//! parsers they share. Also home to the compound-selector matching
//! helpers (`matches_compound`) used for `::slotted(...)` matching.

use dom::{Document, NodeId};

use crate::{
    AnimationDirection, AnimationSpec, Color, ComputedStyle, Display, Length, Sides, StyleState, TimingFn,
    TransitionSpec,
};

/// Parse a whitespace-separated 1–4 value box shorthand into sides.
fn parse_sides(value: &str) -> Sides<Length> {
    let parts: Vec<Length> = split_top_level(value)
        .iter()
        .map(|t| parse_length(t))
        .collect();
    match parts.as_slice() {
        [a] => Sides::new(a.clone()),
        [v, h] => Sides {
            top: v.clone(),
            right: h.clone(),
            bottom: v.clone(),
            left: h.clone(),
        },
        [t, h, b] => Sides {
            top: t.clone(),
            right: h.clone(),
            bottom: b.clone(),
            left: h.clone(),
        },
        [t, r, b, l] => Sides {
            top: t.clone(),
            right: r.clone(),
            bottom: b.clone(),
            left: l.clone(),
        },
        _ => Sides::new(Length::ZERO),
    }
}

/// Layout currently uses horizontal, left-to-right writing throughout.
fn physical_property(name: &str) -> &str {
    match name {
        "block-size" => "height",
        "border-block-end" => "border-bottom",
        "border-block-end-color" => "border-bottom-color",
        "border-block-end-style" => "border-bottom-style",
        "border-block-end-width" => "border-bottom-width",
        "border-block-start" => "border-top",
        "border-block-start-color" => "border-top-color",
        "border-block-start-style" => "border-top-style",
        "border-block-start-width" => "border-top-width",
        "border-end-end-radius" => "border-bottom-right-radius",
        "border-end-start-radius" => "border-bottom-left-radius",
        "border-inline-end" => "border-right",
        "border-inline-end-color" => "border-right-color",
        "border-inline-end-style" => "border-right-style",
        "border-inline-end-width" => "border-right-width",
        "border-inline-start" => "border-left",
        "border-inline-start-color" => "border-left-color",
        "border-inline-start-style" => "border-left-style",
        "border-inline-start-width" => "border-left-width",
        "border-start-end-radius" => "border-top-right-radius",
        "border-start-start-radius" => "border-top-left-radius",
        "inline-size" => "width",
        "inset-block-end" => "bottom",
        "inset-block-start" => "top",
        "inset-inline-end" => "right",
        "inset-inline-start" => "left",
        "margin-block-end" => "margin-bottom",
        "margin-block-start" => "margin-top",
        "margin-inline-end" => "margin-right",
        "margin-inline-start" => "margin-left",
        "max-block-size" => "max-height",
        "max-inline-size" => "max-width",
        "min-block-size" => "min-height",
        "min-inline-size" => "min-width",
        "overflow-block" => "overflow-y",
        "overflow-inline" => "overflow-x",
        "padding-block-end" => "padding-bottom",
        "padding-block-start" => "padding-top",
        "padding-inline-end" => "padding-right",
        "padding-inline-start" => "padding-left",
        _ => name,
    }
}

// Inline styles and scoped declaration lists bypass Stylo shorthand expansion.
fn logical_pair(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "border-block" => ("border-top", "border-bottom"),
        "border-block-color" => ("border-top-color", "border-bottom-color"),
        "border-block-style" => ("border-top-style", "border-bottom-style"),
        "border-block-width" => ("border-top-width", "border-bottom-width"),
        "border-inline" => ("border-left", "border-right"),
        "border-inline-color" => ("border-left-color", "border-right-color"),
        "border-inline-style" => ("border-left-style", "border-right-style"),
        "border-inline-width" => ("border-left-width", "border-right-width"),
        "inset-block" => ("top", "bottom"),
        "inset-inline" => ("left", "right"),
        "margin-block" => ("margin-top", "margin-bottom"),
        "margin-inline" => ("margin-left", "margin-right"),
        "padding-block" => ("padding-top", "padding-bottom"),
        "padding-inline" => ("padding-left", "padding-right"),
        _ => return None,
    })
}

/// Apply `decl: value` pairs onto a computed style — the engines'
/// shared value layer.
pub fn apply_declarations(style: &mut ComputedStyle, decls: &[(String, String)]) {
    for (name, value) in decls {
        let value = value.trim();
        let name = name.trim();
        if name.starts_with("--") {
            // Custom property: stored verbatim; `var()` inside is
            // substituted at computed-value time.
            style.custom.insert(name.to_string(), value.to_string());
            continue;
        }
        if value.contains("var(") {
            // Held for the css-variables resolution pass (invalid
            // until substituted — never applied raw).
            continue;
        }
        if let Some((start, end)) = logical_pair(name) {
            if matches!(name, "border-block" | "border-inline") {
                apply_declarations(
                    style,
                    &[(start.into(), value.into()), (end.into(), value.into())],
                );
            } else {
                let parts = split_top_level(value);
                if let [a] | [a, _] = parts.as_slice() {
                    apply_declarations(
                        style,
                        &[
                            (start.into(), a.clone()),
                            (end.into(), parts.get(1).unwrap_or(a).clone()),
                        ],
                    );
                }
            }
            continue;
        }
        let name = physical_property(name);
        match name {
            "box-decoration-break" => match value {
                "clone" => style.clone_decoration = true,
                "slice" | "initial" | "unset" => style.clone_decoration = false,
                _ => {}
            },
            "box-sizing" => match value {
                "content-box" => style.content_box = true,
                "border-box" => style.content_box = false,
                _ => {}
            },
            "aspect-ratio" => {
                if value == "auto" {
                    style.aspect_ratio = None;
                } else {
                    let (w, h) = value.split_once('/').unwrap_or((value, "1"));
                    if let (Ok(w), Ok(h)) = (w.trim().parse::<f32>(), h.trim().parse::<f32>()) {
                        if w > 0.0 && h > 0.0 && (w / h).is_finite() {
                            style.aspect_ratio = Some(w / h);
                        }
                    }
                }
            }
            "translate" => {
                let parts = split_top_level(value);
                match parts.as_slice() {
                    [x] if x == "none" => style.translate = None,
                    [x] => style.translate = Some((parse_length(x), Length::ZERO)),
                    [x, y] => style.translate = Some((parse_length(x), parse_length(y))),
                    _ => {}
                }
            }
            "rotate" => {
                if value == "none" {
                    style.rotate = None;
                } else if let Some(a) = parse_angle_deg(value.strip_prefix("z ").unwrap_or(value)) {
                    style.rotate = Some(a.to_radians());
                }
            }
            "scale" => {
                let factor = |v: &str| match v.strip_suffix('%') {
                    Some(p) => p.parse::<f32>().ok().map(|n| n / 100.0),
                    None => v.parse::<f32>().ok(),
                };
                let mut parts = value.split_whitespace();
                if value == "none" {
                    style.scale = None;
                } else if let Some(x) = parts.next().and_then(factor) {
                    if let Some(y) = parts.next().map_or(Some(x), factor) {
                        if parts.next().is_none() {
                            style.scale = Some((x, y));
                        }
                    }
                }
            }
            "display" => {
                style.display = match value {
                    "none" => Display::None,
                    "inline" => Display::Inline,
                    "inline-block" => Display::InlineBlock,
                    "flex" | "inline-flex" => Display::Flex,
                    "grid" | "inline-grid" => Display::Grid,
                    _ => Display::Block,
                };
            }
            // Not inherited per CSS (applies to inline-level boxes).
            "vertical-align" | "alignment-baseline" | "baseline-shift" => {
                use crate::VerticalAlign as V;
                if name != "baseline-shift" {
                    style.alignment_baseline = match value {
                        "text-top" => V::TextTop,
                        "text-bottom" => V::TextBottom,
                        "middle" => V::Middle,
                        _ => V::Baseline,
                    };
                }
                if name != "alignment-baseline" {
                    style.baseline_shift = match value {
                        "sub" => V::Sub,
                        "super" => V::Super,
                        "top" => V::Top,
                        "bottom" => V::Bottom,
                        "baseline" | "text-top" | "text-bottom" | "middle" => V::Baseline,
                        other => match parse_length(other) {
                            Length::Px(0.0) | Length::Percent(0.0) => V::Baseline,
                            length => V::Length(length),
                        },
                    };
                }
                // The shaper can apply one vertical shift per run.
                style.vertical_align = if style.baseline_shift == V::Baseline {
                    style.alignment_baseline.clone()
                } else {
                    style.baseline_shift.clone()
                };
            }
            // ---- flexbox ----
            "flex-flow" => {
                let mut direction = "row";
                let mut wrap = "nowrap";
                for token in value.split_whitespace() {
                    match token {
                        "wrap" | "wrap-reverse" | "nowrap" => wrap = token,
                        _ => direction = token,
                    }
                }
                apply_declarations(
                    style,
                    &[
                        ("flex-direction".into(), direction.into()),
                        ("flex-wrap".into(), wrap.into()),
                    ],
                );
            }
            "place-content" => {
                let mut parts = value.split_whitespace();
                if let Some(first) = parts.next() {
                    style.align_content = parse_item_align(first);
                    style.justify_content =
                        parse_content_distribution(parts.next().unwrap_or(first));
                }
            }
            "flex-direction" => {
                style.flex_direction = match value {
                    "row-reverse" => crate::FlexDirection::RowReverse,
                    "column" => crate::FlexDirection::Column,
                    "column-reverse" => crate::FlexDirection::ColumnReverse,
                    _ => crate::FlexDirection::Row,
                };
            }
            "flex-wrap" => {
                style.flex_wrap = match value {
                    "wrap" => crate::FlexWrap::Wrap,
                    "wrap-reverse" => crate::FlexWrap::WrapReverse,
                    _ => crate::FlexWrap::NoWrap,
                };
            }
            "justify-content" => style.justify_content = parse_content_distribution(value),
            "justify-items" => style.justify_items = parse_inline_item_align(value),
            "justify-self" => style.justify_self = parse_inline_item_align(value),
            "align-items" => style.align_items = parse_item_align(value),
            "align-self" => {
                style.align_self = if value == "auto" {
                    None
                } else {
                    parse_item_align(value)
                }
            }
            "align-content" => style.align_content = parse_item_align(value),
            "place-items" | "place-self" => {
                let mut values = value.split_whitespace();
                let Some(block) = values.next() else { continue };
                let inline = values.next().unwrap_or(if name == "place-items" && block == "baseline" {
                    "start"
                } else {
                    block
                });
                if values.next().is_some() {
                    continue;
                }
                let block = parse_item_align(block);
                let inline = parse_inline_item_align(inline);
                if name == "place-items" {
                    style.align_items = block;
                    style.justify_items = inline;
                } else {
                    style.align_self = block;
                    style.justify_self = inline;
                }
            }
            "gap" => {
                let parts = split_top_level(value);
                let row = parts
                    .first()
                    .map(|t| parse_length(t))
                    .unwrap_or(Length::ZERO);
                let column = parts
                    .get(1)
                    .map(|t| parse_length(t))
                    .unwrap_or_else(|| row.clone());
                style.gap = (row, column);
            }
            "row-gap" => style.gap.0 = parse_length(value),
            "column-gap" => style.gap.1 = parse_length(value),
            "order" => style.order = value.parse().unwrap_or(0),
            "flex-grow" => style.flex_grow = value.trim().parse().unwrap_or(0.0),
            "flex-shrink" => style.flex_shrink = value.trim().parse().unwrap_or(1.0),
            "flex-basis" => style.flex_basis = parse_length(value),
            "flex" => {
                // `flex: none | auto | <grow> [<shrink> [<basis>]]`
                let parts = split_top_level(value);
                match parts.as_slice() {
                    [p] if p == "none" => {
                        style.flex_grow = 0.0;
                        style.flex_shrink = 0.0;
                        style.flex_basis = Length::Auto;
                    }
                    [p] if p == "auto" => {
                        style.flex_grow = 1.0;
                        style.flex_shrink = 1.0;
                        style.flex_basis = Length::Auto;
                    }
                    _ => {
                        // Per the shorthand grammar: unitless numbers
                        // are grow/shrink; anything else is the basis.
                        let mut numbers = parts.iter().filter_map(|t| t.parse::<f32>().ok());
                        if let Some(g) = numbers.next() {
                            style.flex_grow = g;
                            style.flex_shrink = 1.0;
                            style.flex_basis = Length::ZERO;
                        }
                        if let Some(sh) = numbers.next() {
                            style.flex_shrink = sh;
                        }
                        if let Some(b) = parts.iter().find(|t| t.parse::<f32>().is_err()) {
                            style.flex_basis = parse_length(b);
                        }
                    }
                }
            }
            // ---- grid ----
            "grid-template-columns" => {
                style.grid_template_columns = parse_track_list(value);
            }
            "grid-template-rows" => {
                style.grid_template_rows = parse_track_list(value);
            }
            "grid-auto-rows" => style.grid_auto_rows = parse_track_list(value),
            "grid-auto-columns" => style.grid_auto_columns = parse_track_list(value),
            "grid-auto-flow" => {
                style.grid_auto_flow = match value.replace(' ', "").as_str() {
                    "column" => crate::GridFlow::Column,
                    "rowdense" => crate::GridFlow::RowDense,
                    "columndense" => crate::GridFlow::ColumnDense,
                    _ => crate::GridFlow::Row,
                };
            }
            "grid-area" => {
                let mut lines = value.split('/').map(parse_placement);
                let mut next = || lines.next().unwrap_or(crate::LinePlacement::Auto);
                let (row, col) = (next(), next());
                style.grid_row = (row, next());
                style.grid_column = (col, next());
            }
            "grid-column" => style.grid_column = parse_line_pair(value),
            "grid-row" => style.grid_row = parse_line_pair(value),
            "grid-column-start" => style.grid_column.0 = parse_placement(value),
            "grid-column-end" => style.grid_column.1 = parse_placement(value),
            "grid-row-start" => style.grid_row.0 = parse_placement(value),
            "grid-row-end" => style.grid_row.1 = parse_placement(value),
            "width" => style.width = parse_length(value),
            "height" => style.height = parse_length(value),
            "min-width" => style.min_width = parse_length(value),
            "max-width" => style.max_width = parse_length(value),
            "min-height" => style.min_height = parse_length(value),
            "max-height" => style.max_height = parse_length(value),
            "margin" => style.margin = parse_sides(value),
            "margin-top" => style.margin.top = parse_length(value),
            "margin-right" => style.margin.right = parse_length(value),
            "margin-bottom" => style.margin.bottom = parse_length(value),
            "margin-left" => style.margin.left = parse_length(value),
            "padding" => style.padding = parse_sides(value),
            "padding-top" => style.padding.top = parse_length(value),
            "padding-right" => style.padding.right = parse_length(value),
            "padding-bottom" => style.padding.bottom = parse_length(value),
            "padding-left" => style.padding.left = parse_length(value),
            "background" => {
                if let Some(g) = parse_gradient(value) {
                    style.background_image = Some(g);
                } else if let Some(c) = Color::parse(value) {
                    style.background = c;
                }
            }
            "background-color" => {
                if let Some(c) = Color::parse(value) {
                    style.background = c;
                }
            }
            "background-image" => {
                style.background_image = parse_gradient(value);
            }
            "color" => {
                if let Some(c) = Color::parse(value) {
                    style.color = c;
                }
            }
            "caret-color" => {
                if value.eq_ignore_ascii_case("auto") || value.eq_ignore_ascii_case("initial") {
                    style.caret_color = None;
                } else if let Some(color) = Color::parse(value) {
                    style.caret_color = Some(color);
                }
            }
            "font-size" => {
                style.font_size = parse_length(value).resolve_font_size(style.font_size);
            }
            "font-family" => {
                // The whole stack; the shaper resolves the first
                // available family (per-glyph fallback is a
                // documented deviation — resolution is per run).
                let fam = value.to_string();
                if !fam.trim().is_empty() {
                    style.font_family = fam;
                }
            }
            "font-weight" => {
                style.font_weight = match value {
                    "normal" => 400,
                    "bold" => 700,
                    "lighter" => 300,
                    "bolder" => 800,
                    _ => value.trim().parse().unwrap_or(400),
                };
            }
            "line-height" => {
                let v = value.trim();
                let resolved = if let Ok(m) = v.parse::<f32>() {
                    if !v.contains("px") && !v.contains('%') && !v.contains("em") {
                        // Unitless multiplier: the common CSS form.
                        style.font_size * m
                    } else {
                        parse_length(v).resolve_font_size(style.font_size)
                    }
                } else {
                    parse_length(v).resolve_font_size(style.font_size)
                };
                if resolved > 0.0 {
                    style.line_height = Some(resolved);
                }
            }
            "text-align" => {
                style.text_align = match value {
                    "center" => crate::TextAlign::Center,
                    "right" => crate::TextAlign::Right,
                    "justify" => crate::TextAlign::Justify,
                    _ => crate::TextAlign::Left,
                };
            }
            "letter-spacing" => {
                style.letter_spacing = if value == "normal" {
                    None
                } else {
                    Some(parse_length(value).resolve(0.0, style.font_size, 0.0))
                };
            }
            "word-spacing" => {
                style.word_spacing = if value == "normal" {
                    None
                } else {
                    Some(parse_length(value).resolve(0.0, style.font_size, 0.0))
                };
            }
            "white-space" => {
                style.white_space = match value {
                    "nowrap" => crate::WhiteSpace::NoWrap,
                    "pre" => crate::WhiteSpace::Pre,
                    "pre-wrap" => crate::WhiteSpace::PreWrap,
                    "pre-line" => crate::WhiteSpace::PreLine,
                    _ => crate::WhiteSpace::Normal,
                };
            }
            // CSS Text 4 splits white-space into two longhands (this
            // is how Stylo's shorthand expansion delivers them):
            // collapse behavior and wrap behavior, updated
            // component-wise.
            "white-space-collapse" => {
                use crate::WhiteSpace as Ws;
                let wraps = matches!(style.white_space, Ws::Normal | Ws::PreWrap | Ws::PreLine);
                style.white_space = match (value, wraps) {
                    ("preserve", true) => Ws::PreWrap,
                    ("preserve", false) => Ws::Pre,
                    ("preserve-breaks", _) => Ws::PreLine,
                    ("preserve-spaces", true) => Ws::PreWrap,
                    ("preserve-spaces", false) => Ws::Pre,
                    (_, true) => Ws::Normal,
                    (_, false) => Ws::NoWrap,
                };
            }
            "text-wrap" | "text-wrap-mode" => {
                use crate::WhiteSpace as Ws;
                let nowrap = value == "nowrap";
                style.white_space = match (style.white_space, nowrap) {
                    (Ws::Pre | Ws::PreWrap, true) => Ws::Pre,
                    (Ws::Pre | Ws::PreWrap, false) => Ws::PreWrap,
                    (Ws::PreLine, _) => Ws::PreLine,
                    (_, true) => Ws::NoWrap,
                    (_, false) => Ws::Normal,
                };
            }
            "font-style" => {
                style.font_style = match value {
                    "italic" | "oblique" => crate::FontStyle::Italic,
                    _ => crate::FontStyle::Normal,
                };
            }
            "text-decoration" | "text-decoration-line" => {
                // "underline overline red", "none", or a bare line.
                let mut saw_line = false;
                for word in value.split_whitespace() {
                    saw_line = true;
                    match word {
                        "underline" => style.text_decoration.underline = true,
                        "overline" => style.text_decoration.overline = true,
                        "line-through" => style.text_decoration.line_through = true,
                        "none" => style.text_decoration = crate::TextDecoration::default(),
                        other => {
                            if let Some(c) = Color::parse(other) {
                                style.text_decoration.color = Some(c);
                            }
                        }
                    }
                }
                if !saw_line {
                    style.text_decoration = crate::TextDecoration::default();
                }
            }
            "content" => {
                style.content = parse_content(value);
            }
            "text-decoration-color" => {
                style.text_decoration.color = Color::parse(value);
            }
            "border-width" => {
                let widths: Vec<_> = value.split_whitespace().map(border_width).collect();
                if let [top, ..] = widths.as_slice() {
                    let right = widths.get(1).unwrap_or(top);
                    style.border_width = Sides {
                        top: *top,
                        right: *right,
                        bottom: *widths.get(2).unwrap_or(top),
                        left: *widths.get(3).unwrap_or(right),
                    };
                }
            }
            "border-top-width" => style.border_width.top = border_width(value),
            "border-right-width" => style.border_width.right = border_width(value),
            "border-bottom-width" => style.border_width.bottom = border_width(value),
            "border-left-width" => style.border_width.left = border_width(value),
            "border-collapse" => match value {
                "collapse" => style.border_collapse = true,
                "separate" | "initial" => style.border_collapse = false,
                _ => {}
            },
            "border-color" => {
                style.border_color = parse_color_sides(value);
            }
            "border-top-color" => {
                if let Some(c) = Color::parse(value) {
                    style.border_color.top = c;
                }
            }
            "border-right-color" => {
                if let Some(c) = Color::parse(value) {
                    style.border_color.right = c;
                }
            }
            "border-bottom-color" => {
                if let Some(c) = Color::parse(value) {
                    style.border_color.bottom = c;
                }
            }
            "border-left-color" => {
                if let Some(c) = Color::parse(value) {
                    style.border_color.left = c;
                }
            }
            "border-style"
            | "border-top-style"
            | "border-right-style"
            | "border-bottom-style"
            | "border-left-style" => {
                let styles: Vec<crate::BorderStyle> =
                    value.split_whitespace().map(border_style).collect();
                let s = |i: usize| {
                    styles
                        .get(i)
                        .or(styles.first())
                        .copied()
                        .unwrap_or(crate::BorderStyle::Solid)
                };
                let (top, right, bottom, left) = match styles.len() {
                    0 => return,
                    1 => (s(0), s(0), s(0), s(0)),
                    2 => (s(0), s(1), s(0), s(1)),
                    3 => (s(0), s(1), s(2), s(1)),
                    _ => (s(0), s(1), s(2), s(3)),
                };
                match name {
                    "border-style" => {
                        style.border_style = crate::Sides::new(top);
                        style.border_style.right = right;
                        style.border_style.bottom = bottom;
                        style.border_style.left = left;
                    }
                    "border-top-style" => style.border_style.top = top,
                    "border-right-style" => style.border_style.right = right,
                    "border-bottom-style" => style.border_style.bottom = bottom,
                    "border-left-style" => style.border_style.left = left,
                    _ => unreachable!(),
                };
            }
            // Inline styles reach us without Stylo's shorthand expansion.
            "border" | "border-top" | "border-right" | "border-bottom" | "border-left" => {
                let mut width = None;
                let mut color = style.color;
                let mut kind = crate::BorderStyle::Solid;
                for token in split_top_level(value) {
                    match token.as_str() {
                        t if border_style(t) != crate::BorderStyle::Other => kind = border_style(t),
                        "0" => width = Some(0.0),
                        "thin" | "medium" | "thick" => width = Some(border_width(token.as_str())),
                        t if t.ends_with("px") => width = Some(border_width(t)),
                        t => {
                            if let Some(c) = Color::parse(t) {
                                color = c;
                            }
                        }
                    }
                }
                let width = width.unwrap_or(3.0);
                fn set<T: Copy>(sides: &mut Sides<T>, side: &str, value: T) {
                    match side {
                        "border-top" => sides.top = value,
                        "border-right" => sides.right = value,
                        "border-bottom" => sides.bottom = value,
                        "border-left" => sides.left = value,
                        _ => *sides = Sides::new(value),
                    }
                }
                set(&mut style.border_width, name, width);
                set(&mut style.border_color, name, color);
                set(&mut style.border_style, name, kind);
            }
            "border-radius" => {
                let (x, y) = value.split_once('/').unwrap_or((value, value));
                (style.border_radius, style.radius_fraction[0]) = parse_corners(x);
                (style.border_radius_y, style.radius_fraction[1]) = parse_corners(y);
            }
            "overflow" => {
                let (x, y) = parse_overflow(value);
                style.overflow.x = x;
                style.overflow.y = y;
            }
            "overflow-x" => style.overflow.x = parse_overflow(value).0,
            "overflow-y" => style.overflow.y = parse_overflow(value).0,
            "float" => {
                style.float = match value {
                    "left" => crate::Float::Left,
                    "right" => crate::Float::Right,
                    _ => crate::Float::None,
                };
            }
            "clear" => {
                style.clear = match value {
                    "left" => crate::Clear::Left,
                    "right" => crate::Clear::Right,
                    "both" => crate::Clear::Both,
                    _ => crate::Clear::None,
                };
            }
            "position" => {
                style.position = match value {
                    "relative" => crate::Position::Relative,
                    "absolute" => crate::Position::Absolute,
                    "fixed" => crate::Position::Fixed,
                    "sticky" => crate::Position::Sticky,
                    _ => crate::Position::Static,
                };
            }
            "inset" => style.inset = parse_sides(value),
            "top" => style.inset.top = parse_length(value),
            "right" => style.inset.right = parse_length(value),
            "bottom" => style.inset.bottom = parse_length(value),
            "left" => style.inset.left = parse_length(value),
            "z-index" => style.z_index = value.trim().parse().ok(),
            "filter" => style.filter = parse_filters(value, style.font_size),
            "backdrop-filter" => style.backdrop_filter = parse_filters(value, style.font_size),
            "box-shadow" => style.box_shadow = parse_box_shadows(value, style),
            "text-shadow" => style.text_shadow = parse_text_shadows(value, style),
            // ---- SVG presentation properties ----
            "cx" | "cy" | "r" | "rx" | "ry" | "x" | "y" | "stroke-linecap" | "stroke-linejoin"
            | "stroke-miterlimit" | "stroke-dasharray" | "stroke-dashoffset" => {
                style.svg_attributes.retain(|(key, _)| key != name);
                style
                    .svg_attributes
                    .push((name.to_owned(), value.to_owned()));
            }
            "fill" => {
                if value == "none" {
                    style.fill = Some(Color::TRANSPARENT);
                } else if let Some(c) = Color::parse(value) {
                    style.fill = Some(c);
                }
            }
            "fill-opacity" => {
                if let Ok(v) = value.parse::<f32>() {
                    style.fill_opacity = Some(v.clamp(0.0, 1.0));
                }
            }
            "fill-rule" => style.fill_rule_evenodd = Some(value == "evenodd"),
            "stroke" => {
                if value == "none" {
                    style.stroke = Some(Color::TRANSPARENT);
                } else if let Some(c) = Color::parse(value) {
                    style.stroke = Some(c);
                }
            }
            "stroke-opacity" => {
                if let Ok(v) = value.parse::<f32>() {
                    style.stroke_opacity = Some(v.clamp(0.0, 1.0));
                }
            }
            "stroke-width" => {
                style.stroke_width = Some(parse_length(value).resolve(0.0, 16.0, 1.0));
            }
            "transform" => style.transform_ops = parse_transform(value),
            "opacity" => {
                if let Ok(v) = value.trim().parse::<f32>() {
                    style.opacity = v.clamp(0.0, 1.0);
                }
            }
            // ---- transitions & animations ----
            "transition" => parse_transition_list(value, style),
            "transition-property" => {
                let names = value.split(',').map(|t| t.trim().to_string());
                resize_specs(style.transitions_mut(), names.collect());
            }
            "transition-duration" => {
                set_durations(style.transitions_mut(), value);
            }
            "transition-delay" => set_delays(style.transitions_mut(), value),
            "transition-timing-function" => set_timings(style.transitions_mut(), value),
            "animation" => parse_animation_list(value, style),
            "animation-name" => {
                let names = value.split(',').map(|t| t.trim().to_string());
                resize_anims(style.animations_mut(), names.collect());
            }
            "animation-duration" => set_durations(style.animations_mut(), value),
            "animation-delay" => set_delays(style.animations_mut(), value),
            "animation-timing-function" => set_timings(style.animations_mut(), value),
            "animation-iteration-count" => {
                let v: Vec<f32> = value
                    .split(',')
                    .map(|t| {
                        if t.trim() == "infinite" {
                            f32::INFINITY
                        } else {
                            t.trim().parse().unwrap_or(1.0)
                        }
                    })
                    .collect();
                let specs = style.animations_mut();
                for (i, spec) in specs.iter_mut().enumerate() {
                    spec.iterations = v[i % v.len()];
                }
            }
            "animation-direction" | "animation-fill-mode" | "animation-play-state" => {
                let values: Vec<&str> = value.split(',').map(str::trim).collect();
                for (i, spec) in style.animations_mut().iter_mut().enumerate() {
                    let keyword = values[i % values.len()];
                    match name {
                        "animation-direction" => spec.direction = animation_direction(keyword),
                        "animation-fill-mode" => {
                            spec.fill_forwards = matches!(keyword, "forwards" | "both");
                            spec.fill_backwards = matches!(keyword, "backwards" | "both");
                        }
                        _ => spec.paused = keyword == "paused",
                    }
                }
            }
            "transform-origin" => {
                style.transform_origin = parse_transform_origin(value);
            }
            "border-top-left-radius" => {
                let (x, y) = radius_pair(value);
                (
                    style.border_radius.top_left,
                    style.radius_fraction[0].top_left,
                ) = x;
                (
                    style.border_radius_y.top_left,
                    style.radius_fraction[1].top_left,
                ) = y;
            }
            "border-top-right-radius" => {
                let (x, y) = radius_pair(value);
                (
                    style.border_radius.top_right,
                    style.radius_fraction[0].top_right,
                ) = x;
                (
                    style.border_radius_y.top_right,
                    style.radius_fraction[1].top_right,
                ) = y;
            }
            "border-bottom-right-radius" => {
                let (x, y) = radius_pair(value);
                (
                    style.border_radius.bottom_right,
                    style.radius_fraction[0].bottom_right,
                ) = x;
                (
                    style.border_radius_y.bottom_right,
                    style.radius_fraction[1].bottom_right,
                ) = y;
            }
            "border-bottom-left-radius" => {
                let (x, y) = radius_pair(value);
                (
                    style.border_radius.bottom_left,
                    style.radius_fraction[0].bottom_left,
                ) = x;
                (
                    style.border_radius_y.bottom_left,
                    style.radius_fraction[1].bottom_left,
                ) = y;
            }
            _ => {} // Unknown properties are ignored, like browsers do.
        }
    }
}

fn parse_length(value: &str) -> Length {
    let value = value.trim();
    if value == "auto" {
        return Length::Auto;
    }
    if value.starts_with("calc(") {
        return crate::parse_calc(value).unwrap_or(Length::Auto);
    }
    if let Some(p) = value.strip_suffix('%') {
        return Length::Percent(p.trim().parse().unwrap_or(0.0));
    }
    if let Some(px) = value.strip_suffix("px") {
        return Length::Px(px.trim().parse().unwrap_or(0.0));
    }
    if let Some(vw) = value.strip_suffix("vw") {
        return Length::Vw(vw.trim().parse().unwrap_or(0.0));
    }
    if let Some(vh) = value.strip_suffix("vh") {
        return Length::Vh(vh.trim().parse().unwrap_or(0.0));
    }
    if let Some(vmin) = value.strip_suffix("vmin") {
        return Length::Vmin(vmin.trim().parse().unwrap_or(0.0));
    }
    if let Some(vmax) = value.strip_suffix("vmax") {
        return Length::Vmax(vmax.trim().parse().unwrap_or(0.0));
    }
    if let Some(rlh) = value.strip_suffix("rlh") {
        return Length::Rlh(rlh.trim().parse().unwrap_or(0.0));
    }
    if let Some(lh) = value.strip_suffix("lh") {
        return Length::Lh(lh.trim().parse().unwrap_or(0.0));
    }
    if let Some(ex) = value.strip_suffix("ex") {
        return Length::Ex(ex.trim().parse().unwrap_or(0.0));
    }
    if let Some(ch) = value.strip_suffix("ch") {
        return Length::Ch(ch.trim().parse().unwrap_or(0.0));
    }
    if let Some(rem) = value.strip_suffix("rem") {
        return Length::Rem(rem.trim().parse().unwrap_or(0.0));
    }
    if let Some(em) = value.strip_suffix("em") {
        return Length::Em(em.trim().parse().unwrap_or(0.0));
    }
    if let Ok(v) = value.parse::<f32>() {
        return Length::Px(v);
    }
    Length::Auto
}

/// Split a value on top-level whitespace (parens-aware, so
/// `calc(1px + 2px) 4px` stays two tokens).
pub fn split_top_level(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in value.chars() {
        match c {
            '(' => {
                depth += 1;
                cur.push(c);
            }
            ')' => {
                depth -= 1;
                cur.push(c);
            }
            c if c.is_whitespace() && depth == 0 => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Parse a 1–4 value color shorthand into sides (CSS order:
/// top right bottom left).
fn parse_color_sides(value: &str) -> Sides<Color> {
    let parts: Vec<Color> = split_top_level(value)
        .iter()
        .filter_map(|t| Color::parse(t))
        .collect();
    match parts.as_slice() {
        [a] => Sides::new(*a),
        [v, h] => Sides::new(*v).with_horizontal(*h),
        [t, h, b] => Sides {
            top: *t,
            right: *h,
            bottom: *b,
            left: *h,
        },
        [t, r, b, l] => Sides {
            top: *t,
            right: *r,
            bottom: *b,
            left: *l,
        },
        _ => Sides::new(Color::BLACK),
    }
}

impl<T: Clone> Sides<T> {
    fn with_horizontal(&self, h: T) -> Self {
        Sides {
            top: self.top.clone(),
            right: h.clone(),
            bottom: self.bottom.clone(),
            left: h,
        }
    }
}

/// Parse an overflow value: `visible|hidden|auto|scroll`. One value
/// sets both axes; two set x then y.
fn parse_overflow(value: &str) -> (crate::OverflowMode, crate::OverflowMode) {
    use crate::OverflowMode as M;
    let first = |w: &str| match w {
        "hidden" => M::Hidden,
        "auto" => M::Auto,
        "scroll" => M::Scroll,
        _ => M::Visible,
    };
    let mut parts = value.split_whitespace();
    let x = first(parts.next().unwrap_or("visible"));
    let y = parts.next().map(first).unwrap_or(x);
    (x, y)
}

fn border_style(value: &str) -> crate::BorderStyle {
    use crate::BorderStyle::*;
    match value {
        "none" => None,
        "hidden" => Hidden,
        "solid" => Solid,
        "dashed" => Dashed,
        "dotted" => Dotted,
        "double" => Double,
        "groove" => Groove,
        "ridge" => Ridge,
        "inset" => Inset,
        "outset" => Outset,
        _ => Other,
    }
}

fn radius_component(value: &str) -> (f32, f32) {
    match value.strip_suffix('%') {
        Some(n) => (0., n.parse::<f32>().unwrap_or_default() / 100.),
        None => (parse_px(value), 0.),
    }
}

fn radius_pair(value: &str) -> ((f32, f32), (f32, f32)) {
    let mut parts = value.split_whitespace().map(radius_component);
    let x = parts.next().unwrap_or_default();
    (x, parts.next().unwrap_or(x))
}

fn parse_corners(value: &str) -> (crate::Corners, crate::Corners) {
    let mut parts = value.split_whitespace().map(radius_component);
    let a = parts.next().unwrap_or_default();
    let b = parts.next().unwrap_or(a);
    let c = parts.next().unwrap_or(a);
    let d = parts.next().unwrap_or(b);
    let corners = |[top_left, top_right, bottom_right, bottom_left]: [f32; 4]| crate::Corners {
        top_left,
        top_right,
        bottom_right,
        bottom_left,
    };
    (corners([a.0, b.0, c.0, d.0]), corners([a.1, b.1, c.1, d.1]))
}

/// Extract `::slotted(compound) { ... }` rules from a (scoped)
/// stylesheet: returns the css with those rules' selectors replaced
/// by an impossible tag (so the normal parse never matches them) and
/// the extracted `(compound, declarations)` pairs for shadow-side
/// slotted matching.
pub fn extract_slotted_rules(css: &str) -> (String, Vec<(String, Vec<(String, String)>)>) {
    let mut cleaned = String::with_capacity(css.len());
    let mut out = Vec::new();
    let mut rest = css;
    while let Some(pos) = rest.find("::slotted(") {
        cleaned.push_str(&rest[..pos]);
        let after = &rest[pos + "::slotted(".len()..];
        let Some(close) = after.find(')') else {
            cleaned.push_str(&rest[pos..]);
            return (cleaned, out);
        };
        let compound = after[..close].trim().to_string();
        let after_close = &after[close + 1..];
        // Expect a declaration block next (allowing whitespace).
        let block_start = after_close.find('{');
        let mut decls = Vec::new();
        let mut consumed = after_close.len();
        if let Some(bs) = block_start {
            let inner = &after_close[bs + 1..];
            if let Some(be) = inner.find('}') {
                decls = parse_declarations(&inner[..be]);
                consumed = bs + 1 + be + 1;
            }
        }
        out.push((compound, decls));
        // Emit a never-matching rule placeholder to keep the css
        // structurally intact (selectors are comma-joined lists;
        // replacing just the pseudo keeps brace balance).
        cleaned.push_str("\nx-slotted-never-match {}\n");
        rest = &after_close[consumed..];
        // Skip past the rule's trailing content up to the next '}'
        // boundary already consumed; remaining text continues.
    }
    cleaned.push_str(rest);
    (cleaned, out)
}

/// `justify-content` value.
fn parse_content_distribution(value: &str) -> Option<crate::ContentDistribution> {
    use crate::ContentDistribution as D;
    Some(match value.trim() {
        "center" => D::Center,
        "flex-end" | "end" => D::End,
        "space-between" => D::SpaceBetween,
        "space-around" => D::SpaceAround,
        "space-evenly" => D::SpaceEvenly,
        "flex-start" | "start" => D::Start,
        _ => return None,
    })
}

/// `align-items` / `align-self` / `align-content` value.
fn parse_item_align(value: &str) -> Option<crate::ItemAlign> {
    use crate::ItemAlign as A;
    Some(match value.trim() {
        "stretch" => A::Stretch,
        "flex-start" | "start" => A::Start,
        "center" => A::Center,
        "flex-end" | "end" => A::End,
        "baseline" => A::Baseline,
        _ => return None,
    })
}

/// Inline-axis alignment in Weber's left-to-right layout.
fn parse_inline_item_align(value: &str) -> Option<crate::ItemAlign> {
    match value {
        "left" | "self-start" => Some(crate::ItemAlign::Start),
        "right" | "self-end" => Some(crate::ItemAlign::End),
        _ => parse_item_align(value),
    }
}

/// Parse a grid track list: `100px 1fr auto repeat(3, 1fr)
/// minmax(100px, 1fr)`. `none` → empty. Unrecognized tracks degrade
/// to `auto`.
fn parse_track_list(value: &str) -> Vec<crate::TrackSize> {
    let value = value.trim();
    if value.is_empty() || value == "none" {
        return Vec::new();
    }
    split_top_level(value)
        .iter()
        .map(|t| parse_track(t))
        .collect()
}

fn parse_track(tok: &str) -> crate::TrackSize {
    use crate::TrackSize as T;
    let tok = tok.trim();
    match tok {
        "auto" => return T::Auto,
        "min-content" => return T::MinContent,
        "max-content" => return T::MaxContent,
        _ => {}
    }
    if let Some(inner) = tok.strip_prefix("fit-content(").and_then(|s| s.strip_suffix(')')) {
        return T::FitContent(parse_length(inner));
    }
    if let Some(fr) = tok.strip_suffix("fr") {
        if let Ok(f) = fr.trim().parse::<f32>() {
            return T::Fr(f);
        }
    }
    if let Some(inner) = tok
        .strip_prefix("repeat(")
        .and_then(|s| s.strip_suffix(')'))
    {
        // repeat(N, <tracks>); auto-fill/auto-fit unsupported → the
        // repetition degrades to a single auto track.
        if let Some((count, rest)) = inner.split_once(',') {
            if let Ok(n) = count.trim().parse::<u16>() {
                return T::Repeat(n, parse_track_list(rest));
            }
        }
        return T::Auto;
    }
    if let Some(inner) = tok
        .strip_prefix("minmax(")
        .and_then(|s| s.strip_suffix(')'))
    {
        if let Some((min, max)) = inner.split_once(',') {
            return T::MinMax(Box::new(parse_track(min)), Box::new(parse_track(max)));
        }
        return T::Auto;
    }
    T::Fixed(parse_length(tok))
}

/// One grid placement: `auto` | `span N` | a (possibly negative) line
/// index.
fn parse_placement(value: &str) -> crate::LinePlacement {
    let value = value.trim();
    if value == "auto" {
        return crate::LinePlacement::Auto;
    }
    if let Some(n) = value.strip_prefix("span") {
        if let Ok(n) = n.trim().parse::<u16>() {
            return crate::LinePlacement::Span(n);
        }
    }
    value
        .parse::<i16>()
        .map(crate::LinePlacement::Line)
        .unwrap_or(crate::LinePlacement::Auto)
}

/// `grid-column` / `grid-row`: `start [/ end]`.
fn parse_line_pair(value: &str) -> (crate::LinePlacement, crate::LinePlacement) {
    let (start, end) = match value.split_once('/') {
        Some((a, b)) => (parse_placement(a), parse_placement(b)),
        None => (parse_placement(value), crate::LinePlacement::Auto),
    };
    (start, end)
}

fn border_width(value: &str) -> f32 {
    match value {
        "thin" => 1.0,
        "medium" => 3.0,
        "thick" => 5.0,
        _ => parse_px(value).max(0.0),
    }
}

/// A px-only length, for properties that reject % and auto.
fn parse_px(value: &str) -> f32 {
    value
        .trim()
        .strip_suffix("px")
        .and_then(|p| p.trim().parse().ok())
        .unwrap_or(0.0)
}

pub fn parse_declarations(body: &str) -> Vec<(String, String)> {
    body.split(';')
        .filter_map(|decl| {
            let (name, value) = decl.split_once(':')?;
            Some((name.trim().to_string(), value.trim().to_string()))
        })
        .collect()
}

/// Compound matching, reusing the DOM's grammar (`tag#id.class`),
/// plus state pseudo-classes as `:suffixes`
/// (`:hover`/`:focus`/`:active`/`:disabled`/`:enabled`/`:checked`).
pub fn matches_compound(doc: &Document, node: NodeId, compound: &str) -> bool {
    matches_compound_state(doc, node, compound, None)
}

pub fn matches_compound_state(
    doc: &Document,
    node: NodeId,
    compound: &str,
    state: Option<&StyleState>,
) -> bool {
    // Split off state pseudo-classes: `button:active:hover`.
    let mut pseudos = Vec::new();
    let mut base = compound;
    while let Some((head, pseudo)) = base.rsplit_once(':') {
        pseudos.push(pseudo);
        base = head;
    }
    let Some(el) = doc.element(node) else {
        return false;
    };
    let truthy = |v: &str| v != "false";
    // `:hover`/`:active` match the designated element and its
    // composed-tree ancestors (Selectors 4 §11.1/§11.2): walk up from
    // the designated node — a hit means `node` is it or its ancestor.
    let ancestor_or_self = |target: Option<NodeId>| {
        let mut cur = target;
        while let Some(n) = cur {
            if n == node {
                return true;
            }
            cur = doc.flat_parent(n);
        }
        false
    };
    for pseudo in pseudos {
        let ok = match pseudo {
            "hover" => state.is_some_and(|s| ancestor_or_self(s.hovered)),
            "focus" => state.is_some_and(|s| s.focused == Some(node)),
            "active" => state.is_some_and(|s| ancestor_or_self(s.active)),
            "disabled" => el.attr("disabled").is_some_and(truthy),
            "enabled" => !el.attr("disabled").is_some_and(truthy),
            "checked" => el.attr("checked").is_some_and(truthy),
            _ => return false, // unknown pseudo: never matches
        };
        if !ok {
            return false;
        }
    }
    let mut segments = base.split('.');
    let head = segments.next().unwrap_or("");
    if let Some((t, id)) = head.split_once('#') {
        if !t.is_empty() && el.tag != t {
            return false;
        }
        if el.id.as_deref() != Some(id) {
            return false;
        }
    } else if let Some(id) = head.strip_prefix('#') {
        if el.id.as_deref() != Some(id) {
            return false;
        }
    } else if !head.is_empty() && head != "*" && el.tag != head {
        return false;
    }
    for class in segments {
        if !class.is_empty() && !el.classes.iter().any(|c| c == class) {
            return false;
        }
    }
    true
}

/// Parse a `transform` list into a function list (kept structured so
/// animations can interpolate per function). Supported: translate(X/Y)?,
/// scale(X/Y)?, rotate, skew(X/Y)?, matrix. Angles: deg/rad/turn.
fn parse_transform(value: &str) -> Vec<crate::TransformOp> {
    use crate::TransformOp as Op;
    let value = value.trim();
    if value == "none" || value.is_empty() {
        return Vec::new();
    }
    let mut ops = Vec::new();
    let angle = |v: &str| parse_angle_deg(v).unwrap_or(0.0).to_radians();
    let mut rest = value;
    while let Some(open) = rest.find('(') {
        let name = rest[..open].trim();
        let Some(close) = rest[open..].find(')') else {
            break;
        };
        let args = &rest[open + 1..open + close];
        let parts: Vec<&str> = args
            .split([',', ' '])
            .filter(|t| !t.trim().is_empty())
            .collect();
        let num = |i: usize| -> f32 {
            parts
                .get(i)
                .and_then(|t| t.trim().parse().ok())
                .unwrap_or(0.0)
        };
        match name {
            "translate" | "translateX" | "translateY" => {
                // Each axis: px or % of the box (kept separate).
                let axis = |v: Option<&&str>| -> (f32, f32) {
                    let v = match v {
                        Some(v) => v.trim(),
                        None => return (0.0, 0.0),
                    };
                    if let Some(p) = v.strip_suffix('%') {
                        (0.0, p.trim().parse().unwrap_or(0.0))
                    } else if let Some(px) = v.strip_suffix("px") {
                        (px.trim().parse().unwrap_or(0.0), 0.0)
                    } else {
                        (v.parse().unwrap_or(0.0), 0.0)
                    }
                };
                let (x, y) = match name {
                    "translateX" => (axis(parts.first()), (0.0, 0.0)),
                    "translateY" => ((0.0, 0.0), axis(parts.first())),
                    _ => (axis(parts.first()), axis(parts.get(1))),
                };
                if x.0 != 0.0 || y.0 != 0.0 {
                    ops.push(Op::Translate(x.0, y.0));
                }
                if x.1 != 0.0 || y.1 != 0.0 {
                    ops.push(Op::TranslatePct(x.1, y.1));
                }
            }
            "scale" | "scaleX" | "scaleY" => {
                let (sx, sy) = match name {
                    "scale" => (num(0), if parts.len() > 1 { num(1) } else { num(0) }),
                    "scaleX" => (num(0), 1.0),
                    _ => (1.0, num(0)),
                };
                ops.push(Op::Scale(sx, sy));
            }
            "rotate" => ops.push(Op::Rotate(angle(parts.first().unwrap_or(&"0")))),
            "skew" | "skewX" | "skewY" => {
                let (ax, ay) = match name {
                    "skew" => (
                        angle(parts.first().unwrap_or(&"0")),
                        parts.get(1).map_or(0.0, |t| angle(t)),
                    ),
                    "skewX" => (angle(parts.first().unwrap_or(&"0")), 0.0),
                    _ => (0.0, angle(parts.first().unwrap_or(&"0"))),
                };
                ops.push(Op::Skew(ax, ay));
            }
            "matrix" if parts.len() >= 6 => {
                ops.push(Op::Matrix([num(0), num(1), num(2), num(3), num(4), num(5)]));
            }
            _ => {}
        }
        rest = &rest[open + close + 1..];
    }
    ops
}

/// Parse `transform-origin`: keywords, px, %, two values (x y).
fn parse_transform_origin(value: &str) -> (Length, Length) {
    let mut x = Length::Percent(50.0);
    let mut y = Length::Percent(50.0);
    for (i, tok) in value.split_whitespace().enumerate() {
        let l = match tok {
            "left" => Length::Percent(0.0),
            "right" => Length::Percent(100.0),
            "top" => Length::Percent(0.0),
            "bottom" => Length::Percent(100.0),
            "center" => Length::Percent(50.0),
            other => parse_length(other),
        };
        // Horizontal keywords assign x; vertical keywords y, wherever
        // they appear (CSS swaps as needed).
        match tok {
            "top" | "bottom" => y = l,
            _ if i == 0 => x = l,
            _ => y = l,
        }
    }
    (x, y)
}

// ---- transitions & animations -----------------------------------------------

/// A seconds value: `0.3s` or `300ms`.
fn parse_time(v: &str) -> f32 {
    let v = v.trim();
    if let Some(ms) = v.strip_suffix("ms") {
        ms.trim().parse::<f32>().unwrap_or(0.0) / 1000.0
    } else if let Some(s) = v.strip_suffix('s') {
        s.trim().parse().unwrap_or(0.0)
    } else {
        v.parse().unwrap_or(0.0)
    }
}

/// A timing function: keywords or cubic-bezier(x1, y1, x2, y2).
pub fn parse_timing(v: &str) -> TimingFn {
    let v = v.trim();
    match v {
        "linear" => TimingFn::Linear,
        "ease-in" => TimingFn::EaseIn,
        "ease-out" => TimingFn::EaseOut,
        "ease-in-out" => TimingFn::EaseInOut,
        "ease" => TimingFn::Ease,
        _ => {
            if let Some(args) = v
                .strip_prefix("cubic-bezier(")
                .and_then(|r| r.strip_suffix(')'))
            {
                let n: Vec<f32> = args
                    .split(',')
                    .filter_map(|t| t.trim().parse().ok())
                    .collect();
                if n.len() == 4 {
                    return TimingFn::CubicBezier(n[0], n[1], n[2], n[3]);
                }
            }
            TimingFn::Ease
        }
    }
}

/// Rebuild the transition list from a property-name list.
fn resize_specs(specs: &mut Vec<TransitionSpec>, names: Vec<String>) {
    specs.clear();
    for n in names {
        specs.push(TransitionSpec {
            property: n,
            duration: 0.0,
            delay: 0.0,
            timing: TimingFn::default(),
        });
    }
}

/// Rebuild the animation list from a name list.
fn resize_anims(specs: &mut Vec<AnimationSpec>, names: Vec<String>) {
    specs.clear();
    for n in names {
        specs.push(AnimationSpec {
            name: n,
            duration: 0.0,
            delay: 0.0,
            timing: TimingFn::default(),
            iterations: 1.0,
            direction: AnimationDirection::Normal,
            fill_forwards: false,
            fill_backwards: false,
            paused: false,
        });
    }
}

/// The duration/delay/timing fields shared by transition and
/// animation specs.
trait Timed {
    fn duration(&mut self) -> &mut f32;
    fn delay(&mut self) -> &mut f32;
    fn timing(&mut self) -> &mut TimingFn;
}

impl Timed for TransitionSpec {
    fn duration(&mut self) -> &mut f32 {
        &mut self.duration
    }
    fn delay(&mut self) -> &mut f32 {
        &mut self.delay
    }
    fn timing(&mut self) -> &mut TimingFn {
        &mut self.timing
    }
}

impl Timed for AnimationSpec {
    fn duration(&mut self) -> &mut f32 {
        &mut self.duration
    }
    fn delay(&mut self) -> &mut f32 {
        &mut self.delay
    }
    fn timing(&mut self) -> &mut TimingFn {
        &mut self.timing
    }
}

/// A per-index list setter with CSS list cycling.
fn cycle_set<S: Timed, T: Copy>(specs: &mut [S], values: Vec<T>, set: impl Fn(&mut S, T)) {
    if values.is_empty() {
        return;
    }
    for (i, spec) in specs.iter_mut().enumerate() {
        set(spec, values[i % values.len()]);
    }
}

fn set_durations<S: Timed>(specs: &mut [S], value: &str) {
    cycle_set(specs, value.split(',').map(parse_time).collect(), |s, d| {
        *s.duration() = d
    });
}

fn set_delays<S: Timed>(specs: &mut [S], value: &str) {
    cycle_set(specs, value.split(',').map(parse_time).collect(), |s, d| {
        *s.delay() = d
    });
}

fn set_timings<S: Timed>(specs: &mut [S], value: &str) {
    cycle_set(
        specs,
        split_commas(value).into_iter().map(parse_timing).collect(),
        |s, t| *s.timing() = t,
    );
}

/// The `transition` shorthand: [property] [duration] [timing] [delay]
/// per comma group (first time is the duration, second the delay).
fn parse_transition_list(value: &str, style: &mut ComputedStyle) {
    let mut specs = Vec::new();
    for group in split_commas(value) {
        let mut spec = TransitionSpec {
            property: "all".to_string(),
            duration: 0.0,
            delay: 0.0,
            timing: TimingFn::default(),
        };
        let mut times = 0;
        for tok in split_top_level(group) {
            if tok.ends_with("ms")
                || tok.ends_with('s') && tok[..tok.len() - 1].trim().parse::<f32>().is_ok()
            {
                if times == 0 {
                    spec.duration = parse_time(&tok);
                } else {
                    spec.delay = parse_time(&tok);
                }
                times += 1;
            } else if tok.contains("cubic-bezier")
                || matches!(
                    tok.as_str(),
                    "linear" | "ease" | "ease-in" | "ease-out" | "ease-in-out"
                )
            {
                spec.timing = parse_timing(&tok);
            } else {
                spec.property = tok;
            }
        }
        specs.push(spec);
    }
    style.transitions = specs;
}

fn animation_direction(value: &str) -> AnimationDirection {
    match value {
        "reverse" => AnimationDirection::Reverse,
        "alternate" => AnimationDirection::Alternate,
        "alternate-reverse" => AnimationDirection::AlternateReverse,
        _ => AnimationDirection::Normal,
    }
}

/// The `animation` shorthand: name, duration, delay, timing, iteration
/// count, direction, fill-mode per comma group. Keywords are claimed
/// first; the remaining ident is the name.
fn parse_animation_list(value: &str, style: &mut ComputedStyle) {
    let mut specs = Vec::new();
    for group in split_commas(value) {
        let mut spec = AnimationSpec {
            name: String::new(),
            duration: 0.0,
            delay: 0.0,
            timing: TimingFn::default(),
            iterations: 1.0,
            direction: AnimationDirection::Normal,
            fill_forwards: false,
            fill_backwards: false,
            paused: false,
        };
        let mut times = 0;
        for tok in split_top_level(group) {
            match tok.as_str() {
                "infinite" => spec.iterations = f32::INFINITY,
                "normal" | "reverse" | "alternate" | "alternate-reverse" => {
                    spec.direction = animation_direction(&tok);
                }
                "none" | "forwards" | "backwards" | "both" => {
                    spec.fill_forwards = matches!(tok.as_str(), "forwards" | "both");
                    spec.fill_backwards = matches!(tok.as_str(), "backwards" | "both");
                }
                "paused" | "running" => spec.paused = tok == "paused",
                "linear" | "ease" | "ease-in" | "ease-out" | "ease-in-out" => {
                    spec.timing = parse_timing(&tok)
                }
                t if t.starts_with("cubic-bezier(") => spec.timing = parse_timing(t),
                t if t.ends_with("ms")
                    || t.ends_with('s') && t[..t.len() - 1].trim().parse::<f32>().is_ok() =>
                {
                    if times == 0 {
                        spec.duration = parse_time(t);
                    } else {
                        spec.delay = parse_time(t);
                    }
                    times += 1;
                }
                t if t.parse::<f32>().is_ok() => spec.iterations = t.parse().unwrap(),
                _ => spec.name = tok,
            }
        }
        specs.push(spec);
    }
    style.animations = specs;
}

/// Parse a CSS filter list into [`crate::Filter`] values. `none` and
/// empty clear the list. Unknown filter functions are ignored.
/// `blur()` resolves its `<length>` against `font_size` (em supported);
/// `drop-shadow()` parses its offset/blur but drops the color (not
/// rendered in v1).
fn parse_filters(value: &str, font_size: f32) -> Vec<crate::Filter> {
    let value = value.trim();
    if value.is_empty() || value == "none" {
        return Vec::new();
    }
    let mut out = Vec::new();
    // Filters are space-separated functions; split on top-level
    // whitespace outside parens.
    let mut depth = 0;
    let mut cur = String::new();
    let mut parts = Vec::new();
    for c in value.chars() {
        match c {
            '(' => {
                depth += 1;
                cur.push(c);
            }
            ')' => {
                depth -= 1;
                cur.push(c);
                if depth == 0 {
                    parts.push(std::mem::take(&mut cur));
                }
            }
            c if c.is_whitespace() && depth == 0 => {
                if !cur.is_empty() {
                    parts.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        parts.push(cur);
    }

    for part in parts {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let lower = part.to_ascii_lowercase();

        // blur(<length>)
        if let Some(inner) = lower
            .strip_prefix("blur(")
            .and_then(|s| s.strip_suffix(')'))
        {
            let px = parse_length(inner.trim())
                .resolve(0.0, font_size, 0.0)
                .max(0.0);
            out.push(crate::Filter::Blur(px));
            continue;
        }
        // brightness(<number>|<percentage>)
        if let Some(inner) = lower
            .strip_prefix("brightness(")
            .and_then(|s| s.strip_suffix(')'))
        {
            if let Some(v) = parse_filter_number_percentage(inner.trim()) {
                out.push(crate::Filter::Brightness(v));
            }
            continue;
        }
        // contrast(<number>|<percentage>)
        if let Some(inner) = lower
            .strip_prefix("contrast(")
            .and_then(|s| s.strip_suffix(')'))
        {
            if let Some(v) = parse_filter_number_percentage(inner.trim()) {
                out.push(crate::Filter::Contrast(v));
            }
            continue;
        }
        // grayscale(<number>|<percentage>)
        if let Some(inner) = lower
            .strip_prefix("grayscale(")
            .and_then(|s| s.strip_suffix(')'))
        {
            if let Some(v) = parse_filter_number_percentage(inner.trim()) {
                out.push(crate::Filter::Grayscale(v));
            }
            continue;
        }
        // hue-rotate(<angle>)
        if let Some(inner) = lower
            .strip_prefix("hue-rotate(")
            .and_then(|s| s.strip_suffix(')'))
        {
            if let Some(deg) = parse_angle_deg(inner.trim()) {
                out.push(crate::Filter::HueRotate(deg));
            }
            continue;
        }
        // invert(<number>|<percentage>)
        if let Some(inner) = lower
            .strip_prefix("invert(")
            .and_then(|s| s.strip_suffix(')'))
        {
            if let Some(v) = parse_filter_number_percentage(inner.trim()) {
                out.push(crate::Filter::Invert(v));
            }
            continue;
        }
        // opacity(<number>|<percentage>)
        if let Some(inner) = lower
            .strip_prefix("opacity(")
            .and_then(|s| s.strip_suffix(')'))
        {
            if let Some(v) = parse_filter_number_percentage(inner.trim()) {
                out.push(crate::Filter::Opacity(v));
            }
            continue;
        }
        // saturate(<number>|<percentage>)
        if let Some(inner) = lower
            .strip_prefix("saturate(")
            .and_then(|s| s.strip_suffix(')'))
        {
            if let Some(v) = parse_filter_number_percentage(inner.trim()) {
                out.push(crate::Filter::Saturate(v));
            }
            continue;
        }
        // sepia(<number>|<percentage>)
        if let Some(inner) = lower
            .strip_prefix("sepia(")
            .and_then(|s| s.strip_suffix(')'))
        {
            if let Some(v) = parse_filter_number_percentage(inner.trim()) {
                out.push(crate::Filter::Sepia(v));
            }
            continue;
        }
        // drop-shadow(<offset-x> <offset-y> [blur] [color]) — parsed,
        // not rendered in v1. We just record its presence.
        if lower.starts_with("drop-shadow(") && lower.ends_with(')') {
            out.push(crate::Filter::DropShadow);
            continue;
        }
        // url(<url>) — SVG filter reference, parsed, not rendered.
        if lower.starts_with("url(") && lower.ends_with(')') {
            out.push(crate::Filter::Url);
            continue;
        }
        // Unknown filter function: ignored.
    }
    out
}

/// Parse a `<number-percentage>` for filter functions: `50%` → 0.5,
/// `1` → 1.0, `2` → 2.0. Returns `None` on parse failure.
fn parse_filter_number_percentage(v: &str) -> Option<f32> {
    let v = v.trim();
    if let Some(pct) = v.strip_suffix('%') {
        pct.trim().parse::<f32>().ok().map(|n| n / 100.0)
    } else {
        v.parse::<f32>().ok()
    }
}

/// Parse an angle value to degrees: `90deg`, `0.25turn`, `1.57rad`,
/// or a bare number treated as degrees.
fn parse_angle_deg(v: &str) -> Option<f32> {
    let v = v.trim();
    if let Some(d) = v.strip_suffix("deg") {
        d.trim().parse::<f32>().ok()
    } else if let Some(g) = v.strip_suffix("grad") {
        g.trim().parse::<f32>().ok().map(|n| n * 0.9)
    } else if let Some(r) = v.strip_suffix("rad") {
        r.trim().parse::<f32>().ok().map(|n| n.to_degrees())
    } else if let Some(t) = v.strip_suffix("turn") {
        t.trim().parse::<f32>().ok().map(|n| n * 360.0)
    } else {
        v.parse::<f32>().ok()
    }
}

/// Parse one shadow's token stream: lengths are offsets/blur/spread in
/// order; `inset` and the color can appear anywhere.
fn parse_shadow_parts(value: &str) -> (bool, Vec<f32>, Option<Color>) {
    let mut inset = false;
    let mut lengths = Vec::new();
    let mut color = None;
    for tok in split_top_level(value) {
        if tok == "inset" {
            inset = true;
        } else if let Some(c) = Color::parse(&tok) {
            color = Some(c);
        } else {
            lengths.push(parse_length(&tok).resolve(0.0, 16.0, 0.0));
        }
    }
    (inset, lengths, color)
}

/// `box-shadow` list: `[inset] dx dy [blur] [spread] [color]` per group.
fn parse_box_shadows(value: &str, style: &ComputedStyle) -> Vec<crate::BoxShadow> {
    if value.trim() == "none" {
        return Vec::new();
    }
    split_shadow_groups(value)
        .iter()
        .map(|g| {
            let (inset, l, color) = parse_shadow_parts(g);
            crate::BoxShadow {
                dx: l.first().copied().unwrap_or(0.0),
                dy: l.get(1).copied().unwrap_or(0.0),
                blur: l.get(2).copied().unwrap_or(0.0),
                spread: l.get(3).copied().unwrap_or(0.0),
                color: color.unwrap_or(style.color),
                inset,
            }
        })
        .collect()
}

/// `text-shadow` list: `dx dy [blur] [color]` per group.
fn parse_text_shadows(value: &str, style: &ComputedStyle) -> Vec<crate::TextShadow> {
    if value.trim() == "none" {
        return Vec::new();
    }
    split_shadow_groups(value)
        .iter()
        .map(|g| {
            let (_inset, l, color) = parse_shadow_parts(g);
            crate::TextShadow {
                dx: l.first().copied().unwrap_or(0.0),
                dy: l.get(1).copied().unwrap_or(0.0),
                blur: l.get(2).copied().unwrap_or(0.0),
                color: color.unwrap_or(style.color),
            }
        })
        .collect()
}

/// Split a shadow list on top-level commas (parens-aware for rgba()).
fn split_shadow_groups(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut cur = String::new();
    for c in value.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

// ---- custom properties (css-variables-1) -------------------------------------

/// Split at the first top-level comma (paren depth 0).
fn split_top_level_comma(input: &str) -> (&str, Option<&str>) {
    let mut depth = 0i32;
    for (i, c) in input.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => return (&input[..i], Some(&input[i + 1..])),
            _ => {}
        }
    }
    (input, None)
}

/// Resolve `var(--name[, fallback])` references in a declaration
/// value against the element's custom properties. Missing names
/// without a fallback and reference cycles make the declaration
/// invalid at computed-value time (`None`, per css-variables-1 §4.1).
pub fn substitute_vars(
    value: &str,
    custom: &std::collections::HashMap<String, String>,
) -> Option<String> {
    substitute_vars_depth(value, custom, 0)
}

fn substitute_vars_depth(
    value: &str,
    custom: &std::collections::HashMap<String, String>,
    depth: usize,
) -> Option<String> {
    if depth > 8 {
        return None; // reference cycle
    }
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find("var(") {
        out.push_str(&rest[..at]);
        let bytes = rest.as_bytes();
        let mut pdepth = 1i32;
        let mut end = at + 4;
        while end < bytes.len() && pdepth > 0 {
            match bytes[end] {
                b'(' => pdepth += 1,
                b')' => pdepth -= 1,
                _ => {}
            }
            end += 1;
        }
        if pdepth != 0 {
            return None;
        }
        let inner = &rest[at + 4..end - 1];
        let (name, fallback) = split_top_level_comma(inner);
        let name = name.trim();
        let resolved = if let Some(v) = custom.get(name) {
            substitute_vars_depth(v, custom, depth + 1)?
        } else if let Some(fb) = fallback {
            substitute_vars_depth(fb.trim(), custom, depth + 1)?
        } else {
            return None;
        };
        out.push_str(&resolved);
        rest = &rest[end..];
    }
    out.push_str(rest);
    Some(out)
}

/// Parse the `content` property: quoted strings, `attr(name)`,
/// `none`/`normal`. Unsupported items (`url()`, counters) are skipped.
pub fn parse_content(value: &str) -> crate::ContentValue {
    match value {
        "none" => return crate::ContentValue::None,
        "normal" => return crate::ContentValue::Normal,
        _ => {}
    }
    let mut items = Vec::new();
    let mut rest = value.trim();
    while !rest.is_empty() {
        if let Some(q) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') {
            let Some(end) = rest[1..].find(q) else { break };
            items.push(crate::ContentItem::Str(rest[1..end + 1].to_string()));
            rest = rest[end + 2..].trim_start();
        } else if let Some(after) = rest.strip_prefix("attr(") {
            let Some(end) = after.find(')') else { break };
            items.push(crate::ContentItem::Attr(after[..end].trim().to_string()));
            rest = after[end + 1..].trim_start();
        } else {
            // Unknown item (url, counter, image): skip the token.
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            rest = rest[end..].trim_start();
        }
    }
    crate::ContentValue::Items(items)
}

// ---- gradients ------------------------------------------------------------

/// Strip `name(...)` off a CSS function value, case-insensitively.
fn strip_function<'a>(value: &'a str, name: &str) -> Option<&'a str> {
    let v = value.trim();
    if v.len() < name.len() + 2 || !v.is_char_boundary(name.len()) {
        return None;
    }
    if !v[..name.len()].eq_ignore_ascii_case(name) {
        return None;
    }
    let rest = v[name.len()..].trim_start();
    let inner = rest.strip_prefix('(')?.strip_suffix(')')?;
    Some(inner.trim())
}

/// Split at top-level commas (commas inside `rgb(...)` stay put).
fn split_commas(input: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, c) in input.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(input[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(input[start..].trim());
    out
}

/// `45deg`, `0.25turn`, `to right`, `to bottom left`, …
fn parse_gradient_direction(value: &str) -> Option<crate::GradientKind> {
    use crate::GradientKind::{Corner, Linear};
    let v = value.trim().to_ascii_lowercase();
    if let Some(rest) = v.strip_prefix("to ") {
        let mut words = rest.split_whitespace();
        let first = words.next()?;
        if let Some(second) = words.next() {
            if words.next().is_some() {
                return None;
            }
            let (x, y) = match (first, second) {
                (x @ ("left" | "right"), y @ ("top" | "bottom"))
                | (y @ ("top" | "bottom"), x @ ("left" | "right")) => (x, y),
                _ => return None,
            };
            return Some(Corner {
                right: x == "right",
                bottom: y == "bottom",
            });
        }
        let angle_deg = match first {
            "top" => 0.0,
            "right" => 90.0,
            "bottom" => 180.0,
            "left" => 270.0,
            _ => return None,
        };
        return Some(Linear { angle_deg });
    }
    let (num, scale) = if let Some(n) = v.strip_suffix("deg") {
        (n, 1.0)
    } else if let Some(n) = v.strip_suffix("grad") {
        (n, 0.9)
    } else if let Some(n) = v.strip_suffix("rad") {
        (n, 180.0 / std::f32::consts::PI)
    } else if let Some(n) = v.strip_suffix("turn") {
        (n, 360.0)
    } else {
        return None;
    };
    Some(Linear {
        angle_deg: num.trim().parse::<f32>().ok()? * scale,
    })
}

/// The `at <x> <y>` center of a radial gradient (box-relative 0..1).
fn parse_gradient_center(value: &str) -> Option<[f32; 2]> {
    let lower = value.to_ascii_lowercase();
    let after = if let Some(rest) = lower.strip_prefix("at ") {
        &value[3..]
    } else {
        let idx = lower.find(" at ")?;
        value.get(idx + 4..)?
    };
    let mut cx = None;
    let mut cy = None;
    for tok in after.split_whitespace() {
        let t = tok.trim().to_ascii_lowercase();
        match t.as_str() {
            "left" => cx = Some(0.0),
            "right" => cx = Some(1.0),
            "top" => cy = Some(0.0),
            "bottom" => cy = Some(1.0),
            "center" => {
                if cx.is_none() {
                    cx = Some(0.5);
                } else {
                    cy = Some(0.5);
                }
            }
            _ => {
                if let Some(p) = t.strip_suffix('%') {
                    let val = p.trim().parse::<f32>().ok()? / 100.0;
                    if cx.is_none() {
                        cx = Some(val);
                    } else {
                        cy = Some(val);
                    }
                }
            }
        }
    }
    Some([cx.unwrap_or(0.5), cy.unwrap_or(0.5)])
}

/// Parse the color-stop list of a gradient. Missing positions are
/// distributed evenly (first 0, last 1).
fn parse_gradient_stops(args: &[&str]) -> Option<Vec<crate::GradientStop>> {
    let mut parsed: Vec<(Color, Option<f32>)> = Vec::new();
    for arg in args {
        let toks = split_top_level(arg);
        if toks.is_empty() {
            continue;
        }
        let (color_text, offset) = match toks.last() {
            Some(last) if last.ends_with('%') => (
                toks[..toks.len() - 1].join(" "),
                last.trim_end_matches('%')
                    .trim()
                    .parse::<f32>()
                    .ok()
                    .map(|v| v / 100.0),
            ),
            _ => (arg.trim().to_string(), None),
        };
        let color = Color::parse(&color_text)?;
        parsed.push((color, offset));
    }
    if parsed.len() < 2 {
        return None;
    }
    let n = parsed.len();
    let mut stops: Vec<crate::GradientStop> = parsed
        .into_iter()
        .enumerate()
        .map(|(i, (color, off))| {
            let offset = off.unwrap_or_else(|| {
                if i == 0 {
                    0.0
                } else if i == n - 1 {
                    1.0
                } else {
                    i as f32 / (n - 1) as f32
                }
            });
            crate::GradientStop {
                color,
                offset: offset.clamp(0.0, 1.0),
            }
        })
        .collect();
    for i in 1..stops.len() {
        if stops[i].offset < stops[i - 1].offset {
            stops[i].offset = stops[i - 1].offset;
        }
    }
    Some(stops)
}

/// Parse `linear-gradient(...)` / `radial-gradient(...)`. `none` and
/// unsupported image values return `None`.
pub fn parse_gradient(value: &str) -> Option<crate::Gradient> {
    let v = value.trim();
    if let Some(body) = strip_function(v, "linear-gradient") {
        let args = split_commas(body);
        let (first, rest) = args.split_first()?;
        let (kind, stops) = match parse_gradient_direction(first) {
            Some(kind) => (kind, rest),
            None => (
                crate::GradientKind::Linear { angle_deg: 180.0 },
                args.as_slice(),
            ),
        };
        return Some(crate::Gradient {
            kind,
            stops: parse_gradient_stops(stops)?,
        });
    }
    if let Some(body) = strip_function(v, "radial-gradient") {
        let args = split_commas(body);
        let mut center = [0.5, 0.5];
        let mut circle = false;
        let mut start = 0;
        if let Some(first) = args.first() {
            let f = first.trim().to_ascii_lowercase();
            circle = f.split_whitespace().any(|word| word == "circle");
            if f.split_whitespace().any(|word| word == "at") {
                if let Some(c) = parse_gradient_center(first) {
                    center = c;
                }
                start = 1;
            } else if f.starts_with("circle")
                || f.starts_with("ellipse")
                || f.starts_with("closest")
                || f.starts_with("farthest")
                || f.starts_with("contain")
                || f.starts_with("cover")
            {
                start = 1;
            }
        }
        let stops = parse_gradient_stops(&args[start..])?;
        return Some(crate::Gradient {
            kind: if circle {
                crate::GradientKind::Radial { center }
            } else {
                crate::GradientKind::Ellipse { center }
            },
            stops,
        });
    }
    None
}

/// Extract `::part(name) { ... }` rules from a scoped stylesheet.
/// Returns `(name, declarations)` pairs. (Multi-name `::part(a b)`
/// splits on whitespace.)
pub fn extract_part_rules(css: &str) -> (String, Vec<(String, Vec<(String, String)>)>) {
    let mut cleaned = String::with_capacity(css.len());
    let mut out = Vec::new();
    let mut rest = css;
    while let Some(pos) = rest.find("::part(") {
        cleaned.push_str(&rest[..pos]);
        let after = &rest[pos + "::part(".len()..];
        let Some(close) = after.find(')') else { break };
        let names = after[..close].trim().to_string();
        let after_close = &after[close + 1..];
        let mut decls = Vec::new();
        let mut consumed = after_close.len();
        if let Some(bs) = after_close.find('{') {
            let inner = &after_close[bs + 1..];
            if let Some(be) = inner.find('}') {
                decls = parse_declarations(&inner[..be]);
                consumed = bs + 1 + be + 1;
            }
        }
        for name in names.split_whitespace() {
            out.push((name.to_string(), decls.clone()));
        }
        // Keep the surrounding selector list structurally intact with
        // a never-matching placeholder (same trick as `::slotted`), so
        // the removed rule's host prefix cannot merge into the next
        // selector.
        cleaned.push_str("\nx-part-never-match {}\n");
        rest = &after_close[consumed..];
    }
    cleaned.push_str(rest);
    (cleaned, out)
}

/// Does element `node` carry `part` name in its `part` attribute?
pub fn matches_part(doc: &dom::Document, node: dom::NodeId, name: &str) -> bool {
    doc.element(node)
        .and_then(|e| e.attr("part"))
        .is_some_and(|p| p.split_whitespace().any(|n| n == name))
}
