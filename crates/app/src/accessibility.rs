//! Translate the rendered document into the desktop accessibility tree.

use std::collections::HashMap;

use accesskit::{
    Action, Node, NodeId, Orientation, Rect, Role, Toggled, TreeId, TreeInfo, TreeUpdate,
};
use ui::{Document, NodeId as DomId, Window, layout::LayoutBox};

fn id(node: DomId) -> NodeId {
    NodeId(u64::from(node.0))
}

pub(crate) fn snapshot(window: &mut Window, title: &str, scale: f64) -> TreeUpdate {
    let focus = id(window.active_element());
    let viewport = window.viewport();
    let document = window.document();
    let mut bounds = HashMap::new();
    collect_bounds(document.layout_tree(viewport), &mut bounds, scale);

    let root = document.root();
    let mut nodes = Vec::new();
    let mut window_node = Node::new(Role::Window);
    window_node.set_label(title);
    window_node.set_children(children(document, root, &bounds, &mut nodes));
    nodes.push((id(root), window_node));

    let mut tree = TreeInfo::new(id(root));
    tree.toolkit_name = Some("Weber".into());
    TreeUpdate {
        focus: if nodes.iter().any(|(node, _)| *node == focus) {
            focus
        } else {
            id(root)
        },
        tree: Some(tree),
        tree_id: TreeId::ROOT,
        nodes,
    }
}

fn collect_bounds(layout: &LayoutBox, bounds: &mut HashMap<DomId, Rect>, scale: f64) {
    if let Some(node) = layout
        .node
        .or_else(|| layout.text.as_ref().map(|text| text.node))
    {
        let rect = Rect::new(
            f64::from(layout.x) * scale,
            f64::from(layout.y) * scale,
            f64::from(layout.x + layout.width) * scale,
            f64::from(layout.y + layout.height) * scale,
        );
        bounds
            .entry(node)
            .and_modify(|previous| *previous = previous.union(rect))
            .or_insert(rect);
    }
    for child in &layout.children {
        collect_bounds(child, bounds, scale);
    }
}

