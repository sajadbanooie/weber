//! Group widget: `<ui-tabs>` with `<ui-tab>` items (and `<ui-panel>`
//! for the pair shape). One component module over the three tags —
//! the parent tag runs the group; items are passive content.
//!
//! Two association shapes (see [`crate::group`]):
//!
//! - **Containment**: `<ui-tab title="…">content</ui-tab>` children.
//!   The tab holds both its header title and its panel content.
//! - **Pair**: `<ui-tab for="p1">Label</ui-tab>` +
//!   `<ui-panel id="p1">content</ui-panel>`. The tab is the header
//!   (its text is the label); the panel is linked by `for`/id.
//!
//! Group state: the parent's `selected` attribute (the outward
//! channel — modules can set it to drive the group). Header clicks
//! select; a composed `change` custom event fires with the index as
//! detail. Items added dynamically rebuild via `SlotChange`.

use dom::NodeId;
use ui::{Component, Event, Window};

/// One resolved group item: its header label and its panel node.
struct Item {
    /// Header text (the `title` attribute or the tab's text content).
    label: String,
    /// The panel element (the tab itself, or the referenced panel).
    panel: NodeId,
}

/// Parent-tag state of the group.
struct GroupParent {
    headers: NodeId,
    /// Header div nodes, index-aligned with items.
    header_nodes: Vec<NodeId>,
    panels: NodeId,
    /// Panel slot elements, index-aligned (kept stable across syncs —
    /// recreating them would churn SlotChange).
    slots: Vec<NodeId>,
    /// The panel node ids of the last build (change detection).
    items_sig: Vec<NodeId>,
}

/// One component instance. Only the parent tag has real state; item
/// tags are passive (`parent` is `None`).
pub struct Tabs {
    host: NodeId,
    parent: Option<GroupParent>,
}

impl Tabs {
    fn new_parent(host: NodeId, window: &mut Window) -> Self {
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
        let headers = doc.create_element("div");
        doc.set_attribute(headers, "role", "tablist");
        doc.set_attribute(
            headers,
            "style",
            "display: flex; border-bottom: 1px solid #bbb;",
        );
        let panels = doc.create_element("div");
        doc.append(root, headers);
        doc.append(root, panels);
        let mut tabs = Tabs {
            host,
            parent: Some(GroupParent {
                headers,
                header_nodes: Vec::new(),
                panels,
                slots: Vec::new(),
                items_sig: Vec::new(),
            }),
        };
        tabs.rebuild(window);
        tabs
    }

    fn new_item(host: NodeId) -> Self {
        Tabs { host, parent: None }
    }

    /// The group items: `<ui-tab>` children, each resolved to
    /// (label, panel) — containment (`title` attr, the tab itself) or
    /// pair (`for` attr → a `<ui-panel>` by id).
    fn items(&self, window: &mut Window) -> Vec<Item> {
        let doc = window.document();
        crate::group::tagged_children(doc.dom(), self.host, &["ui-tab"])
            .iter()
            .map(|&tab| {
                let el = doc.dom().element(tab).expect("tab element");
                if let Some(for_attr) = el.attr("for") {
                    let panel = doc.idref(tab, "for");
                    Item {
                        label: doc.text_content(tab).trim().to_string(),
                        panel: panel.unwrap_or(tab),
                    }
                    // Pair mode: the tab is the header only (hidden).
                } else {
                    let label = el
                        .attr("title")
                        .map(str::to_string)
                        .unwrap_or_else(|| doc.text_content(tab).trim().to_string());
                    Item { label, panel: tab }
                }
            })
            .collect()
    }

    fn selected(&self, window: &mut Window) -> usize {
        window
            .document()
            .dom()
            .element(self.host)
            .and_then(|el| el.attr("selected"))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    }

    /// (Re)discover the items and rebuild structure ONLY when the
    /// item set changed (headers and slots are then recreated); the
    /// selection visuals sync in place. Recreating stable nodes on
    /// every pass would churn SlotChange and detach click targets.
    fn rebuild(&mut self, window: &mut Window) {
        let items = self.items(window);
        let sig: Vec<NodeId> = items.iter().map(|i| i.panel).collect();
        if self.parent.as_ref().is_some_and(|p| p.items_sig != sig) {
            self.rebuild_structure(window, items, sig);
        }
        self.sync(window);
    }

