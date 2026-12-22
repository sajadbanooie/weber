//! Form submission: the `<form>` element's event and data machinery.
//!
//! There is no networking and no navigation. Submitting a form fires a
//! [`Event::Submit`](crate::Event::Submit) carrying the constructed
//! [`FormData`]; the default action is a no-op. Resetting fires
//! [`Event::Reset`](crate::Event::Reset) and (unless prevented)
//! restores the defaults the widgets captured at mount.
//!
//! The entry list follows HTML §4.10.21.1: named, enabled controls in
//! tree order; unchecked checkboxes/radios are skipped; submit buttons
//! are skipped unless they are the submitter; `form="id"` controls are
//! associated with the referenced form.

use dom::{Document, NodeId, NodeKind};

/// A form's name/value entries, in tree order — the Rust equivalent of
/// `FormData`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormData {
    entries: Vec<(String, String)>,
}

impl FormData {
    /// An empty entry list.
    pub fn new() -> Self {
        Self::default()
    }

    /// Append one entry (`FormData::append`).
    pub fn append(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.entries.push((name.into(), value.into()));
    }

    /// Replace the first entry named `name`, or append one
    /// (`FormData::set`).
    pub fn set(&mut self, name: &str, value: impl Into<String>) {
        let value = value.into();
        if let Some(entry) = self.entries.iter_mut().find(|(n, _)| n == name) {
            entry.1 = value;
        } else {
            self.entries.push((name.to_string(), value));
        }
    }

    /// The first value for `name` (`FormData::get`).
    pub fn get(&self, name: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// Every value for `name` (`FormData::getAll`).
    pub fn get_all(&self, name: &str) -> Vec<&str> {
        self.entries
            .iter()
            .filter(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
            .collect()
    }

    /// The entries as `(name, value)` pairs.
    pub fn entries(&self) -> &[(String, String)] {
        &self.entries
    }

    /// Iterate the entries as borrowed pairs.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> + '_ {
        self.entries.iter().map(|(n, v)| (n.as_str(), v.as_str()))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains(&self, name: &str) -> bool {
        self.entries.iter().any(|(n, _)| n == name)
    }
}

impl IntoIterator for FormData {
    type Item = (String, String);
    type IntoIter = std::vec::IntoIter<(String, String)>;

    fn into_iter(self) -> Self::IntoIter {
        self.entries.into_iter()
    }
}

impl<'a> IntoIterator for &'a FormData {
    type Item = &'a (String, String);
    type IntoIter = std::slice::Iter<'a, (String, String)>;

    fn into_iter(self) -> Self::IntoIter {
        self.entries.iter()
    }
}

fn truthy(value: &str) -> bool {
    value != "false"
}

fn attr<'a>(doc: &'a Document, node: NodeId, name: &str) -> Option<&'a str> {
    doc.element(node).and_then(|el| el.attr(name))
}

fn disabled(doc: &Document, node: NodeId) -> bool {
    attr(doc, node, "disabled").is_some_and(truthy)
}

/// The form a control belongs to: its `form="id"` target when present
/// and valid, otherwise its nearest ancestor `<form>` in the light
/// tree. Controls inside a shadow tree are not associated with an
/// outer form (per the platform).
pub fn owner_form(doc: &Document, node: NodeId) -> Option<NodeId> {
    if let Some(id) = attr(doc, node, "form") {
        // A specified `form` attribute wins; when it names nothing, the
        // control has no owner (it does not fall back to an ancestor).
        return doc
            .by_id(id)
            .filter(|&form| doc.element(form).is_some_and(|el| el.tag == "form"));
    }
    let mut cur = doc.parent(node);
    while let Some(n) = cur {
        if matches!(doc.kind(n), NodeKind::ShadowRoot) {
            return None;
        }
        if doc.element(n).is_some_and(|el| el.tag == "form") {
            return Some(n);
        }
        cur = doc.parent(n);
    }
    None
}

/// What activating a button does to its form.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Activation {
    Submit,
    Reset,
}

