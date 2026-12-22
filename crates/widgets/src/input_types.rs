//! Value syntax and stepping shared by single-line inputs and sliders.
use dom::ElementData;

pub(crate) fn kind(el: &ElementData) -> String {
    el.attr("type").unwrap_or("text").to_ascii_lowercase()
}

fn digits(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|c| c.is_ascii_digit())
}

fn year(s: &str) -> Option<u64> {
    (s.len() >= 4 && digits(s, s.len()))
        .then(|| s.parse().ok())
        .flatten()
        .filter(|&y| y > 0)
}

fn leap(y: u64) -> bool {
    y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400))
}

pub(crate) fn month(s: &str) -> Option<(u64, u8)> {
    let (y, m) = s.split_once('-')?;
    let m = digits(m, 2).then(|| m.parse().ok()).flatten()?;
    (1..=12).contains(&m).then_some((year(y)?, m))
}

pub(crate) fn date(s: &str) -> bool {
    date_parts(s).is_some()
}

pub(crate) fn date_parts(s: &str) -> Option<(u64, u8, u8)> {
    let (ym, day) = s.rsplit_once('-')?;
    let (year, month) = month(ym)?;
    if !digits(day, 2) {
        return None;
    }
    let day = day.parse().ok()?;
    (1..=days(year, month))
        .contains(&day)
        .then_some((year, month, day))
}

pub(crate) fn days(y: u64, m: u8) -> u8 {
    match m {
        2 if leap(y) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn week(s: &str) -> bool {
    let Some((y, w)) = s.split_once("-W") else {
        return false;
    };
    let Some(y) = year(y) else { return false };
    // Gregorian weekdays repeat every 400 years. Monday is zero.
    let n = (y - 1) % 400;
    let jan1 = (n + n / 4 - n / 100) % 7;
    let last = if jan1 == 3 || (jan1 == 2 && leap(y)) {
        53
    } else {
        52
    };
    digits(w, 2) && (1..=last).contains(&w.parse().unwrap_or(0))
}

fn time(s: &str) -> bool {
    let mut parts = s.split(':');
    let h = parts.next().unwrap_or("");
    let m = parts.next().unwrap_or("");
    if !digits(h, 2) || h >= "24" || !digits(m, 2) || m >= "60" {
        return false;
    }
    let Some(sec) = parts.next() else { return true };
    let (sec, frac) = sec
        .split_once('.')
        .map_or((sec, None), |(s, f)| (s, Some(f)));
    parts.next().is_none()
        && digits(sec, 2)
        && sec < "60"
        && frac.is_none_or(|f| (1..=3).contains(&f.len()) && digits(f, f.len()))
}

fn number(s: &str) -> Option<f64> {
    if s.starts_with('+') || s.split(['e', 'E']).next()?.ends_with('.') {
        return None;
    }
    s.parse::<f64>().ok().filter(|n| n.is_finite())
}

pub(crate) fn sanitize(el: &ElementData, s: &str) -> String {
    let ty = kind(el);
    let valid = match ty.as_str() {
        "number" => number(s).is_some(),
        "date" => date(s),
        "week" => week(s),
        "month" => month(s).is_some(),
        "time" => time(s),
        "datetime-local" => {
            return s
                .split_once(['T', ' '])
                .filter(|(d, t)| date(d) && time(t))
                .map(|(d, t)| format!("{d}T{t}"))
                .unwrap_or_default();
        }
        "color" => {
            return if s.len() == 7
                && s.starts_with('#')
                && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
            {
                s.to_ascii_lowercase()
            } else {
                "#000000".into()
            };
        }
        "email" | "url" => {
            let clean = s.replace(['\r', '\n'], "");
            if ty == "email" && el.attr("multiple").is_some() {
                return clean
                    .split(',')
                    .map(str::trim_ascii)
                    .collect::<Vec<_>>()
                    .join(",");
            }
            return clean.trim_ascii().into();
        }
        "search" | "tel" => return s.replace(['\r', '\n'], ""),
        _ => true,
    };
    if valid { s.into() } else { String::new() }
}

pub(crate) struct Scale {
    pub min: f64,
    pub max: f64,
    step: Option<f64>,
    base: f64,
}

impl Scale {
    pub fn new(el: &ElementData, slider: bool) -> Self {
        let min = el.attr("min").and_then(number);
        let base = min
            .or_else(|| {
                el.attr("data-default-value")
                    .or_else(|| el.attr("value"))
                    .and_then(number)
            })
            .unwrap_or(0.);
        let min = min.unwrap_or(if slider { 0. } else { f64::MIN });
        let max = el
            .attr("max")
            .and_then(number)
            .unwrap_or(if slider { 100. } else { f64::MAX })
            .max(min);
        let step = el.attr("step").unwrap_or("");
        let step = (!step.eq_ignore_ascii_case("any"))
            .then(|| number(step).filter(|&n| n > 0.).unwrap_or(1.));
        Self {
            min,
            max,
            base,
            step,
        }
    }

    pub fn position(&self, value: &str) -> f64 {
        number(value)
            .unwrap_or(self.min / 2. + self.max / 2.)
            .clamp(self.min, self.max)
    }

    pub fn adjust(&self, value: f64, direction: i32) -> String {
        let mut v = value.clamp(self.min, self.max);
        let direction = if v != value { 0 } else { direction };
        if let Some(step) = self.step {
            let index = (v - self.base) / step;
            let nearest = index.round();
            let aligned = (index - nearest).abs() < 1e-9;
            let i = match direction {
                0 => (index + 0.5).floor(),
                _ if aligned => nearest + f64::from(direction),
                1 => index.ceil(),
                _ => index.floor(),
            };
            // Bound the step index before multiplying. For example, the
            // interval 0.1..=0.3 contains two full steps of 0.1.
            let lo = ((self.min - self.base) / step - 1e-9).ceil();
            let hi = ((self.max - self.base) / step + 1e-9).floor();
            let next = self.base + i.max(lo).min(hi) * step;
            if next.is_finite() {
                // Remove binary arithmetic noise from decimal steps.
                v = format!("{next:.14e}").parse::<f64>().unwrap_or(v);
            }
        } else {
            v += f64::from(direction)
        }
        v.clamp(self.min, self.max).to_string()
    }
}
