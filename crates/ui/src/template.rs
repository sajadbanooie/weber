//! Runtime template renderer — the "engine" compilation backend.
//!
//! A [`Template`] is the parsed IR ([`template::TNode`]s) plus dynamic
//! slots: closures compiled from the template's expressions. The
//! compiler's `engine` backend emits code that *constructs* a
//! `Template`; interpretation happens here at runtime. Template
//! expressions are Rust evaluated with two names in scope: `state`
//! (the component) and, inside each-blocks, `item` (`&str`).
//!
//! Rendering model (v1, documented): the static structure is built
//! once into a shadow tree; `render` re-applies every slot. `if`
//! blocks toggle `display`; unkeyed `each` blocks rebuild their
//! children per render; **keyed** `{#each expr as item (key)}` blocks
//! ([`Slot::KeyedEach`]) diff by key — reuse, reorder, update,
//! remove, insert — without rebuilding children.

use std::collections::HashMap;

use template::{TAttr as AttrKind, TNode as NodeKind};
pub use template::{TAttr, TNode, TSegment};

use crate::{Document, NodeId};

/// Generated bindings use presence for Rust booleans. The inherent method
/// takes priority over the general string conversion at the expression site,
/// so strings such as "false" and "" are still ordinary attribute values.
#[doc(hidden)]
pub struct Binding<'a, T: ?Sized>(pub &'a T);

impl Binding<'_, bool> {
    pub fn attribute(self) -> Option<String> {
        self.0.then(String::new)
    }
}

#[doc(hidden)]
pub trait StringBinding {
    fn attribute(self) -> Option<String>;
}

impl<T: ToString + ?Sized> StringBinding for Binding<'_, T> {
    fn attribute(self) -> Option<String> {
        Some(self.0.to_string())
    }
}

/// Apply a generated binding through the component observation hooks.
#[doc(hidden)]
pub fn set_binding(window: &mut crate::Window, id: NodeId, name: &str, value: Option<String>) {
    if window
        .document()
        .dom()
        .element(id)
        .and_then(|e| e.attr(name))
        == value.as_deref()
    {
        return;
    }
    match value {
        Some(value) => window.set_attribute(id, name, &value),
        None => window.remove_attribute(id, name),
    }
}

/// One item of a keyed `{#each}` block.
#[derive(Clone, Debug)]
pub struct EachItem {
    /// Stable key for diffing (`{#each xs as x (key)}`).
    pub key: String,
    /// The item rendered inside the body (`&str` in expressions).
    pub value: String,
}

/// A dynamic behavior bound to a template node.
pub enum Slot<S> {
    /// `{=expr}` text — reactive: replaces the node's text at render.
    Text {
        node: usize,
        eval: Box<dyn Fn(&S) -> String>,
    },
    /// `{expr}` text — static: evaluated ONCE at mount.
    Once {
        node: usize,
        eval: Box<dyn Fn(&S) -> String>,
    },
    /// `{expr}` inside an each body — evaluated per item at build.
    ItemText {
        node: usize,
        eval: Box<dyn Fn(&S, &str) -> String>,
    },
    /// `attr={expr}` inside an each body — set per item, at that item's
    /// nodes only (a template id has one instance per iteration).
    ItemAttr {
        node: usize,
        name: String,
        eval: Box<dyn Fn(&S, &str) -> String>,
    },
    /// Generated per-item binding with boolean presence semantics.
    ItemAttrBinding {
        node: usize,
        name: String,
        eval: Box<dyn Fn(&S, &str) -> Option<String>>,
    },
    /// `attr={expr}`.
    Attr {
        node: usize,
        name: String,
        eval: Box<dyn Fn(&S) -> String>,
    },
    /// Generated attribute, with removal for false boolean bindings.
    AttrBinding {
        node: usize,
        name: String,
        once: bool,
        eval: Box<dyn Fn(&S) -> Option<String>>,
    },
    /// `class:name={expr}`.
    Class {
        node: usize,
        name: String,
        eval: Box<dyn Fn(&S) -> bool>,
    },
    /// `attr={expr}` — static: set once at mount.
    OnceAttr {
        node: usize,
        name: String,
        eval: Box<dyn Fn(&S) -> String>,
    },
    /// `{#if expr}` — toggles the branch anchors' display.
    If {
        node: usize,
        eval: Box<dyn Fn(&S) -> bool>,
    },
    /// `{#each expr as item}` — items to render.
    Each {
        node: usize,
        eval: Box<dyn Fn(&S) -> Vec<String>>,
    },
    /// `{#each expr as item (key)}` — keyed each; diffed by key,
    /// reordering/reusing DOM nodes instead of rebuilding.
    KeyedEach {
        node: usize,
        eval: Box<dyn Fn(&S) -> Vec<EachItem>>,
    },
    /// `{#await}` — pending/then/catch branch selection. `then_var`
    /// value is bound inside `then`, `catch_var` inside `catch`.
    Await {
        node: usize,
        eval: Box<dyn Fn(&S) -> AwaitState>,
    },
}