/// The nearest submit/reset button at or above `node`, walking the flat
/// tree so a click inside a widget's shadow chrome still activates the
/// host button. Stops at a `<form>` boundary.
pub fn click_activation(doc: &Document, node: NodeId) -> Option<(NodeId, Activation)> {
    let mut cur = Some(node);
    while let Some(n) = cur {
        if let Some(el) = doc.element(n) {
            if el.tag == "form" {
                return None;
            }
            let ty = el.attr("type").unwrap_or("");
            let action = match el.tag.as_str() {
                "button" if ty.is_empty() || ty.eq_ignore_ascii_case("submit") => {
                    Some(Activation::Submit)
                }
                "button" if ty.eq_ignore_ascii_case("reset") => Some(Activation::Reset),
                "input"
                    if ty.eq_ignore_ascii_case("submit") || ty.eq_ignore_ascii_case("image") =>
                {
                    Some(Activation::Submit)
                }
                "input" if ty.eq_ignore_ascii_case("reset") => Some(Activation::Reset),
                _ => None,
            };
            if let Some(action) = action {
                // A disabled button does not activate (and the walk
                // stops at it — its form is not reachable through it).
                return (!disabled(doc, n)).then_some((n, action));
            }
        }
        cur = doc.flat_parent(n);
    }
    None
}

/// Is this node a submit button (`<button>` default/`type=submit`,
/// `<input type=submit|image>`)?
pub fn is_submit_button(doc: &Document, node: NodeId) -> bool {
    let Some(el) = doc.element(node) else {
        return false;
    };
    match el.tag.as_str() {
        "button" => el.attr("type").map_or(true, |ty| {
            ty.is_empty() || ty.eq_ignore_ascii_case("submit")
        }),
        "input" => el.attr("type").is_some_and(|ty| {
            ty.eq_ignore_ascii_case("submit") || ty.eq_ignore_ascii_case("image")
        }),
        _ => false,
    }
}

/// A single-line text entry: an `<input>` whose type participates in
/// implicit submission. `textarea` deliberately does not: Enter splits
/// its lines instead.
pub fn is_text_entry(doc: &Document, node: NodeId) -> bool {
    let Some(el) = doc.element(node) else {
        return false;
    };
    if el.tag != "input" {
        return false;
    }
    let ty = el.attr("type").unwrap_or("text").to_ascii_lowercase();
    !matches!(
        ty.as_str(),
        "submit"
            | "reset"
            | "button"
            | "image"
            | "checkbox"
            | "radio"
            | "file"
            | "hidden"
            | "range"
            | "color"
    )
}

/// Is `node` inside a shadow tree? (Walks light parents; a shadow
/// root's parent is its host.)
fn in_shadow_tree(doc: &Document, node: NodeId) -> bool {
    let mut cur = Some(node);
    while let Some(n) = cur {
        if matches!(doc.kind(n), NodeKind::ShadowRoot) {
            return true;
        }
        cur = doc.parent(n);
    }
    false
}

fn is_control(doc: &Document, node: NodeId) -> bool {
    doc.element(node)
        .is_some_and(|el| matches!(el.tag.as_str(), "input" | "textarea" | "select" | "button"))
}

/// Every submittable control associated with `form`, in tree order.
fn controls(doc: &Document, form: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    if in_shadow_tree(doc, form) {
        // A form inside a component's shadow tree: its controls are in
        // that tree, invisible to a document-wide light-DOM walk.
        doc.walk_from(form, &mut |doc, node| {
            if is_control(doc, node) && owner_form(doc, node) == Some(form) {
                out.push(node);
            }
        });
    } else {
        // A light-DOM form: document order covers descendants and
        // controls elsewhere associated through `form="id"`.
        doc.walk(&mut |doc, node| {
            if is_control(doc, node) && owner_form(doc, node) == Some(form) {
                out.push(node);
            }
        });
    }
    out
}

fn option_value(doc: &Document, option: NodeId) -> String {
    attr(doc, option, "value")
        .map(str::to_string)
        .unwrap_or_else(|| doc.text_content(option))
}

