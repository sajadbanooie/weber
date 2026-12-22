//! A small `calc()` parser: `+ - * /`, parentheses, and length
//! leaves (px, %, em, rem). Enough for the box model; nested
//! calc() and non-length functions (min/max/clamp) are future work.

use crate::{CalcNode, Length};

/// Parse a `calc(...)` string (including the `calc()` wrapper) into
/// an expression tree.
pub fn parse_calc(input: &str) -> Option<Length> {
    let inner = input.trim();
    let inner = inner
        .strip_prefix("calc(")
        .and_then(|s| s.strip_suffix(')'))?;
    let tokens = tokenize(inner)?;
    let mut parser = Parser { tokens, pos: 0 };
    let node = parser.expr()?;
    if parser.pos != parser.tokens.len() {
        return None; // trailing garbage
    }
    Some(Length::Calc(Box::new(node)))
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f32),
    Length(Length),
    Op(char),
    LParen,
    RParen,
    Comma,
    /// `min` / `max` / `clamp` (followed by `(`).
    Func(String),
}

fn tokenize(s: &str) -> Option<Vec<Tok>> {
    let mut toks = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        match c {
            '+' | '-' | '*' | '/' => {
                toks.push(Tok::Op(c));
                i += 1;
            }
            '(' => {
                toks.push(Tok::LParen);
                i += 1;
            }
            ')' => {
                toks.push(Tok::RParen);
                i += 1;
            }
            ',' => {
                toks.push(Tok::Comma);
                i += 1;
            }
            'a'..='z' | 'A'..='Z' => {
                let start = i;
                while i < chars.len() && chars[i].is_ascii_alphabetic() {
                    i += 1;
                }
                let name: String = chars[start..i].iter().collect();
                toks.push(Tok::Func(name));
            }
            '0'..='9' | '.' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                    i += 1;
                }
                let num: f32 = chars[start..i].iter().collect::<String>().parse().ok()?;
                if i < chars.len() && chars[i] == '%' {
                    toks.push(Tok::Length(Length::Percent(num)));
                    i += 1;
                } else {
                    // Unit: letters immediately following the number.
                    let ustart = i;
                    while i < chars.len() && chars[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let unit: String = chars[ustart..i].iter().collect();
                    let len = match unit.as_str() {
                        "" => Tok::Num(num),
                        "px" => Tok::Length(Length::Px(num)),
                        "em" => Tok::Length(Length::Em(num)),
                        "rem" => Tok::Length(Length::Rem(num)),
                        "ex" => Tok::Length(Length::Ex(num)),
                        "ch" => Tok::Length(Length::Ch(num)),
                        "lh" => Tok::Length(Length::Lh(num)),
                        "rlh" => Tok::Length(Length::Rlh(num)),
                        _ => return None, // unsupported unit
                    };
                    toks.push(len);
                }
            }
            _ => return None,
        }
    }
    Some(toks)
}

struct Parser {
    tokens: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.tokens.get(self.pos).cloned();
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    /// expr := term (('+' | '-') term)*
    fn expr(&mut self) -> Option<CalcNode> {
        let mut lhs = self.term()?;
        loop {
            match self.peek() {
                Some(Tok::Op('+')) => {
                    self.next();
                    lhs = CalcNode::Add(Box::new(lhs), Box::new(self.term()?));
                }
                Some(Tok::Op('-')) => {
                    self.next();
                    lhs = CalcNode::Sub(Box::new(lhs), Box::new(self.term()?));
                }
                _ => break,
            }
        }
        Some(lhs)
    }

    /// term := factor (('*' | '/') factor)*
    fn term(&mut self) -> Option<CalcNode> {
        let mut lhs = self.factor()?;
        loop {
            match self.peek() {
                Some(Tok::Op('*')) => {
                    self.next();
                    let rhs = self.number()?;
                    lhs = CalcNode::Mul(Box::new(lhs), rhs);
                }
                Some(Tok::Op('/')) => {
                    self.next();
                    let rhs = self.number()?;
                    lhs = CalcNode::Div(Box::new(lhs), rhs);
                }
                _ => break,
            }
        }
        Some(lhs)
    }