fn children(
    document: &Document,
    parent: DomId,
    bounds: &HashMap<DomId, Rect>,
    nodes: &mut Vec<(NodeId, Node)>,
) -> Vec<NodeId> {
    let dom = document.dom();
    let assigned = if dom
        .element(parent)
        .is_some_and(|element| element.tag == "slot")
    {
        let host = dom.containing_component_host(parent);
        dom.assigned_nodes(parent)
            .into_iter()
            .filter(|&node| host.is_some_and(|host| dom.assigned_slot(host, node) == Some(parent)))
            .collect()
    } else {
        Vec::new()
    };
    let source = dom.shadow_root(parent).unwrap_or(parent);
    let child_ids = if assigned.is_empty() {
        dom.children(source)
    } else {
        &assigned
    };
    child_ids
        .iter()
        .filter_map(|&node| {
            let rect = bounds.get(&node).copied();
            if let Some(text) = dom.text(node) {
                let rect = rect?;
                if !text.trim().is_empty() {
                    let mut leaf = Node::new(Role::Label);
                    leaf.set_value(text.trim());
                    leaf.set_bounds(rect);
                    nodes.push((id(node), leaf));
                    return Some(id(node));
                }
                return None;
            }
            let element = dom.element(node)?;
            let attr = |name| element.attr(name);
            if dom.is_inert(node) || attr("aria-hidden") == Some("true") || attr("hidden").is_some()
            {
                return None;
            }
            let input_type = attr("type").unwrap_or("").to_ascii_lowercase();
            let role = match (attr("role"), element.tag.as_str(), input_type.as_str()) {
                (Some("tab"), _, _) => Role::Tab,
                (Some("tablist"), _, _) => Role::TabList,
                (Some("listbox"), _, _) => Role::ListBox,
                (Some("option"), _, _) => Role::ListBoxOption,
                (Some("separator"), _, _) if attr("aria-valuenow").is_some() => Role::Splitter,
                (Some("button"), _, _)
                | (_, "button", _)
                | (_, "input", "submit" | "reset" | "button" | "image") => Role::Button,
                (_, "input", "checkbox") if attr("switch").is_some() => Role::Switch,
                (_, "input", "checkbox") => Role::CheckBox,
                (_, "input", "radio") => Role::RadioButton,
                (_, "input", "search") => Role::SearchInput,
                (_, "input", "email") => Role::EmailInput,
                (_, "input", "tel") => Role::PhoneNumberInput,
                (_, "input", "url") => Role::UrlInput,
                (_, "input", "number") => Role::NumberInput,
                (_, "input", "week") => Role::WeekInput,
                (_, "input", "month") => Role::MonthInput,
                (_, "input", "date") => Role::DateInput,
                (_, "input", "datetime-local") => Role::DateTimeInput,
                (_, "input", "time") => Role::TimeInput,
                (_, "input", "file") => Role::Button,
                (_, "input", "range") => Role::Slider,
                (_, "input", "color") => Role::ColorWell,
                (_, "input", "password") => Role::PasswordInput,
                (_, "input", "hidden") => return None,
                (_, "input", _) => Role::TextInput,
                (_, "textarea", _) => Role::MultilineTextInput,
                (_, "select", _) => Role::ComboBox,
                (_, "a", _) if attr("href").is_some() => Role::Link,
                (_, "summary", _) => Role::DisclosureTriangle,
                (_, "dialog", _) => Role::Dialog,
                (_, "details", _) => Role::Details,
                (_, "fieldset", _) => Role::Group,
                (_, "img", _) => Role::Image,
                (_, "h1" | "h2" | "h3" | "h4" | "h5" | "h6", _) => Role::Heading,
                _ => Role::GenericContainer,
            };
            let mut semantic = Node::new(role);
            if role == Role::Dialog && attr("aria-modal") == Some("true") {
                semantic.set_modal();
            }
            if let Some(rect) = rect {
                semantic.set_bounds(rect);
            }
            let clickable = matches!(
                role,
                Role::Button
                    | Role::DateInput
                    | Role::ColorWell
                    | Role::CheckBox
                    | Role::Switch
                    | Role::RadioButton
                    | Role::ComboBox
                    | Role::Link
                    | Role::DisclosureTriangle
                    | Role::Tab
                    | Role::ListBoxOption
            );
            let leaf = clickable && role != Role::ComboBox
                || is_editor(role)
                || matches!(role, Role::Image | Role::Slider | Role::Splitter);
            if leaf && rect.is_none() {
                return None;
            }
            if !leaf {
                let descendants = children(document, node, bounds, nodes);
                if rect.is_none() && descendants.is_empty() {
                    return None;
                }
                semantic.set_children(descendants);
            }

            let name = accessible_name(document, node, role, input_type.as_str());
            if !name.is_empty() {
                semantic.set_label(name);
            }
            if attr("disabled").is_some() || attr("aria-disabled") == Some("true") {
                semantic.set_disabled();
            } else {
                if ui::is_focusable(dom, node) {
                    semantic.add_action(Action::Focus);
                }
                if clickable {
                    semantic.add_action(Action::Click);
                }
            }
            if attr("readonly").is_some() {
                semantic.set_read_only();
            }
            if (is_editor(role) && role != Role::PasswordInput) || role == Role::ComboBox {
                semantic.set_value(attr("value").unwrap_or(""));
            }
            if matches!(role, Role::Slider | Role::NumberInput) {
                let numeric = |name| {
                    attr(name)
                        .and_then(|s| s.parse::<f64>().ok())
                        .filter(|n| n.is_finite())
                };
                if let Some(value) = numeric("value") {
                    semantic.set_numeric_value(value);
                }
                let slider = role == Role::Slider;
                if let Some(min) = numeric("min").or(slider.then_some(0.)) {
                    semantic.set_min_numeric_value(min);
                }
                if let Some(max) = numeric("max").or(slider.then_some(100.)) {
                    semantic.set_max_numeric_value(max);
                }
            }
            if role == Role::Splitter {
                for (name, setter) in [
                    (
                        "aria-valuenow",
                        Node::set_numeric_value as fn(&mut Node, f64),
                    ),
                    ("aria-valuemin", Node::set_min_numeric_value),
                    ("aria-valuemax", Node::set_max_numeric_value),
                ] {
                    if let Some(value) = attr(name)
                        .and_then(|s| s.parse::<f64>().ok())
                        .filter(|n| n.is_finite())
                    {
                        setter(&mut semantic, value);
                    }
                }
                semantic.set_orientation(if attr("aria-orientation") == Some("vertical") {
                    Orientation::Vertical
                } else {
                    Orientation::Horizontal
                });
                if let Some(controls) = attr("aria-controls") {
                    for target in controls
                        .split_whitespace()
                        .filter_map(|name| document.by_id(name))
                    {
                        if bounds.contains_key(&target) {
                            semantic.push_controlled(id(target));
                        }
                    }
                }
            }
            if matches!(role, Role::CheckBox | Role::RadioButton | Role::Switch) {
                let checked = attr("checked").is_some_and(|value| {
                    value != "false" && (role == Role::Switch || value != "0")
                });
                semantic.set_toggled(if checked {
                    Toggled::True
                } else {
                    Toggled::False
                });
            }
            if role == Role::DisclosureTriangle {
                semantic.set_expanded(
                    dom.parent(node)
                        .and_then(|parent| dom.element(parent))
                        .is_some_and(|parent| {
                            parent.attr("open").is_some_and(|value| value != "false")
                        }),
                );
            } else if let Some(expanded) = attr("aria-expanded") {
                semantic.set_expanded(expanded == "true");
            }
            if let Some(selected) = attr("aria-selected") {
                semantic.set_selected(selected == "true");
            }
            if role == Role::Dialog && attr("modal") == Some("true") {
                semantic.set_modal();
            }
            if role == Role::Heading
                && let Ok(level) = element.tag[1..].parse()
            {
                semantic.set_level(level);
            }
            nodes.push((id(node), semantic));
            Some(id(node))
        })
        .collect()
}

