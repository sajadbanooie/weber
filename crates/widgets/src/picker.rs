//! In-app modal pickers. A window reuses one dialog and its row/cell nodes.
use crate::input_types::{date, date_parts, days, kind, month};
use dom::NodeId;
use std::{cell::RefCell, path::PathBuf, rc::Rc, time::SystemTime};
use ui::{Event, InputData, InputKind, Window};

#[derive(Default, Clone)]
pub(crate) struct Pickers(Rc<RefCell<Option<Dialog>>>);

impl Pickers {
    pub fn bind(&self, w: &mut Window, host: NodeId) {
        let shared = self.0.clone();
        w.add_event_listener(host, move |w, ev| {
            if !matches!(&ev.event, Event::Custom {name,target,..} if name=="show-picker" && *target==host) {
                return;
            }
            let Some(choice) = Choice::new(w, host) else {return};
            let mut state = shared.borrow_mut();
            let dialog = state.get_or_insert_with(|| {
                let doc = w.document();
                let node = doc.create_element("dialog");
                doc.set_attribute(node, "tabindex", "-1");
                doc.set_attribute(node, "aria-modal", "true");
                let shared = shared.clone();
                w.add_event_listener(node, move |w, ev| {
                    if let Some(dialog) = shared.borrow_mut().as_mut() {
                        dialog.event(w,ev);
                    }
                });
                Dialog {node, host, rows:vec![],choice:None}
            });
            if dialog.choice.is_some() { return; }
            dialog.host = host;
            dialog.choice = Some(choice);
            let doc=w.document();
            let parent=doc.query_selector("body").unwrap_or(doc.root());
            doc.append(parent,dialog.node);
            dialog.render(w);
            w.show_modal(dialog.node);
        });
    }
}

struct Dialog {
    node: NodeId,
    host: NodeId,
    rows: Vec<(NodeId, Vec<NodeId>)>,
    choice: Option<Choice>,
}

enum Choice {
    Date {
        year: u64,
        month: u8,
        selected: String,
        min: String,
        max: String,
    },
    Color([u8; 3]),
    File(Files),
}

struct Files {
    dir: PathBuf,
    entries: Vec<(PathBuf, bool)>,
    page: usize,
    selected: Option<PathBuf>,
    error: bool,
}

const PAGE: usize = 7;
impl Files {
    fn read(dir: PathBuf) -> Self {
        let mut entries = vec![];
        let result = std::fs::read_dir(&dir);
        let error = result.is_err();
        if let Ok(list) = result {
            for entry in list.flatten() {
                let path = entry.path();
                if path
                    .file_name()
                    .is_none_or(|s| s.to_string_lossy().starts_with('.'))
                {
                    continue;
                }
                let folder = path.is_dir();
                if folder || path.is_file() {
                    entries.push((path, folder));
                }
            }
            entries.sort_by(|(a, ad), (b, bd)| bd.cmp(ad).then_with(|| a.cmp(b)));
        }
        Self {
            dir,
            entries,
            page: 0,
            selected: None,
            error,
        }
    }
}

fn today() -> (u64, u8, u8) {
    let mut n = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        / 86400;
    let mut y = 1970;
    let mut m = 1;
    while n >= u64::from(days(y, m)) {
        n -= u64::from(days(y, m));
        m += 1;
        if m == 13 {
            y += 1;
            m = 1;
        }
    }
    (y, m, n as u8 + 1)
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}
fn rgb(s: &str) -> Option<[u8; 3]> {
    if !s.is_ascii() || s.len() != 7 || !s.starts_with('#') {
        return None;
    }
    Some([
        u8::from_str_radix(&s[1..3], 16).ok()?,
        u8::from_str_radix(&s[3..5], 16).ok()?,
        u8::from_str_radix(&s[5..], 16).ok()?,
    ])
}

fn within_date_bounds(value: &str, min: &str, max: &str) -> bool {
    date_parts(value).is_some_and(|date| {
        date_parts(min).is_none_or(|min| date >= min)
            && date_parts(max).is_none_or(|max| date <= max)
    })
}

impl Choice {
    fn new(w: &mut Window, host: NodeId) -> Option<Self> {
        let doc = w.document().dom();
        let el = doc.element(host)?;
        if el.attr("disabled").is_some() || doc.is_inert(host) {
            return None;
        }
        let value = el.attr("value").unwrap_or("");
        match kind(el).as_str() {
            "file" => Some(Self::File(Files::read(
                std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            ))),
            _ if el.attr("readonly").is_some() => None,
            "color" => Some(Self::Color(rgb(value).unwrap_or_default())),
            "date" => {
                let (y, m, d) = today();
                let bound = |key| el.attr(key).filter(|v| date(v)).unwrap_or("").to_owned();
                let min = bound("min");
                let max = bound("max");
                let mut selected = if date(value) {
                    value.to_owned()
                } else {
                    format!("{y:04}-{m:02}-{d:02}")
                };
                if !min.is_empty() && date_parts(&selected) < date_parts(&min) {
                    selected = min.clone()
                }
                if !max.is_empty() && date_parts(&selected) > date_parts(&max) {
                    selected = max.clone()
                }
                let (year, month) = month(selected.rsplit_once('-')?.0)?;
                Some(Self::Date {
                    year,
                    month,
                    selected,
                    min,
                    max,
                })
            }
            _ => None,
        }
    }

