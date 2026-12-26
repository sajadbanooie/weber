//! Set 3 — text editing: `<input>` (single-line) and `<textarea>`
//! (multi-line). `<input>` dispatch to the choice controls lives here
//! too — checkbox/radio are the same element.

use std::time::Duration;

use crate::input_types::{Scale, kind, sanitize};
use dom::NodeId;
use ui::{
    ClipboardData, Component, CompositionData, Document, Event, InputData, InputKind, KeyData,
    MouseButton, TextPoint, TimerId, Window,
};

/// Word boundaries around `offset` for double-click selection:
/// expand over word chars (alphanumeric + `_`); on a non-word char,
/// the symbol/whitespace run is selected instead.
fn word_range(chars: &[char], offset: usize) -> Option<(usize, usize)> {
    if chars.is_empty() {
        return None;
    }
    let rel = offset.min(chars.len());
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let in_word = rel < chars.len() && is_word(chars[rel])
        || rel > 0 && rel == chars.len() && is_word(chars[rel - 1]);
    let (mut s, mut e) = (rel, rel);
    if in_word {
        while s > 0 && is_word(chars[s - 1]) {
            s -= 1;
        }
        while e < chars.len() && is_word(chars[e]) {
            e += 1;
        }
    } else {
        while s > 0 && !is_word(chars[s - 1]) {
            s -= 1;
        }
        while e < chars.len() && !is_word(chars[e]) {
            e += 1;
        }
    }
    (s < e).then_some((s, e))
}

/// The painted caret color (dark, per platform convention).
const CARET: [f32; 4] = [0.1, 0.1, 0.1, 1.0];

/// Splice a provisional or committed composition over the current selection.
fn replace_chars(value: &str, a: usize, b: usize, replacement: &str) -> String {
    let lo = a.min(b);
    let hi = a.max(b);
    let mut result: String = value.chars().take(lo).collect();
    result.push_str(replacement);
    result.extend(value.chars().skip(hi));
    result
}

fn composition_editable(window: &mut Window, host: NodeId) -> bool {
    window.active_element() == host
        && window
            .document()
            .dom()
            .element(host)
            .is_some_and(|element| {
                element.attr("disabled").is_none() && element.attr("readonly").is_none()
            })
}

fn single_line(text: &str) -> String {
    text.chars().filter(|c| !matches!(c, '\r' | '\n')).collect()
}

/// A single-line text field: `<input value="..." placeholder="...">`.
///
/// - The current text is the host's `value` attribute (DOM state).
/// - The caret and editing keys are instance state.
/// - Edits emit `BeforeInput` + `Input` on the host.
/// - Click focuses (engine default action); typing goes to the
///   focused input; Tab moves on (engine default action).
///
/// Known v1 gaps (docs/spec-coverage.md): drag
/// auto-scroll at the field's edge is not wired for the field's own
/// drags.
pub struct Input {
    host: NodeId,
    field: NodeId,
    text: NodeId,
    caret: usize,
    /// Selection anchor; the selection is anchor..caret when they
    /// differ (the caret is the focus end). Shift+arrows/Home/End
    /// extend, Ctrl+A selects all, typing or Backspace/Delete
    /// replaces the selection, mouse drags select.
    anchor: usize,
    /// A mouse drag selection is in progress over the field's text.
    dragging: bool,
    focused: bool,
    /// Caret blink: the visible phase (toggled by `blink_timer`) and
    /// the driving interval, armed while focused.
    caret_on: bool,
    blink_timer: Option<TimerId>,
    preedit: Option<CompositionData>,
    /// Caret position the component intends, attached to its own
    /// value-attribute writes: notifications (which may be queued
    /// and delivered after the edit returns) consume this instead of
    /// treating the change as external.
    edit_caret: Option<usize>,
    /// Incomplete typed values stay editable without entering form data.
    draft: Option<String>,
}

impl Input {
    fn new(host: NodeId, window: &mut Window) -> Self {
        let doc = window.document();
        // Make the host focusable unless the author opted out.
        if doc
            .dom()
            .element(host)
            .and_then(|el| el.attr("tabindex"))
            .is_none()
        {
            doc.set_attribute(host, "tabindex", "0");
        }
        let root = doc.dom_mut().attach_shadow(host);
        let field = doc.create_element("div");
        doc.set_attribute(field, "part", "field");
        doc.dom_mut().set_control_box(host, field);
        let text = doc.create_element("span");
        doc.set_attribute(text, "part", "value");
        doc.append(field, text);
        doc.append(root, field);

        let value = Self::normalize(doc, host);
        // Capture the mount-time value for form reset.
        if doc
            .dom()
            .element(host)
            .and_then(|el| el.attr("data-default-value"))
            .is_none()
        {
            doc.set_attribute(host, "data-default-value", &value);
        }
        let mut input = Input {
            host,
            field,
            text,
            caret: value.chars().count(),
            anchor: value.chars().count(),
            dragging: false,
            focused: false,
            caret_on: true,
            blink_timer: None,
            preedit: None,
            edit_caret: None,
            draft: None,
        };
        input.render(window);
        input
    }

    fn value_of(doc: &dom::Document, host: NodeId) -> String {
        doc.element(host)
            .and_then(|el| el.attr("value"))
            .unwrap_or("")
            .to_string()
    }

    fn normalize(doc: &mut Document, host: NodeId) -> String {
        let el = doc.dom().element(host).unwrap();
        let raw = el.attr("value").unwrap_or("");
        let value = sanitize(el, raw);
        if value != raw {
            doc.set_attribute(host, "value", &value);
        }
        value
    }

    fn editing_value(&self, doc: &dom::Document) -> String {
        self.draft
            .clone()
            .unwrap_or_else(|| Self::value_of(doc, self.host))
    }

    fn accepts_text(&self, doc: &dom::Document, text: &str) -> bool {
        let ty = kind(doc.element(self.host).unwrap());
        text.bytes().all(|b| match ty.as_str() {
            "number" => b.is_ascii_digit() || matches!(b, b'.' | b'+' | b'-' | b'e' | b'E'),
            "date" | "month" => b.is_ascii_digit() || b == b'-',
            "week" => b.is_ascii_digit() || matches!(b, b'-' | b'W'),
            "time" => b.is_ascii_digit() || matches!(b, b':' | b'.'),
            "datetime-local" => b.is_ascii_digit() || matches!(b, b'-' | b':' | b'.' | b'T' | b' '),
            "color" => b.is_ascii_hexdigit() || b == b'#',
            _ => true,
        })
    }

    fn is_password(&self, doc: &dom::Document) -> bool {
        doc.element(self.host)
            .and_then(|el| el.attr("type"))
            .is_some_and(|ty| ty.eq_ignore_ascii_case("password"))
    }