/// The form's entry list (`new FormData(form)`), optionally including
/// `submitter` when it is a named submit button.
pub fn collect_form_data(doc: &Document, form: NodeId, submitter: Option<NodeId>) -> FormData {
    let mut out = FormData::new();
    for node in controls(doc, form) {
        let Some(el) = doc.element(node) else {
            continue;
        };
        let name = el.attr("name").unwrap_or("");
        if name.is_empty() || disabled(doc, node) {
            continue;
        }
        let ty = el.attr("type").unwrap_or("").to_ascii_lowercase();
        match el.tag.as_str() {
            "input" => match ty.as_str() {
                "submit" | "image" => {
                    if submitter == Some(node) {
                        out.append(name, el.attr("value").unwrap_or(""));
                    }
                }
                "reset" | "button" => {}
                "checkbox" | "radio" => {
                    if attr(doc, node, "checked").is_some_and(truthy) {
                        out.append(name, el.attr("value").unwrap_or("on"));
                    }
                }
                // String form data carries the selected basename only.
                "file" => {
                    if let Some(filename) = el.attr("value").filter(|s| !s.is_empty()) {
                        out.append(name, filename);
                    }
                }
                _ => out.append(name, el.attr("value").unwrap_or("")),
            },
            "textarea" => {
                let value = el
                    .attr("value")
                    .map(str::to_string)
                    .unwrap_or_else(|| doc.text_content(node));
                out.append(name, value);
            }
            "select" => {
                let options: Vec<NodeId> = doc
                    .children(node)
                    .iter()
                    .copied()
                    .filter(|&c| doc.element(c).is_some_and(|el| el.tag == "option"))
                    .collect();
                let multiple = el.attr("multiple").is_some_and(truthy);
                let mut selected: Vec<NodeId> = options
                    .iter()
                    .copied()
                    .filter(|&option| attr(doc, option, "selected").is_some_and(truthy))
                    .collect();
                // A single-select with nothing marked submits its first
                // option (the browser's display state).
                if selected.is_empty() && !multiple {
                    selected.extend(options.first().copied());
                }
                for option in selected {
                    out.append(name, option_value(doc, option));
                }
            }
            "button" => {
                if submitter == Some(node) && is_submit_button(doc, node) {
                    out.append(name, el.attr("value").unwrap_or(""));
                }
            }
            _ => {}
        }
    }
    out
}

/// The form's default submit button: the first enabled submit button in
/// tree order, if any.
pub fn default_submit_button(doc: &Document, form: NodeId) -> Option<NodeId> {
    controls(doc, form)
        .into_iter()
        .find(|&node| is_submit_button(doc, node) && !disabled(doc, node))
}

/// How many single-line text entries the form has (disabled ones do
/// not count). Used for the no-submit-button implicit submission rule.
pub fn text_entry_count(doc: &Document, form: NodeId) -> usize {
    controls(doc, form)
        .into_iter()
        .filter(|&node| is_text_entry(doc, node) && !disabled(doc, node))
        .count()
}

/// Attribute writes that restore a form's controls to their mount-time
/// defaults. The caller applies them through `Window::set_attribute`
/// so the owning widgets re-render.
pub fn reset_updates(doc: &Document, form: NodeId) -> Vec<(NodeId, &'static str, String)> {
    let mut out = Vec::new();
    for node in controls(doc, form) {
        let Some(el) = doc.element(node) else {
            continue;
        };
        let ty = el.attr("type").unwrap_or("").to_ascii_lowercase();
        match el.tag.as_str() {
            "input" => match ty.as_str() {
                "checkbox" | "radio" => {
                    if let Some(default) = el.attr("data-default-checked") {
                        let value = if truthy(default) { "true" } else { "false" };
                        out.push((node, "checked", value.to_string()));
                    }
                }
                "submit" | "reset" | "button" | "image" => {}
                "file" => out.push((node, "value", String::new())),
                _ => {
                    if let Some(default) = el.attr("data-default-value") {
                        out.push((node, "value", default.to_string()));
                    }
                }
            },
            "textarea" => {
                if let Some(default) = el.attr("data-default-value") {
                    out.push((node, "value", default.to_string()));
                }
            }
            "select" => {
                let Some(index) = el
                    .attr("data-default-index")
                    .and_then(|v| v.parse::<usize>().ok())
                else {
                    continue;
                };
                let options: Vec<NodeId> = doc
                    .children(node)
                    .iter()
                    .copied()
                    .filter(|&c| doc.element(c).is_some_and(|el| el.tag == "option"))
                    .collect();
                let mut label = String::new();
                for (i, &option) in options.iter().enumerate() {
                    let selected = i == index;
                    out.push((
                        option,
                        "selected",
                        if selected { "true" } else { "false" }.to_string(),
                    ));
                    if selected {
                        label = option_value(doc, option);
                    }
                }
                out.push((node, "value", label));
            }
            _ => {}
        }
    }
    out
}
