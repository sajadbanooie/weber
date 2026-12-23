//! Compile and run the same application and composition probes on each backend.
use std::{cell::Cell, rc::Rc};
use ui::{Event, NodeId, Window, layout::LayoutBox, style::Color};

#[path = "../src/entry.rs"]
mod entry;

macro_rules! backend {
    ($name:ident) => {
        mod $name {
            include!(concat!(
                env!("OUT_DIR"),
                "/",
                stringify!($name),
                "/ui_card.rs"
            ));
            include!(concat!(
                env!("OUT_DIR"),
                "/",
                stringify!($name),
                "/x_probe.rs"
            ));
            include!(concat!(
                env!("OUT_DIR"),
                "/",
                stringify!($name),
                "/x_parent.rs"
            ));

            #[test]
            fn cards() {
                super::cards(ui_card::register);
            }
            #[test]
            fn projection() {
                super::projection(x_probe::register);
            }
            #[test]
            fn props() {
                super::props(x_probe::register, x_parent::register);
            }
        }
    };
}

backend!(engine);
backend!(code);
backend!(macros);

fn click(window: &mut Window, target: NodeId) {
    window.dispatch(Event::Click(ui::MouseData {
        target: Some(target),
        x: 0.,
        y: 0.,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
}

fn shadow_children(window: &mut Window, host: NodeId) -> Vec<NodeId> {
    let dom = window.document().dom();
    dom.children(dom.shadow_root(host).unwrap()).to_vec()
}

fn find(layout: &LayoutBox, node: NodeId) -> Option<&LayoutBox> {
    if layout.node == Some(node) {
        return Some(layout);
    }
    layout.children.iter().find_map(|child| find(child, node))
}

fn has_text(layout: &LayoutBox, text: &str) -> bool {
    layout
        .text
        .as_ref()
        .is_some_and(|run| run.content.contains(text))
        || layout.children.iter().any(|child| has_text(child, text))
}

fn cards(register: fn(&mut Window)) {
    let mut window = Window::from_html(include_str!("../page.html"));
    widgets::register_all(&mut window);
    register(&mut window);
    entry::main(&mut window);
    window.pump();
    let settings = window.document().by_id("settings").unwrap();
    let status = window.document().by_id("status").unwrap();
    let save = window.document().by_id("save").unwrap();
    let message = window.document().by_id("message").unwrap();
    let first = shadow_children(&mut window, settings)[0];
    let second = shadow_children(&mut window, status)[0];
    let header = window.document().dom().children(first)[0];
    let layout = window.document().layout_tree((800., 600.));
    let section = find(layout, first).unwrap();
    assert_eq!(section.background, Color::rgb(241, 245, 255));
    assert_eq!(
        find(layout, second).unwrap().background,
        Color::rgb(255, 255, 255)
    );
    assert_eq!(find(layout, header).unwrap().x - section.x, 13.);
    assert_eq!(
        find(layout, message).unwrap().x - find(layout, second).unwrap().x,
        16.
    );
    assert!(has_text(section, "Settings"));
    assert!(!has_text(section, "Notice"));
    assert!(has_text(find(layout, second).unwrap(), "Notice"));
    let button = find(layout, save).unwrap();
    assert!((section.x + section.width - button.x - button.width - 13.).abs() < 1.);
    let point = (button.x + 3., button.y + 3.);
    let target = window.hit_test(point).expect("hit the save button");
    click(&mut window, target);
    assert_eq!(window.document().text_content(message), "Changes saved.");

    // A card inside the private template is outside the document's
    // selector scope, even when it carries the same class as the outer card.
    let nested = window.document().create_element("ui-card");
    window.set_attribute(nested, "class", "settings");
    window.document().append(first, nested);
    window.pump();
    let inner = shadow_children(&mut window, nested)[0];
    let inner_header = window.document().dom().children(inner)[0];
    let layout = window.document().layout_tree((800., 600.));
    let inner_box = find(layout, inner).unwrap();
    // The theme inherits, while the outer instance's variant stays local.
    assert_eq!(inner_box.background, Color::rgb(241, 245, 255));
    assert_eq!(find(layout, inner_header).unwrap().x - inner_box.x, 12.);

    window.remove_attribute(settings, "class");
    window.remove_attribute(settings, "variant");
    let layout = window.document().layout_tree((800., 600.));
    assert_eq!(
        find(layout, inner).unwrap().background,
        Color::rgb(255, 255, 255)
    );
    assert_eq!(
        find(layout, header).unwrap().x - find(layout, first).unwrap().x,
        8.
    );
}

fn projection(register: fn(&mut Window)) {
    let mut window = Window::from_html(r#"<x-probe><input slot="move" id="live"></x-probe>"#);
    widgets::register_all(&mut window);
    register(&mut window);
    window.pump();
    let host = window.document().query_selector("x-probe").unwrap();
    let live = window.document().by_id("live").unwrap();
    let slots = shadow_children(&mut window, host);
    assert_eq!(window.document().dom().assigned_nodes(slots[1]), [live]);
    assert!(window.document().dom().assigned_nodes(slots[2]).is_empty());
    let layout = window.document().layout_tree((800., 600.));
    assert_eq!(
        find(layout, slots[0]).unwrap().background,
        Color::rgb(0, 0, 255)
    );
    assert!(!has_text(layout, "First"));
    assert!(has_text(layout, "Second"));
    assert!(has_text(layout, "Empty"));
    let clicks = Rc::new(Cell::new(0));
    let count = clicks.clone();
    window.add_event_listener(live, move |_, event| {
        if matches!(event.event, Event::Click(_)) {
            count.set(count.get() + 1);
        }
    });
    assert!(window.focus(live));
    for key in ["e", "d", "i", "t"] {
        window.dispatch(Event::KeyDown(ui::KeyData {
            target: Some(window.active_element()),
            key: key.into(),
            code: String::new(),
            location: ui::KeyLocation::Standard,
            modifiers: ui::Modifiers::NONE,
            repeat: false,
        }));
        window.pump();
    }
    let caret = window.document().caret().unwrap().0;
    window.remove_attribute(live, "slot");
    window.pump();
    assert_eq!(window.active_element(), live);
    let doc = window.document();
    assert_eq!(doc.by_id("live"), Some(live));
    assert_eq!(doc.caret().unwrap().0, caret);
    assert_eq!(doc.dom().assigned_nodes(slots[3]), [live]);
    assert_eq!(doc.dom().element(live).unwrap().attr("value"), Some("edit"));
    let layout = doc.layout_tree((800., 600.));
    assert!(has_text(layout, "First"));
    assert!(!has_text(layout, "Empty"));
    assert!(find(layout, live).is_some());
    click(&mut window, live);
    assert_eq!(clicks.get(), 1);
}

fn props(register: fn(&mut Window), parent: fn(&mut Window)) {
    let mut window = Window::from_html(
        r#"<x-probe max-items="12" label="" enabled="false"></x-probe><x-parent></x-parent>"#,
    );
    register(&mut window);
    parent(&mut window);
    window.pump();
    let host = window.document().query_selector("x-probe").unwrap();
    let output = shadow_children(&mut window, host)[0];
    assert_eq!(window.document().text_content(output), ":12:true:0");
    click(&mut window, output);
    window.set_attribute(host, "label", "local");
    window.set_attribute(host, "max-items", "256");
    assert_eq!(window.document().text_content(output), "local:7:true:1");
    window.set_attribute(host, "max-items", "5");
    window.set_attribute(host, "max-items", "invalid");
    window.remove_attribute(host, "label");
    window.remove_attribute(host, "enabled");
    assert_eq!(window.document().text_content(output), "default:7:false:1");
    let text = window.document().dom().children(output)[0];
    window.document().set_text(text, "unchanged");
    window.set_attribute(host, "max-items", "007");
    assert_eq!(window.document().text_content(output), "unchanged");
    window.set_attribute(host, "max-items", "9");
    window.remove_attribute(host, "max-items");
    assert_eq!(window.document().text_content(output), "default:7:false:1");

    let parent = window.document().query_selector("x-parent").unwrap();
    let children = shadow_children(&mut window, parent);
    let nested = shadow_children(&mut window, children[1])[0];
    assert_eq!(window.document().text_content(nested), "default:7:false:0");
    click(&mut window, children[0]);
    assert_eq!(window.document().text_content(nested), "default:7:true:0");
    click(&mut window, children[0]);
    assert_eq!(window.document().text_content(nested), "default:7:false:0");
    assert!(
        window
            .document()
            .dom()
            .element(children[1])
            .unwrap()
            .attr("enabled")
            .is_none()
    );
}
