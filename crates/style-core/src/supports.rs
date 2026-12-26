//! `@supports` evaluation (css-conditional-3): conditions over
//! property support, with `not`/`and`/`or` combinators and
//! parenthesized conditions. Property support is name-level (value
//! validity is a documented approximation — blocks with unknown
//! properties drop).
//!
//! Keep `SUPPORTED_PROPERTIES` in sync with `decls.rs`'s
//! `apply_declarations` arms.

/// The properties this engine knows how to apply (name-level
/// support for `@supports`).
pub const SUPPORTED_PROPERTIES: &[&str] = &[
    "align-content",
    "align-items",
    "align-self",
    "alignment-baseline",
    "animation",
    "animation-delay",
    "animation-direction",
    "animation-duration",
    "animation-fill-mode",
    "animation-iteration-count",
    "animation-name",
    "animation-play-state",
    "animation-timing-function",
    "aspect-ratio",
    "backdrop-filter",
    "background",
    "background-color",
    "background-image",
    "background-position",
    "background-position-x",
    "background-position-y",
    "background-size",
    "background-repeat",
    "background-origin",
    "background-clip",
    "background-attachment",
    "baseline-shift",
    "block-size",
    "border",
    "border-block",
    "border-block-color",
    "border-block-end",
    "border-block-end-color",
    "border-block-end-style",
    "border-block-end-width",
    "border-block-start",
    "border-block-start-color",
    "border-block-start-style",
    "border-block-start-width",
    "border-block-style",
    "border-block-width",
    "border-bottom",
    "border-bottom-color",
    "border-bottom-left-radius",
    "border-bottom-right-radius",
    "border-bottom-style",
    "border-bottom-width",
    "border-collapse",
    "border-spacing",
    "border-color",
    "border-end-end-radius",
    "border-end-start-radius",
    "border-inline",
    "border-inline-color",
    "border-inline-end",
    "border-inline-end-color",
    "border-inline-end-style",
    "border-inline-end-width",
    "border-inline-start",
    "border-inline-start-color",
    "border-inline-start-style",
    "border-inline-start-width",
    "border-inline-style",
    "border-inline-width",
    "border-left",
    "border-left-color",
    "border-left-style",
    "border-left-width",
    "border-radius",
    "border-right",
    "border-right-color",
    "border-right-style",
    "border-right-width",
    "border-start-end-radius",
    "border-start-start-radius",
    "border-style",
    "border-top",
    "border-top-color",
    "border-top-left-radius",
    "border-top-right-radius",
    "border-top-style",
    "border-top-width",
    "border-width",
    "bottom",
    "box-shadow",
    "box-decoration-break",
    "box-sizing",
    "clear",
    "caret-color",
    "color",
    "column-gap",
    "content",
    "cx",
    "cy",
    "display",
    "fill",
    "fill-opacity",
    "fill-rule",
    "filter",
    "flex",
    "flex-basis",
    "flex-direction",
    "flex-flow",
    "flex-grow",
    "flex-shrink",
    "flex-wrap",
    "float",
    "font-family",
    "font-size",
    "font-style",
    "font-weight",
    "gap",
    "grid-area",
    "grid-auto-columns",
    "grid-auto-flow",
    "grid-auto-rows",
    "grid-column",
    "grid-column-end",
    "grid-column-start",
    "grid-row",
    "grid-row-end",
    "grid-row-start",
    "grid-template-columns",
    "grid-template-rows",
    "height",
    "inline-size",
    "inset",
    "inset-block",
    "inset-block-end",
    "inset-block-start",
    "inset-inline",
    "inset-inline-end",
    "inset-inline-start",
    "justify-content",
    "justify-items",
    "justify-self",
    "left",
    "letter-spacing",
    "line-height",
    "margin",
    "margin-block",
    "margin-block-end",
    "margin-block-start",
    "margin-bottom",
    "margin-inline",
    "margin-inline-end",
    "margin-inline-start",
    "margin-left",
    "margin-right",
    "margin-top",
    "max-block-size",
    "max-height",
    "max-inline-size",
    "max-width",
    "min-block-size",
    "min-height",
    "min-inline-size",
    "min-width",
    "opacity",
    "order",
    "overflow",
    "overflow-block",
    "overflow-inline",
    "overflow-x",
    "overflow-y",
    "padding",
    "padding-block",
    "padding-block-end",
    "padding-block-start",
    "padding-bottom",
    "padding-inline",
    "padding-inline-end",
    "padding-inline-start",
    "padding-left",
    "padding-right",
    "padding-top",
    "place-content",
    "place-items",
    "place-self",
    "position",
    "r",
    "right",
    "rotate",
    "row-gap",
    "rx",
    "ry",
    "scale",
    "stroke",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-opacity",
    "stroke-width",
    "text-align",
    "text-decoration",
    "text-decoration-color",
    "text-decoration-line",
    "text-shadow",
    "text-wrap",
    "text-wrap-mode",
    "top",
    "transform",
    "transform-origin",
    "transition",
    "transition-delay",
    "transition-duration",
    "transition-property",
    "transition-timing-function",
    "translate",
    "vertical-align",
    "white-space",
    "white-space-collapse",
    "width",
    "word-spacing",
    "x",
    "y",
    "z-index",
];

