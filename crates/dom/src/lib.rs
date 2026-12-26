//! The binary DOM: a Rust-native document tree.
//!
//! Nodes live in an arena and are referenced by [`NodeId`], a cheap
//! copyable index. There are no reference cycles and no JS-style
//! pointers — modules receive `NodeId`s and borrow the [`Document`].

use std::collections::HashMap;

/// Stable handle to a node in a [`Document`]. Cheap to copy and store.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct NodeId(pub u32);

#[derive(Debug)]
pub struct ElementData {
    pub tag: String,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attributes: HashMap<String, String>,
    /// The component's internal tree. Not part of `children`, so
    /// selectors, hit-testing-in-light-dom, and Tab order never see
    /// it; layout and event routing reach it explicitly.
    pub shadow_root: Option<NodeId>,
    /// Shadow `closed` mode: `shadowRoot` returns `None` to outside
    /// callers; internal traversal still reaches it.
    pub shadow_closed: bool,
    /// `delegatesFocus`: focusing the host focuses the first
    /// focusable inside its shadow tree.
    pub delegates_focus: bool,
}

impl ElementData {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attributes.get(name).map(String::as_str)
    }
}

#[derive(Debug)]
pub enum NodeKind {
    Document,
    /// A component's internal tree root. Its `flat_parent` is the
    /// host element; its `parent` is the host too (so `is_connected`
    /// and ancestor walks reach the document through it).
    ShadowRoot,
    Element(ElementData),
    Text(String),
}

#[derive(Debug)]
struct Node {
    kind: NodeKind,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
}

/// Keep the `class` attribute string in sync with the token list.
fn sync_class_attr(el: &mut ElementData) {
    if el.classes.is_empty() {
        el.attributes.remove("class");
    } else {
        el.attributes
            .insert("class".to_string(), el.classes.join(" "));
    }
}

/// An arena-backed document tree.
#[derive(Debug, Default)]
pub struct Document {
    nodes: Vec<Node>,
    // Component-owned defaults are separate from author attributes.
    default_styles: HashMap<NodeId, String>,
    control_boxes: HashMap<NodeId, NodeId>,
    option_sources: HashMap<NodeId, NodeId>,
    /// id attribute -> node, kept roughly in sync by mutation methods.
    id_index: HashMap<String, NodeId>,
    /// shadow root -> its host element.
    shadow_hosts: HashMap<NodeId, NodeId>,
    /// A mutation hint for slotchange delivery. Assignment queries are live.
    slots_dirty: bool,
}

impl Document {
    pub fn new() -> Self {
        let mut doc = Document::default();
        // NodeId(0) is always the document root.
        doc.nodes.push(Node {
            kind: NodeKind::Document,
            parent: None,
            children: Vec::new(),
        });
        doc
    }

    pub fn set_default_style(&mut self, node: NodeId, css: &str) {
        if css.is_empty() {
            self.default_styles.remove(&node);
        } else {
            self.default_styles.insert(node, css.to_owned());
        }
    }

    /// Route author box decorations to the visible control in the host's shadow tree.
    pub fn set_control_box(&mut self, host: NodeId, control: NodeId) {
        self.control_boxes.insert(host, control);
    }

    pub fn control_box(&self, host: NodeId) -> Option<NodeId> {
        self.control_boxes.get(&host).copied()
    }

    /// Associate a transient shadow menu row with its light-DOM option.
    pub fn set_option_source(&mut self, row: NodeId, option: Option<NodeId>) {
        if let Some(option) = option {
            self.option_sources.insert(row, option);
        } else {
            self.option_sources.remove(&row);
        }
    }

    pub fn option_source(&self, row: NodeId) -> Option<NodeId> {
        self.option_sources.get(&row).copied()
    }

    pub fn default_style(&self, node: NodeId) -> Option<&str> {
        self.default_styles.get(&node).map(String::as_str)
    }

    pub fn root(&self) -> NodeId {
        NodeId(0)
    }

    pub fn create_element(&mut self, tag: &str) -> NodeId {
        self.alloc(NodeKind::Element(ElementData {
            tag: tag.to_ascii_lowercase(),
            id: None,
            classes: Vec::new(),
            attributes: HashMap::new(),
            shadow_root: None,
            shadow_closed: false,
            delegates_focus: false,
        }))
    }