/// State of an `{#await}` block.
#[derive(Clone, Debug)]
pub enum AwaitState {
    /// `{#await}` pending branch.
    Pending,
    /// `{:then value}` — stringified `value`.
    Ready(String),
    /// `{:catch error}` — stringified `error`.
    Failed(String),
}

/// A compiled template: structure + dynamic slots + the DOM anchors
/// created at mount (interior mutability so `render` borrows
/// immutably alongside the state).
pub struct Template<S> {
    pub nodes: Vec<TNode>,
    pub slots: Vec<Slot<S>>,
    mounted: std::cell::RefCell<Mounted>,
}

/// DOM anchors produced by [`Template::mount`].
#[derive(Default)]
pub struct Mounted {
    /// Template node id -> DOM node id.
    ids: Vec<Option<NodeId>>,
    /// Template node id -> every DOM node ever mounted for it. A node
    /// inside `{#each}` has one instance per iteration, so event
    /// dispatch must consider all of them, not just the last built.
    /// Detached ids are harmless (they can never be an event target).
    instances: HashMap<usize, Vec<NodeId>>,
    /// If/Each block id -> (then-anchor, else-anchor).
    anchors: HashMap<usize, (NodeId, Option<NodeId>)>,
    /// Keyed-each block id -> current keyed items (for diffing).
    keyed: HashMap<usize, Vec<KeyedItem>>,
    /// `{#await}` block id -> (pending, then, catch) anchors.
    await_anchors: HashMap<usize, (NodeId, NodeId, NodeId)>,
}

impl Mounted {
    /// The DOM node a template node id was mounted as.
    pub fn node(&self, id: usize) -> Option<NodeId> {
        self.ids.get(id).copied().flatten()
    }
}

impl<S> Template<S> {
    pub fn new(nodes: Vec<TNode>, slots: Vec<Slot<S>>) -> Self {
        Template {
            nodes,
            slots,
            mounted: std::cell::RefCell::new(Mounted::default()),
        }
    }

    /// The DOM node a template node id was mounted as.
    pub fn node(&self, id: usize) -> Option<NodeId> {
        self.mounted.borrow().ids.get(id).copied().flatten()
    }

