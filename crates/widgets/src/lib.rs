//! Framework-shipped components, grouped by widget set.
//!
//! Widgets are ordinary `Component`s: value/state lives in the host's
//! attributes (the DOM is inspectable), rendering happens in a shadow
//! tree, and behavior arrives as events. Apps can copy this pattern
//! for their own widgets.
//!
//! The grouping follows the widget-suite roadmap in
//! `docs/spec-coverage.md`:
//!
//! - Set 1, basic controls — `button`: `<button>`.
//! - Set 2, choice controls — `choice`: checkbox, radio, `<select>`.
//! - Set 3, text editing — `text`: `<input>` text field, `<textarea>`.
//!   (`<input>` dispatch to checkbox/radio lives here too — they are
//!   the same element.)
//! - Set 4, navigation — `nav`: `<a href>`.
//! - Set 5, disclosure/overlays — `disclosure`: `<details>`, `<dialog>`,
//!   `<fieldset>`/`<legend>`.
//! - Groups — `tabs`: `<ui-tabs>`/`<ui-tab>`/`<ui-panel>` (containment
//!   and pair association, see `group`).
//!
//! ## Public styling and composition
//!
//! | Widget | Parts | Slots or theme variables |
//! |---|---|---|
//! | Button | — | Default slot, with `value` as fallback |
//! | Checkbox, radio | `control` | — |
//! | Switch | `track`, `thumb` | — |
//! | Range | `track`, `fill`, `thumb` | — |
//! | File input | `field` | — |
//! | Text input, textarea | `field`, `value` | `--input-background`, `--input-border-color`, `--input-focus-border-color`, `--input-text-color`, `--input-placeholder-color`, `--input-caret-color` |
//! | Select | `control`, `value`, `popup`, `option`, `selected` | `--select-background`, `--select-color`, `--select-border`, `--select-padding`, `--select-selected-background` |
//! | Details | — | `summary` and default |
//! | Fieldset | `field`, `legend` | `legend` and default |
//! | Tabs | `tablist`, `tab` | Panels are assigned by the widget |
//! | Splitter | `divider` | `primary`, `secondary` |
//!
//! Select menus and picker dialogs share `--popup-background`, `--popup-color`,
//! `--popup-border-color`, `--popup-radius`, `--popup-shadow`,
//! `--popup-item-background`, `--popup-selected-background` and
//! `--popup-selected-color`. Set shared values on `:root` to reach dialogs
//! mounted under the document body. Published names are compatibility commitments.

mod button;
mod choice;
mod controls;
mod disclosure;
mod group;
mod input_types;
mod nav;
mod picker;
mod splitter;
mod tabs;
mod text;

pub use button::{Button, register_button};
pub use choice::{Checkbox, Radio, Select, register_select};
pub use controls::set_file_name;
pub use disclosure::{
    Details, Dialog, Fieldset, register_details, register_dialog, register_fieldset,
};
pub use nav::{Link, register_link};
pub use splitter::{Splitter, register_splitter};
pub use tabs::{Tabs, register_tabs};
pub use text::{Input, Textarea, register_input, register_textarea};

use dom::NodeId;

/// Register every shipped widget on the window.
pub fn register_all(window: &mut ui::Window) {
    register_button(window);
    register_input(window);
    register_select(window);
    register_textarea(window);
    register_link(window);
    register_details(window);
    register_dialog(window);
    register_tabs(window);
    register_fieldset(window);
    register_splitter(window);
}

/// Boolean-attribute truthiness: present and not literally "false".
pub(crate) fn truthy(v: &str) -> bool {
    v != "false"
}

/// `node` is `ancestor` itself or descends from it (light DOM).
pub(crate) fn is_within(doc: &dom::Document, ancestor: NodeId, node: NodeId) -> bool {
    let mut cur = Some(node);
    while let Some(n) = cur {
        if n == ancestor {
            return true;
        }
        cur = doc.parent(n);
    }
    false
}

/// Is the event target "on" this component, for activation: the host
/// itself, a light-DOM descendant (for unshadowed components), or a
/// node inside the host's shadow tree. Hit-testing hands the component
/// the TRUE internal target for clicks inside its shadow tree (the
/// engine's design: the innermost component sees the real target), so
/// comparing against the host alone misses real clicks.
pub(crate) fn targets_component(doc: &dom::Document, host: NodeId, target: NodeId) -> bool {
    target == host
        || is_within(doc, host, target)
        || ui::style::scope_of(doc, target) == doc.shadow_root(host)
}

/// Find a node's layout box (cloned) in the tree.
pub(crate) fn find_box(lb: &ui::layout::LayoutBox, node: NodeId) -> Option<ui::layout::LayoutBox> {
    if lb.node == Some(node) {
        return Some(lb.clone());
    }
    lb.children.iter().find_map(|c| find_box(c, node))
}

/// Find the box holding a text node's run boxes: the (anonymous)
/// inline-flow container whose children are the runs. An empty line's
/// text node has no runs — callers fall back to an ancestor's box.
pub(crate) fn find_flow_box(
    lb: &ui::layout::LayoutBox,
    node: NodeId,
) -> Option<ui::layout::LayoutBox> {
    if lb
        .children
        .iter()
        .any(|c| c.node == Some(node) && c.text.is_some())
    {
        return Some(lb.clone());
    }
    lb.children.iter().find_map(|c| find_flow_box(c, node))
}
