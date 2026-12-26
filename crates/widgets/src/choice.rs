//! Set 2 — choice controls: checkbox, radio, `<select>`.

use dom::NodeId;
use ui::{Component, Event, InputData, InputKind, Window};

use crate::truthy;

/// `<input type="checkbox">`: a toggle with a `checked` attribute.
pub struct Checkbox {
    host: NodeId,
    mark: NodeId,
    box_: NodeId,
    track: NodeId,
}

impl Checkbox {
    pub(crate) fn new(host: NodeId, window: &mut Window) -> Self {
        let doc = window.document();
        if !Self::disabled(doc.dom(), host)
            && doc
                .dom()
                .element(host)
                .and_then(|el| el.attr("tabindex"))
                .is_none()
        {
            doc.set_attribute(host, "tabindex", "0");
        }
        let root = doc.dom_mut().attach_shadow(host);
        let row = doc.create_element("div");
        doc.set_default_style(row, "display: flex; gap: 6px; align-items: center;");
        let box_ = doc.create_element("div");
        doc.set_attribute(box_, "part", "control");
        let mark = doc.dom_mut().create_text("");
        doc.append(box_, mark);
        doc.append(row, box_);
        let track = doc.create_element("div");
        doc.set_attribute(track, "part", "track");
        let thumb = doc.create_element("div");
        doc.set_attribute(thumb, "part", "thumb");
        doc.set_default_style(
            thumb,
            "width:14px; height:14px; border-radius:7px; background:white;",
        );
        doc.append(track, thumb);
        doc.append(row, track);
        let label_slot = doc.create_element("slot");
        doc.append(row, label_slot);
        doc.append(root, row);
        // Capture the mount-time checked state for form reset.
        let default = doc
            .dom()
            .element(host)
            .and_then(|el| el.attr("checked"))
            .is_some_and(truthy);
        if doc
            .dom()
            .element(host)
            .and_then(|el| el.attr("data-default-checked"))
            .is_none()
        {
            doc.set_attribute(
                host,
                "data-default-checked",
                if default { "true" } else { "false" },
            );
        }
        let cb = Checkbox {
            host,
            mark,
            box_,
            track,
        };
        cb.render(window);
        cb
    }

    fn disabled(doc: &dom::Document, host: NodeId) -> bool {
        doc.element(host)
            .and_then(|el| el.attr("disabled"))
            .is_some_and(truthy)
    }

    fn checked(&self, window: &mut Window) -> bool {
        window
            .document()
            .dom()
            .element(self.host)
            .and_then(|el| el.attr("checked"))
            .is_some_and(truthy)
    }

    fn render(&self, window: &mut Window) {
        let checked = self.checked(window);
        let doc = window.document();
        let is_switch = doc
            .dom()
            .element(self.host)
            .unwrap()
            .attr("switch")
            .is_some();
        doc.dom_mut()
            .set_control_box(self.host, if is_switch { self.track } else { self.box_ });
        let box_display = if is_switch { "none" } else { "block" };
        doc.set_default_style(
            self.box_,
            &format!(
                "display:{box_display}; width:14px; height:14px; border:1px solid #888; \
                 border-radius:3px; background:white; text-align:center; \
                 line-height:14px; font-size:12px;"
            ),
        );
        doc.set_text(self.mark, if checked && !is_switch { "✓" } else { "" });
        let display = if is_switch { "flex" } else { "none" };
        let background = match (Self::disabled(doc.dom(), self.host), checked) {
            (true, _) => "#999",
            (false, true) => "#06c",
            (false, false) => "#626b76",
        };
        let alignment = if checked { "flex-end" } else { "flex-start" };
        doc.set_default_style(
            self.track,
            &format!(
                "display:{display}; box-sizing:border-box; width:34px; height:18px; \
                 padding:2px; border-radius:9px; background:{background}; \
                 align-items:center; justify-content:{alignment}; flex-shrink:0;"
            ),
        );
    }

