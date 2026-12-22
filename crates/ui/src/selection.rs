//! Document selection and ordered ranges in rendered character coordinates.
use crate::{Document, Event, TextPoint, Window};

/// An ordered snapshot. Editing the selection does not change saved ranges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    start: TextPoint,
    end: TextPoint,
}

impl Range {
    pub fn start(&self) -> TextPoint {
        self.start
    }
    pub fn end(&self) -> TextPoint {
        self.end
    }
    pub fn collapsed(&self) -> bool {
        self.start == self.end
    }
    /// Read rendered text without replacing the active selection.
    pub fn text(&self, document: &mut Document, viewport: (f32, f32)) -> Option<String> {
        document.relayout_if_needed(viewport);
        let points = document.checked_points(self.start, self.end)?;
        Some(document.range_text(viewport, points).unwrap_or_default())
    }

    pub fn set_start(&mut self, document: &mut Document, point: TextPoint) -> bool {
        let Some(range) = document.create_range(point, self.end) else {
            return false;
        };
        self.start = point;
        self.end = range.end;
        true
    }

    pub fn set_end(&mut self, document: &mut Document, point: TextPoint) -> bool {
        let Some(range) = document.create_range(self.start, point) else {
            return false;
        };
        self.start = range.start;
        self.end = point;
        true
    }

    pub fn collapse(&mut self, to_start: bool) {
        if to_start {
            self.end = self.start;
        } else {
            self.start = self.end;
        }
    }
}

/// A live view of the document's single selection. Offsets count rendered
/// characters, as for mouse selection. Invalid edits leave it unchanged.
pub struct Selection<'a>(&'a mut Document);

impl Window {
    pub fn get_selection(&mut self) -> Selection<'_> {
        self.document().get_selection()
    }
}

impl Document {
    pub fn get_selection(&mut self) -> Selection<'_> {
        Selection(self)
    }

    /// Order light-DOM text endpoints. Reject detached nodes and offsets
    /// outside the text. A saved range is checked again when applied.
    pub fn create_range(&mut self, a: TextPoint, b: TextPoint) -> Option<Range> {
        let (_, start, end) = self.checked_points(a, b)?;
        Some(Range { start, end })
    }

    fn checked_points(&mut self, a: TextPoint, b: TextPoint) -> Option<crate::SelectionPaint> {
        // Whitespace collapsing can move a space into the next span, so
        // raw DOM string lengths cannot validate rendered coordinates.
        fn contains(lb: &layout::LayoutBox, p: TextPoint) -> bool {
            lb.text.as_ref().is_some_and(|r| {
                r.node == p.node && (r.start..r.start + r.carets.len()).contains(&p.offset)
            }) || lb.children.iter().any(|c| contains(c, p))
        }
        let points = self.order_points(a, b);
        for p in [a, b] {
            if !points.0.contains_key(&p.node) || !self.doc.is_connected(p.node) {
                return None;
            }
            self.doc.text(p.node)?;
        }
        let viewport = self.last_viewport;
        if viewport == (0., 0.) {
            // Standalone documents may not yet have a viewport.
            for p in [a, b] {
                if p.offset > self.doc.text(p.node)?.chars().count() {
                    return None;
                }
            }
        } else {
            let layout = self.layout_tree(viewport);
            if !contains(layout, a) || !contains(layout, b) {
                return None;
            }
        }
        Some(points)
    }
}

impl Selection<'_> {
    pub fn anchor(&self) -> Option<TextPoint> {
        self.0.selection().map(|s| s.0)
    }
    pub fn focus(&self) -> Option<TextPoint> {
        self.0.selection().map(|s| s.1)
    }
    pub fn range_count(&self) -> usize {
        usize::from(self.0.selection().is_some())
    }
    pub fn is_collapsed(&self) -> bool {
        self.anchor() == self.focus()
    }
    pub fn get_range_at(&self, index: usize) -> Option<Range> {
        if index != 0 {
            return None;
        }
        let (a, b) = self.0.selection()?;
        let (_, start, end) = self.0.order_points(a, b);
        Some(Range { start, end })
    }

    fn update(&mut self, value: Option<(TextPoint, TextPoint)>) {
        if self.0.selection() == value {
            return;
        }
        self.0.set_selection(value);
        let target = self
            .focus()
            .and_then(|p| self.0.doc.parent(p.node))
            .unwrap_or_else(|| self.0.root());
        self.0.pending_events.push(Event::Select { target });
    }

    pub fn set_base_and_extent(&mut self, anchor: TextPoint, focus: TextPoint) -> bool {
        if self.0.create_range(anchor, focus).is_none() {
            return false;
        }
        self.update(Some((anchor, focus)));
        true
    }
    pub fn collapse(&mut self, point: TextPoint) -> bool {
        self.set_base_and_extent(point, point)
    }
    pub fn extend(&mut self, focus: TextPoint) -> bool {
        self.anchor()
            .is_some_and(|a| self.set_base_and_extent(a, focus))
    }
    pub fn add_range(&mut self, range: Range) -> bool {
        self.range_count() == 0 && self.set_base_and_extent(range.start, range.end)
    }
    pub fn remove_all_ranges(&mut self) {
        self.update(None);
    }
    pub fn remove_range(&mut self, range: Range) -> bool {
        if self.get_range_at(0) != Some(range) {
            return false;
        }
        self.remove_all_ranges();
        true
    }
}