    fn set_value(&mut self, window: &mut Window, value: String, kind: InputKind) {
        let clean = sanitize(window.document().dom().element(self.host).unwrap(), &value);
        self.draft = (clean != value).then_some(value);
        let value = clean;
        // Notify BEFORE mutating (BeforeInput), then mutate, then
        // Input. Both carry the host as target and are delivered in
        // the same pump's fixed point.
        window.dispatch(Event::BeforeInput(InputData {
            target: Some(self.host),
            kind: kind.clone(),
            data: Some(value.clone()),
            is_composing: false,
        }));
        // The attribute is the state of record; the change
        // notification routes back through on_attribute_changed.
        // Attach our caret intent so a queued notification doesn't
        // mistake this for an external change.
        self.edit_caret = Some(self.caret);
        window.set_attribute(self.host, "value", &value);
        window.dispatch(Event::Input(InputData {
            target: Some(self.host),
            kind,
            data: Some(value),
            is_composing: false,
        }));
    }

    /// The selected char range (ordered), if any.
    fn sel_range(&self) -> Option<(usize, usize)> {
        (self.anchor != self.caret)
            .then(|| (self.anchor.min(self.caret), self.anchor.max(self.caret)))
    }

    /// Redraw the field from state: the value (or placeholder when
    /// empty and blurred). The caret is painted by the document (not
    /// inserted into the text). Preedit has its own display offsets;
    /// the committed selection stays fixed until composition ends.
    fn render(&mut self, window: &mut Window) {
        let doc = window.document();
        let value = self.editing_value(doc.dom());
        let chars: Vec<char> = value.chars().collect();
        self.caret = self.caret.min(chars.len());
        self.anchor = self.anchor.min(chars.len());

        let mut visual_caret = Some(self.caret);
        let mut visual_selection = self.sel_range();
        let value = if let Some(preedit) = &self.preedit {
            let at = self.caret.min(self.anchor);
            let text = single_line(&preedit.data);
            let offset = |end| {
                at + single_line(&preedit.data.chars().take(end).collect::<String>())
                    .chars()
                    .count()
            };
            visual_caret = preedit.cursor.map(|(_, end)| offset(end));
            visual_selection = Some(preedit.cursor.map_or(
                (at, at + text.chars().count()),
                |(start, end)| {
                    if start == end {
                        (at, at + text.chars().count())
                    } else {
                        (offset(start.min(end)), offset(start.max(end)))
                    }
                },
            ));
            replace_chars(&value, self.anchor, self.caret, &text)
        } else {
            value
        };

        let ty = kind(doc.dom().element(self.host).unwrap());
        let hint = match ty.as_str() {
            "date" => "YYYY-MM-DD",
            "time" => "HH:MM",
            "week" => "YYYY-Www",
            "month" => "YYYY-MM",
            "datetime-local" => "YYYY-MM-DDTHH:MM",
            _ => "",
        };
        let (display, placeholder) = if value.is_empty() && !self.focused {
            let ph = doc
                .dom()
                .element(self.host)
                .and_then(|el| el.attr("placeholder"))
                .unwrap_or(hint)
                .to_string();
            (ph, true)
        } else if value.is_empty() {
            // Focused + empty: a space keeps the line box (and the
            // field's height) without affecting value offsets.
            (" ".to_string(), false)
        } else if self.is_password(doc.dom()) {
            // Mask after splicing preedit, preserving character offsets for hit testing.
            ("•".repeat(value.chars().count()), false)
        } else {
            (value, false)
        };

        let empty = display.is_empty();
        doc.set_text(self.text, display);
        doc.set_default_style(
            self.text,
            // white-space: pre keeps trailing spaces significant and
            // the value single-line; overflow clips the spill.
            // An empty blurred field has no text node content, so an
            // inline-block strut keeps its line box (and the host's
            // height) instead of collapsing to zero.
            if empty {
                "display: inline-block; height: 1.2em; \
                 color: var(--input-text-color); white-space: pre; overflow: hidden;"
            } else if placeholder {
                "color: var(--input-placeholder-color, #999); white-space: pre; overflow: hidden;"
            } else {
                "color: var(--input-text-color); caret-color: var(--input-caret-color); \
                 white-space: pre; overflow: hidden;"
            },
        );
        // Focus ring on the field box.
        let swatch = if ty == "color" {
            format!(
                "border-left: 24px solid {};",
                Self::value_of(doc.dom(), self.host)
            )
        } else {
            String::new()
        };
        let border_color = if self.focused {
            "var(--input-focus-border-color, #06c)"
        } else {
            "var(--input-border-color, #888)"
        };
        doc.set_default_style(
            self.field,
            &format!(
                "display: block; padding: 6px; border: 1px solid {border_color}; \
                 border-radius: 4px; background-color: var(--input-background, white); \
                 min-height: 20px; {swatch}"
            ),
        );

        // Selection highlight + caret via the document machinery.
        let text_node = doc.dom().children(self.text).first().copied();
        let cur = doc.selection();
        let sel_ours =
            cur.is_some_and(|(a, b)| text_node.is_some_and(|tn| a.node == tn || b.node == tn));
        let caret_ours = doc.caret().is_some_and(|(p, _)| Some(p.node) == text_node);
        if self.focused {
            if let (Some(tn), Some((lo, hi))) = (text_node, visual_selection) {
                doc.set_selection(Some((
                    TextPoint {
                        node: tn,
                        offset: lo,
                    },
                    TextPoint {
                        node: tn,
                        offset: hi,
                    },
                )));
            } else if sel_ours {
                doc.set_selection(None);
            }
            if let (Some(tn), Some(offset)) = (text_node, visual_caret)
                && (self.caret_on || self.preedit.is_some())
            {
                doc.set_caret(Some((TextPoint { node: tn, offset }, CARET)));
            } else if caret_ours {
                doc.set_caret(None);
            }
        } else {
            if sel_ours {
                doc.set_selection(None);
            }
            if caret_ours {
                doc.set_caret(None);
            }
        }
    }