    fn ty(&self) -> &'static str {
        match self {
            Self::Date { .. } => "date",
            Self::Color(_) => "color",
            Self::File(_) => "file",
        }
    }
}

struct Cell {
    label: String,
    action: String,
    style: String,
}

impl Cell {
    fn label(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            action: String::new(),
            style: String::new(),
        }
    }
    fn button(label: impl Into<String>, action: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            action: action.into(),
            style: "background:var(--popup-item-background, #edf2f7);".into(),
        }
    }
    fn selected(mut self, yes: bool) -> Self {
        if yes {
            self.style = "background:var(--popup-selected-background, #195abb);color:var(--popup-selected-color, white);".into()
        }
        self
    }
}

impl Choice {
    fn rows(&self) -> Vec<Vec<Cell>> {
        let mut rows = vec![];
        match self {
            Self::Date {
                year,
                month,
                selected,
                min,
                max,
            } => {
                let (y, m) = (*year, *month);
                let names = [
                    "January",
                    "February",
                    "March",
                    "April",
                    "May",
                    "June",
                    "July",
                    "August",
                    "September",
                    "October",
                    "November",
                    "December",
                ];
                rows.push(vec![
                    Cell::button("«", "prev-year"),
                    Cell::button("‹", "prev-month"),
                    Cell {
                        label: format!("{} {y}", names[m as usize - 1]),
                        action: String::new(),
                        style: "flex:4; font-weight:bold;".into(),
                    },
                    Cell::button("›", "next-month"),
                    Cell::button("»", "next-year"),
                ]);
                rows.push(
                    ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]
                        .map(Cell::label)
                        .into(),
                );
                let n = (y - 1) % 400;
                let first =
                    (n + n / 4 - n / 100 + (1..m).map(|i| u64::from(days(y, i))).sum::<u64>()) % 7;
                for week in 0..6 {
                    let mut row = vec![];
                    for wd in 0..7 {
                        let d = week * 7 + wd + 1 - first as i32;
                        if d < 1 || d > i32::from(days(y, m)) {
                            row.push(Cell::label(""));
                            continue;
                        }
                        let value = format!("{y:04}-{m:02}-{d:02}");
                        if !within_date_bounds(&value, min, max) {
                            let mut cell = Cell::label(d.to_string());
                            cell.style = "color:#aab2bf;".into();
                            row.push(cell);
                        } else {
                            row.push(
                                Cell::button(d.to_string(), &value).selected(&value == selected),
                            );
                        }
                    }
                    rows.push(row);
                }
            }
            Self::Color(color) => {
                let value = hex(*color);
                rows.push(vec![
                    Cell {
                        label: String::new(),
                        action: String::new(),
                        style: format!("background:{value};"),
                    },
                    Cell::label(value),
                ]);
                for palette in [
                    [
                        "#000000", "#475569", "#94a3b8", "#cbd5e1", "#e2e8f0", "#ffffff",
                    ],
                    [
                        "#dc2626", "#ea580c", "#eab308", "#16a34a", "#0891b2", "#2563eb",
                    ],
                    [
                        "#991b1b", "#92400e", "#166534", "#0f766e", "#4338ca", "#9333ea",
                    ],
                    [
                        "#fda4af", "#fdba74", "#fde68a", "#86efac", "#7dd3fc", "#c4b5fd",
                    ],
                ] {
                    rows.push(
                        palette
                            .map(|s| Cell {
                                label: String::new(),
                                action: s.into(),
                                style: format!("background:{s};border:1px solid #a0aec0;"),
                            })
                            .into(),
                    );
                }
                for (idx, channel) in ["Red", "Green", "Blue"].iter().enumerate() {
                    let mut row = vec![Cell::label(*channel)];
                    for delta in [-16, -1, 0, 1, 16] {
                        row.push(if delta == 0 {
                            Cell::label(color[idx].to_string())
                        } else {
                            Cell::button(format!("{delta:+}"), format!("rgb-{idx}-{delta}"))
                        });
                    }
                    rows.push(row);
                }
            }
            Self::File(files) => {
                rows.push(vec![
                    Cell::button("Parent", "up"),
                    Cell {
                        label: files.dir.display().to_string(),
                        action: String::new(),
                        style: "flex:4;".into(),
                    },
                ]);
                if files.entries.is_empty() {
                    rows.push(vec![Cell::label(if files.error {
                        "Cannot read folder"
                    } else {
                        "Empty folder"
                    })]);
                }
                for (i, (path, dir)) in files
                    .entries
                    .iter()
                    .enumerate()
                    .skip(files.page * PAGE)
                    .take(PAGE)
                {
                    let name = path.file_name().unwrap().to_string_lossy();
                    let label = if *dir {
                        format!("{name}/")
                    } else {
                        name.into_owned()
                    };
                    let mut cell = Cell::button(label, format!("entry-{i}"))
                        .selected(files.selected.as_ref() == Some(path));
                    cell.style.push_str("text-align:left; padding-left:8px;");
                    rows.push(vec![cell]);
                }
                rows.push(vec![
                    Cell::button("Previous", "prev"),
                    Cell::label(format!(
                        "{} / {}",
                        files.page + 1,
                        files.entries.len().div_ceil(PAGE).max(1)
                    )),
                    Cell::button("Next", "next"),
                ]);
            }
        }
        let ready = match self {
            Self::File(f) => f.selected.is_some(),
            Self::Date {
                selected, min, max, ..
            } => within_date_bounds(selected, min, max),
            Self::Color(_) => true,
        };
        let ok = if matches!(self, Self::File(_)) {
            "Open"
        } else {
            "Apply"
        };
        rows.push(vec![
            Cell::button("Cancel", "cancel"),
            if ready {
                Cell::button(ok, "apply").selected(true)
            } else {
                Cell::label(ok)
            },
        ]);
        rows
    }
}