    /// Attach (or return) a component's internal tree for `host`.
    /// Shadow content is invisible to normal tree traversal.
    pub fn attach_shadow(&mut self, host: NodeId) -> NodeId {
        self.attach_shadow_with(host, false, false)
    }

    /// `attachShadow({mode, delegatesFocus})`. `closed` hides
    /// `shadowRoot` from outside callers; `delegates_focus` routes
    /// host focus to the first focusable inside.
    pub fn attach_shadow_with(
        &mut self,
        host: NodeId,
        closed: bool,
        delegates_focus: bool,
    ) -> NodeId {
        if let NodeKind::Element(el) = &self.nodes[host.0 as usize].kind {
            if let Some(existing) = el.shadow_root {
                return existing;
            }
        }
        let root = self.alloc(NodeKind::ShadowRoot);
        self.nodes[root.0 as usize].parent = Some(host);
        self.shadow_hosts.insert(root, host);
        if let NodeKind::Element(el) = &mut self.nodes[host.0 as usize].kind {
            el.shadow_root = Some(root);
            el.shadow_closed = closed;
            el.delegates_focus = delegates_focus;
        }
        root
    }

    /// The shadow root for `host` (internal traversal; works for
    /// `closed` shadow trees).
    pub fn shadow_root(&self, host: NodeId) -> Option<NodeId> {
        match self.kind(host) {
            NodeKind::Element(el) => el.shadow_root,
            _ => None,
        }
    }

    /// `Element.shadowRoot` accessor: `None` for `closed` shadow trees.
    pub fn element_shadow_root(&self, host: NodeId) -> Option<NodeId> {
        match self.kind(host) {
            NodeKind::Element(el) if !el.shadow_closed => el.shadow_root,
            _ => None,
        }
    }

    /// The host element of a shadow root (reverse of `shadow_root`).
    pub fn shadow_host(&self, root: NodeId) -> Option<NodeId> {
        self.shadow_hosts.get(&root).copied()
    }

    /// Parent across shadow boundaries, ignoring projection. Use
    /// `composed_parent` to follow an assigned child through its slot.
    pub fn flat_parent(&self, node: NodeId) -> Option<NodeId> {
        if let NodeKind::ShadowRoot = self.kind(node) {
            return self.shadow_hosts.get(&node).copied();
        }
        self.nodes[node.0 as usize].parent
    }

    /// The innermost component host containing `node`, if any: the
    /// first shadow host crossed walking flat parents.
    pub fn containing_component_host(&self, mut node: NodeId) -> Option<NodeId> {
        while let Some(p) = self.flat_parent(node) {
            if let NodeKind::ShadowRoot = self.kind(node) {
                // `node` is a shadow root: `p` is its host.
                return Some(p);
            }
            node = p;
        }
        None
    }

    /// The first slot with this name in shadow tree order. A nested
    /// component's shadow root is outside this search.
    fn first_slot(&self, host: NodeId, name: &str) -> Option<NodeId> {
        let mut stack = vec![self.shadow_root(host)?];
        while let Some(node) = stack.pop() {
            if self
                .element(node)
                .is_some_and(|el| el.tag == "slot" && el.attr("name").unwrap_or("") == name)
            {
                return Some(node);
            }
            stack.extend(self.children(node).iter().rev().copied());
        }
        None
    }

    fn slot_name(&self, child: NodeId) -> &str {
        self.element(child)
            .and_then(|el| el.attr("slot"))
            .unwrap_or("")
    }

    /// The ordered direct light children assigned to this slot, excluding fallback.
    pub fn assigned_nodes(&self, slot: NodeId) -> Vec<NodeId> {
        let Some(el) = self.element(slot).filter(|el| el.tag == "slot") else {
            return Vec::new();
        };
        let Some(host) = self.containing_component_host(slot) else {
            return Vec::new();
        };
        let name = el.attr("name").unwrap_or("");
        if self.first_slot(host, name) != Some(slot) {
            return Vec::new();
        }
        self.children(host)
            .iter()
            .copied()
            .filter(|&child| self.slot_name(child) == name)
            .collect()
    }

    /// Only direct light children (including text) participate in assignment.
    pub fn assigned_slot(&self, host: NodeId, child: NodeId) -> Option<NodeId> {
        if self.parent(child) != Some(host) || matches!(self.kind(child), NodeKind::ShadowRoot) {
            return None;
        }
        self.first_slot(host, self.slot_name(child))
    }