    /// Full structural build for a new item set: assign panel slots,
    /// (re)build the header row and the panel slots.
    fn rebuild_structure(&mut self, window: &mut Window, items: Vec<Item>, sig: Vec<NodeId>) {
        let selected = self.selected(window).min(items.len().saturating_sub(1));
        let Some(parent) = &mut self.parent else {
            return;
        };
        let headers = parent.headers;
        let panels = parent.panels;
        let doc = window.document();

        // Assign each panel its slot (don't clobber author slots).
        for (i, item) in items.iter().enumerate() {
            if doc
                .dom()
                .element(item.panel)
                .and_then(|el| el.attr("slot"))
                .is_none()
            {
                doc.set_attribute(item.panel, "slot", &format!("panel-{i}"));
            }
        }

        // Header row.
        let old = doc.dom().children(headers).to_vec();
        for c in old {
            doc.dom_mut().remove_child(c);
        }
        parent.header_nodes.clear();
        for (i, item) in items.iter().enumerate() {
            let h = doc.create_element("div");
            let active = i == selected;
            doc.set_attribute(h, "role", "tab");
            doc.set_attribute(h, "aria-selected", if active { "true" } else { "false" });
            doc.set_attribute(
                h,
                "style",
                &format!(
                    "padding: 6px 12px; cursor: default; \
                     border-bottom: 2px solid {}; color: {};",
                    if active { "#06c" } else { "transparent" },
                    if active { "#06c" } else { "#333" },
                ),
            );
            doc.set_text(h, &item.label);
            doc.append(headers, h);
            parent.header_nodes.push(h);
        }

        // Panel slots (kept as stable nodes across selection syncs).
        let old = doc.dom().children(panels).to_vec();
        for c in old {
            doc.dom_mut().remove_child(c);
        }
        parent.slots.clear();
        for (i, _) in items.iter().enumerate() {
            let slot = doc.create_element("slot");
            doc.set_attribute(slot, "name", &format!("panel-{i}"));
            doc.set_attribute(
                slot,
                "style",
                if i == selected {
                    "display: block;"
                } else {
                    "display: none;"
                },
            );
            doc.append(panels, slot);
            parent.slots.push(slot);
        }
        parent.items_sig = sig;
    }

    /// Selection visuals, in place: header styles and slot display.
    fn sync(&mut self, window: &mut Window) {
        let selected = self.selected(window);
        let Some(parent) = &mut self.parent else {
            return;
        };
        let doc = window.document();
        for (i, &h) in parent.header_nodes.iter().enumerate() {
            let active = i == selected;
            doc.set_attribute(h, "aria-selected", if active { "true" } else { "false" });
            doc.set_attribute(
                h,
                "style",
                &format!(
                    "padding: 6px 12px; cursor: default;                      border-bottom: 2px solid {}; color: {};",
                    if active { "#06c" } else { "transparent" },
                    if active { "#06c" } else { "#333" },
                ),
            );
        }
        for (i, &slot) in parent.slots.iter().enumerate() {
            doc.set_attribute(
                slot,
                "style",
                if i == selected {
                    "display: block;"
                } else {
                    "display: none;"
                },
            );
        }
    }

    fn select(&mut self, window: &mut Window, index: usize) {
        if index == self.selected(window) {
            return;
        }
        window.set_attribute(self.host, "selected", &index.to_string());
        window.emit_custom(self.host, "change", Some(index.to_string()), true);
    }
}

impl Component for Tabs {
    fn observed_attributes(&self) -> &[&str] {
        &["selected"]
    }

    fn on_attribute_changed(&mut self, window: &mut Window, name: &str, _v: Option<&str>) {
        if name == "selected" && self.parent.is_some() {
            self.sync(window);
        }
    }

    fn on_event(&mut self, window: &mut Window, event: &Event) {
        let Some(parent) = &mut self.parent else {
            return;
        };
        match event {
            // A header click selects its item.
            Event::Click(d) => {
                let t = d.target.unwrap_or(self.host);
                if let Some(index) = parent.header_nodes.iter().position(|&h| h == t) {
                    self.select(window, index);
                }
            }
            // Items added/removed dynamically: rediscover.
            Event::SlotChange { .. } => {
                self.rebuild(window);
            }
            _ => {}
        }
    }

    fn on_mutation(&mut self, window: &mut Window, records: &[ui::MutationRecord]) {
        // Structural changes only (content, not our own style/slot
        // attribute writes — those would churn).
        if records.iter().any(|r| {
            matches!(
                r.kind,
                ui::MutationKind::ChildList { .. } | ui::MutationKind::CharacterData { .. }
            )
        }) {
            self.rebuild(window);
        }
    }
}

/// Register the group module: one component over the associated tags
/// (the parent `ui-tabs` and the item tags `ui-tab` / `ui-panel`).
pub fn register_tabs(window: &mut Window) {
    for tag in ["ui-tabs", "ui-tab", "ui-panel"] {
        window.register_component(tag, |host, window| {
            let tag = window
                .document()
                .dom()
                .element(host)
                .map(|el| el.tag.clone())
                .unwrap_or_default();
            match tag.as_str() {
                "ui-tabs" => Box::new(Tabs::new_parent(host, window)) as Box<dyn Component>,
                _ => Box::new(Tabs::new_item(host)),
            }
        });
    }
}