impl Dialog {
    fn render(&mut self, w: &mut Window) {
        let choice = self.choice.as_ref().unwrap();
        let rows = choice.rows();
        let (vw, vh) = w.viewport();
        let width = (vw - 16.).clamp(180., 368.);
        let height = ((vh - 48.) / rows.len() as f32).clamp(22., 36.);
        let left = ((vw - width) / 2.).max(0.);
        let top = ((vh - height * rows.len() as f32 - 28.) / 2.).max(0.);
        let doc = w.document();
        doc.set_attribute(self.node, "data-picker", choice.ty());
        doc.set_attribute(self.node, "aria-label", &format!("Choose {}", choice.ty()));
        doc.set_default_style(
            self.node,
            &format!(
                "display:block;position:fixed;z-index:10000;left:{left}px;top:{top}px;\
             width:{width}px;max-height:96vh;overflow:auto;box-sizing:border-box;\
             padding:12px;border:1px solid var(--popup-border-color, #adbacb);\
             border-radius:var(--popup-radius, 12px);background:var(--popup-background, white);\
             color:var(--popup-color, #172437);font-size:14px;box-shadow:var(--popup-shadow, 0 8px 28px #0003);"
            ),
        );
        for (i, row) in rows.iter().enumerate() {
            if self.rows.len() == i {
                let n = doc.create_element("div");
                self.rows.push((n, vec![]));
            }
            let (node, cells) = &mut self.rows[i];
            if doc.dom().parent(*node).is_none() {
                doc.append(self.node, *node);
            }
            doc.set_default_style(*node, &format!("display:flex;gap:4px;height:{height}px;"));
            for (j, cell) in row.iter().enumerate() {
                if cells.len() == j {
                    let n = doc.create_element("div");
                    cells.push(n);
                }
                let n = cells[j];
                if doc.dom().parent(n).is_none() {
                    doc.append(*node, n);
                }
                doc.set_default_style(
                    n,
                    &format!(
                        "display:block;flex:1;min-width:0;height:{}px;line-height:{}px;\
                     border-radius:5px;text-align:center;white-space:nowrap;overflow:hidden;{}",
                        height - 4.,
                        height - 4.,
                        cell.style
                    ),
                );
                doc.set_text(n, &cell.label);
                if cell.action.is_empty() {
                    for attr in ["data-action", "tabindex", "role", "aria-label"] {
                        doc.remove_attribute(n, attr);
                    }
                } else {
                    doc.set_attribute(n, "data-action", &cell.action);
                    doc.set_attribute(n, "role", "button");
                    doc.set_attribute(
                        n,
                        "aria-label",
                        if cell.label.is_empty()
                            || cell.action.ends_with("month")
                            || cell.action.ends_with("year")
                        {
                            &cell.action
                        } else {
                            &cell.label
                        },
                    );
                    doc.set_attribute(n, "tabindex", "0");
                }
            }
            for &n in &cells[row.len()..] {
                if doc.dom().parent(n).is_some() {
                    doc.remove(n);
                }
            }
        }
        // A broad application display rule must not revive unused pooled rows.
        for (node, _) in &self.rows[rows.len()..] {
            if doc.dom().parent(*node).is_some() {
                doc.remove(*node);
            }
        }
    }