    /// Ancestor traversal for composed events and focus, without changing
    /// the DOM parent used for selector scope and component ownership.
    pub fn composed_parent(&self, node: NodeId) -> Option<NodeId> {
        let parent = self.flat_parent(node)?;
        Some(self.assigned_slot(parent, node).unwrap_or(parent))
    }

    /// The nodes shown at a slot, or ordinary children outside a slot.
    pub fn projected_children(&self, node: NodeId) -> std::borrow::Cow<'_, [NodeId]> {
        let assigned = self.assigned_nodes(node);
        if assigned.is_empty() {
            std::borrow::Cow::Borrowed(self.children(node))
        } else {
            std::borrow::Cow::Owned(assigned)
        }
    }

    /// Whether structural or slot-name mutations warrant diffing assignments.
    pub fn take_slots_dirty(&mut self) -> bool {
        std::mem::take(&mut self.slots_dirty)
    }

    /// Every tree root: the document plus all shadow roots,
    /// transitively (shadow trees can host nested components).
    pub fn tree_roots(&self) -> Vec<NodeId> {
        let mut roots = vec![self.root()];
        let mut i = 0;
        while i < roots.len() {
            let root = roots[i];
            i += 1;
            let mut stack = vec![root];
            while let Some(n) = stack.pop() {
                if let NodeKind::Element(el) = self.kind(n) {
                    if let Some(sr) = el.shadow_root {
                        roots.push(sr);
                    }
                }
                for &c in self.children(n) {
                    stack.push(c);
                }
            }
        }
        roots
    }

    pub fn create_text(&mut self, text: impl Into<String>) -> NodeId {
        self.alloc(NodeKind::Text(text.into()))
    }

    fn alloc(&mut self, kind: NodeKind) -> NodeId {
        let id = NodeId(self.nodes.len() as u32);
        self.nodes.push(Node {
            kind,
            parent: None,
            children: Vec::new(),
        });
        id
    }

    /// Attach `child` under `parent`. Detaches it from a previous
    /// parent first, so the tree stays well-formed.
    pub fn append_child(&mut self, parent: NodeId, child: NodeId) {
        if let Some(old_parent) = self.nodes[child.0 as usize].parent {
            let siblings = &mut self.nodes[old_parent.0 as usize].children;
            siblings.retain(|&id| id != child);
        }
        self.nodes[child.0 as usize].parent = Some(parent);
        self.nodes[parent.0 as usize].children.push(child);
        self.slots_dirty = true;
        self.reindex_subtree(child);
    }

    pub fn set_text(&mut self, node: NodeId, text: impl Into<String>) {
        if let NodeKind::Text(slot) = &mut self.nodes[node.0 as usize].kind {
            *slot = text.into();
        }
    }

    pub fn set_attribute(&mut self, node: NodeId, name: &str, value: &str) {
        if name == "slot"
            || (name == "name" && self.element(node).is_some_and(|el| el.tag == "slot"))
        {
            self.slots_dirty = true;
        }
        if let NodeKind::Element(el) = &mut self.nodes[node.0 as usize].kind {
            if name == "id" {
                if let Some(old) = el.id.take() {
                    self.id_index.remove(&old);
                }
                el.id = Some(value.to_string());
            }
            if name == "class" {
                el.classes = value.split_whitespace().map(str::to_string).collect();
            }
            el.attributes.insert(name.to_string(), value.to_string());
        }
        if name == "id" {
            self.id_index.insert(value.to_string(), node);
        }
    }

    /// `removeAttribute`: remove `name`, returning it to absent.
    /// Clears `id`/`class` bookkeeping (`id_index`, `classes`).
    pub fn remove_attribute(&mut self, node: NodeId, name: &str) -> Option<String> {
        if name == "slot"
            || (name == "name" && self.element(node).is_some_and(|el| el.tag == "slot"))
        {
            self.slots_dirty = true;
        }
        if let NodeKind::Element(el) = &mut self.nodes[node.0 as usize].kind {
            let old = el.attributes.remove(name);
            if name == "id" {
                if let Some(old_id) = el.id.take() {
                    self.id_index.remove(&old_id);
                }
            }
            if name == "class" {
                el.classes.clear();
            }
            old
        } else {
            None
        }
    }

    pub fn add_class(&mut self, node: NodeId, class: &str) {
        if let NodeKind::Element(el) = &mut self.nodes[node.0 as usize].kind {
            if !el.classes.iter().any(|c| c == class) {
                el.classes.push(class.to_string());
                sync_class_attr(el);
            }
        }
    }

    pub fn remove_class(&mut self, node: NodeId, class: &str) {
        if let NodeKind::Element(el) = &mut self.nodes[node.0 as usize].kind {
            if el.classes.iter().any(|c| c == class) {
                el.classes.retain(|c| c != class);
                sync_class_attr(el);
            }
        }
    }

    /// `classList.toggle`: remove if present, add otherwise (with the
    /// optional `force`). Returns whether the class is now present.
    pub fn toggle_class(&mut self, node: NodeId, class: &str, force: Option<bool>) -> bool {
        let has = self
            .element(node)
            .is_some_and(|el| el.classes.iter().any(|c| c == class));
        let want = force.unwrap_or(!has);
        if want {
            self.add_class(node, class);
        } else {
            self.remove_class(node, class);
        }
        want
    }

    /// `classList.contains`.
    pub fn has_class(&self, node: NodeId, class: &str) -> bool {
        self.element(node)
            .is_some_and(|el| el.classes.iter().any(|c| c == class))
    }

    /// `classList.replace`: swap one token for another. Returns false
    /// (no-op) when `old` is absent.
    pub fn replace_class(&mut self, node: NodeId, old: &str, new: &str) -> bool {
        if !self.has_class(node, old) {
            return false;
        }
        self.remove_class(node, old);
        self.add_class(node, new);
        true
    }

    /// `Node.cloneNode`: a detached copy. Deep clones copy the
    /// children recursively; shadow roots are never cloned (per spec).
    /// The clone is detached: its ids register when it attaches.
    pub fn clone_node(&mut self, node: NodeId, deep: bool) -> NodeId {
        let kind = match self.kind(node) {
            NodeKind::Document => NodeKind::Document,
            NodeKind::ShadowRoot => NodeKind::ShadowRoot,
            NodeKind::Text(t) => NodeKind::Text(t.clone()),
            NodeKind::Element(el) => NodeKind::Element(ElementData {
                tag: el.tag.clone(),
                id: el.id.clone(),
                classes: el.classes.clone(),
                attributes: el.attributes.clone(),
                shadow_root: None,
                shadow_closed: false,
                delegates_focus: false,
            }),
        };
        let clone = self.alloc(kind);
        if deep {
            let kids = self.children(node).to_vec();
            for c in kids {
                let c = self.clone_node(c, true);
                self.nodes[c.0 as usize].parent = Some(clone);
                self.nodes[clone.0 as usize].children.push(c);
            }
        }
        clone
    }

    // ---- read-only access -------------------------------------------------

    pub fn kind(&self, node: NodeId) -> &NodeKind {
        &self.nodes[node.0 as usize].kind
    }

    /// Is `node` `ancestor` or inside it?
    pub fn is_descendant_or_self(&self, node: NodeId, ancestor: NodeId) -> bool {
        let mut cur = Some(node);
        while let Some(n) = cur {
            if n == ancestor {
                return true;
            }
            cur = self.parent(n);
        }
        false
    }

    /// Is `node` inside an `inert` subtree (or itself inert)?
    pub fn is_inert(&self, node: NodeId) -> bool {
        let mut cur = Some(node);
        while let Some(n) = cur {
            if let Some(el) = self.element(n) {
                if el.attr("inert").is_some() {
                    return true;
                }
            }
            cur = self.composed_parent(n);
        }
        false
    }

    pub fn element(&self, node: NodeId) -> Option<&ElementData> {
        match self.kind(node) {
            NodeKind::Element(el) => Some(el),
            _ => None,
        }
    }

    pub fn is_element(&self, node: NodeId) -> bool {
        matches!(self.kind(node), NodeKind::Element(_))
    }

    pub fn text(&self, node: NodeId) -> Option<&str> {
        match self.kind(node) {
            NodeKind::Text(t) => Some(t),
            _ => None,
        }
    }

    /// Detach `child` from its parent. The detached subtree's ids
    /// leave the id index (re-attaching re-registers them).
    pub fn remove_child(&mut self, child: NodeId) {
        if let Some(parent) = self.nodes[child.0 as usize].parent {
            self.nodes[parent.0 as usize]
                .children
                .retain(|&c| c != child);
            self.nodes[child.0 as usize].parent = None;
            self.slots_dirty = true;
            self.deindex_subtree(child);
        }
    }

    /// Remove the id-index entries of a detached subtree.
    fn deindex_subtree(&mut self, node: NodeId) {
        let mut stack = vec![node];
        while let Some(n) = stack.pop() {
            if let Some(el) = self.element(n) {
                if let Some(id) = el.id.clone() {
                    if self.id_index.get(&id) == Some(&n) {
                        self.id_index.remove(&id);
                    }
                }
            }
            stack.extend_from_slice(self.children(n));
        }
    }

    /// (Re)register the id-index entries of an attached subtree.
    fn reindex_subtree(&mut self, node: NodeId) {
        let mut stack = vec![node];
        while let Some(n) = stack.pop() {
            if let Some(el) = self.element(n) {
                if let Some(id) = el.id.clone() {
                    self.id_index.insert(id, n);
                }
            }
            stack.extend_from_slice(self.children(n));
        }
    }

    // ---- the mutation surface (WHATWG DOM §4.2.5–4.2.6, in Rust shape) ------

    /// `Node.insertBefore`: insert `new` under `parent` before
    /// `reference` (`None` = append, like `appendChild`). Detaches
    /// `new` from a previous parent first. Returns `new`.
    pub fn insert_before(
        &mut self,
        parent: NodeId,
        new: NodeId,
        reference: Option<NodeId>,
    ) -> NodeId {
        self.remove_child(new);
        let pos = match reference {
            Some(r) => self.nodes[parent.0 as usize]
                .children
                .iter()
                .position(|&c| c == r)
                .unwrap_or(self.nodes[parent.0 as usize].children.len()),
            None => self.nodes[parent.0 as usize].children.len(),
        };
        self.nodes[new.0 as usize].parent = Some(parent);
        self.nodes[parent.0 as usize].children.insert(pos, new);
        self.slots_dirty = true;
        self.reindex_subtree(new);
        new
    }

    /// `Node.replaceChild`: put `new` where `old` is and detach `old`.
    /// Returns `old`. No-op (returns `old`) if `old` is not a child.
    pub fn replace_child(&mut self, parent: NodeId, new: NodeId, old: NodeId) -> NodeId {
        let Some(pos) = self.nodes[parent.0 as usize]
            .children
            .iter()
            .position(|&c| c == old)
        else {
            return old;
        };
        self.remove_child(new);
        self.remove_child(old);
        self.nodes[new.0 as usize].parent = Some(parent);
        self.nodes[parent.0 as usize].children.insert(pos, new);
        self.slots_dirty = true;
        old
    }

    /// `ChildNode.remove()`: detach the node from its parent.
    pub fn remove(&mut self, node: NodeId) {
        self.remove_child(node);
    }

    /// `ChildNode.before(...)`: insert the nodes just before `node`
    /// under its parent.
    pub fn before(&mut self, node: NodeId, nodes: &[NodeId]) {
        if let Some(parent) = self.parent(node) {
            for &n in nodes {
                self.insert_before(parent, n, Some(node));
            }
        }
    }

    /// `ChildNode.after(...)`: insert the nodes just after `node`.
    pub fn after(&mut self, node: NodeId, nodes: &[NodeId]) {
        if let Some(parent) = self.parent(node) {
            let next = self.nodes[node.0 as usize].parent.and_then(|p| {
                self.nodes[p.0 as usize]
                    .children
                    .iter()
                    .position(|&c| c == node)
                    .and_then(|i| self.nodes[p.0 as usize].children.get(i + 1).copied())
            });
            for &n in nodes {
                self.insert_before(parent, n, next);
            }
        }
    }

    /// `ChildNode.replaceWith(...)`: swap the node for the given nodes.
    pub fn replace_with(&mut self, node: NodeId, nodes: &[NodeId]) {
        if let Some(parent) = self.parent(node) {
            for &n in nodes {
                self.insert_before(parent, n, Some(node));
            }
            self.remove_child(node);
        }
    }

    /// `ParentNode.replaceChildren(...)`: detach all children, then
    /// append the given nodes in order.
    pub fn replace_children(&mut self, parent: NodeId, nodes: &[NodeId]) {
        let old: Vec<NodeId> = self.nodes[parent.0 as usize].children.clone();
        for c in old {
            self.remove_child(c);
        }
        for &n in nodes {
            self.append_child(parent, n);
        }
    }

    /// `Node.textContent` (get): the concatenation of all descendant
    /// text — the LIGHT tree only (shadow content is not part of a
    /// host's text content, per spec). `None`-ish cases (document,
    /// shadow roots) return the concatenation as well.
    pub fn text_content(&self, node: NodeId) -> String {
        let mut out = String::new();
        let mut stack = vec![node];
        while let Some(n) = stack.pop() {
            match self.kind(n) {
                NodeKind::Text(t) => out.push_str(t),
                _ => {
                    for &c in self.children(n).iter().rev() {
                        stack.push(c);
                    }
                }
            }
        }
        out
    }

    /// `Node.textContent = ...` (set): on a text node, set its data;
    /// on an element, replace all children with a single text node
    /// (the empty string removes all children).
    pub fn set_text_content(&mut self, node: NodeId, text: &str) {
        if matches!(self.kind(node), NodeKind::Text(_)) {
            self.set_text(node, text);
            return;
        }
        self.replace_children(node, &[]);
        if !text.is_empty() {
            let t = self.create_text(text);
            self.append_child(node, t);
        }
    }

    /// Is the node attached to the document? (Shadow-tree nodes
    /// connect through their host.)
    pub fn is_connected(&self, node: NodeId) -> bool {
        let mut cur = Some(node);
        while let Some(n) = cur {
            if n == self.root() {
                return true;
            }
            cur = self.parent(n);
        }
        false
    }

    pub fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.nodes[node.0 as usize].parent
    }

    pub fn children(&self, node: NodeId) -> &[NodeId] {
        &self.nodes[node.0 as usize].children
    }

    /// Document-level id lookup: shadow content is not visible
    /// (components scope their internals).
    pub fn by_id(&self, id: &str) -> Option<NodeId> {
        let node = self.id_index.get(id).copied()?;
        if self.containing_component_host(node).is_some() {
            return None;
        }
        Some(node)
    }

    /// Depth-first walk over every node, invoking `f` on each.
    pub fn walk(&self, f: &mut impl FnMut(&Document, NodeId)) {
        self.walk_from(self.root(), f);
    }

    pub fn walk_from(&self, start: NodeId, f: &mut impl FnMut(&Document, NodeId)) {
        f(self, start);
        for &child in self.children(start) {
            self.walk_from(child, f);
        }
    }

    /// First match of `selector`, using a deliberately tiny selector
    /// grammar: `tag`, `#id`, `.class`, `tag.class`, and descendant
    /// compounds separated by spaces (e.g. `div.panel .title`).
    pub fn query_selector(&self, selector: &str) -> Option<NodeId> {
        self.query_selector_all(selector).into_iter().next()
    }

    pub fn query_selector_all(&self, selector: &str) -> Vec<NodeId> {
        let compounds: Vec<&str> = selector.split_whitespace().collect();
        if compounds.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut stack = vec![self.root()];
        while let Some(node) = stack.pop() {
            if self.matches_compounds(node, &compounds) {
                out.push(node);
            }
            // Push children in reverse so traversal stays document order.
            for &child in self.children(node).iter().rev() {
                stack.push(child);
            }
        }
        out
    }

    fn matches_compounds(&self, node: NodeId, compounds: &[&str]) -> bool {
        if !self.matches_compound(node, compounds.last().unwrap()) {
            return false;
        }
        let mut rest = &compounds[..compounds.len() - 1];
        let mut ancestor = self.parent(node);
        while !rest.is_empty() {
            let Some(a) = ancestor else { return false };
            if self.is_element(a) && self.matches_compound(a, rest.last().unwrap()) {
                rest = &rest[..rest.len() - 1];
            }
            ancestor = self.parent(a);
        }
        true
    }

    /// Grammar: `[tag][#id][.class]*`, e.g. `div`, `.panel`, `div#main.warn`.
    fn matches_compound(&self, node: NodeId, compound: &str) -> bool {
        let Some(el) = self.element(node) else {
            return false;
        };
        let mut segments = compound.split('.');
        let head = segments.next().unwrap_or("");
        if let Some((t, id)) = head.split_once('#') {
            if !t.is_empty() && el.tag != t {
                return false;
            }
            if el.id.as_deref() != Some(id) {
                return false;
            }
        } else if let Some(id) = head.strip_prefix('#') {
            if el.id.as_deref() != Some(id) {
                return false;
            }
        } else if !head.is_empty() && el.tag != head {
            return false;
        }
        for class in segments {
            if !class.is_empty() && !el.classes.iter().any(|c| c == class) {
                return false;
            }
        }
        true
    }
}