    fn toggle(&mut self, window: &mut Window) {
        let next = !self.checked(window);
        // The attribute is the state of record; the change
        // notification routes back through on_attribute_changed.
        window.set_attribute(self.host, "checked", if next { "true" } else { "false" });
        window.dispatch(Event::Input(InputData {
            target: Some(self.host),
            kind: InputKind::Other("toggle".into()),
            data: Some(next.to_string()),
            is_composing: false,
        }));
    }
}

impl Component for Checkbox {
    fn observed_attributes(&self) -> &[&str] {
        &["checked", "disabled", "switch"]
    }

    fn on_attribute_changed(&mut self, window: &mut Window, _name: &str, _v: Option<&str>) {
        self.render(window);
    }

    fn on_event(&mut self, window: &mut Window, event: &Event) {
        if Self::disabled(window.document().dom(), self.host) {
            return;
        }
        match event {
            Event::Click(d) => {
                let hit = d.target.is_some_and(|t| {
                    crate::targets_component(window.document().dom(), self.host, t)
                });
                if hit {
                    self.toggle(window);
                }
            }
            Event::KeyDown(d) if window.active_element() == self.host && d.key == " " => {
                self.toggle(window);
            }
            _ => {}
        }
    }
}

/// `<input type="radio">`: a grouped single-choice control. Radios
/// with the same `name` uncheck each other (tree-wide v1).
pub struct Radio {
    host: NodeId,
    dot: NodeId,
}

impl Radio {
    pub(crate) fn new(host: NodeId, window: &mut Window) -> Self {
        let doc = window.document();
        if !Self::disabled(doc.dom(), host)
            && doc
                .dom()
                .element(host)
                .and_then(|el| el.attr("tabindex"))
                .is_none()
        {
            doc.set_attribute(host, "tabindex", "0");
        }
        let root = doc.dom_mut().attach_shadow(host);
        let row = doc.create_element("div");
        doc.set_default_style(row, "display: flex; gap: 6px; align-items: center;");
        let circle = doc.create_element("div");
        doc.set_attribute(circle, "part", "control");
        doc.dom_mut().set_control_box(host, circle);
        doc.set_default_style(
            circle,
            "display: block; width: 14px; height: 14px; border: 1px solid #888; \
             border-radius: 7px; background: white; text-align: center; \
             line-height: 12px; font-size: 10px;",
        );
        let dot = doc.dom_mut().create_text("");
        doc.append(circle, dot);
        doc.append(row, circle);
        let label_slot = doc.create_element("slot");
        doc.append(row, label_slot);
        doc.append(root, row);
        // Capture the mount-time checked state for form reset.
        let default = doc
            .dom()
            .element(host)
            .and_then(|el| el.attr("checked"))
            .is_some_and(truthy);
        if doc
            .dom()
            .element(host)
            .and_then(|el| el.attr("data-default-checked"))
            .is_none()
        {
            doc.set_attribute(
                host,
                "data-default-checked",
                if default { "true" } else { "false" },
            );
        }
        let mut r = Radio { host, dot };
        r.sync_dot(window);
        r
    }

    fn disabled(doc: &dom::Document, host: NodeId) -> bool {
        doc.element(host)
            .and_then(|el| el.attr("disabled"))
            .is_some_and(truthy)
    }

    fn name(&self, window: &mut Window) -> Option<String> {
        window
            .document()
            .dom()
            .element(self.host)
            .and_then(|el| el.attr("name"))
            .map(str::to_string)
    }

    fn checked(&self, window: &mut Window) -> bool {
        window
            .document()
            .dom()
            .element(self.host)
            .and_then(|el| el.attr("checked"))
            .is_some_and(truthy)
    }

    fn sync_dot(&mut self, window: &mut Window) {
        let text = if self.checked(window) { "●" } else { "" };
        let doc = window.document();
        doc.set_text(self.dot, text);
    }

