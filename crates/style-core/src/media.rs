//! Media queries: parsing and evaluation for the subset the
//! framework supports (css-mediaqueries-3, with level-4 range syntax
//! still out). Supported: media types (`all`/`screen` match, `print`
//! and unknown types never do — this is a screen UA), `not`/`only`
//! prefixes, comma-separated query lists (OR), and the features
//! `(min-|max-)width`, `(min-|max-)height`, exact `width`/`height`,
//! and `orientation` — with px/em/rem and viewport units, joined by
//! `and`. `@media` blocks are extracted textually (shared by the
//! engines) and their rules are stored with the parsed query,
//! evaluated per restyle against the live viewport.

/// A length in a media feature. em/rem resolve to the 16px initial
/// font size (per css-mediaqueries-3 §6.4); viewport units resolve at
/// match time against the viewport itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaLength {
    Px(f32),
    Vw(f32),
    Vh(f32),
    Vmin(f32),
    Vmax(f32),
}

impl MediaLength {
    fn resolve(self, viewport: (f32, f32)) -> f32 {
        match self {
            MediaLength::Px(v) => v,
            MediaLength::Vw(v) => v / 100.0 * viewport.0,
            MediaLength::Vh(v) => v / 100.0 * viewport.1,
            MediaLength::Vmin(v) => v / 100.0 * viewport.0.min(viewport.1),
            MediaLength::Vmax(v) => v / 100.0 * viewport.0.max(viewport.1),
        }
    }

    fn parse(value: &str) -> Option<MediaLength> {
        let value = value.trim();
        let split = value
            .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
            .unwrap_or(value.len());
        let (num, unit) = value.split_at(split);
        let v: f32 = num.parse().ok()?;
        Some(match unit.trim() {
            "" | "px" => MediaLength::Px(v),
            // Spec: em/rem in media queries use the initial font size.
            "em" | "rem" => MediaLength::Px(v * 16.0),
            "vw" => MediaLength::Vw(v),
            "vh" => MediaLength::Vh(v),
            "vmin" => MediaLength::Vmin(v),
            "vmax" => MediaLength::Vmax(v),
            _ => return None,
        })
    }
}

/// One media feature condition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaCondition {
    Width(MediaLength),
    MinWidth(MediaLength),
    MaxWidth(MediaLength),
    Height(MediaLength),
    MinHeight(MediaLength),
    MaxHeight(MediaLength),
    /// `orientation: landscape` — width > height (square is portrait,
    /// per css-mediaqueries-3 §4.4).
    Landscape,
    Portrait,
    /// `prefers-color-scheme: dark` (light matches when not dark).
    /// The UA's flag is engine-set (`set_color_scheme`).
    DarkColorScheme,
    LightColorScheme,
}

impl MediaCondition {
    fn matches(self, viewport: (f32, f32), dark: bool) -> bool {
        match self {
            MediaCondition::Width(l) => viewport.0 == l.resolve(viewport),
            MediaCondition::MinWidth(l) => viewport.0 >= l.resolve(viewport),
            MediaCondition::MaxWidth(l) => viewport.0 <= l.resolve(viewport),
            MediaCondition::Height(l) => viewport.1 == l.resolve(viewport),
            MediaCondition::MinHeight(l) => viewport.1 >= l.resolve(viewport),
            MediaCondition::MaxHeight(l) => viewport.1 <= l.resolve(viewport),
            MediaCondition::Landscape => viewport.0 > viewport.1,
            MediaCondition::Portrait => viewport.0 <= viewport.1,
            MediaCondition::DarkColorScheme => dark,
            MediaCondition::LightColorScheme => !dark,
        }
    }

    /// Parse one parenthesized condition, either `feature: value` or
    /// the level-4 range syntax `(400px <= width < 900px)` /
    /// `(width >= 400px)`. One group can yield several conditions.
    fn parse(inner: &str) -> Option<Vec<MediaCondition>> {
        if !inner.contains(':') {
            return parse_range(inner);
        }
        let (feature, value) = inner.split_once(':')?;
        let feature = feature.trim();
        let value = value.trim();
        Some(vec![match feature {
            "width" => MediaCondition::Width(MediaLength::parse(value)?),
            "min-width" => MediaCondition::MinWidth(MediaLength::parse(value)?),
            "max-width" => MediaCondition::MaxWidth(MediaLength::parse(value)?),
            "height" => MediaCondition::Height(MediaLength::parse(value)?),
            "min-height" => MediaCondition::MinHeight(MediaLength::parse(value)?),
            "max-height" => MediaCondition::MaxHeight(MediaLength::parse(value)?),
            "orientation" => match value {
                "landscape" => MediaCondition::Landscape,
                "portrait" => MediaCondition::Portrait,
                _ => return None,
            },
            "prefers-color-scheme" => match value {
                "dark" => MediaCondition::DarkColorScheme,
                "light" => MediaCondition::LightColorScheme,
                _ => return None,
            },
            _ => return None,
        }])
    }
}