    fn on_key(&mut self, window: &mut Window, data: &KeyData) {
        let value = self.editing_value(window.document().dom());
        let mut chars: Vec<char> = value.chars().collect();
        self.caret = self.caret.min(chars.len());
        self.anchor = self.anchor.min(chars.len());
        self.caret_on = true; // activity restarts the visible phase
        let shift = data.modifiers.shift;
        let sel = self.sel_range();

        let el = window.document().dom().element(self.host).unwrap();
        if el.attr("disabled").is_some() {
            return;
        }
        let readonly = el.attr("readonly").is_some();
        let ty = kind(el);
        match data.key.as_str() {
            _ if readonly
                && !matches!(
                    data.key.as_str(),
                    "ArrowLeft" | "ArrowRight" | "Home" | "End"
                )
                && !(data.modifiers.ctrl && matches!(data.key.as_str(), "a" | "c")) =>
            {
                return;
            }
            "Escape" if ty == "search" && !value.is_empty() => {
                self.anchor = 0;
                self.caret = 0;
                self.set_value(window, String::new(), InputKind::DeleteContentBackward);
                self.render(window);
            }
            "ArrowUp" | "ArrowDown" if ty == "number" => {
                let scale = Scale::new(el, false);
                let direction = if data.key == "ArrowUp" { 1 } else { -1 };
                let next = scale.adjust(value.parse().unwrap_or(0.), direction);
                if next != value {
                    self.anchor = next.len();
                    self.caret = self.anchor;
                    self.set_value(window, next, InputKind::Other("step".into()));
                    self.render(window);
                }
            }
            "Backspace" => {
                if let Some((lo, hi)) = sel {
                    chars.drain(lo..hi);
                    self.caret = lo;
                    let v: String = chars.into_iter().collect();
                    self.set_value(window, v, InputKind::DeleteContentBackward);
                } else if self.caret > 0 {
                    chars.remove(self.caret - 1);
                    self.caret -= 1;
                    let v: String = chars.into_iter().collect();
                    self.set_value(window, v, InputKind::DeleteContentBackward);
                }
                self.anchor = self.caret;
                self.render(window);
            }
            "Delete" => {
                if let Some((lo, hi)) = sel {
                    chars.drain(lo..hi);
                    self.caret = lo;
                    let v: String = chars.into_iter().collect();
                    self.set_value(window, v, InputKind::DeleteContentForward);
                } else if self.caret < chars.len() {
                    chars.remove(self.caret);
                    let v: String = chars.into_iter().collect();
                    self.set_value(window, v, InputKind::DeleteContentForward);
                }
                self.anchor = self.caret;
                self.render(window);
            }
            "ArrowLeft" => {
                if !shift && sel.is_some() {
                    // Collapse to the left edge, like browsers.
                    self.caret = sel.unwrap().0;
                } else {
                    self.caret = self.caret.saturating_sub(1);
                }
                if !shift {
                    self.anchor = self.caret;
                }
                self.render(window);
            }
            "ArrowRight" => {
                if !shift && sel.is_some() {
                    self.caret = sel.unwrap().1;
                } else {
                    self.caret = (self.caret + 1).min(chars.len());
                }
                if !shift {
                    self.anchor = self.caret;
                }
                self.render(window);
            }
            "Home" => {
                self.caret = 0;
                if !shift {
                    self.anchor = self.caret;
                }
                self.render(window);
            }
            "End" => {
                self.caret = chars.len();
                if !shift {
                    self.anchor = self.caret;
                }
                self.render(window);
            }
            // Ctrl+A: select all.
            "a" if data.modifiers.ctrl && !data.modifiers.meta => {
                self.anchor = 0;
                self.caret = chars.len();
                self.render(window);
            }
            // Never export a password through the clipboard or clipboard events.
            "c" | "x" if data.modifiers.ctrl && self.is_password(window.document().dom()) => {}
            // Ctrl+C: copy the selection.
            "c" if data.modifiers.ctrl && !data.modifiers.meta => {
                if let Some((lo, hi)) = sel {
                    let text: String = chars[lo..hi].iter().collect();
                    window.clipboard_set_text(text.clone());
                    window.dispatch(Event::Copy(ClipboardData {
                        target: Some(self.host),
                        text,
                    }));
                }
            }
            // Ctrl+X: copy + delete the selection.
            "x" if data.modifiers.ctrl && !data.modifiers.meta => {
                if let Some((lo, hi)) = sel {
                    let text: String = chars[lo..hi].iter().collect();
                    window.clipboard_set_text(text.clone());
                    window.dispatch(Event::Cut(ClipboardData {
                        target: Some(self.host),
                        text,
                    }));
                    chars.drain(lo..hi);
                    self.caret = lo;
                    self.anchor = lo;
                    let v: String = chars.into_iter().collect();
                    self.set_value(window, v, InputKind::Other("deleteByCut".into()));
                    self.render(window);
                }
            }
            // Ctrl+V: paste over the selection / at the caret.
            "v" if data.modifiers.ctrl && !data.modifiers.meta => {
                if let Some(text) = window.clipboard_text() {
                    // Single-line field: newlines become spaces.
                    let text = text.replace('\n', " ");
                    if !text.is_empty() && self.accepts_text(window.document().dom(), &text) {
                        if let Some((lo, hi)) = sel {
                            chars.drain(lo..hi);
                            self.caret = lo;
                        }
                        let insert: Vec<char> = text.chars().collect();
                        let at = self.caret.min(chars.len());
                        for (i, c) in insert.iter().enumerate() {
                            chars.insert(at + i, *c);
                        }
                        self.caret = at + insert.len();
                        self.anchor = self.caret;
                        let v: String = chars.into_iter().collect();
                        self.set_value(window, v, InputKind::InsertFromPaste);
                        self.render(window);
                    }
                    window.dispatch(Event::Paste(ClipboardData {
                        target: Some(self.host),
                        text,
                    }));
                }
            }
            // Single printable character, no control modifiers.
            _ if data.key.chars().count() == 1 && !data.modifiers.ctrl && !data.modifiers.meta => {
                if !self.accepts_text(window.document().dom(), &data.key) {
                    return;
                }
                let c = data.key.chars().next().unwrap();
                if let Some((lo, hi)) = sel {
                    chars.drain(lo..hi);
                    self.caret = lo;
                }
                chars.insert(self.caret.min(chars.len()), c);
                self.caret += 1;
                self.anchor = self.caret;
                let v: String = chars.into_iter().collect();
                self.set_value(window, v, InputKind::InsertText);
                self.render(window);
            }
            _ => {}
        }
    }
}

impl Component for Input {
    fn observed_attributes(&self) -> &[&str] {
        &["value", "placeholder", "type", "multiple"]
    }

    fn on_attribute_changed(&mut self, window: &mut Window, name: &str, _value: Option<&str>) {
        if name != "placeholder" && self.edit_caret.is_none() {
            self.draft = None;
            Self::normalize(window.document(), self.host);
        }
        if name != "value" {
            self.render(window);
            return;
        }
        let value = self.editing_value(window.document().dom());
        if let Some(caret) = self.edit_caret.take() {
            self.caret = caret.min(value.chars().count());
        } else {
            // External change: browsers move the caret to the end.
            self.caret = value.chars().count();
        }
        self.anchor = self.caret;
        self.render(window);
    }