    fn check(&mut self, window: &mut Window) {
        if self.checked(window) {
            return;
        }
        // Uncheck same-name siblings (tree-wide v1).
        let name = self.name(window);
        let mut others = Vec::new();
        {
            let doc = window.document().dom();
            let mut stack = vec![doc.root()];
            while let Some(n) = stack.pop() {
                if let dom::NodeKind::Element(el) = doc.kind(n) {
                    if el.tag == "input"
                        && el.attr("type") == Some("radio")
                        && el.attr("checked").is_some_and(truthy)
                        && name
                            .as_deref()
                            .is_some_and(|nm| el.attr("name") == Some(nm))
                        && n != self.host
                    {
                        others.push(n);
                    }
                }
                for &c in doc.children(n) {
                    stack.push(c);
                }
            }
        }
        for other in others {
            window.set_attribute(other, "checked", "false");
        }
        window.set_attribute(self.host, "checked", "true");
        window.dispatch(Event::Input(InputData {
            target: Some(self.host),
            kind: InputKind::Other("check".into()),
            data: None,
            is_composing: false,
        }));
    }
}

impl Component for Radio {
    fn observed_attributes(&self) -> &[&str] {
        &["checked", "disabled", "name"]
    }

    fn on_attribute_changed(&mut self, window: &mut Window, _name: &str, _v: Option<&str>) {
        self.sync_dot(window);
    }

    fn on_event(&mut self, window: &mut Window, event: &Event) {
        if Self::disabled(window.document().dom(), self.host) {
            return;
        }
        match event {
            Event::Click(d) => {
                let hit = d.target.is_some_and(|t| {
                    crate::targets_component(window.document().dom(), self.host, t)
                });
                if hit {
                    self.check(window);
                }
            }
            Event::KeyDown(d) if window.active_element() == self.host && d.key == " " => {
                self.check(window);
            }
            _ => {}
        }
    }
}

struct SelectOption {
    node: NodeId,
    value: String,
    label: String,
    selected: bool,
}

/// `<select>` with `<option>` light children: closed it shows the
/// selected option; clicking opens an absolutely-positioned popup
/// built from the current options.
pub struct Select {
    host: NodeId,
    display: NodeId,
    /// Hidden in-flow label column giving the select the intrinsic width
    /// of its longest option without painting or hit-testing it.
    sizer: NodeId,
    sizer_rows: Vec<NodeId>,
    sizer_key: Vec<(NodeId, String)>,
    /// The open popup's option rows (index-aligned with options()).
    rows: Vec<NodeId>,
    popup: Option<NodeId>,
    open: bool,
}