/// A tiny epsilon for the strict range operators (`>` / `<`):
/// css-mediaqueries-4 has no "next representable value" concept we
/// can query, and px-quantized inputs make it exact in practice.
const RANGE_EPS: f32 = 0.02;

/// Level-4 range syntax: `(width >= 400px)`, `(400px < width)`,
/// `(400px <= width < 900px)`. Only width/height features.
fn parse_range(inner: &str) -> Option<Vec<MediaCondition>> {
    let tokens: Vec<&str> = inner.split_whitespace().collect();
    let feature_of = |t: &str| match t {
        "width" => Some(0u8),
        "height" => Some(1u8),
        _ => None,
    };
    let make = |feature: u8, op: &str, l: MediaLength, flip: bool| {
        let lo = matches!(op, ">=" | ">");
        let strict = matches!(op, "<" | ">");
        let l = if strict && (lo != flip) {
            MediaLength::Px(l.resolve((f32::MAX, f32::MAX)) + RANGE_EPS)
        } else if strict {
            MediaLength::Px(l.resolve((f32::MAX, f32::MAX)) - RANGE_EPS)
        } else {
            l
        };
        // Map (feature, direction, value) onto the plain conditions.
        let min = lo != flip;
        match (feature, min) {
            (0, true) => MediaCondition::MinWidth(l),
            (0, false) => MediaCondition::MaxWidth(l),
            (1, true) => MediaCondition::MinHeight(l),
            (1, false) => MediaCondition::MaxHeight(l),
            _ => unreachable!(),
        }
    };
    match tokens.as_slice() {
        // (width >= 400px) or (400px <= width) or (width = 400px)
        [a, op, b] => {
            let op = *op;
            if let Some(f) = feature_of(a) {
                if op == "=" {
                    let l = MediaLength::parse(b)?;
                    return Some(vec![if f == 0 {
                        MediaCondition::Width(l)
                    } else {
                        MediaCondition::Height(l)
                    }]);
                }
                if !matches!(op, "<=" | "<" | ">=" | ">") {
                    return None;
                }
                let l = MediaLength::parse(b)?;
                Some(vec![make(f, op, l, false)])
            } else {
                if !matches!(op, "<=" | "<" | ">=" | ">") {
                    return None;
                }
                let l = MediaLength::parse(a)?;
                let f = feature_of(b)?;
                Some(vec![make(f, op, l, true)])
            }
        }
        // (400px <= width < 900px)
        [a, op1, f, op2, b] => {
            if !matches!(op1, &"<=" | &"<") || !matches!(op2, &"<=" | &"<") {
                return None;
            }
            let lo = MediaLength::parse(a)?;
            let hi = MediaLength::parse(b)?;
            let f = feature_of(f)?;
            let lo = if *op1 == "<" {
                MediaLength::Px(lo.resolve((f32::MAX, f32::MAX)) + RANGE_EPS)
            } else {
                lo
            };
            let hi = if *op2 == "<" {
                MediaLength::Px(hi.resolve((f32::MAX, f32::MAX)) - RANGE_EPS)
            } else {
                hi
            };
            Some(vec![
                if f == 0 {
                    MediaCondition::MinWidth(lo)
                } else {
                    MediaCondition::MinHeight(lo)
                },
                if f == 0 {
                    MediaCondition::MaxWidth(hi)
                } else {
                    MediaCondition::MaxHeight(hi)
                },
            ])
        }
        _ => None,
    }
}

/// One media query: `[not|only] [type] [and (feature)]*`. `not`
/// negates the WHOLE query, type included (css-mediaqueries-3 §3.1).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaQuery {
    pub negate: bool,
    /// The media type's truth: screen/all match, print (and unknown
    /// types) never do.
    pub medium: bool,
    pub conditions: Vec<MediaCondition>,
}

