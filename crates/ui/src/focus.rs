//! Focus management, modeled on the HTML spec §6.5 "Focus".
//!
//! Implemented:
//! - Focusability: `tabindex` attribute (spec integer-parsing rules:
//!   invalid → -1, empty → 0) or the native focusable set
//!   (`a[href]`, `area[href]`, `input`, `button`, `select`,
//!   `textarea`, `summary`, `iframe`, `[contenteditable]`).
//! - Sequential focus navigation order: positive `tabindex` ascending,
//!   then everything else in tree order. `tabindex="-1"` is focusable
//!   but skipped by Tab.
//! - Focus steps: blur old (focusout + blur), focus new (focusin +
//!   focus), with `related` targets set per spec.
//! - Default actions: left mousedown on a focusable element focuses
//!   it; Tab / Shift+Tab walk the sequential order.
//!
//! Deliberately not implemented (see docs/spec-coverage.md):
//! independent shadow-DOM focus scopes, `<iframe>` navigation scope, `autofocus`,
//! `:focus-visible` styling, and `preventDefault()`. `inert` subtrees
//! are unfocusable; modal `<dialog>` traps focus.

use dom::{Document, NodeId};

/// Elements natively focusable when they carry no `tabindex`.
/// Mirrors the spec's "specially focusable" list, minus `disabled`
/// (we don't model form control state yet).
const NATIVE_FOCUSABLE: &[&str] = &["input", "button", "select", "textarea", "summary", "iframe"];

/// Parse `tabindex` per the spec's rules for parsing integers:
/// absent → `None`; empty → `0`; invalid → `-1`.
fn parse_tabindex(doc: &Document, node: NodeId) -> Option<i32> {
    let el = doc.element(node)?;
    let raw = el.attr("tabindex")?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Some(0);
    }
    Some(trimmed.parse().unwrap_or(-1))
}

/// Is this element focusable at all (click- and script-focusable)?
pub fn is_focusable(doc: &Document, node: NodeId) -> bool {
    if doc.is_inert(node) {
        return false;
    }
    if parse_tabindex(doc, node).is_some() {
        return true;
    }
    let Some(el) = doc.element(node) else {
        return false;
    };
    if NATIVE_FOCUSABLE.contains(&el.tag.as_str()) {
        return true;
    }
    if matches!(el.tag.as_str(), "a" | "area") && el.attr("href").is_some() {
        return true;
    }
    el.attr("contenteditable").is_some()
}

/// Does Tab reach this element? Everything focusable except
/// `tabindex="-1"`.
fn is_sequential(doc: &Document, node: NodeId, focusable: bool) -> bool {
    match parse_tabindex(doc, node) {
        Some(-1) => false,
        Some(_) => true,
        None => focusable,
    }
}

/// The sequential focus navigation order (HTML spec §6.5.3 "Sequential
/// focus navigation"): positive `tabindex` values ascending first,
/// then the remaining focusable elements in tree order. `extra` admits
/// additional focusable elements the DOM alone can't reveal (the
/// window passes "is a scroll container" — scrollers are focusable,
/// as in modern browsers).
pub fn sequential_order(doc: &Document, extra: &dyn Fn(&Document, NodeId) -> bool) -> Vec<NodeId> {
    let mut positive: Vec<(i32, usize, NodeId)> = Vec::new();
    let mut rest: Vec<NodeId> = Vec::new();
    let mut tree_index = 0usize;
    walk_focus_tree(doc, doc.root(), &mut |node| {
        tree_index += 1;
        let focusable = is_focusable(doc, node) || extra(doc, node);
        if !focusable || !is_sequential(doc, node, focusable) {
            return;
        }
        match parse_tabindex(doc, node) {
            Some(t) if t > 0 => positive.push((t, tree_index, node)),
            _ => rest.push(node),
        }
    });
    positive.sort_by_key(|&(t, i, _)| (t, i));
    positive
        .into_iter()
        .map(|(_, _, n)| n)
        .chain(rest)
        .collect()
}

fn walk_focus_tree(doc: &Document, node: NodeId, visit: &mut impl FnMut(NodeId)) {
    if doc.is_inert(node) {
        return;
    }
    visit(node);
    if doc.element(node).is_some_and(|el| el.tag == "slot")
        && let Some(host) = doc.containing_component_host(node)
    {
        let assigned = doc.assigned_nodes(node);
        if !assigned.is_empty() && doc.assigned_slot(host, assigned[0]) == Some(node) {
            for child in assigned {
                walk_focus_tree(doc, child, visit);
            }
            return;
        }
    }
    let source = doc.shadow_root(node).unwrap_or(node);
    for &child in doc.children(source) {
        walk_focus_tree(doc, child, visit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dom::Document;

    fn build() -> (Document, Vec<NodeId>) {
        let mut doc = Document::new();
        let body = doc.create_element("body");
        doc.append_child(doc.root(), body);
        let tags = ["input", "button", "a", "div", "span"];
        let nodes: Vec<NodeId> = tags
            .iter()
            .map(|t| {
                let n = doc.create_element(t);
                doc.append_child(body, n);
                n
            })
            .collect();
        // a[href]
        doc.set_attribute(nodes[2], "href", "#");
        // tabindex values: div=2, span=-1, button=1
        doc.set_attribute(nodes[3], "tabindex", "2");
        doc.set_attribute(nodes[4], "tabindex", "-1");
        doc.set_attribute(nodes[1], "tabindex", "1");
        (doc, nodes)
    }

    #[test]
    fn focusability_rules() {
        let (mut doc, n) = build();
        assert!(is_focusable(&doc, n[0]), "input is natively focusable");
        assert!(is_focusable(&doc, n[2]), "a[href] is focusable");
        assert!(is_focusable(&doc, n[4]), "tabindex=-1 is still focusable");

        // A genuinely attribute-free div is not focusable.
        let plain = doc.create_element("div");
        assert!(!is_focusable(&doc, plain));
    }

    #[test]
    fn tabindex_parsing_edge_cases() {
        let mut doc = Document::new();
        let a = doc.create_element("div");
        let b = doc.create_element("div");
        let c = doc.create_element("div");
        doc.set_attribute(a, "tabindex", "");
        doc.set_attribute(b, "tabindex", "nonsense");
        doc.set_attribute(c, "tabindex", "  3 ");
        assert_eq!(parse_tabindex(&doc, a), Some(0), "empty string → 0");
        assert_eq!(parse_tabindex(&doc, b), Some(-1), "invalid → -1");
        assert_eq!(parse_tabindex(&doc, c), Some(3), "whitespace tolerated");
    }

    #[test]
    fn sequential_order_matches_spec() {
        let (doc, n) = build();
        let order = sequential_order(&doc, &|_, _| false);
        // Positive tabindex ascending: button(1), div(2); then tree
        // order of the rest: input (native), a[href] (native).
        // span has tabindex=-1 and is excluded.
        assert_eq!(order, vec![n[1], n[3], n[0], n[2]]);
    }
}

/// Is `node` `ancestor` or inside it?
pub fn is_within(doc: &Document, ancestor: NodeId, node: NodeId) -> bool {
    let mut cur = Some(node);
    while let Some(n) = cur {
        if n == ancestor {
            return true;
        }
        cur = doc.parent(n);
    }
    false
}