impl Select {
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
        // The popup positions against the host.
        doc.set_default_style(
            host,
            "position: relative; display: inline-block; color: var(--select-color, black);",
        );
        doc.set_attribute(host, "aria-expanded", "false");
        let root = doc.dom_mut().attach_shadow(host);
        let box_ = doc.create_element("div");
        doc.set_attribute(box_, "part", "control");
        doc.dom_mut().set_control_box(host, box_);
        doc.set_default_style(
            box_,
            "display: block; position: relative; min-width: 80px; border-radius: 4px; \
             border: 1px solid var(--select-border, #888); padding: var(--select-padding, 3px 8px); \
             background: var(--select-background, var(--input-background, white));",
        );
        let display = doc.create_element("span");
        doc.set_attribute(display, "part", "value");
        doc.set_default_style(display, "padding-right: 16px;");
        doc.append(box_, display);
        let arrow = doc.create_element("span");
        doc.set_attribute(arrow, "aria-hidden", "true");
        doc.set_default_style(
            arrow,
            "position: absolute; right: 8px; top: 0; bottom: 0; display: flex; align-items: center;",
        );
        doc.set_text(arrow, "▾");
        doc.append(box_, arrow);
        let sizer = doc.create_element("div");
        doc.set_attribute(sizer, "aria-hidden", "true");
        doc.set_default_style(sizer, "opacity: 0; height: 0; overflow: hidden;");
        doc.append(box_, sizer);
        doc.append(root, box_);
        let mut sel = Select {
            host,
            display,
            sizer,
            sizer_rows: Vec::new(),
            sizer_key: Vec::new(),
            rows: Vec::new(),
            popup: None,
            open: false,
        };
        // Initial value: the selected (or first) option's value.
        let options = sel.options(window);
        let default_index = Self::selected_index(&options);
        let initial = default_index
            .map(|i| options[i].value.as_str())
            .unwrap_or_default();
        window.document().set_attribute(host, "value", initial);
        // Capture the mount-time selection for form reset.
        if window
            .document()
            .dom()
            .element(host)
            .and_then(|el| el.attr("data-default-index"))
            .is_none()
        {
            if let Some(i) = default_index {
                window
                    .document()
                    .set_attribute(host, "data-default-index", &i.to_string());
            }
        }
        sel.sync_sizer(window, &options);
        sel.sync_display(window, default_index.map(|i| &options[i]));
        sel
    }

    fn options(&self, window: &mut Window) -> Vec<SelectOption> {
        let dom = window.document().dom();
        dom.children(self.host)
            .iter()
            .filter_map(|&node| {
                let el = dom.element(node)?;
                if el.tag != "option" {
                    return None;
                }
                let text = dom.text_content(node);
                let value = el.attr("value").unwrap_or(&text).to_owned();
                let label = el
                    .attr("label")
                    .unwrap_or(if text.is_empty() { &value } else { &text })
                    .to_owned();
                let selected = el.attr("selected").is_some_and(truthy);
                Some(SelectOption {
                    node,
                    value,
                    label,
                    selected,
                })
            })
            .collect()
    }

    fn selected_index(options: &[SelectOption]) -> Option<usize> {
        options
            .iter()
            .position(|option| option.selected)
            .or_else(|| (!options.is_empty()).then_some(0))
    }

    fn sync_display(&self, window: &mut Window, option: Option<&SelectOption>) {
        let text = option.map(|o| o.label.as_str()).unwrap_or_default();
        window.document().set_text(self.display, text);
    }

    fn sync_sizer(&mut self, window: &mut Window, options: &[SelectOption]) {
        let key: Vec<(NodeId, String)> = options
            .iter()
            .map(|o| (o.node, o.label.clone()))
            .collect();
        if key == self.sizer_key {
            return;
        }
        let doc = window.document();
        for &row in &self.sizer_rows {
            doc.dom_mut().set_option_source(row, None);
            doc.dom_mut().remove_child(row);
        }
        self.sizer_rows.clear();
        for option in options {
            let row = doc.create_element("div");
            doc.dom_mut().set_option_source(row, Some(option.node));
            doc.set_default_style(row, "padding-right: 16px;");
            let text = doc.dom_mut().create_text(option.label.clone());
            doc.append(row, text);
            doc.append(self.sizer, row);
            self.sizer_rows.push(row);
        }
        self.sizer_key = key;
    }

    fn open_popup(&mut self, window: &mut Window) {
        if self.open {
            return;
        }
        self.open = true;
        let options = self.options(window);
        let selected = Self::selected_index(&options);
        let popup = window.document().create_element("div");

        let doc = window.document();
        doc.set_attribute(self.host, "aria-expanded", "true");
        doc.set_attribute(popup, "part", "popup");
        doc.set_attribute(popup, "role", "listbox");
        doc.set_default_style(
            popup,
            "position: absolute; top: 100%; left: 0; min-width: 100%; box-sizing: border-box; z-index: 1000; \
             background: var(--popup-background, var(--select-background, white)); \
             color: var(--popup-color); \
             border: 1px solid var(--popup-border-color, var(--select-border, #888)); \
             border-radius: var(--popup-radius, 4px); \
             box-shadow: var(--popup-shadow, 0 2px 6px rgba(0,0,0,0.2));",
        );
        self.rows.clear();
        for (index, option) in options.iter().enumerate() {
            let row = doc.create_element("div");
            doc.dom_mut().set_option_source(row, Some(option.node));
            let active = selected == Some(index);
            doc.set_attribute(
                row,
                "part",
                if active { "option selected" } else { "option" },
            );
            doc.set_attribute(row, "role", "option");
            doc.set_attribute(row, "aria-selected", if active { "true" } else { "false" });
            doc.set_default_style(
                row,
                if active {
                    "padding: var(--select-padding, 3px 8px); color: var(--popup-selected-color); \
                     background: var(--popup-selected-background, var(--select-selected-background, var(--popup-item-background, rgba(80, 140, 240, 0.22))));"
                } else {
                    "padding: var(--select-padding, 3px 8px); background: var(--popup-item-background, transparent);"
                },
            );
            let t = doc.dom_mut().create_text(option.label.clone());
            doc.append(row, t);
            doc.append(popup, row);
            self.rows.push(row);
        }
        let root = doc.dom().shadow_root(self.host).unwrap();
        doc.append(root, popup);
        doc.set_popup(self.host, popup, true);
        self.popup = Some(popup);
    }

    fn close_popup(&mut self, window: &mut Window) {
        if !self.open {
            return;
        }
        self.open = false;
        window.set_attribute(self.host, "aria-expanded", "false");
        if let Some(popup) = self.popup.take() {
            let doc = window.document();
            doc.set_popup(self.host, popup, false);
            for &row in &self.rows {
                doc.dom_mut().set_option_source(row, None);
            }
            if let Some(parent) = doc.dom().parent(popup) {
                doc.dom_mut().remove_child(popup);
                let _ = parent;
            }
        }
        self.rows.clear();
    }

    fn mark_selected(window: &mut Window, options: &[SelectOption], index: usize) {
        for (i, option) in options.iter().enumerate() {
            window.set_attribute(
                option.node,
                "selected",
                if i == index { "true" } else { "false" },
            );
        }
    }

    fn choose(&mut self, window: &mut Window, index: usize) {
        let options = self.options(window);
        let Some(option) = options.get(index) else {
            return;
        };
        Self::mark_selected(window, &options, index);
        window.set_attribute(self.host, "value", &option.value);
        self.sync_display(window, Some(option));
        self.close_popup(window);
        window.dispatch(Event::Input(InputData {
            target: Some(self.host),
            kind: InputKind::Other("select".into()),
            data: Some(option.value.clone()),
            is_composing: false,
        }));
    }
}