impl MediaQuery {
    /// `not screen and (min-width: 400px)`, `(orientation: landscape)`.
    /// Unsupported syntax makes the whole query match nothing
    /// (conservative: the block is dropped) — `None`.
    pub fn parse(input: &str) -> Option<MediaQuery> {
        let mut query = MediaQuery {
            negate: false,
            medium: true,
            conditions: Vec::new(),
        };
        let mut rest = input.trim();

        // Prefixes: `not` / `only` (level-3 legacy gate).
        for (kw, is_not) in [("not", true), ("only", false)] {
            if let Some(after) = strip_keyword(rest, kw) {
                query.negate = is_not;
                rest = after;
                break;
            }
        }

        // Optional media type (an identifier, not a condition).
        if !rest.starts_with('(') {
            let (word, after) = take_ident(rest)?;
            // Unknown types (tv, speech, …) never match, per
            // css-mediaqueries-3 — but they parse.
            query.medium = matches!(word, "all" | "screen");
            rest = after;
            if !rest.is_empty() {
                rest = strip_keyword(rest, "and")?;
                if !rest.starts_with('(') {
                    return None;
                }
            }
        }

        // `(feature: value)` conditions joined by `and`.
        let mut rest = rest.trim_start();
        while rest.starts_with('(') {
            let end = rest.find(')')?;
            let conds = MediaCondition::parse(rest[1..end].trim())?;
            query.conditions.extend(conds);
            rest = rest[end + 1..].trim_start();
            if rest.is_empty() {
                break;
            }
            rest = strip_keyword(rest, "and")?.trim_start();
            if !rest.starts_with('(') {
                return None;
            }
        }
        if !rest.is_empty() {
            return None;
        }
        Some(query)
    }

    pub fn matches(&self, viewport: (f32, f32), dark: bool) -> bool {
        let result = self.medium && self.conditions.iter().all(|c| c.matches(viewport, dark));
        result != self.negate
    }
}

/// A comma-separated media query list: matches when ANY query does
/// (css-mediaqueries-3 §3.1).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaQueryList(pub Vec<MediaQuery>);

impl MediaQueryList {
    pub fn parse(input: &str) -> Option<MediaQueryList> {
        let mut queries = Vec::new();
        for part in input.split(',') {
            queries.push(MediaQuery::parse(part)?);
        }
        (!queries.is_empty()).then_some(MediaQueryList(queries))
    }

    pub fn matches(&self, viewport: (f32, f32), dark: bool) -> bool {
        self.0.iter().any(|q| q.matches(viewport, dark))
    }
}

/// `keyword` at the start, on a word boundary (the next char is not
/// an identifier char); returns the rest, trimmed.
fn strip_keyword<'a>(input: &'a str, keyword: &str) -> Option<&'a str> {
    let after = input.strip_prefix(keyword)?;
    if after.starts_with(|c: char| c.is_alphanumeric() || c == '-' || c == '_') {
        return None;
    }
    Some(after.trim_start())
}