    fn on_event(&mut self, window: &mut Window, event: &Event) {
        let before = (self.anchor, self.caret);
        match event {
            Event::Focus(d) if d.target == self.host => {
                self.focused = true;
                self.caret_on = true;
                // Caret blink: a 500ms interval toggles the painted
                // caret (per platform convention).
                let host = self.host;
                self.blink_timer = Some(window.set_interval(
                    move |w| w.emit_custom(host, "caret-blink", None, false),
                    Duration::from_millis(500),
                ));
                self.render(window);
            }
            Event::Blur(d) if d.target == self.host => {
                self.focused = false;
                self.draft = None;
                self.preedit = None;
                self.dragging = false;
                if let Some(id) = self.blink_timer.take() {
                    window.clear_timer(id);
                }
                self.caret_on = true;
                // Caret to end on blur, like browsers.
                let value = self.editing_value(window.document().dom());
                self.caret = value.chars().count();
                self.anchor = self.caret;
                self.render(window);
            }
            Event::Custom { name, target, .. } if name == "caret-blink" && *target == self.host => {
                if self.focused {
                    self.caret_on = !self.caret_on;
                    self.render(window);
                }
            }
            Event::CompositionUpdate(data) if data.target == self.host => {
                self.preedit = (composition_editable(window, self.host) && !data.data.is_empty())
                    .then(|| data.clone());
                self.render(window);
            }
            Event::CompositionEnd(data) if data.target == self.host => {
                self.preedit = None;
                if !data.data.is_empty() && composition_editable(window, self.host) {
                    let value = self.editing_value(window.document().dom());
                    let text = single_line(&data.data);
                    if !text.is_empty() && self.accepts_text(window.document().dom(), &text) {
                        let value = replace_chars(&value, self.anchor, self.caret, &text);
                        self.caret = self.anchor.min(self.caret) + text.chars().count();
                        self.anchor = self.caret;
                        self.set_value(window, value, InputKind::InsertCompositionText);
                    }
                }
                self.caret_on = true;
                self.render(window);
            }
            Event::KeyDown(data) => {
                if self.preedit.is_none() && window.active_element() == self.host {
                    self.on_key(window, data);
                }
            }
            Event::DblClick(d) if self.preedit.is_none() => {
                // Double-click selects the word around the caret
                // (set by the press that just landed).
                let _ = d;
                let value = self.editing_value(window.document().dom());
                let chars: Vec<char> = value.chars().collect();
                if let Some((s, e)) = word_range(&chars, self.caret) {
                    self.anchor = s;
                    self.caret = e;
                    self.render(window);
                }
            }
            Event::MouseDown(d) if d.button == MouseButton::Left && self.preedit.is_none() => {
                // Click into the field's text: position the caret,
                // arm a drag selection. A click on the field's
                // padding sends the caret to the end, like browsers.
                self.caret_on = true;
                let vp = window.viewport();
                let max = self.editing_value(window.document().dom()).chars().count();
                let text_node = window.document().dom().children(self.text).first().copied();
                let hit = window.document().hit_text_any((d.x, d.y), vp);
                match (hit, text_node) {
                    (Some(p), Some(tn)) if p.node == tn && (self.focused || max > 0) => {
                        self.caret = p.offset.min(max);
                        self.anchor = self.caret;
                        self.dragging = true;
                    }
                    _ => {
                        self.caret = max;
                        self.anchor = self.caret;
                    }
                }
                self.render(window);
            }
            Event::MouseMove(d) if self.dragging && self.preedit.is_none() => {
                let vp = window.viewport();
                let max = self.editing_value(window.document().dom()).chars().count();
                let text_node = window.document().dom().children(self.text).first().copied();
                if let Some(p) = window.document().hit_text_any((d.x, d.y), vp) {
                    if Some(p.node) == text_node {
                        self.caret = p.offset.min(max);
                        self.render(window);
                    }
                }
            }
            Event::MouseUp(_) => {
                self.dragging = false;
            }
            _ => {}
        }
        if (self.anchor, self.caret) != before {
            window.dispatch(Event::Select { target: self.host });
        }
    }
}

/// Register the `<input>` component on the window. Dispatches on
/// `type`: `checkbox`/`radio` are the choice controls; `submit`,
/// `reset`, `button`, and `image` render as buttons; `hidden` is
/// inert; anything else is the single-line text field.
pub fn register_input(window: &mut Window) {
    let pickers = crate::picker::Pickers::default();
    window.register_component("input", move |host, window| {
        pickers.bind(window, host);
        let ty = window
            .document()
            .dom()
            .element(host)
            .and_then(|el| el.attr("type"))
            .unwrap_or("")
            .to_ascii_lowercase();
        match ty.as_str() {
            "range" => Box::new(crate::controls::Range::new(host, window)) as Box<dyn Component>,
            "file" => Box::new(crate::controls::FileInput::new(host, window)),
            "checkbox" => {
                Box::new(crate::choice::Checkbox::new(host, window)) as Box<dyn Component>
            }
            "radio" => Box::new(crate::choice::Radio::new(host, window)),
            "submit" | "reset" | "button" | "image" => {
                let label = match ty.as_str() {
                    "reset" => "Reset",
                    "button" => "Button",
                    _ => "Submit",
                };
                let doc = window.document();
                if doc
                    .dom()
                    .element(host)
                    .and_then(|el| el.attr("value"))
                    .is_none()
                {
                    doc.set_attribute(host, "value", label);
                }
                Box::new(crate::button::Button::new(host, window))
            }
            "hidden" => {
                let doc = window.document();
                doc.set_default_style(host, "display:none;");
                if doc
                    .dom()
                    .element(host)
                    .and_then(|el| el.attr("data-default-value"))
                    .is_none()
                {
                    let value = Input::value_of(doc.dom(), host);
                    doc.set_attribute(host, "data-default-value", &value);
                }
                Box::new(Hidden)
            }
            _ => Box::new(Input::new(host, window)),
        }
    });
}

/// `<input type="hidden">`: no chrome and no editing; it still
/// contributes its `value` to form submission.
struct Hidden;

impl Component for Hidden {}

// ---- multi-line ---------------------------------------------------------------

fn lines_of(value: &str) -> Vec<Vec<char>> {
    value.split('\n').map(|l| l.chars().collect()).collect()
}