fn is_editor(role: Role) -> bool {
    matches!(
        role,
        Role::TextInput
            | Role::MultilineTextInput
            | Role::PasswordInput
            | Role::SearchInput
            | Role::EmailInput
            | Role::PhoneNumberInput
            | Role::UrlInput
            | Role::NumberInput
            | Role::WeekInput
            | Role::MonthInput
            | Role::DateInput
            | Role::DateTimeInput
            | Role::TimeInput
            | Role::ColorWell
    )
}

fn accessible_name(document: &Document, node: DomId, role: Role, input_type: &str) -> String {
    let dom = document.dom();
    let element = dom.element(node).expect("element");
    if let Some(references) = element.attr("aria-labelledby") {
        let name = references
            .split_whitespace()
            .filter_map(|id| document.by_id(id))
            .map(|target| document.text_content(target))
            .collect::<Vec<_>>()
            .join(" ");
        if !name.trim().is_empty() {
            return name;
        }
    }
    if let Some(label) = element.attr("aria-label") {
        return label.into();
    }
    if is_editor(role)
        || input_type == "file"
        || matches!(
            role,
            Role::Slider | Role::ComboBox | Role::CheckBox | Role::RadioButton | Role::Switch
        )
    {
        let labels = document.query_selector_all("label");
        let explicit = labels
            .iter()
            .find(|&&label| {
                let target = dom.element(label).and_then(|label| label.attr("for"));
                target.is_some() && target == element.attr("id")
            })
            .copied();
        let implicit =
            std::iter::successors(dom.parent(node), |&parent| dom.parent(parent)).find(|parent| {
                labels.contains(parent)
                    && dom
                        .element(*parent)
                        .is_some_and(|label| label.attr("for").is_none())
            });
        if let Some(label) = explicit.or(implicit) {
            return document.text_content(label).trim().into();
        }
    }
    let label = match role {
        Role::Image => element.attr("alt").unwrap_or(""),
        _ if is_editor(role) => element.attr("placeholder").unwrap_or(""),
        Role::Button if element.tag == "input" && input_type == "file" => "Choose file",
        Role::Button if element.tag == "input" && input_type == "image" => element
            .attr("alt")
            .or_else(|| element.attr("value"))
            .unwrap_or(""),
        Role::Button if element.tag == "input" => element.attr("value").unwrap_or(""),
        Role::Button | Role::Link | Role::DisclosureTriangle | Role::Tab | Role::ListBoxOption => {
            return document.text_content(node).trim().into();
        }
        _ => element.attr("title").unwrap_or(""),
    };
    label.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_exposes_controls_without_leaking_passwords_or_hidden_content() {
        let mut window = Window::from_html(
            r#"
            <label for="editor">Notes</label><textarea id="editor" value="draft"></textarea>
            <input id="checked" type="checkbox" checked aria-label="Published">
            <input id="slider" type="range" value="42">
            <input id="secret" type="password" value="secret">
            <button id="submit" disabled>Save</button>
            <button id="hidden" style="display: none">Hidden</button>
        "#,
        );
        let element = |window: &mut Window, name| window.document().by_id(name).unwrap();
        let editor = element(&mut window, "editor");
        let checkbox = element(&mut window, "checked");
        let slider = element(&mut window, "slider");
        let password = element(&mut window, "secret");
        let submit = element(&mut window, "submit");
        let hidden = element(&mut window, "hidden");
        window.focus(editor);
        window.pump();

        let tree = snapshot(&mut window, "Weber test", 1.0);
        let node = |dom| {
            tree.nodes
                .iter()
                .find(|(node, _)| *node == id(dom))
                .map(|(_, node)| node)
        };
        assert_eq!(tree.focus, id(editor));
        let editor = node(editor).unwrap();
        assert_eq!(editor.role(), Role::MultilineTextInput);
        assert_eq!(editor.label(), Some("Notes"));
        assert_eq!(editor.value(), Some("draft"));
        assert!(editor.supports_action(Action::Focus));
        assert_eq!(node(checkbox).unwrap().toggled(), Some(Toggled::True));
        assert_eq!(node(slider).unwrap().role(), Role::Slider);
        assert_eq!(node(slider).unwrap().numeric_value(), Some(42.0));
        assert_eq!(node(password).unwrap().role(), Role::PasswordInput);
        assert_eq!(node(password).unwrap().value(), None);
        assert!(node(submit).unwrap().is_disabled());
        assert!(!node(submit).unwrap().supports_action(Action::Click));
        assert!(node(hidden).is_none());
    }
}