    fn event(&mut self, w: &mut Window, ev: &mut ui::EventDispatch) {
        let Some(choice) = self.choice.as_mut() else {
            return;
        };
        let action = match &ev.event {
            Event::KeyDown(d) if d.key == "Escape" => "cancel".into(),
            Event::Custom { name, .. } if name == "close" && !w.is_modal(self.node) => {
                "cancel".into()
            }
            Event::Click(_) | Event::KeyDown(_) => {
                if let Event::KeyDown(d) = &ev.event {
                    if !matches!(d.key.as_str(), "Enter" | " ") || d.repeat {
                        return;
                    }
                    ev.prevent_default();
                }
                let Some(target) = ev.event.target() else {
                    return;
                };
                let doc = w.document().dom();
                let Some(action) = std::iter::successors(Some(target), |&n| doc.parent(n))
                    .take_while(|&n| n != self.node)
                    .find_map(|n| doc.element(n)?.attr("data-action"))
                else {
                    return;
                };
                action.to_owned()
            }
            _ => return,
        };
        match action.as_str() {
            "cancel" | "apply" => {
                let choice = self.choice.take().unwrap();
                if w.is_modal(self.node) {
                    w.close_modal(self.node);
                }
                w.document().remove(self.node);
                if !w.document().is_connected(self.host) {
                    return;
                }
                w.focus(self.host);
                if action == "apply" {
                    choice.commit(w, self.host)
                }
            }
            _ => {
                choice.act(&action);
                self.render(w);
            }
        }
    }
}

impl Choice {
    fn act(&mut self, action: &str) {
        match self {
            Self::Date {
                year,
                month,
                selected,
                ..
            } => match action {
                "prev-year" if *year > 1 => *year -= 1,
                "next-year" => *year = year.saturating_add(1),
                "prev-month" if *month > 1 => *month -= 1,
                "prev-month" if *year > 1 => {
                    *year -= 1;
                    *month = 12;
                }
                "next-month" if *month < 12 => *month += 1,
                "next-month" => {
                    *year = year.saturating_add(1);
                    *month = 1;
                }
                value if date(value) => *selected = value.to_owned(),
                _ => {}
            },
            Self::Color(color) => {
                if let Some(value) = rgb(action) {
                    *color = value
                } else if let Some((channel, step)) =
                    action.strip_prefix("rgb-").and_then(|s| s.split_once('-'))
                    && let Ok(i) = channel.parse::<usize>()
                    && let Some(c) = color.get_mut(i)
                    && let Ok(delta) = step.parse::<i8>()
                {
                    *c = c.saturating_add_signed(delta)
                }
            }
            Self::File(files) => {
                let dir = match action {
                    "up" => files.dir.parent().map(PathBuf::from),
                    "prev" if files.page > 0 => {
                        files.page -= 1;
                        files.selected = None;
                        None
                    }
                    "next" if (files.page + 1) * PAGE < files.entries.len() => {
                        files.page += 1;
                        files.selected = None;
                        None
                    }
                    _ => {
                        let Some((path, folder)) = action
                            .strip_prefix("entry-")
                            .and_then(|s| s.parse::<usize>().ok())
                            .and_then(|i| files.entries.get(i))
                        else {
                            return;
                        };
                        if *folder {
                            Some(path.clone())
                        } else {
                            files.selected = Some(path.clone());
                            None
                        }
                    }
                };
                if let Some(dir) = dir {
                    *files = Files::read(dir)
                }
            }
        }
    }

    fn commit(self, w: &mut Window, host: NodeId) {
        let doc = w.document().dom();
        let Some(el) = doc.element(host) else { return };
        if kind(el) != self.ty()
            || el.attr("disabled").is_some()
            || el.attr("readonly").is_some() && self.ty() != "file"
            || doc.is_inert(host)
        {
            return;
        }
        let value = match self {
            Self::Date { selected, .. } => {
                if !within_date_bounds(
                    &selected,
                    el.attr("min").unwrap_or(""),
                    el.attr("max").unwrap_or(""),
                ) {
                    return;
                }
                selected
            }
            Self::Color(color) => hex(color),
            Self::File(files) => {
                if let Some(path) = files.selected
                    && path.is_file()
                {
                    crate::set_file_name(w, host, &path.file_name().unwrap().to_string_lossy());
                    w.emit_custom(
                        host,
                        "file-selected",
                        Some(path.to_string_lossy().into_owned()),
                        true,
                    );
                }
                return;
            }
        };
        if el.attr("value") == Some(&value) {
            return;
        }
        w.set_attribute(host, "value", &value);
        w.dispatch(Event::Input(InputData {
            target: Some(host),
            kind: InputKind::Other("picker".into()),
            data: Some(value),
            is_composing: false,
        }));
    }
}