fn join_lines(lines: &[Vec<char>]) -> String {
    lines
        .iter()
        .map(|l| l.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Linear char offset of a (line, col) position in the joined text
/// (newlines count as one char).
fn linear(lines: &[Vec<char>], pos: (usize, usize)) -> usize {
    lines[..pos.0].iter().map(|l| l.len() + 1).sum::<usize>() + pos.1
}

/// Delete the ordered range [lo, hi) across lines; returns the new
/// lines (the caret lands at `lo`).
fn delete_range(lines: &[Vec<char>], lo: (usize, usize), hi: (usize, usize)) -> Vec<Vec<char>> {
    let mut flat: Vec<char> = join_lines(lines).chars().collect();
    flat.drain(linear(lines, lo)..linear(lines, hi));
    lines_of(&flat.into_iter().collect::<String>())
}

/// The (line, col) of a linear char offset.
fn pos_of(lines: &[Vec<char>], mut i: usize) -> (usize, usize) {
    for (l, line) in lines.iter().enumerate() {
        if i <= line.len() {
            return (l, i);
        }
        i -= line.len() + 1;
    }
    let l = lines.len() - 1;
    (l, lines[l].len())
}

/// The ordered selection range of (anchor, caret), if non-empty.
fn sel_range2(a: (usize, usize), b: (usize, usize)) -> Option<((usize, usize), (usize, usize))> {
    if a == b {
        None
    } else if a < b {
        Some((a, b))
    } else {
        Some((b, a))
    }
}

/// A multi-line text field: `<textarea>`.
///
/// - The current text is the host's `value` attribute (newlines
///   included); the initial value falls back to the element's text
///   content, like the platform's `defaultValue`.
/// - The caret is a (line, column) pair in characters, painted by the
///   document machinery (a bar glyph, blinking while focused).
/// - Enter splits the line; Backspace/Delete at a line edge merges
///   with the neighbor; arrows move within and across lines;
///   Home/End bound the current line.
/// - Edits emit `BeforeInput` + `Input` on the host.
///
/// Known v1 gaps: soft-wrapping is visual only (the caret walks
/// logical lines).
pub struct Textarea {
    host: NodeId,
    field: NodeId,
    /// (line, column) in chars.
    caret: (usize, usize),
    /// Selection anchor (same coordinate space as the caret);
    /// Shift+arrows extend, Ctrl+A selects all, edits replace,
    /// mouse drags select.
    anchor: (usize, usize),
    /// A mouse drag selection is in progress over the field's text.
    dragging: bool,
    /// Text node of each rendered line, repopulated by every render
    /// (selection endpoints reference these).
    line_texts: Vec<NodeId>,
    focused: bool,
    /// Caret blink, see [`Input::caret_on`].
    caret_on: bool,
    blink_timer: Option<TimerId>,
    preedit: Option<CompositionData>,
    /// See [`Input::edit_caret`].
    edit_caret: Option<(usize, usize)>,
}

impl Textarea {
    fn new(host: NodeId, window: &mut Window) -> Self {
        let doc = window.document();
        if doc
            .dom()
            .element(host)
            .and_then(|el| el.attr("tabindex"))
            .is_none()
        {
            doc.set_attribute(host, "tabindex", "0");
        }
        let root = doc.dom_mut().attach_shadow(host);
        let field = doc.create_element("div");
        doc.set_attribute(field, "part", "field");
        doc.dom_mut().set_control_box(host, field);
        doc.append(root, field);

        // Initial value: the attribute, else the element's text
        // content (the platform's defaultValue).
        let mut value = Self::value_of(doc.dom(), host);
        if value.is_empty() {
            value = doc
                .dom()
                .children(host)
                .iter()
                .find_map(|&c| doc.dom().text(c).map(str::to_string))
                .unwrap_or_default();
            if !value.is_empty() {
                doc.set_attribute(host, "value", &value);
            }
        }
        // Capture the mount-time value for form reset.
        if doc
            .dom()
            .element(host)
            .and_then(|el| el.attr("data-default-value"))
            .is_none()
        {
            doc.set_attribute(host, "data-default-value", &value);
        }
        let lines = lines_of(&value);
        let caret = (lines.len() - 1, lines.last().map_or(0, |l| l.len()));
        let mut ta = Textarea {
            host,
            field,
            caret,
            anchor: caret,
            dragging: false,
            line_texts: Vec::new(),
            focused: false,
            caret_on: true,
            blink_timer: None,
            preedit: None,
            edit_caret: None,
        };
        ta.render(window);
        ta
    }

    fn value_of(doc: &dom::Document, host: NodeId) -> String {
        doc.element(host)
            .and_then(|el| el.attr("value"))
            .unwrap_or("")
            .to_string()
    }

    fn set_value(&mut self, window: &mut Window, lines: &[Vec<char>], kind: InputKind) {
        // Notify BEFORE mutating (BeforeInput), then mutate, then
        // Input (same ordering as Input).
        let value = join_lines(lines);
        window.dispatch(Event::BeforeInput(InputData {
            target: Some(self.host),
            kind: kind.clone(),
            data: Some(value.clone()),
            is_composing: false,
        }));
        self.edit_caret = Some(self.caret);
        window.set_attribute(self.host, "value", &value);
        window.dispatch(Event::Input(InputData {
            target: Some(self.host),
            kind,
            data: Some(value),
            is_composing: false,
        }));
    }

    fn push_line(doc: &mut Document, parent: NodeId, text: &str, placeholder: bool) -> NodeId {
        let span = doc.create_element("span");
        doc.set_attribute(span, "part", "value");
        let color = if placeholder {
            "var(--input-placeholder-color, #999)"
        } else {
            "var(--input-text-color)"
        };
        doc.set_default_style(
            span,
            &format!("display: block; min-height: 19px; white-space: pre-wrap; color: {color};"),
        );
        let t = doc.dom_mut().create_text(text);
        doc.append(span, t);
        doc.append(parent, span);
        t
    }

    /// Redraw the field from state: one block span per logical line.
    /// The caret is painted by the document (not inserted into the
    /// text), so rendered offsets equal value offsets — mouse
    /// hit-testing and clipboard extraction are exact.
    fn render(&mut self, window: &mut Window) {
        let doc = window.document();
        // Drop any selection/caret referencing the previous render's
        // line text nodes — they are about to be replaced.
        let stale = doc.selection().is_some_and(|(a, b)| {
            self.line_texts.contains(&a.node) || self.line_texts.contains(&b.node)
        });
        if stale {
            doc.set_selection(None);
        }
        let stale_caret = doc
            .caret()
            .is_some_and(|(p, _)| self.line_texts.contains(&p.node));
        if stale_caret {
            doc.set_caret(None);
        }

        let value = Self::value_of(doc.dom(), self.host);
        let lines = lines_of(&value);
        self.caret.0 = self.caret.0.min(lines.len() - 1);
        self.caret.1 = self.caret.1.min(lines[self.caret.0].len());
        self.anchor.0 = self.anchor.0.min(lines.len() - 1);
        self.anchor.1 = self.anchor.1.min(lines[self.anchor.0].len());

        let mut visual_caret = Some(self.caret);
        let mut visual_selection = sel_range2(self.anchor, self.caret);
        let lines = if let Some(preedit) = &self.preedit {
            let anchor = linear(&lines, self.anchor);
            let caret = linear(&lines, self.caret);
            let at = anchor.min(caret);
            let value = replace_chars(&value, anchor, caret, &preedit.data);
            let lines = lines_of(&value);
            let position = |offset| pos_of(&lines, at + offset);
            visual_caret = preedit.cursor.map(|(_, end)| position(end));
            visual_selection = Some(preedit.cursor.map_or(
                (position(0), position(preedit.data.chars().count())),
                |(start, end)| {
                    if start == end {
                        (position(0), position(preedit.data.chars().count()))
                    } else {
                        (position(start.min(end)), position(start.max(end)))
                    }
                },
            ));
            lines
        } else {
            lines
        };

        let old = doc.dom().children(self.field).to_vec();
        for child in old {
            doc.dom_mut().remove_child(child);
        }
        self.line_texts.clear();

        if value.is_empty() && !self.focused {
            let ph = doc
                .dom()
                .element(self.host)
                .and_then(|el| el.attr("placeholder"))
                .unwrap_or("")
                .to_string();
            let tn = Self::push_line(doc, self.field, &ph, true);
            self.line_texts.push(tn);
        } else {
            for line in &lines {
                let text: String = line.iter().collect();
                let tn = Self::push_line(doc, self.field, &text, false);
                self.line_texts.push(tn);
            }
        }

        // Focus ring on the field box.
        let border_color = if self.focused {
            "var(--input-focus-border-color, #06c)"
        } else {
            "var(--input-border-color, #888)"
        };
        doc.set_default_style(
            self.field,
            &format!(
                "display: block; padding: 6px; border: 1px solid {border_color}; \
                 border-radius: 4px; background: var(--input-background, white); min-height: 60px;"
            ),
        );

        // Selection highlight + caret via the document machinery;
        // offsets are per rendered line text node.
        let cur = doc.selection();
        let ours = cur.is_some_and(|(a, b)| {
            self.line_texts.contains(&a.node) || self.line_texts.contains(&b.node)
        });
        if self.focused {
            if let Some((lo, hi)) = visual_selection {
                doc.set_selection(Some((
                    TextPoint {
                        node: self.line_texts[lo.0],
                        offset: lo.1,
                    },
                    TextPoint {
                        node: self.line_texts[hi.0],
                        offset: hi.1,
                    },
                )));
            } else if ours {
                doc.set_selection(None);
            }
            if let Some((line, offset)) = visual_caret
                && (self.caret_on || self.preedit.is_some())
            {
                if let Some(&tn) = self.line_texts.get(line) {
                    doc.set_caret(Some((TextPoint { node: tn, offset }, CARET)));
                }
            } else if doc
                .caret()
                .is_some_and(|(p, _)| self.line_texts.contains(&p.node))
            {
                doc.set_caret(None);
            }
        } else {
            if ours {
                doc.set_selection(None);
            }
            if doc
                .caret()
                .is_some_and(|(p, _)| self.line_texts.contains(&p.node))
            {
                doc.set_caret(None);
            }
        }
    }

    fn on_key(&mut self, window: &mut Window, data: &KeyData) {
        let value = Self::value_of(window.document().dom(), self.host);
        let mut lines = lines_of(&value);
        self.caret.0 = self.caret.0.min(lines.len() - 1);
        self.caret.1 = self.caret.1.min(lines[self.caret.0].len());
        self.anchor.0 = self.anchor.0.min(lines.len() - 1);
        self.anchor.1 = self.anchor.1.min(lines[self.anchor.0].len());
        let shift = data.modifiers.shift;
        let sel = sel_range2(self.anchor, self.caret);
        let (line, col) = self.caret;
        self.caret_on = true; // activity restarts the visible phase

        match data.key.as_str() {
            "Enter" => {
                if let Some((lo, hi)) = sel {
                    lines = delete_range(&lines, lo, hi);
                    self.caret = lo;
                }
                let (line, col) = self.caret;
                let rest: Vec<char> = lines[line].split_off(col);
                lines.insert(line + 1, rest);
                self.caret = (line + 1, 0);
                self.anchor = self.caret;
                self.set_value(window, &lines, InputKind::Other("insertLineBreak".into()));
                self.render(window);
            }
            "Backspace" => {
                if let Some((lo, hi)) = sel {
                    lines = delete_range(&lines, lo, hi);
                    self.caret = lo;
                } else if col > 0 {
                    lines[line].remove(col - 1);
                    self.caret = (line, col - 1);
                } else if line > 0 {
                    let cur = lines.remove(line);
                    let prev_len = lines[line - 1].len();
                    lines[line - 1].extend(cur);
                    self.caret = (line - 1, prev_len);
                } else {
                    return;
                }
                self.anchor = self.caret;
                self.set_value(window, &lines, InputKind::DeleteContentBackward);
                self.render(window);
            }
            "Delete" => {
                if let Some((lo, hi)) = sel {
                    lines = delete_range(&lines, lo, hi);
                    self.caret = lo;
                } else if col < lines[line].len() {
                    lines[line].remove(col);
                } else if line + 1 < lines.len() {
                    let next = lines.remove(line + 1);
                    lines[line].extend(next);
                } else {
                    return;
                }
                self.anchor = self.caret;
                self.set_value(window, &lines, InputKind::DeleteContentForward);
                self.render(window);
            }
            "ArrowLeft" => {
                if !shift && sel.is_some() {
                    self.caret = sel.unwrap().0; // collapse to the left edge
                } else {
                    self.caret = if col > 0 {
                        (line, col - 1)
                    } else if line > 0 {
                        (line - 1, lines[line - 1].len())
                    } else {
                        (0, 0)
                    };
                }
                if !shift {
                    self.anchor = self.caret;
                }
                self.render(window);
            }
            "ArrowRight" => {
                if !shift && sel.is_some() {
                    self.caret = sel.unwrap().1;
                } else {
                    self.caret = if col < lines[line].len() {
                        (line, col + 1)
                    } else if line + 1 < lines.len() {
                        (line + 1, 0)
                    } else {
                        (line, col)
                    };
                }
                if !shift {
                    self.anchor = self.caret;
                }
                self.render(window);
            }
            "ArrowUp" | "ArrowDown" => {
                let up = data.key == "ArrowUp";
                if let Some(pos) = self.move_visual(window, up, &lines) {
                    self.caret = pos;
                }
                if !shift {
                    self.anchor = self.caret;
                }
                self.render(window);
            }
            "Home" => {
                self.caret = (line, 0);
                if !shift {
                    self.anchor = self.caret;
                }
                self.render(window);
            }
            "End" => {
                self.caret = (line, lines[line].len());
                if !shift {
                    self.anchor = self.caret;
                }
                self.render(window);
            }
            // Ctrl+A: select all.
            "a" if data.modifiers.ctrl && !data.modifiers.meta => {
                self.anchor = (0, 0);
                self.caret = (lines.len() - 1, lines[lines.len() - 1].len());
                self.render(window);
            }
            // Ctrl+C: copy the selection (with its newlines).
            "c" if data.modifiers.ctrl && !data.modifiers.meta => {
                if let Some((lo, hi)) = sel {
                    let flat: Vec<char> = join_lines(&lines).chars().collect();
                    let text: String = flat[linear(&lines, lo)..linear(&lines, hi)]
                        .iter()
                        .collect();
                    window.clipboard_set_text(text.clone());
                    window.dispatch(Event::Copy(ClipboardData {
                        target: Some(self.host),
                        text,
                    }));
                }
            }
            // Ctrl+X: copy + delete the selection.
            "x" if data.modifiers.ctrl && !data.modifiers.meta => {
                if let Some((lo, hi)) = sel {
                    let flat: Vec<char> = join_lines(&lines).chars().collect();
                    let text: String = flat[linear(&lines, lo)..linear(&lines, hi)]
                        .iter()
                        .collect();
                    window.clipboard_set_text(text.clone());
                    window.dispatch(Event::Cut(ClipboardData {
                        target: Some(self.host),
                        text,
                    }));
                    lines = delete_range(&lines, lo, hi);
                    self.caret = lo;
                    self.anchor = lo;
                    self.set_value(window, &lines, InputKind::Other("deleteByCut".into()));
                    self.render(window);
                }
            }
            // Ctrl+V: paste over the selection / at the caret,
            // newlines included.
            "v" if data.modifiers.ctrl && !data.modifiers.meta => {
                if let Some(text) = window.clipboard_text() {
                    if !text.is_empty() {
                        if let Some((lo, hi)) = sel {
                            lines = delete_range(&lines, lo, hi);
                            self.caret = lo;
                        }
                        let at = linear(&lines, self.caret);
                        let pasted: Vec<char> = text.chars().collect();
                        let mut flat: Vec<char> = join_lines(&lines).chars().collect();
                        for (i, c) in pasted.iter().enumerate() {
                            flat.insert(at + i, *c);
                        }
                        lines = lines_of(&flat.into_iter().collect::<String>());
                        self.caret = pos_of(&lines, at + pasted.len());
                        self.anchor = self.caret;
                        self.set_value(window, &lines, InputKind::InsertFromPaste);
                        self.render(window);
                    }
                    window.dispatch(Event::Paste(ClipboardData {
                        target: Some(self.host),
                        text,
                    }));
                }
            }
            // Single printable character, no control modifiers.
            _ if data.key.chars().count() == 1 && !data.modifiers.ctrl && !data.modifiers.meta => {
                let c = data.key.chars().next().unwrap();
                if let Some((lo, hi)) = sel {
                    lines = delete_range(&lines, lo, hi);
                    self.caret = lo;
                }
                let (line, col) = self.caret;
                lines[line].insert(col, c);
                self.caret = (line, col + 1);
                self.anchor = self.caret;
                self.set_value(window, &lines, InputKind::InsertText);
                self.render(window);
            }
            _ => {}
        }
    }

    /// The index of the EMPTY line whose vertical band contains the
    /// point's y (its text node produces no run to hit-test), else
    /// None.
    fn empty_line_at(
        &self,
        window: &mut Window,
        point: (f32, f32),
        lines: &[Vec<char>],
    ) -> Option<usize> {
        let viewport = window.viewport();
        let layout = window.document().layout_tree(viewport).clone();
        (0..self.line_texts.len()).find(|&i| {
            if !lines.get(i).is_some_and(|l| l.is_empty()) {
                return false;
            }
            // The line's box: its text node's, else its span's.
            let mut cur = Some(self.line_texts[i]);
            let b = loop {
                match cur {
                    Some(n) => {
                        if let Some(b) = crate::find_box(&layout, n) {
                            break Some(b);
                        }
                        cur = window.document().dom().parent(n);
                    }
                    None => break None,
                }
            };
            b.is_some_and(|b| point.1 >= b.y && point.1 < b.y + b.height)
        })
    }

    /// ArrowUp/ArrowDown over soft-wrapped text: move a visual line
    /// at the same x when possible, across logical lines at the
    /// boundary (landing on the nearest boundary of the closest
    /// visual line there).
    fn move_visual(
        &self,
        window: &mut Window,
        up: bool,
        lines: &[Vec<char>],
    ) -> Option<(usize, usize)> {
        let viewport = window.viewport();
        let layout = window.document().layout_tree(viewport).clone();
        // A line's box: the flow container holding its runs, else the
        // nearest ancestor's box — an empty line's text node has no
        // runs, but its span (with min-height) has a box.
        let mut line_box = |i: usize| -> Option<ui::layout::LayoutBox> {
            let tn = *self.line_texts.get(i)?;
            if let Some(b) = crate::find_flow_box(&layout, tn) {
                return Some(b);
            }
            let mut cur = Some(tn);
            while let Some(n) = cur {
                if let Some(b) = crate::find_box(&layout, n) {
                    return Some(b);
                }
                cur = window.document().dom().parent(n);
            }
            None
        };
        let tb = line_box(self.caret.0)?;
        let vlines = ui::layout::visual_lines(&tb);
        let col = self.caret.1;
        let line_end = |rb: &ui::layout::LayoutBox| {
            let (s, e) = ui::layout::run_range(rb);
            let _ = s;
            e
        };
        // The current visual line (its [start, end) covers the caret
        // column; gaps at wrap points belong to the earlier line) and
        // the caret's x on it. An empty line has no runs: its caret
        // sits at the line's left edge.
        let (cur, x) = if vlines.is_empty() {
            (0, tb.x)
        } else {
            let cur = vlines
                .iter()
                .position(|line| {
                    let s = ui::layout::run_range(line[0]).0;
                    let e = line_end(line[line.len() - 1]);
                    col >= s && col <= e
                })
                .unwrap_or(vlines.len() - 1);
            let line = &vlines[cur];
            let run = line
                .iter()
                .find(|r| {
                    let (s, e) = ui::layout::run_range(r);
                    col >= s && col <= e
                })
                .copied()
                .unwrap_or(line[line.len() - 1]);
            (cur, ui::layout::run_caret_x(run, col))
        };
        // Nearest offset to x across a line's runs.
        let nearest = |line: &Vec<&ui::layout::LayoutBox>| -> (usize, f32) {
            let mut best = (0usize, f32::MAX);
            for r in line {
                let o = ui::layout::run_offset_at_x(r, x);
                let d = (ui::layout::run_caret_x(r, o) - x).abs();
                if d < best.1 {
                    best = (o, d);
                }
            }
            best
        };
        let target = if up {
            cur.checked_sub(1)
        } else {
            (cur + 1 < vlines.len()).then_some(cur + 1)
        };
        if let Some(t) = target {
            return Some((self.caret.0, nearest(&vlines[t]).0));
        }
        // At the edge: cross to the adjacent logical line's closest
        // visual line (last when going up, first when going down). An
        // empty target line has a single caret position.
        let nl = if up {
            self.caret.0.checked_sub(1)
        } else {
            (self.caret.0 + 1 < lines.len()).then_some(self.caret.0 + 1)
        }?;
        let tb2 = line_box(nl)?;
        let vlines2 = ui::layout::visual_lines(&tb2);
        if vlines2.is_empty() {
            return Some((nl, 0));
        }
        let line = if up { vlines2.last() } else { vlines2.first() }?;
        Some((nl, nearest(line).0))
    }
}

impl Component for Textarea {
    fn observed_attributes(&self) -> &[&str] {
        &["value", "placeholder"]
    }

    fn on_attribute_changed(&mut self, window: &mut Window, _name: &str, _value: Option<&str>) {
        let value = Self::value_of(window.document().dom(), self.host);
        let lines = lines_of(&value);
        if let Some((l, c)) = self.edit_caret.take() {
            let l = l.min(lines.len() - 1);
            self.caret = (l, c.min(lines[l].len()));
        } else {
            // External change: caret to the end, like browsers.
            self.caret = (lines.len() - 1, lines.last().map_or(0, |l| l.len()));
        }
        self.anchor = self.caret;
        self.render(window);
    }

    fn on_event(&mut self, window: &mut Window, event: &Event) {
        let before = (self.anchor, self.caret);
        match event {
            Event::Focus(d) if d.target == self.host => {
                self.focused = true;
                self.caret_on = true;
                let host = self.host;
                self.blink_timer = Some(window.set_interval(
                    move |w| w.emit_custom(host, "caret-blink", None, false),
                    Duration::from_millis(500),
                ));
                self.render(window);
            }
            Event::Blur(d) if d.target == self.host => {
                self.focused = false;
                self.preedit = None;
                self.dragging = false;
                if let Some(id) = self.blink_timer.take() {
                    window.clear_timer(id);
                }
                self.caret_on = true;
                // Caret to end on blur, like browsers.
                let value = Self::value_of(window.document().dom(), self.host);
                let lines = lines_of(&value);
                self.caret = (lines.len() - 1, lines.last().map_or(0, |l| l.len()));
                self.anchor = self.caret;
                self.render(window);
            }
            Event::Custom { name, target, .. } if name == "caret-blink" && *target == self.host => {
                if self.focused {
                    self.caret_on = !self.caret_on;
                    self.render(window);
                }
            }
            Event::CompositionUpdate(data) if data.target == self.host => {
                self.preedit = (composition_editable(window, self.host) && !data.data.is_empty())
                    .then(|| data.clone());
                self.render(window);
            }
            Event::CompositionEnd(data) if data.target == self.host => {
                self.preedit = None;
                if !data.data.is_empty() && composition_editable(window, self.host) {
                    let value = Self::value_of(window.document().dom(), self.host);
                    let lines = lines_of(&value);
                    let anchor = linear(&lines, self.anchor);
                    let caret = linear(&lines, self.caret);
                    let text = data.data.replace("\r\n", "\n").replace('\r', "\n");
                    let value = replace_chars(&value, anchor, caret, &text);
                    let lines = lines_of(&value);
                    self.caret = pos_of(&lines, anchor.min(caret) + text.chars().count());
                    self.anchor = self.caret;
                    self.set_value(window, &lines, InputKind::InsertCompositionText);
                }
                self.caret_on = true;
                self.render(window);
            }
            Event::KeyDown(data) => {
                if self.preedit.is_none() && window.active_element() == self.host {
                    self.on_key(window, data);
                }
            }
            Event::DblClick(d) if self.preedit.is_none() => {
                // Double-click selects the word around the caret.
                let _ = d;
                let value = Self::value_of(window.document().dom(), self.host);
                let lines = lines_of(&value);
                if let Some(line) = lines.get(self.caret.0) {
                    if let Some((s, e)) = word_range(line, self.caret.1) {
                        self.anchor = (self.caret.0, s);
                        self.caret = (self.caret.0, e);
                        self.render(window);
                    }
                }
            }
            Event::MouseDown(d) if d.button == MouseButton::Left && self.preedit.is_none() => {
                // Click into the field's text: position the caret,
                // arm a drag selection. A click on padding sends the
                // caret to the end, like browsers.
                self.caret_on = true;
                let vp = window.viewport();
                let value = Self::value_of(window.document().dom(), self.host);
                let lines = lines_of(&value);
                let hit = window.document().hit_text_any((d.x, d.y), vp);
                let mine = hit.and_then(|p| {
                    self.line_texts
                        .iter()
                        .position(|&n| n == p.node)
                        .map(|l| (l, p.offset.min(lines[l].len())))
                });
                match mine {
                    Some(pos) if self.focused || !value.is_empty() => {
                        self.caret = pos;
                        self.anchor = pos;
                        self.dragging = true;
                    }
                    _ => {
                        // A click on an empty line hits no text run;
                        // land at its start (its only position).
                        // Anything else sends the caret to the end,
                        // like browsers.
                        match self.empty_line_at(window, (d.x, d.y), &lines) {
                            Some(l) => {
                                self.caret = (l, 0);
                                self.anchor = self.caret;
                                self.dragging = true;
                            }
                            None => {
                                self.caret = (lines.len() - 1, lines.last().map_or(0, |l| l.len()));
                                self.anchor = self.caret;
                            }
                        }
                    }
                }
                self.render(window);
            }
            Event::MouseMove(d) if self.dragging && self.preedit.is_none() => {
                let vp = window.viewport();
                let value = Self::value_of(window.document().dom(), self.host);
                let lines = lines_of(&value);
                let hit = window.document().hit_text_any((d.x, d.y), vp);
                if let Some(p) = hit {
                    if let Some(l) = self.line_texts.iter().position(|&n| n == p.node) {
                        self.caret = (l, p.offset.min(lines[l].len()));
                        self.render(window);
                    }
                }
            }
            Event::MouseUp(_) => {
                self.dragging = false;
            }
            _ => {}
        }
        if (self.anchor, self.caret) != before {
            window.dispatch(Event::Select { target: self.host });
        }
    }
}

/// Register the `<textarea>` component on the window.
pub fn register_textarea(window: &mut Window) {
    window.register_component("textarea", |host, window| {
        Box::new(Textarea::new(host, window))
    });
}
