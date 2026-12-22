//! HTML table slots and collapsed borders shared by grid layout and scene building.
use super::{Color, Display, Document, NodeId, Sides, StyleMap};
use std::collections::BTreeMap;
use style_core::BorderStyle;

pub struct Cell {
    pub node: NodeId,
    pub row: usize,
    pub col: usize,
    pub rows: usize,
    pub cols: usize,
    pub inset: Sides<f32>,
}

pub struct Edge {
    pub horizontal: bool,
    pub line: usize,
    pub start: usize,
    pub end: usize,
    pub width: f32,
    pub color: Color,
    pub style: BorderStyle,
}

#[derive(Default)]
pub struct Table {
    pub cells: Vec<Cell>,
    pub columns: usize,
    pub rows: usize,
    pub edges: Vec<Edge>,
    pub inset: Sides<f32>,
}

fn span(value: Option<&str>, limit: usize) -> usize {
    let s = value.unwrap_or("").trim_start();
    let s = s.strip_prefix('+').unwrap_or(s);
    let digits = s.bytes().take_while(u8::is_ascii_digit);
    digits
        .map(|b| usize::from(b - b'0'))
        .reduce(|n, d| (n * 10 + d).min(limit))
        .unwrap_or(1)
}

impl Table {
    pub fn new(doc: &Document, styles: &StyleMap, node: NodeId) -> Self {
        fn collect(doc: &Document, styles: &StyleMap, node: NodeId, rows: &mut Vec<NodeId>) {
            for &c in doc.children(node) {
                if styles.get(c).is_some_and(|s| s.display == Display::None) {
                    continue;
                }
                match doc.element(c) {
                    Some(el) if el.tag == "tr" => rows.push(c),
                    Some(el) if el.tag != "table" => collect(doc, styles, c, rows),
                    _ => {}
                }
            }
        }
        let mut rows = Vec::new();
        collect(doc, styles, node, &mut rows);
        // Taffy uses signed 16-bit grid lines, including the final line.
        const LIMIT: usize = i16::MAX as usize - 1;
        rows.truncate(LIMIT);
        let mut table = Table {
            rows: rows.len(),
            ..Self::default()
        };
        let mut occupied = Vec::new();
        let mut group_end = 0;
        for (row, &tr) in rows.iter().enumerate() {
            if row == group_end {
                group_end = row + 1;
                while group_end < rows.len() && doc.parent(rows[group_end]) == doc.parent(tr) {
                    group_end += 1;
                }
            }
            let mut col = 0;
            for &c in doc.children(tr) {
                let Some(el) = doc.element(c) else { continue };
                if !(el.tag == "td" || el.tag == "th")
                    || styles.get(c).is_some_and(|s| s.display == Display::None)
                {
                    continue;
                }
                let cols = span(el.attr("colspan"), 1000).max(1);
                let height = span(el.attr("rowspan"), 65534);
                let height = if height == 0 {
                    group_end - row
                } else {
                    height.min(group_end - row)
                };
                // Store only the first free row per column, even for very tall cells.
                while col + cols <= LIMIT {
                    occupied.resize(occupied.len().max(col + cols), 0);
                    let Some(offset) = occupied[col..col + cols].iter().position(|&end| end > row)
                    else {
                        break;
                    };
                    col += offset + 1;
                }
                if col + cols > LIMIT {
                    break;
                }
                occupied[col..col + cols].fill(row + height);
                table.cells.push(Cell {
                    node: c,
                    row,
                    col,
                    rows: height,
                    cols,
                    inset: Sides::new(0.),
                });
                col += cols;
                table.columns = table.columns.max(col);
            }
        }
        if table.columns > 0 && styles.get(node).is_some_and(|s| s.border_collapse) {
            table.collapse(styles, node);
        }
        table
    }

    fn collapse(&mut self, styles: &StyleMap, table: NodeId) {
        #[derive(Clone, Copy)]
        enum Side {
            Top,
            Right,
            Bottom,
            Left,
        }
        use Side::*;
        #[derive(Clone, Copy)]
        struct Candidate {
            cell: usize,
            side: Side,
            end: usize,
            width: f32,
            color: Color,
            style: BorderStyle,
        }
        let mut lines = BTreeMap::new();
        let count = self.cells.len();
        for i in 0..=count {
            let (node, x, y, right, bottom) = match self.cells.get(i) {
                Some(c) => (c.node, c.col, c.row, c.col + c.cols, c.row + c.rows),
                None => (table, 0, 0, self.columns, self.rows),
            };
            let Some(s) = styles.get(node) else { continue };
            let (w, c, b) = (s.border_width, s.border_color, s.border_style);
            for (side, horizontal, line, start, end, width, color, style) in [
                (Top, true, y, x, right, w.top, c.top, b.top),
                (Bottom, true, bottom, x, right, w.bottom, c.bottom, b.bottom),
                (Left, false, x, y, bottom, w.left, c.left, b.left),
                (Right, false, right, y, bottom, w.right, c.right, b.right),
            ] {
                let events = lines.entry((horizontal, line)).or_insert_with(Vec::new);
                events.push((
                    start,
                    Some(Candidate {
                        cell: i,
                        side,
                        end,
                        width,
                        color,
                        style,
                    }),
                ));
                events.push((end, None));
            }
        }
        // Split at every incident corner. Only the two adjacent cells and
        // possibly the table compete on any one interval.
        for ((horizontal, line), mut events) in lines {
            events.sort_by_key(|e| e.0);
            let mut active: Vec<Candidate> = Vec::new();
            let mut start = 0;
            for (end, next) in events {
                if end > start && !active.is_empty() {
                    let rank = |c: &Candidate| {
                        use BorderStyle::*;
                        let priority = match c.style {
                            Hidden => 9,
                            Double => 8,
                            Solid | Other => 7,
                            Dashed => 6,
                            Dotted => 5,
                            Ridge => 4,
                            Outset => 3,
                            Groove => 2,
                            Inset => 1,
                            None => 0,
                        };
                        (
                            c.style == Hidden,
                            if c.style == None {
                                0
                            } else {
                                c.width.max(0.).to_bits()
                            },
                            priority,
                            std::cmp::Reverse(c.cell),
                        )
                    };
                    let winner = active.iter().max_by_key(|c| rank(c)).unwrap();
                    if winner.width > 0.
                        && !matches!(winner.style, BorderStyle::Hidden | BorderStyle::None)
                    {
                        self.edges.push(Edge {
                            horizontal,
                            line,
                            start,
                            end,
                            width: winner.width,
                            color: winner.color,
                            style: winner.style,
                        });
                        for candidate in &active {
                            let inset = match self.cells.get_mut(candidate.cell) {
                                Some(c) => &mut c.inset,
                                None => &mut self.inset,
                            };
                            let v = match candidate.side {
                                Top => &mut inset.top,
                                Right => &mut inset.right,
                                Bottom => &mut inset.bottom,
                                Left => &mut inset.left,
                            };
                            *v = v.max(winner.width / 2.);
                        }
                    }
                }
                active.retain(|c| c.end > end);
                active.extend(next);
                start = end;
            }
        }
    }
}