    /// Does `target` equal, or descend from, any mounted instance of
    /// template node `id`? A node inside an `{#each}` block has one
    /// instance per iteration, and any of them may be the event target
    /// (the last one built is not necessarily the one clicked).
    pub fn matches_target(&self, doc: &dom::Document, id: usize, target: NodeId) -> bool {
        let m = self.mounted.borrow();
        let mut check = |n: NodeId| n == target || doc.is_descendant_or_self(target, n);
        if let Some(n) = m.ids.get(id).copied().flatten() {
            if check(n) {
                return true;
            }
        }
        if let Some(all) = m.instances.get(&id) {
            for &n in all {
                if check(n) {
                    return true;
                }
            }
        }
        for items in m.keyed.values() {
            for item in items {
                if let Some(&n) = item.ids.get(&id) {
                    if check(n) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Build the static DOM under `parent`, recording anchors for
    /// [`Template::render`]. `Once` slots (static `{expr}` text) are
    /// evaluated now, against the initial state.
    pub fn mount(&self, doc: &mut Document, parent: NodeId, state: &S) {
        let count = self.nodes.iter().map(node_count).sum::<usize>().max(1);
        let mut m = Mounted {
            ids: vec![None; count],
            instances: HashMap::new(),
            anchors: HashMap::new(),
            keyed: HashMap::new(),
            await_anchors: HashMap::new(),
        };
        let mut resolve = |_: usize| String::new();
        build_nodes(doc, parent, &self.nodes, &mut resolve, &mut m);
        *self.mounted.borrow_mut() = m;
        // Static text and attributes: evaluate once, now.
        for slot in &self.slots {
            match slot {
                Slot::Once { node, eval } => {
                    if let Some(id) = self.mounted.borrow().ids[*node] {
                        doc.set_text(id, eval(state));
                    }
                }
                Slot::AttrBinding {
                    node,
                    name,
                    once: true,
                    eval,
                } => {
                    if let Some(id) = self.mounted.borrow().ids[*node]
                        && let Some(value) = eval(state)
                    {
                        doc.set_attribute(id, name, &value);
                    }
                }
                Slot::OnceAttr { node, name, eval } => {
                    if let Some(id) = self.mounted.borrow().ids[*node] {
                        doc.set_attribute(id, name, &eval(state));
                    }
                }
                _ => {}
            }
        }
    }

    /// Re-apply every slot against the current state.
    ///
    /// Attribute writes go through [`crate::Window::set_attribute`] so a
    /// component observing a bound attribute (e.g. `<input bind:value>`)
    /// is notified and redraws.
    pub fn render(&self, window: &mut crate::Window, state: &S) {
        let mut m = self.mounted.borrow_mut();
        // Rebuild each-blocks after the slot pass (build_nodes needs
        // &self while we iterate slots by index).
        let mut rebuilds: Vec<(usize, Vec<String>)> = Vec::new();
        let mut keyed_rebuilds: Vec<(usize, Vec<EachItem>)> = Vec::new();

        for i in 0..self.slots.len() {
            match &self.slots[i] {
                Slot::Text { node, eval } => {
                    if let Some(id) = m.ids[*node] {
                        let text = eval(state);
                        window.document().set_text(id, text);
                    }
                }
                Slot::Once { .. } | Slot::OnceAttr { .. } => {} // evaluated at mount
                Slot::AttrBinding {
                    node,
                    name,
                    once,
                    eval,
                } => {
                    if !once && let Some(id) = m.ids[*node] {
                        set_binding(window, id, name, eval(state));
                    }
                }
                Slot::Attr { node, name, eval } => {
                    if let Some(id) = m.ids[*node] {
                        set_binding(window, id, name, Some(eval(state)));
                    }
                }
                Slot::Class { node, name, eval } => {
                    if let Some(id) = m.ids[*node] {
                        let on = eval(state);
                        let doc = window.document();
                        if on {
                            doc.add_class(id, name);
                        } else {
                            doc.remove_class(id, name);
                        }
                    }
                }
                Slot::If { node, eval } => {
                    let (then_a, els_a) = m.anchors[node];
                    let show_then = eval(state);
                    let doc = window.document();
                    set_display(doc, then_a, show_then);
                    if let Some(els_a) = els_a {
                        set_display(doc, els_a, !show_then);
                    }
                }
                Slot::Each { node, eval } => {
                    rebuilds.push((*node, eval(state)));
                }
                Slot::KeyedEach { node, eval } => {
                    keyed_rebuilds.push((*node, eval(state)));
                }
                Slot::Await { node, eval } => {
                    if let Some((pa, ta, ca)) = m.await_anchors.get(node).copied() {
                        let await_state = eval(state);
                        let doc = window.document();
                        match await_state {
                            AwaitState::Pending => {
                                set_display(doc, pa, true);
                                set_display(doc, ta, false);
                                set_display(doc, ca, false);
                            }
                            AwaitState::Ready(_) => {
                                set_display(doc, pa, false);
                                set_display(doc, ta, true);
                                set_display(doc, ca, false);
                            }
                            AwaitState::Failed(_) => {
                                set_display(doc, pa, false);
                                set_display(doc, ta, false);
                                set_display(doc, ca, true);
                            }
                        }
                    }
                }
                Slot::ItemText { .. } => {} // applied at each-build time
                Slot::ItemAttr { .. } | Slot::ItemAttrBinding { .. } => {} // applied at each-build time
            }
        }

        let item_attrs: Vec<_> = self
            .slots
            .iter()
            .filter(|slot| matches!(slot, Slot::ItemAttr { .. } | Slot::ItemAttrBinding { .. }))
            .collect();

        for (block, items) in rebuilds {
            let doc = window.document();
            let (anchor, _) = m.anchors[&block];
            // Naive v1: rebuild the each body per render.
            for child in doc.dom().children(anchor).to_vec() {
                doc.dom_mut().remove_child(child);
            }
            let body = each_body(&self.nodes, Some(block)).unwrap_or(&[]).to_vec();
            // Drop the previous iteration's node instances so dispatch
            // only considers nodes that are still mounted.
            let mut body_ids = Vec::new();
            collect_ids(&body, &mut body_ids);
            for &id in &body_ids {
                m.instances.remove(&id);
                if let Some(slot) = m.ids.get_mut(id) {
                    *slot = None;
                }
            }
            for item in items {
                let mut resolve = |node_id: usize| -> String {
                    for slot in &self.slots {
                        if let Slot::ItemText { node, eval } = slot {
                            if *node == node_id {
                                return eval(state, &item);
                            }
                        }
                    }
                    String::new()
                };
                build_nodes(window.document(), anchor, &body, &mut resolve, &mut m);
                // Per-item attributes (e.g. `key={item}`) go on this
                // iteration's nodes, before the next build overwrites
                // the id anchors.
                bind_item(window, &item_attrs, state, &item, |node| {
                    body_ids.contains(&node).then(|| m.ids[node]).flatten()
                });
            }
        }

        // Keyed each: diff by key — reuse, reorder, update, remove,
        // insert — instead of rebuilding children.
        let item_texts: Vec<(usize, &dyn Fn(&S, &str) -> String)> = self
            .slots
            .iter()
            .filter_map(|s| match s {
                Slot::ItemText { node, eval } => Some((*node, eval.as_ref())),
                _ => None,
            })
            .collect();
        for (block, items) in keyed_rebuilds {
            let (anchor, _) = m.anchors[&block];
            let body = each_body(&self.nodes, Some(block)).unwrap_or(&[]).to_vec();
            render_keyed(
                window,
                anchor,
                &body,
                items,
                state,
                &item_texts,
                &item_attrs,
                &mut m,
                block,
            );
        }
    }
}

fn bind_item<S>(
    window: &mut crate::Window,
    attrs: &[&Slot<S>],
    state: &S,
    value: &str,
    lookup: impl Fn(usize) -> Option<NodeId>,
) {
    for slot in attrs {
        match slot {
            Slot::ItemAttr { node, name, eval } => {
                if let Some(id) = lookup(*node) {
                    set_binding(window, id, name, Some(eval(state, value)));
                }
            }
            Slot::ItemAttrBinding { node, name, eval } => {
                if let Some(id) = lookup(*node) {
                    set_binding(window, id, name, eval(state, value));
                }
            }
            _ => {}
        }
    }
}

/// One keyed each item: its stable key, DOM roots, and per-template
/// id -> DOM id map (for updating `ItemText` in place).
struct KeyedItem {
    key: String,
    roots: Vec<NodeId>,
    ids: HashMap<usize, NodeId>,
}

/// Keyed `{#each}` diffing: reuse nodes by key, update `ItemText`,
/// reorder via `insert_before`, remove dropped keys, insert new keys.
fn render_keyed<S>(
    window: &mut crate::Window,
    anchor: NodeId,
    body: &[TNode],
    items: Vec<EachItem>,
    state: &S,
    item_texts: &[(usize, &dyn Fn(&S, &str) -> String)],
    item_attrs: &[&Slot<S>],
    m: &mut Mounted,
    block: usize,
) {
    let current = m.keyed.remove(&block).unwrap_or_default();
    let mut by_key: HashMap<String, KeyedItem> =
        current.into_iter().map(|k| (k.key.clone(), k)).collect();
    let mut next: Vec<KeyedItem> = Vec::with_capacity(items.len());

    for item in items {
        let value = item.value.as_str();
        if let Some(mut k) = by_key.remove(&item.key) {
            // Re-apply per-item text for reused nodes (keyed stable, value may change).
            for (node, eval) in item_texts {
                if let Some(dom) = k.ids.get(node).copied() {
                    window.document().set_text(dom, eval(state, value));
                }
            }
            bind_item(window, item_attrs, state, value, |node| {
                k.ids.get(&node).copied()
            });
            k.key = item.key.clone();
            next.push(k);
        } else {
            let mut template_ids = Vec::new();
            collect_ids(body, &mut template_ids);
            let doc = window.document();
            let before = doc.dom().children(anchor).len();
            let mut resolve = |node_id: usize| -> String {
                for (n, eval) in item_texts {
                    if *n == node_id {
                        return eval(state, value);
                    }
                }
                String::new()
            };
            build_nodes(doc, anchor, body, &mut resolve, m);
            let children = doc.dom().children(anchor).to_vec();
            let roots = children[before..].to_vec();
            let mut ids = HashMap::new();
            for id in template_ids {
                if let Some(Some(dom)) = m.ids.get(id).copied() {
                    ids.insert(id, dom);
                }
            }
            bind_item(window, item_attrs, state, value, |node| {
                ids.get(&node).copied()
            });
            next.push(KeyedItem {
                key: item.key.clone(),
                roots,
                ids,
            });
        }
    }

    let doc = window.document();
    // Drop keys no longer present.
    for (_, k) in by_key {
        for &r in &k.roots {
            doc.dom_mut().remove_child(r);
        }
        for (id, dom) in &k.ids {
            if let Some(all) = m.instances.get_mut(id) {
                all.retain(|&n| n != *dom);
            }
        }
    }

    // Reorder: move every root into desired order under `anchor`.
    let ordered: Vec<NodeId> = next.iter().flat_map(|k| k.roots.clone()).collect();
    for &r in &ordered {
        doc.dom_mut().remove_child(r);
    }
    for (i, &r) in ordered.iter().enumerate() {
        let reference = doc.dom().children(anchor).get(i).copied();
        doc.dom_mut().insert_before(anchor, r, reference);
    }

    m.keyed.insert(block, next);
}

/// Collect template ids in a subtree (for per-key id tracking).
fn collect_ids(nodes: &[TNode], out: &mut Vec<usize>) {
    for n in nodes {
        match n {
            NodeKind::Element { children, id, .. } => {
                out.push(*id);
                collect_ids(children, out);
            }
            NodeKind::Text { id, .. } => out.push(*id),
            NodeKind::If { then, els, id, .. } => {
                out.push(*id);
                collect_ids(then, out);
                collect_ids(els, out);
            }
            NodeKind::Each { body, id, .. } => {
                out.push(*id);
                collect_ids(body, out);
            }
            NodeKind::Slot { id, .. } => out.push(*id),
            NodeKind::Await {
                pending,
                then,
                catch,
                id,
                ..
            } => {
                out.push(*id);
                collect_ids(pending, out);
                collect_ids(then, out);
                collect_ids(catch, out);
            }
        }
    }
}

fn set_display(doc: &mut Document, node: NodeId, show: bool) {
    doc.set_attribute(
        node,
        "style",
        if show {
            "display: block;"
        } else {
            "display: none;"
        },
    );
}

fn each_body(nodes: &[NodeKind], block_id: Option<usize>) -> Option<&[TNode]> {
    let id = block_id?;
    for n in nodes {
        match n {
            NodeKind::Each { body, id: nid, .. } if *nid == id => return Some(body),
            NodeKind::Element { children, .. } => {
                if let r @ Some(_) = each_body(children, block_id) {
                    return r;
                }
            }
            TNode::If { then, els, .. } => {
                if let r @ Some(_) = each_body(then, block_id) {
                    return r;
                }
                if let r @ Some(_) = each_body(els, block_id) {
                    return r;
                }
            }
            TNode::Await {
                pending,
                then,
                catch,
                ..
            } => {
                for n in pending.iter().chain(then).chain(catch) {
                    if let r @ Some(_) = each_body(std::slice::from_ref(n), block_id) {
                        return r;
                    }
                }
            }
            _ => {}
        }
    }
    None
}

fn node_count(n: &TNode) -> usize {
    match n {
        NodeKind::Element { children, .. } => 1 + children.iter().map(node_count).sum::<usize>(),
        NodeKind::If { then, els, .. } => {
            1 + then.iter().map(node_count).sum::<usize>()
                + els.iter().map(node_count).sum::<usize>()
        }
        NodeKind::Each { body, .. } => 1 + body.iter().map(node_count).sum::<usize>(),
        NodeKind::Text { .. } => 1,
        NodeKind::Slot { .. } => 1,
        NodeKind::Await {
            pending,
            then,
            catch,
            ..
        } => {
            1 + pending.iter().map(node_count).sum::<usize>()
                + then.iter().map(node_count).sum::<usize>()
                + catch.iter().map(node_count).sum::<usize>()
        }
    }
}

/// Build DOM for `nodes`, recording template-id → DOM-id mapping.
/// `resolve` produces the text for Dynamic segments (empty outside
/// each builds; ItemText evaluations inside).
fn build_nodes(
    doc: &mut Document,
    parent: NodeId,
    nodes: &[NodeKind],
    resolve: &mut dyn FnMut(usize) -> String,
    m: &mut Mounted,
) {
    for node in nodes {
        match node {
            NodeKind::Element {
                tag,
                attrs,
                children,
                id,
            } => {
                let el = doc.create_element(tag);
                for attr in attrs {
                    match attr {
                        AttrKind::Static { name, value } => {
                            doc.set_attribute(el, name, value);
                        }
                        // Bound (once) attributes are applied after
                        // mount via OnceAttr slots; Reactive/others via
                        // their own slots.
                        _ => {}
                    }
                    // Bound/ClassToggle/Event are applied via slots
                    // and the generated event dispatch.
                }
                doc.append(parent, el);
                m.ids[*id] = Some(el);
                m.instances.entry(*id).or_default().push(el);
                build_nodes(doc, el, children, resolve, m);
            }
            NodeKind::Text { segments, id } => {
                // Text mounts directly (no wrapper element — browsers
                // don't have one, and an extra element would become
                // the click target instead of the parent).
                let mut text = String::new();
                for seg in segments {
                    match seg {
                        TSegment::Static(s) => text.push_str(s),
                        TSegment::Dynamic(_) | TSegment::Reactive(_) => {
                            text.push_str(&resolve(*id))
                        }
                    }
                }
                let t = doc.dom_mut().create_text(text);
                doc.append(parent, t);
                m.ids[*id] = Some(t);
                m.instances.entry(*id).or_default().push(t);
            }
            NodeKind::If { then, els, id, .. } => {
                let then_a = doc.create_element("div");
                let els_a = doc.create_element("div");
                doc.append(parent, then_a);
                doc.append(parent, els_a);
                m.anchors.insert(*id, (then_a, Some(els_a)));
                build_nodes(doc, then_a, then, resolve, m);
                build_nodes(doc, els_a, els, resolve, m);
            }
            NodeKind::Each { body, id, .. } => {
                // Body children are built per item at render time.
                let _ = body;
                let anchor = doc.create_element("div");
                doc.append(parent, anchor);
                m.anchors.insert(*id, (anchor, None));
            }
            NodeKind::Slot { name, id, .. } => {
                let slot_el = doc.create_element("slot");
                doc.append(parent, slot_el);
                m.ids[*id] = Some(slot_el);
                m.instances.entry(*id).or_default().push(slot_el);
                if let Some(name) = name {
                    doc.set_attribute(slot_el, "name", name);
                }
            }
            NodeKind::Await {
                pending,
                then,
                catch,
                id,
                ..
            } => {
                // Three anchors; render() picks the visible branch.
                let pa = doc.create_element("div");
                let ta = doc.create_element("div");
                let ca = doc.create_element("div");
                doc.append(parent, pa);
                doc.append(parent, ta);
                doc.append(parent, ca);
                m.anchors.insert(*id, (pa, None));
                // Build pending + then + catch under their anchors; render toggles.
                build_nodes(doc, pa, pending, resolve, m);
                build_nodes(doc, ta, then, resolve, m);
                build_nodes(doc, ca, catch, resolve, m);
                m.anchors.insert(*id, (pa, None));
                m.await_anchors.insert(*id, (pa, ta, ca));
            }
        }
    }
}