/// A leading CSS identifier; returns (ident, rest-trimmed).
fn take_ident(input: &str) -> Option<(&str, &str)> {
    let end = input
        .find(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'))
        .unwrap_or(input.len());
    let (word, rest) = input.split_at(end);
    if word.is_empty() {
        None
    } else {
        Some((word, rest.trim_start()))
    }
}

/// Split `@media <query> { ... }` blocks out of a stylesheet:
/// returns the css with the blocks removed and `(query, block)`
/// pairs. Nested braces inside blocks are balanced.
pub fn split_media_blocks(css: &str) -> (String, Vec<(MediaQueryList, String)>) {
    let mut cleaned = String::with_capacity(css.len());
    let mut blocks = Vec::new();
    let bytes = css.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if css[i..].starts_with("@media") {
            let after = &css[i + "@media".len()..];
            // Query: up to the opening brace.
            let Some(brace) = after.find('{') else {
                cleaned.push_str(&css[i..]);
                return (cleaned, blocks);
            };
            let query_text = after[..brace].trim();
            let query = MediaQueryList::parse(query_text);
            // Balanced block extraction.
            let block_start = i + "@media".len() + brace + 1;
            let mut depth = 1;
            let mut j = block_start;
            while j < bytes.len() && depth > 0 {
                match bytes[j] {
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            let block = &css[block_start..j.saturating_sub(1)];
            if let Some(q) = query {
                blocks.push((q, block.to_string()));
            }
            i = j;
        } else {
            // Copy up to the next '@' or end. A non-@media at-rule
            // (e.g. @keyframes) passes through — step over its '@'
            // so the scan always makes progress.
            let next = css[i..].find('@').map(|p| i + p).unwrap_or(bytes.len());
            if next == i {
                cleaned.push('@');
                i += 1;
            } else {
                cleaned.push_str(&css[i..next]);
                i = next;
            }
        }
    }
    (cleaned, blocks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_evaluates() {
        let q = MediaQueryList::parse("(min-width: 400px) and (max-width: 800px)").unwrap();
        assert!(q.matches((500.0, 100.0), false));
        assert!(q.matches((400.0, 100.0), false));
        assert!(!q.matches((300.0, 100.0), false));
        assert!(!q.matches((900.0, 100.0), false));

        let h = MediaQueryList::parse("(min-height: 600px)").unwrap();
        assert!(h.matches((10.0, 700.0), false));
        assert!(!h.matches((10.0, 500.0), false));
    }

    #[test]
    fn query_lists_are_or() {
        let q = MediaQueryList::parse("(max-width: 400px), (min-width: 800px)").unwrap();
        assert!(q.matches((300.0, 0.0), false));
        assert!(q.matches((900.0, 0.0), false));
        assert!(!q.matches((600.0, 0.0), false));
    }

    #[test]
    fn not_negates_the_whole_query() {
        let q = MediaQueryList::parse("not (min-width: 400px)").unwrap();
        assert!(q.matches((300.0, 0.0), false));
        assert!(!q.matches((500.0, 0.0), false));

        // `not` covers the type too: `not screen` never matches.
        let q = MediaQueryList::parse("not screen").unwrap();
        assert!(!q.matches((500.0, 500.0), false));
    }

    #[test]
    fn media_types() {
        assert!(
            MediaQueryList::parse("screen")
                .unwrap()
                .matches((1.0, 1.0), false)
        );
        assert!(
            MediaQueryList::parse("all")
                .unwrap()
                .matches((1.0, 1.0), false)
        );
        assert!(
            MediaQueryList::parse("only screen and (min-width: 10px)")
                .unwrap()
                .matches((100.0, 0.0), false)
        );
        assert!(
            !MediaQueryList::parse("print")
                .unwrap()
                .matches((100.0, 0.0), false)
        );
        let tv = MediaQueryList::parse("tv").unwrap();
        assert!(
            !tv.matches((100.0, 100.0), false),
            "unknown types never match"
        );
    }

    #[test]
    fn units_and_orientation() {
        let em = MediaQueryList::parse("(min-width: 40em)").unwrap();
        assert!(em.matches((641.0, 0.0), false), "40em = 640px");
        assert!(!em.matches((639.0, 0.0), false));

        let vw = MediaQueryList::parse("(min-width: 50vw)").unwrap();
        assert!(vw.matches((100.0, 0.0), false), "50vw of 100 = 50 <= 100");
        assert!(
            !MediaQueryList::parse("(min-width: 200vw)")
                .unwrap()
                .matches((100.0, 0.0), false)
        );
        assert!(
            MediaQueryList::parse("(min-height: 50vh)")
                .unwrap()
                .matches((0.0, 80.0), false)
        );

        let land = MediaQueryList::parse("(orientation: landscape)").unwrap();
        assert!(land.matches((500.0, 400.0), false));
        assert!(!land.matches((400.0, 500.0), false));
        assert!(!land.matches((400.0, 400.0), false), "square is portrait");
    }

    #[test]
    fn unsupported_features_are_dropped() {
        assert!(MediaQueryList::parse("(aspect-ratio: 1/1)").is_none());
        assert!(MediaQueryList::parse("(hover: hover)").is_none());
        assert!(MediaQueryList::parse("(min-width: 400px) or (min-height: 2px)").is_none());
    }

    #[test]
    fn split_extracts_balanced_blocks() {
        let css =
            "a { color: red; } @media (min-width: 100px) { b { color: blue; } } c { margin: 1px; }";
        let (cleaned, blocks) = split_media_blocks(css);
        assert_eq!(blocks.len(), 1);
        assert!(blocks[0].0.matches((200.0, 0.0), false));
        assert!(!blocks[0].0.matches((50.0, 0.0), false));
        assert!(cleaned.contains("a { color: red; }"));
        assert!(cleaned.contains("c { margin: 1px; }"));
        assert!(!cleaned.contains("@media"));
    }
}

#[cfg(test)]
mod range_and_scheme_tests {
    use super::*;

    #[test]
    fn range_syntax() {
        let q = MediaQueryList::parse("(width >= 400px)").unwrap();
        assert!(q.matches((400.0, 0.0), false));
        assert!(!q.matches((399.0, 0.0), false));

        let q = MediaQueryList::parse("(width > 400px)").unwrap();
        assert!(q.matches((401.0, 0.0), false));
        assert!(!q.matches((400.0, 0.0), false), "strictly greater");

        let q = MediaQueryList::parse("(400px <= width < 900px)").unwrap();
        assert!(q.matches((500.0, 0.0), false));
        assert!(q.matches((400.0, 0.0), false));
        assert!(!q.matches((900.0, 0.0), false), "strictly less");

        let q = MediaQueryList::parse("(700px >= height)").unwrap();
        assert!(q.matches((0.0, 700.0), false));
        assert!(!q.matches((0.0, 701.0), false));
    }

    #[test]
    fn prefers_color_scheme() {
        let dark = MediaQueryList::parse("(prefers-color-scheme: dark)").unwrap();
        let light = MediaQueryList::parse("(prefers-color-scheme: light)").unwrap();
        assert!(dark.matches((0.0, 0.0), true));
        assert!(!dark.matches((0.0, 0.0), false));
        assert!(light.matches((0.0, 0.0), false));
        assert!(!light.matches((0.0, 0.0), true));
    }
}