/// Is `name` a supported property (custom properties always count)?
pub fn property_supported(name: &str) -> bool {
    name.starts_with("--") || SUPPORTED_PROPERTIES.contains(&name)
}

/// A parsed `@supports` condition.
#[derive(Clone, Debug, PartialEq)]
pub enum SupportsCondition {
    /// `(property: value)` — name-level support.
    Decl(String, String),
    Not(Box<SupportsCondition>),
    And(Vec<SupportsCondition>),
    Or(Vec<SupportsCondition>),
}

impl SupportsCondition {
    pub fn evaluate(&self) -> bool {
        match self {
            SupportsCondition::Decl(name, _) => property_supported(name),
            SupportsCondition::Not(c) => !c.evaluate(),
            SupportsCondition::And(cs) => cs.iter().all(|c| c.evaluate()),
            SupportsCondition::Or(cs) => cs.iter().any(|c| c.evaluate()),
        }
    }

    /// Parse a condition string: `(display: grid)`, `not (...)`,
    /// `(...) and (...)`, `(...) or (...)`, nested freely.
    pub fn parse(input: &str) -> Option<SupportsCondition> {
        let input = input.trim();
        // Top-level `or` binds loosest, then `and`, then `not`
        // (which binds to the next condition only, per
        // css-conditional-3's grammar).
        for (kw, make) in [(" or ", "or"), (" and ", "and")] {
            let parts = split_top_level(input, kw);
            if parts.len() > 1 {
                let mut cs = Vec::new();
                for part in parts {
                    cs.push(Self::parse(part)?);
                }
                return Some(if make == "or" {
                    SupportsCondition::Or(cs)
                } else {
                    SupportsCondition::And(cs)
                });
            }
        }
        if let Some(rest) = input.strip_prefix("not") {
            let rest = rest.trim_start();
            return Some(SupportsCondition::Not(Box::new(Self::parse(rest)?)));
        }
        // Parenthesized: a nested condition or a declaration.
        let inner = input.strip_prefix('(')?.strip_suffix(')')?.trim();
        if inner.contains(':') && !inner.contains('(') {
            let (name, value) = inner.split_once(':')?;
            let name = name.trim();
            if name.is_empty() {
                return None;
            }
            return Some(SupportsCondition::Decl(
                name.to_string(),
                value.trim().to_string(),
            ));
        }
        Self::parse(inner)
    }
}

/// Split on `sep` at paren depth 0.
fn split_top_level<'a>(input: &'a str, sep: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut last = 0;
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ if depth == 0 && input[i..].starts_with(sep) => {
                out.push(input[last..i].trim());
                i += sep.len();
                last = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(input[last..].trim());
    out
}

/// Split `@supports <condition> { ... }` blocks out of a stylesheet
/// (same extraction model as `@media`).
pub fn split_supports_blocks(css: &str) -> (String, Vec<(SupportsCondition, String)>) {
    let mut cleaned = String::with_capacity(css.len());
    let mut blocks = Vec::new();
    let bytes = css.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if css[i..].starts_with("@supports") {
            let after = &css[i + "@supports".len()..];
            let Some(brace) = after.find('{') else {
                cleaned.push_str(&css[i..]);
                return (cleaned, blocks);
            };
            let cond_text = after[..brace].trim();
            let cond = SupportsCondition::parse(cond_text);
            let block_start = i + "@supports".len() + brace + 1;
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
            if let Some(c) = cond {
                blocks.push((c, block.to_string()));
            }
            i = j;
        } else {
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
    fn declarations_evaluate_by_property() {
        assert!(
            SupportsCondition::parse("(display: grid)")
                .unwrap()
                .evaluate()
        );
        assert!(
            !SupportsCondition::parse("(backface-visibility: hidden)")
                .unwrap()
                .evaluate()
        );
        assert!(SupportsCondition::parse("(--brand: 1)").unwrap().evaluate());
    }

    #[test]
    fn boolean_combinators() {
        assert!(
            SupportsCondition::parse("not (backface-visibility: hidden)")
                .unwrap()
                .evaluate()
        );
        assert!(
            SupportsCondition::parse("(display: grid) and (color: red)")
                .unwrap()
                .evaluate()
        );
        assert!(
            !SupportsCondition::parse("(display: grid) and (backface-visibility: x)")
                .unwrap()
                .evaluate()
        );
        assert!(
            SupportsCondition::parse("(backface-visibility: x) or (display: flex)")
                .unwrap()
                .evaluate()
        );
        assert!(
            SupportsCondition::parse("not (display: grid) or (display: grid)")
                .unwrap()
                .evaluate()
        );
        assert!(!SupportsCondition::parse("(unknown-fn()").is_none() == false);
    }

    #[test]
    fn splits_blocks() {
        let css = "a { color: red; } @supports (display: grid) { b { color: blue; } }";
        let (cleaned, blocks) = split_supports_blocks(css);
        assert_eq!(blocks.len(), 1);
        assert!(blocks[0].0.evaluate());
        assert!(cleaned.contains("a { color: red; }"));
        assert!(!cleaned.contains("@supports"));
    }
}
