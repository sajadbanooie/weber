//! Group-of-tags association: one component module over several
//! related tags, linked by containment (a parent tag with item
//! children) or by reference (a pair tied with `for="id"`).
//!
//! The two shapes a group of associated tags takes:
//!
//! ```text
//! <ui-tabs>                          <ui-tabs>
//!   <ui-tab title="One">…</ui-tab>     <ui-tab for="p1">One</ui-tab>
//!   <ui-tab title="Two">…</ui-tab>     <ui-panel id="p1">…</ui-panel>
//! </ui-tabs>                         </ui-tabs>
//!   containment                        pair (header + panel by id)
//! ```

use dom::{Document, NodeId};

/// How a tag instance links to its group parent.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GroupLink {
    /// Containment: the nearest ancestor host with a parent tag.
    Contained(NodeId),
    /// Pair: the node this tag's `for` attribute references.
    Paired(NodeId),
}

/// The nearest ancestor (flat tree) whose tag is in `tags` — the
/// containment association for group children.
pub fn containing_group_parent(doc: &Document, host: NodeId, tags: &[&str]) -> Option<NodeId> {
    let mut cur = doc.flat_parent(host);
    while let Some(n) = cur {
        if let Some(el) = doc.element(n) {
            if tags.iter().any(|t| *t == el.tag) {
                return Some(n);
            }
        }
        cur = doc.flat_parent(n);
    }
    None
}

/// The light children of `parent` whose tag is in `tags`, in document
/// order — the parent's item list.
pub fn tagged_children(doc: &Document, parent: NodeId, tags: &[&str]) -> Vec<NodeId> {
    doc.children(parent)
        .iter()
        .copied()
        .filter(|&c| {
            doc.element(c)
                .is_some_and(|el| tags.iter().any(|t| *t == el.tag))
        })
        .collect()
}