    fn factor(&mut self) -> Option<CalcNode> {
        // A leading bare number multiplies the following factor:
        // `2 * 10px`.
        if let Some(Tok::Num(n)) = self.peek() {
            let n = *n;
            self.next();
            if matches!(self.peek(), Some(Tok::Op('*'))) {
                self.next();
                let inner = self.factor()?;
                return Some(CalcNode::Mul(Box::new(inner), n));
            }
            return None; // bare number in an additive position
        }
        match self.next()? {
            Tok::Length(l) => Some(CalcNode::Leaf(l)),
            Tok::LParen => {
                let node = self.expr()?;
                match self.next()? {
                    Tok::RParen => Some(node),
                    _ => None,
                }
            }
            Tok::Func(name) => {
                // min(a, b, …) / max(a, b, …) / clamp(lo, v, hi)
                let mut args = Vec::new();
                match self.next()? {
                    Tok::LParen => {}
                    _ => return None,
                }
                loop {
                    args.push(self.expr()?);
                    match self.next()? {
                        Tok::Comma => continue,
                        Tok::RParen => break,
                        _ => return None,
                    }
                }
                match (name.as_str(), args.len()) {
                    ("min", n) if n >= 1 => Some(CalcNode::Min(args)),
                    ("max", n) if n >= 1 => Some(CalcNode::Max(args)),
                    ("clamp", 3) => {
                        let mut it = args.into_iter();
                        Some(CalcNode::Clamp(
                            Box::new(it.next().unwrap()),
                            Box::new(it.next().unwrap()),
                            Box::new(it.next().unwrap()),
                        ))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn number(&mut self) -> Option<f32> {
        match self.next()? {
            Tok::Num(n) => Some(n),
            Tok::LParen => {
                let node = self.expr()?;
                match self.next()? {
                    Tok::RParen => None, // expression where a number was required
                    _ => None,
                }
                .or_else(|| {
                    let _ = node;
                    None
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(s: &str, base: f32, font: f32) -> f32 {
        match parse_calc(s).unwrap() {
            Length::Calc(node) => Length::eval_calc(&node, base, font),
            other => other.resolve(base, font, -1.0),
        }
    }

    #[test]
    fn simple_arithmetic() {
        assert_eq!(eval("calc(10px + 5px)", 0.0, 16.0), 15.0);
        assert_eq!(eval("calc(10px - 3px)", 0.0, 16.0), 7.0);
        assert_eq!(eval("calc(2 * 10px)", 0.0, 16.0), 20.0);
        assert_eq!(eval("calc(20px / 4)", 0.0, 16.0), 5.0);
    }

    #[test]
    fn mixed_units_against_base() {
        // 100% of 200 minus 20px
        assert_eq!(eval("calc(100% - 20px)", 200.0, 16.0), 180.0);
        // 2em at font 20
        assert_eq!(eval("calc(2em + 5px)", 0.0, 20.0), 45.0);
        // rem uses the root size
        assert_eq!(eval("calc(1rem - 16px)", 0.0, 99.0), 0.0);
    }

    #[test]
    fn parentheses() {
        assert_eq!(eval("calc((10px + 5px) * 2)", 0.0, 16.0), 30.0);
        assert_eq!(eval("calc(50% + (10px - 5px))", 100.0, 16.0), 55.0);
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_calc("calc()").is_none());
        assert!(parse_calc("calc(10px ++ 5px)").is_none());
        assert!(parse_calc("calc(10vw)").is_none());
        assert!(parse_calc("10px").is_none());
    }
}

#[cfg(test)]
mod fns_and_units_tests {
    use super::*;

    fn eval(s: &str, base: f32, font: f32) -> f32 {
        match parse_calc(s).unwrap() {
            Length::Calc(node) => Length::eval_calc(&node, base, font),
            other => other.resolve(base, font, -1.0),
        }
    }

    #[test]
    fn min_max_clamp() {
        assert_eq!(eval("calc(min(10px, 20px, 5px))", 0.0, 16.0), 5.0);
        assert_eq!(eval("calc(max(10px, 20px, 5px))", 0.0, 16.0), 20.0);
        assert_eq!(eval("calc(clamp(10px, 50%, 40px))", 100.0, 16.0), 40.0);
        assert_eq!(eval("calc(clamp(10px, 4px, 40px))", 100.0, 16.0), 10.0);
        assert_eq!(eval("calc(min(100%, 200px) + 10px)", 500.0, 16.0), 210.0);
        assert_eq!(eval("calc(2 * max(10px, 3em))", 0.0, 10.0), 60.0);
    }

    #[test]
    fn font_relative_units() {
        assert_eq!(eval("calc(2ex + 1px)", 0.0, 16.0), 17.0, "ex = 0.5em");
        assert_eq!(eval("calc(4ch)", 0.0, 10.0), 20.0, "ch = 0.5em");
        assert_eq!(eval("calc(1lh)", 0.0, 20.0), 24.0, "lh = 1.2em");
        assert_eq!(eval("calc(1rlh)", 0.0, 20.0), 19.2, "rlh = 1.2rem");
    }
}