impl Component for Select {
    fn observed_attributes(&self) -> &[&str] {
        &["value"]
    }

    fn on_attribute_changed(&mut self, window: &mut Window, _name: &str, value: Option<&str>) {
        let options = self.options(window);
        let selected = Self::selected_index(&options);
        let mut index = selected;
        if let Some(value) = value
            && !selected.is_some_and(|i| options[i].value == value)
            && let Some(matching) = options.iter().position(|o| o.value == value)
        {
            Self::mark_selected(window, &options, matching);
            self.close_popup(window);
            index = Some(matching);
        }
        self.sync_sizer(window, &options);
        self.sync_display(window, index.map(|i| &options[i]));
    }

    fn on_mutation(&mut self, window: &mut Window, _records: &[ui::MutationRecord]) {
        let options = self.options(window);
        self.sync_sizer(window, &options);
    }

    fn on_event(&mut self, window: &mut Window, event: &Event) {
        match event {
            Event::Blur(d) if d.target == self.host => self.close_popup(window),
            Event::Click(d) => {
                // A click on a popup row (an internal target) chooses
                // the option — checked before the chrome toggle, since
                // the rows live in the same shadow tree.
                if let Some(pos) = d
                    .target
                    .and_then(|t| self.rows.iter().position(|&r| r == t))
                {
                    self.choose(window, pos);
                    return;
                }
                // A click anywhere on the select — the host or its
                // shadow chrome — toggles the popup.
                let on_select = d.target.is_some_and(|t| {
                    crate::targets_component(window.document().dom(), self.host, t)
                });
                if on_select {
                    if self.open {
                        self.close_popup(window);
                    } else {
                        self.open_popup(window);
                    }
                }
            }
            Event::KeyDown(d) => {
                if window.active_element() != self.host {
                    return;
                }
                match d.key.as_str() {
                    "Escape" => self.close_popup(window),
                    "Enter" | " " => {
                        if self.open {
                            self.close_popup(window);
                        } else {
                            self.open_popup(window);
                        }
                    }
                    "ArrowDown" | "ArrowUp" if !self.open => {
                        let options = self.options(window);
                        let n = options.len();
                        if n > 0 {
                            let cur = Self::selected_index(&options).unwrap_or(0);
                            let delta = if d.key == "ArrowDown" { 1 } else { n - 1 };
                            self.choose(window, (cur + delta) % n);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

/// Register the `<select>` component on the window.
pub fn register_select(window: &mut Window) {
    window.register_component("select", |host, window| Box::new(Select::new(host, window)));
}
