//! The `<input>` component: typing, caret movement, value attribute
//! as state, BeforeInput/Input events, placeholder rendering.

use std::cell::RefCell;
use std::rc::Rc;

use ui::{Event, InputKind, Window};
use widgets::register_input;

/// A window with the input component registered and one `<input>`.
fn fixture(attr: &str) -> (Window, ui::dom::NodeId) {
    let mut window = Window::from_html(&format!(r#"<input id="field" {attr}>"#));
    register_input(&mut window);
    window.pump();
    let host = window.document().query_selector("input").unwrap();
    (window, host)
}

/// The painted caret's char offset (the document machinery paints
/// the caret; it is not a character in the field's text).
fn caret_offset(window: &mut Window) -> Option<usize> {
    window.document().caret().map(|(p, _)| p.offset)
}

fn field_text(window: &mut Window, host: ui::dom::NodeId) -> String {
    let shadow = window.document().dom().shadow_root(host).unwrap();
    let field = window.document().dom().children(shadow)[0];
    let span = window.document().dom().children(field)[0];
    let text_node = window.document().dom().children(span)[0];
    window
        .document()
        .dom()
        .text(text_node)
        .unwrap_or("")
        .to_string()
}

fn value_of(window: &mut Window, host: ui::dom::NodeId) -> String {
    window
        .document()
        .dom()
        .element(host)
        .and_then(|el| el.attr("value"))
        .unwrap_or("")
        .to_string()
}

fn type_key(window: &mut Window, key: &str) {
    window.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(window.active_element()),
        key: key.to_string(),
        code: String::new(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers::NONE,
        repeat: false,
    }));
    window.pump();
}

#[test]
fn host_becomes_focusable_and_shadow_renders() {
    let (mut window, host) = fixture(r#"value="hi" tabindex="5""#);
    // tabindex respected when present.
    assert_eq!(
        window
            .document()
            .dom()
            .element(host)
            .unwrap()
            .attr("tabindex"),
        Some("5")
    );

    let (mut window2, host2) = fixture("");
    // Added by the component when absent.
    assert_eq!(
        window2
            .document()
            .dom()
            .element(host2)
            .unwrap()
            .attr("tabindex"),
        Some("0")
    );
    // Initial render shows the value, no caret while blurred.
    assert_eq!(field_text(&mut window2, host2), "");
}

#[test]
fn input_theme_variables_reach_the_field_and_painted_caret() {
    let mut window = Window::from_html(
        r#"<style>
            :root {
                --input-background: #fff000;
                --input-border-color: #0000ff;
                --input-focus-border-color: #ff0000;
                --input-placeholder-color: #00ff00;
                --input-text-color: #00ffff;
                --input-caret-color: #ff00ff;
            }
            input.rethemed { --input-caret-color: #0000ff; }
        </style>
        <input placeholder="hint">"#,
    );
    register_input(&mut window);
    window.pump();
    let host = window.document().query_selector("input").unwrap();
    let viewport = (400.0, 200.0);
    let background = [1.0, 240.0 / 255.0, 0.0, 1.0];
    let blue = [0.0, 0.0, 1.0, 1.0];

    let scene = window.document().scene(viewport);
    assert!(
        scene
            .rects
            .iter()
            .any(|rect| { rect.color == background && rect.border_color == [blue; 4] })
    );
    assert!(
        scene
            .texts
            .iter()
            .any(|text| { text.content == "hint" && text.color == [0.0, 1.0, 0.0, 1.0] })
    );

    window.focus(host);
    window.pump();
    type_key(&mut window, "x");
    let scene = window.document().scene(viewport);
    assert!(scene.rects.iter().any(|rect| {
        rect.color == background && rect.border_color == [[1.0, 0.0, 0.0, 1.0]; 4]
    }));
    assert!(
        scene
            .texts
            .iter()
            .any(|text| { text.content == "x" && text.color == [0.0, 1.0, 1.0, 1.0] })
    );
    assert!(
        scene
            .rects
            .iter()
            .any(|rect| { rect.width == 1.5 && rect.color == [1.0, 0.0, 1.0, 1.0] })
    );

    window.set_attribute(host, "class", "rethemed");
    window.pump();
    let scene = window.document().scene(viewport);
    assert!(
        scene
            .rects
            .iter()
            .any(|rect| rect.width == 1.5 && rect.color == blue)
    );
}

#[test]
fn typing_inserts_and_emits_input_events() {
    let (mut window, host) = fixture(r#"value="""#);
    let inputs = Rc::new(RefCell::new(Vec::new()));
    {
        let host_pre = window.document().query_selector("input").unwrap();
        let inputs = inputs.clone();
        window.add_event_listener(host_pre, move |_w, ev| {
            if let Event::Input(data) = &ev.event {
                inputs
                    .borrow_mut()
                    .push((data.kind.clone(), data.data.clone()));
            }
        });
    }

    window.focus(host);
    window.pump();
    type_key(&mut window, "h");
    type_key(&mut window, "i");
    // Events queued during a pump are delivered on the next one.
    window.pump();

    assert_eq!(value_of(&mut window, host), "hi");
    // Caret visible after the typed text.
    assert_eq!(field_text(&mut window, host), "hi");
    assert_eq!(caret_offset(&mut window), Some(2));
    // Input events were emitted on the host (delivered next pump).
    assert_eq!(
        &*inputs.borrow(),
        &[
            (InputKind::InsertText, Some("h".to_string())),
            (InputKind::InsertText, Some("hi".to_string())),
        ]
    );
}

#[test]
fn backspace_delete_and_arrows() {
    let (mut window, host) = fixture(r#"value="abc""#);
    window.focus(host);
    window.pump();

    type_key(&mut window, "Backspace"); // "ab", caret 2
    assert_eq!(value_of(&mut window, host), "ab");
    type_key(&mut window, "ArrowLeft"); // caret 1
    type_key(&mut window, "X"); // "aXb"
    assert_eq!(value_of(&mut window, host), "aXb");
    type_key(&mut window, "Delete"); // "aX": forward-delete removes 'b'
    assert_eq!(value_of(&mut window, host), "aX");
    type_key(&mut window, "Home");
    type_key(&mut window, "Z"); // "ZaX"
    assert_eq!(value_of(&mut window, host), "ZaX");
    type_key(&mut window, "End");
    type_key(&mut window, "!"); // "ZaX!"
    assert_eq!(value_of(&mut window, host), "ZaX!");
}

#[test]
fn keys_ignored_when_not_focused_and_with_ctrl() {
    let (mut window, host) = fixture(r#"value="keep""#);
    // Never focused: typing does nothing.
    type_key(&mut window, "x");
    assert_eq!(value_of(&mut window, host), "keep");

    window.focus(host);
    window.pump();
    window.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(host),
        key: "c".into(),
        code: "KeyC".into(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers {
            ctrl: true,
            ..ui::Modifiers::NONE
        },
        repeat: false,
    }));
    window.pump();
    assert_eq!(value_of(&mut window, host), "keep", "ctrl+c is not text");
}

#[test]
fn external_value_change_updates_render() {
    let (mut window, host) = fixture("");
    window.focus(host);
    window.pump();
    type_key(&mut window, "a");
    assert_eq!(field_text(&mut window, host), "a");
    assert_eq!(caret_offset(&mut window), Some(1));

    // The outside world writes the value attribute.
    window.set_attribute(host, "value", "reset");
    assert_eq!(field_text(&mut window, host), "reset");
    assert_eq!(
        caret_offset(&mut window),
        Some(5),
        "caret to end on external change"
    );
}

#[test]
fn placeholder_shows_only_when_empty_and_blurred() {
    let (mut window, host) = fixture(r#"placeholder="type here""#);
    assert_eq!(field_text(&mut window, host), "type here");

    window.focus(host);
    window.pump();
    assert_eq!(
        field_text(&mut window, host),
        " ",
        "a space keeps the line box"
    );
    assert_eq!(caret_offset(&mut window), Some(0));

    window.blur();
    window.pump();
    assert_eq!(field_text(&mut window, host), "type here");

    // Type something: placeholder never returns while there's text.
    window.focus(host);
    window.pump();
    type_key(&mut window, "x");
    window.blur();
    window.pump();
    assert_eq!(field_text(&mut window, host), "x");
}

#[test]
fn blur_moves_caret_to_end() {
    let (mut window, host) = fixture(r#"value="abc""#);
    window.focus(host);
    window.pump();
    type_key(&mut window, "Home");
    assert_eq!(field_text(&mut window, host), "abc");
    assert_eq!(caret_offset(&mut window), Some(0));
    window.blur();
    window.pump();
    assert_eq!(field_text(&mut window, host), "abc");
    // Refocus: caret at end again.
    window.focus(host);
    window.pump();
    assert_eq!(field_text(&mut window, host), "abc");
    assert_eq!(caret_offset(&mut window), Some(3));
}

#[test]
fn mousedown_focuses_the_input() {
    let (mut window, host) = fixture("");
    window.dispatch(Event::MouseDown(ui::MouseData {
        target: Some(host),
        x: 0.0,
        y: 0.0,
        button: ui::MouseButton::Left,
        buttons: 1,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
    assert_eq!(window.active_element(), host);
    type_key(&mut window, "q");
    assert_eq!(value_of(&mut window, host), "q");
}

#[test]
fn module_sees_value_via_input_events() {
    // Modules receive nothing by default: a module listens on the
    // nodes it cares about (here, directly via add_event_listener).
    let (mut window, host) = fixture("");
    let seen = Rc::new(RefCell::new(Vec::new()));
    {
        let seen = seen.clone();
        window.add_event_listener(host, move |window, event| {
            if let Event::Input(_) = &event.event {
                let v = window
                    .document()
                    .dom()
                    .element(host)
                    .and_then(|el| el.attr("value"))
                    .unwrap_or("")
                    .to_string();
                seen.borrow_mut().push(v);
            }
        });
    }

    window.focus(host);
    window.pump();
    for k in ["a", "b"] {
        window.dispatch(Event::KeyDown(ui::KeyData {
            target: Some(host),
            key: k.into(),
            code: String::new(),
            location: ui::KeyLocation::Standard,
            modifiers: ui::Modifiers::NONE,
            repeat: false,
        }));
        window.pump();
    }
    window.pump(); // flush the last queued Input
    assert_eq!(&*seen.borrow(), &["a".to_string(), "ab".to_string()]);
}

#[test]
fn the_caret_blinks_on_a_timer_while_focused() {
    let (mut window, host) = fixture("value=\"hi\"");
    window.focus(host);
    window.pump();
    assert!(
        caret_offset(&mut window).is_some(),
        "focused: caret visible"
    );

    // 500ms later the blink timer hides it; 500ms more shows it again.
    window.advance_time(std::time::Duration::from_millis(500));
    window.pump();
    assert!(caret_offset(&mut window).is_none(), "blinked off");
    window.advance_time(std::time::Duration::from_millis(500));
    window.pump();
    assert!(caret_offset(&mut window).is_some(), "blinked back on");

    // Blur stops the timer and unpaints the caret.
    window.blur();
    window.pump();
    assert!(caret_offset(&mut window).is_none(), "blurred: no caret");
    window.advance_time(std::time::Duration::from_secs(2));
    window.pump();
    assert!(
        caret_offset(&mut window).is_none(),
        "no blink while blurred"
    );
}

/// The caret rect painted into the scene (a 1.5px bar in the caret
/// color), if any.
fn painted_caret(window: &mut Window) -> Option<ui::paint::RectItem> {
    window
        .scene()
        .rects
        .iter()
        .find(|r| r.color == [0.1, 0.1, 0.1, 1.0])
        .cloned()
}

#[test]
fn the_caret_renders_in_an_empty_field() {
    let (mut window, host) = fixture("");
    window.focus(host);
    window.pump();
    let caret = painted_caret(&mut window).expect("caret in an empty field must paint");
    assert!(
        caret.height > 4.0,
        "caret should be line-height tall, got {}",
        caret.height
    );
}

#[test]
fn caret_after_a_trailing_space() {
    // A trailing space is significant: the caret past it advances by
    // the space's width instead of collapsing to the last glyph.
    let (mut window, host) = fixture(r#"value="ab ""#);
    window.focus(host);
    window.pump();
    let _ = window.scene();
    // End key moves the caret past the trailing space.
    for key in ["End"] {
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
    assert_eq!(caret_offset(&mut window), Some(3));
    // The painted caret sits after the space's advance: compare
    // against the x of a caret when the value had no trailing space.
    let scene = window.scene().clone();
    let caret_rect = scene
        .rects
        .iter()
        .find(|r| (r.width - 1.5).abs() < 0.01 && r.color[0] < 0.2 && r.color[1] < 0.2)
        .expect("caret rect");
    let space_x = caret_rect.x;
    let (mut window2, host2) = fixture(r#"value="ab""#);
    window2.focus(host2);
    window2.pump();
    window2.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(window2.active_element()),
        key: "End".into(),
        code: String::new(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers::NONE,
        repeat: false,
    }));
    window2.pump();
    let scene2 = window2.scene().clone();
    let caret_rect2 = scene2
        .rects
        .iter()
        .find(|r| (r.width - 1.5).abs() < 0.01 && r.color[0] < 0.2 && r.color[1] < 0.2)
        .expect("caret rect");
    assert!(
        space_x > caret_rect2.x + 2.0,
        "caret after the trailing space is further right: {space_x} vs {}",
        caret_rect2.x
    );
}

#[test]
fn focused_empty_input_keeps_full_height() {
    // Empty + focused must not collapse the field below its
    // with-text height.
    let height_of = |window: &mut Window, host: ui::dom::NodeId| -> f32 {
        let layout = window.document().layout_tree((800.0, 600.0)).clone();
        fn find_shadow_box(lb: &ui::layout::LayoutBox, out: &mut Option<(f32, f32)>) {
            if let Some(run) = &lb.text {
                let _ = run;
            }
            // The field box is the bordered white rect: find by
            // matching the input's host in the shadow tree.
            let _ = lb;
            *out = out.or(*out);
        }
        let _ = find_shadow_box;
        let host_box = {
            fn find<'a>(
                lb: &'a ui::layout::LayoutBox,
                node: ui::dom::NodeId,
            ) -> Option<&'a ui::layout::LayoutBox> {
                if lb.node == Some(node) {
                    return Some(lb);
                }
                lb.children.iter().find_map(|c| find(c, node))
            }
            find(&layout, host).unwrap().height
        };
        host_box
    };
    let (mut window, host) = fixture(r#"value="""#);
    window.focus(host);
    window.pump();
    let _ = window.scene();
    let empty_h = height_of(&mut window, host);
    let (mut window2, host2) = fixture(r#"value="x""#);
    window2.focus(host2);
    window2.pump();
    let _ = window2.scene();
    let text_h = height_of(&mut window2, host2);
    assert!(
        (empty_h - text_h).abs() < 1.0,
        "empty focused field keeps the with-text height: {empty_h} vs {text_h}"
    );
}

#[test]
fn ime_preedit_replaces_selection_visually_and_commits_once() {
    let (mut window, host) = fixture(r#"value="abc""#);
    window.focus(host);
    window.pump();
    type_key(&mut window, "Home");
    window.dispatch(Event::KeyDown(ui::KeyData {
        target: Some(host),
        key: "ArrowRight".into(),
        code: String::new(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers {
            shift: true,
            ..ui::Modifiers::NONE
        },
        repeat: false,
    }));
    window.pump();

    for (text, cursor) in [("に", 1), ("日本", 1), ("日本語", 2)] {
        window.dispatch(Event::CompositionUpdate(ui::CompositionData {
            target: host,
            data: text.into(),
            cursor: Some((cursor, cursor)),
        }));
        window.pump();
        assert_eq!(field_text(&mut window, host), format!("{text}bc"));
        assert_eq!(value_of(&mut window, host), "abc");
        assert_eq!(caret_offset(&mut window), Some(cursor));
    }
    window.dispatch(Event::CompositionEnd(ui::CompositionData {
        target: host,
        data: "日本語".into(),
        cursor: None,
    }));
    window.pump();
    assert_eq!(value_of(&mut window, host), "日本語bc");
    assert_eq!(caret_offset(&mut window), Some(3));
    type_key(&mut window, "!");
    assert_eq!(value_of(&mut window, host), "日本語!bc");
}

#[test]
fn password_masks_unicode_and_preserves_caret_across_type_changes() {
    let (mut window, host) = fixture(r#"type="PassWord" placeholder="Password""#);
    assert_eq!(field_text(&mut window, host), "Password");
    window.set_attribute(host, "value", "é🔑");
    window.pump();
    assert_eq!(field_text(&mut window, host), "••");
    window.focus(host);
    window.pump();
    type_key(&mut window, "ArrowLeft");
    type_key(&mut window, "x");
    assert_eq!(field_text(&mut window, host), "•••");
    assert_eq!(value_of(&mut window, host), "éx🔑");

    for (ty, display) in [("text", "éx🔑"), ("password", "•••")] {
        window.set_attribute(host, "type", ty);
        window.pump();
        assert_eq!(field_text(&mut window, host), display);
        assert_eq!(caret_offset(&mut window), Some(2));
    }
    type_key(&mut window, "Backspace");
    assert_eq!(value_of(&mut window, host), "é🔑");
    assert_eq!(field_text(&mut window, host), "••");
}

#[test]
fn password_masks_preedit_before_commit() {
    let (mut window, host) = fixture(r#"type="password" value="a""#);
    window.focus(host);
    window.pump();
    window.dispatch(Event::CompositionUpdate(ui::CompositionData {
        target: host,
        data: "日本".into(),
        cursor: Some((1, 1)),
    }));
    window.pump();
    assert_eq!(field_text(&mut window, host), "•••");
    assert_eq!(value_of(&mut window, host), "a");
    assert_eq!(caret_offset(&mut window), Some(2));
}

#[test]
fn typed_values_normalize_on_mount_and_external_change() {
    for (ty, raw, expected, invalid) in [
        ("date", "2024-02-29", "2024-02-29", "1900-02-29"),
        ("time", "23:59:59.123", "23:59:59.123", "24:00"),
        ("week", "2020-W53", "2020-W53", "2021-W53"),
        ("month", "2025-11", "2025-11", "2025-13"),
        (
            "datetime-local",
            "2026-12-01 12:34",
            "2026-12-01T12:34",
            "2025-02-29T12:34",
        ),
        ("number", "-1.2e3", "-1.2e3", "inf"),
        ("color", "#00AA11", "#00aa11", "red"),
    ] {
        let (mut w, host) = fixture(&format!(r#"type="{ty}" value="{raw}""#));
        assert_eq!(value_of(&mut w, host), expected, "{ty}");
        w.set_attribute(host, "value", invalid);
        assert_eq!(
            value_of(&mut w, host),
            if ty == "color" { "#000000" } else { "" },
            "{ty}"
        );
    }
}

#[test]
fn date_accepts_incremental_edits_and_discards_incomplete_drafts_on_blur() {
    let (mut w, host) = fixture("type=date");
    w.focus(host);
    w.pump();
    for c in "2024-02-2".chars() {
        type_key(&mut w, &c.to_string());
    }
    assert_eq!(field_text(&mut w, host), "2024-02-2");
    assert_eq!(value_of(&mut w, host), "");
    type_key(&mut w, "9");
    assert_eq!(value_of(&mut w, host), "2024-02-29");
    type_key(&mut w, "Backspace");
    w.blur();
    w.pump();
    assert_eq!(field_text(&mut w, host), "YYYY-MM-DD");
}

#[test]
fn number_and_range_step_and_clamp() {
    for ty in ["number", "range"] {
        let (mut w, host) = fixture(&format!("type={ty} min=0.1 max=0.3 step=0.1 value=0.2"));
        w.focus(host);
        w.pump();
        type_key(&mut w, "ArrowUp");
        assert_eq!(value_of(&mut w, host), "0.3", "{ty}");
        type_key(&mut w, "ArrowUp");
        assert_eq!(value_of(&mut w, host), "0.3");
        type_key(&mut w, "ArrowDown");
        assert_eq!(value_of(&mut w, host), "0.2");
    }
}

#[test]
fn search_escape_and_contact_fields() {
    let (mut w, host) = fixture("type=search value=query");
    w.focus(host);
    w.pump();
    type_key(&mut w, "Escape");
    assert_eq!(value_of(&mut w, host), "");
    for (ty, raw, expected) in [
        (
            "email multiple",
            " a@test.org , b@test.org ",
            "a@test.org,b@test.org",
        ),
        ("url", " https://test.org/ ", "https://test.org/"),
        ("tel", "+1 (123) 4\n56", "+1 (123) 456"),
    ] {
        let (mut w, host) = fixture(&format!("type={ty}"));
        w.set_attribute(host, "value", raw);
        assert_eq!(value_of(&mut w, host), expected);
    }
}

#[test]
fn range_drag_coalesces_paint_at_both_endpoints_without_losing_value_events() {
    let mut w = Window::from_html(
        r#"<style>
            input[value] { background: white; }
        </style>
        <input id="field" type="range" value="0" style="display:block;width:240px">
        <p>Unrelated content</p>"#,
    );
    register_input(&mut w);
    w.pump();
    let host = w.document().by_id("field").unwrap();
    let inputs = Rc::new(RefCell::new(Vec::new()));
    let log = inputs.clone();
    w.add_event_listener(host, move |w, ev| {
        if let Event::Input(input) = &ev.event {
            assert_eq!(input.data.as_deref(), Some(value_of(w, host).as_str()));
            log.borrow_mut().push(input.data.clone().unwrap());
        }
    });
    let mutations = Rc::new(RefCell::new(Vec::new()));
    let log = mutations.clone();
    w.observe_mutations(
        host,
        ui::MutationObserverOpts {
            attributes: true,
            ..Default::default()
        },
        move |_, records| {
            for record in records {
                if let ui::MutationKind::Attributes { name, old_value } = &record.kind {
                    assert_eq!(name, "value");
                    log.borrow_mut().push(old_value.clone().unwrap());
                }
            }
        },
    );
    let mouse = |x| ui::MouseData {
        target: Some(host),
        x,
        y: 14.,
        button: ui::MouseButton::Left,
        buttons: 1,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    };
    w.dispatch(Event::MouseDown(mouse(68.)));
    w.pump();
    let order = w.scene().order.clone();
    let style_count = w.document().style_pass_count();
    let layout_count = w.document().relayout_count();
    let snapshot = |w: &mut Window, fraction| {
        let scene = w.scene();
        assert_eq!(scene.order, order);
        let fill = scene
            .rects
            .iter()
            .find(|r| r.height == 6. && r.color == [0., 0.4, 0.8, 1.])
            .unwrap();
        let thumb = scene
            .rects
            .iter()
            .find(|r| r.width == 14. && r.height == 14.)
            .unwrap();
        assert_eq!(fill.transform[0], fraction);
        assert_eq!(thumb.transform[4], fill.width * fraction);
        if fraction == 0. {
            assert_eq!(thumb.transform, ui::paint::TRANSFORM_IDENTITY);
        } else {
            assert_eq!(fill.transform, ui::paint::TRANSFORM_IDENTITY);
        }
        [fill.transform, thumb.transform]
    };

    for (positions, fraction) in [([128., 188., -20.], 0.), ([128., 188., 500.], 1.)] {
        let scene_count = w.document().scene_build_count();
        let reused = w.document().scene_reused_item_count();
        for x in positions {
            w.dispatch(Event::MouseMove(mouse(x)));
            w.pump();
        }
        assert_eq!(w.document().scene_reused_item_count(), reused);
        assert_eq!(w.document().scene_build_count(), scene_count);
        let cached = snapshot(&mut w, fraction);
        assert_eq!(w.document().scene_build_count(), scene_count);
        assert_eq!(w.document().scene_reused_item_count(), reused + 2);
        w.request_repaint();
        assert_eq!(snapshot(&mut w, fraction), cached);
    }

    assert_eq!(w.document().style_pass_count(), style_count);
    assert_eq!(w.document().relayout_count(), layout_count);
    assert_eq!(
        &*inputs.borrow(),
        &["25", "50", "75", "0", "50", "75", "100"]
    );
    assert_eq!(
        &*mutations.borrow(),
        &["0", "25", "50", "75", "0", "50", "75"]
    );
}

#[test]
fn range_value_selector_restyles_and_reflows_only_for_geometry() {
    let mut w = Window::from_html(
        r#"<style>
            #group:has(> input:is([value="25"], [value="50"])) #indicator { background: red; }
            #group:has(> input[value="50"]) #indicator { width: 120px; }
            #indicator { background: blue; width: 60px; height: 20px; }
        </style>
        <div id="group">
            <input id="field" type="range" value="0"><div id="indicator"></div>
        </div>"#,
    );
    register_input(&mut w);
    w.pump();
    w.scene();
    let host = w.document().by_id("field").unwrap();
    let style_count = w.document().style_pass_count();
    let layout_count = w.document().relayout_count();
    let red = [1., 0., 0., 1.];

    w.set_attribute(host, "value", "25");
    assert!(
        w.scene()
            .rects
            .iter()
            .any(|r| r.color == red && r.width == 60.)
    );
    assert_eq!(w.document().style_pass_count(), style_count + 1);
    assert_eq!(w.document().relayout_count(), layout_count);

    w.set_attribute(host, "value", "50");
    assert!(
        w.scene()
            .rects
            .iter()
            .any(|r| r.color == red && r.width == 120.)
    );
    assert_eq!(w.document().style_pass_count(), style_count + 2);
    assert_eq!(w.document().relayout_count(), layout_count + 1);
}

#[test]
fn range_value_generated_content_reflows_without_restyling() {
    let mut w = Window::from_html(
        r#"<style>input::before { content: attr(value); }</style>
        <input type="range" id="field" value="9" style="display:block;width:240px">"#,
    );
    register_input(&mut w);
    w.pump();
    let host = w.document().by_id("field").unwrap();
    let scene = w.scene();
    assert!(scene.texts.iter().any(|t| t.content == "9"));
    let style_count = w.document().style_pass_count();
    let layout_count = w.document().relayout_count();

    w.set_attribute(host, "value", "100");
    assert!(w.scene().texts.iter().any(|t| t.content == "100"));
    assert_eq!(w.document().style_pass_count(), style_count);
    assert_eq!(w.document().relayout_count(), layout_count + 1);
}

#[test]
fn range_drag_uses_track_geometry() {
    let (mut w, host) = fixture(r#"type="range" style="display:block;width:240px""#);
    let doc = w.document();
    let shadow = doc.dom().shadow_root(host).unwrap();
    let track = doc.dom().children(shadow)[0];
    fn find(b: &ui::layout::LayoutBox, track: ui::dom::NodeId) -> Option<&ui::layout::LayoutBox> {
        if b.node == Some(track) {
            return Some(b);
        }
        b.children.iter().find_map(|c| find(c, track))
    }
    let vp = w.viewport();
    let b = find(w.document().layout_tree(vp), track).unwrap();
    let (x, y, width) = (b.x, b.y + 3., b.width);
    assert!(width > 0.);
    w.add_event_listener(host, move |w, ev| {
        if matches!(&ev.event, Event::Input(input) if input.data.as_deref() == Some("25")) {
            w.set_attribute(host, "style", "display:block;width:320px");
            w.motion(host).translate(30., 0.);
        }
    });
    let carrier = w.document().dom().children(track)[1];
    let thumb = w.document().dom().children(carrier)[0];
    for (event, fraction, expected, shift) in [
        (
            Event::MouseDown as fn(ui::MouseData) -> Event,
            0.25,
            "25",
            0.,
        ),
        (Event::MouseMove, 0.75, "75", 30.),
    ] {
        let width = find(w.document().layout_tree(vp), track).unwrap().width;
        w.dispatch(event(ui::MouseData {
            target: Some(track),
            x: x + fraction * width + shift,
            y,
            button: ui::MouseButton::Left,
            buttons: 1,
            modifiers: ui::Modifiers::NONE,
            detail: 1,
            related_target: None,
        }));
        w.pump();
        assert_eq!(value_of(&mut w, host), expected);
        let resized = find(w.document().layout_tree(vp), track).unwrap().width;
        assert_eq!(resized, 320.);
        assert_eq!(w.hit_test((x + fraction * resized + 30., y)), Some(thumb));
    }
    // Warm up hover, then stay within one step while each sample is presented.
    let mut builds = 0;
    for i in 0..20 {
        w.dispatch(Event::MouseMove(ui::MouseData {
            target: Some(track),
            x: x + 30. + 0.75 * 320. + i as f32 * 0.05,
            y,
            button: ui::MouseButton::Left,
            buttons: 1,
            modifiers: ui::Modifiers::NONE,
            detail: 1,
            related_target: None,
        }));
        w.pump();
        w.scene();
        if i == 0 {
            builds = w.document().scene_build_count();
        }
        assert_eq!(w.document().scene_build_count(), builds);
        assert_eq!(value_of(&mut w, host), "75");
    }
}

#[test]
fn range_captures_mouse_across_other_elements_until_left_release() {
    let mut w = Window::from_html(
        r#"<style>#neighbor:hover { background: red; }</style>
        <input id="range" type="range" value="50" style="display:block;width:240px">
        <div id="neighbor" style="position:absolute;left:300px;top:80px;width:200px;height:40px"></div>"#,
    );
    register_input(&mut w);
    w.pump();
    let host = w.document().by_id("range").unwrap();
    let neighbor = w.document().by_id("neighbor").unwrap();
    assert_eq!(w.hit_test((450., 100.)), Some(neighbor));
    let shadow = w.document().dom().shadow_root(host).unwrap();
    let track = w.document().dom().children(shadow)[0];
    let log = Rc::new(RefCell::new(Vec::new()));
    let other = log.clone();
    w.add_event_listener(neighbor, move |_, ev| match ev.event {
        Event::MouseEnter(_) => other.borrow_mut().push("neighbor enter"),
        Event::MouseLeave(_) => other.borrow_mut().push("neighbor leave"),
        Event::MouseMove(_) => other.borrow_mut().push("neighbor move"),
        Event::MouseUp(_) => other.borrow_mut().push("neighbor up"),
        _ => {}
    });
    let range = log.clone();
    w.add_event_listener(host, move |_, ev| match &ev.event {
        Event::MouseMove(d) => {
            assert_eq!(d.target, Some(host));
            assert_eq!(d.buttons, 1);
            assert_eq!(d.y, 100.);
            range.borrow_mut().push("range move");
        }
        Event::MouseUp(d) if d.button == ui::MouseButton::Left => {
            assert_eq!((d.x, d.y, d.buttons), (450., 100., 0));
            range.borrow_mut().push("range up");
        }
        _ => {}
    });
    let data = |target, x, y, buttons| ui::MouseData {
        target,
        x,
        y,
        button: ui::MouseButton::Left,
        buttons,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    };

    w.dispatch(Event::MouseDown(data(Some(track), 60., 14., 1)));
    w.dispatch(Event::MouseMove(data(Some(neighbor), 450., 100., 1)));
    w.pump();
    assert_eq!(w.mouse_capture_target(), Some(host));
    assert_eq!(value_of(&mut w, host), "100");
    assert_eq!(&*log.borrow(), &["range move"]);
    let neighbor_hovered =
        |w: &mut Window| w.scene().rects.iter().any(|r| r.color == [1., 0., 0., 1.]);
    assert!(!neighbor_hovered(&mut w));

    let mut right_up = data(Some(host), 450., 100., 1);
    right_up.button = ui::MouseButton::Right;
    w.dispatch(Event::MouseUp(right_up));
    w.pump();
    assert_eq!(w.mouse_capture_target(), Some(host));

    w.dispatch(Event::MouseMove(data(None, -50., 100., 1)));
    w.dispatch(Event::MouseUp(data(Some(neighbor), 450., 100., 0)));
    w.pump();
    assert_eq!(value_of(&mut w, host), "0");
    assert_eq!(w.mouse_capture_target(), None);
    assert_eq!(
        &*log.borrow(),
        &["range move", "range move", "range up", "neighbor enter"]
    );
    assert!(neighbor_hovered(&mut w));

    w.dispatch(Event::MouseMove(data(Some(neighbor), 450., 100., 0)));
    w.pump();
    assert_eq!(log.borrow().last(), Some(&"neighbor move"));
    assert_eq!(value_of(&mut w, host), "0");
}

#[test]
fn range_capture_cancels_on_disable_blur_input_loss_cancel_or_removal() {
    let (mut w, host) = fixture(r#"type="range" style="display:block;width:240px""#);
    let down = Event::MouseDown(ui::MouseData {
        target: Some(host),
        x: 60.,
        y: 14.,
        button: ui::MouseButton::Left,
        buttons: 1,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    });
    w.dispatch(down.clone());
    w.pump();
    assert_eq!(w.mouse_capture_target(), Some(host));
    w.set_attribute(host, "disabled", "");
    assert_eq!(w.mouse_capture_target(), None);
    w.dispatch(down.clone());
    w.pump();
    assert_eq!(w.mouse_capture_target(), None);

    w.remove_attribute(host, "disabled");
    w.dispatch(down.clone());
    w.pump();
    assert_eq!(w.mouse_capture_target(), Some(host));
    let root = w.document().root();
    assert!(w.focus(root));
    assert_eq!(w.mouse_capture_target(), None);
    w.pump();

    w.dispatch(down.clone());
    w.pump();
    assert_eq!(w.mouse_capture_target(), Some(host));
    w.cancel_drag();
    assert_eq!(w.mouse_capture_target(), None);

    w.dispatch(down.clone());
    w.dispatch(Event::PointerCancel(ui::PointerData {
        target: Some(host),
        pointer_id: 1,
        pointer_type: ui::PointerType::Mouse,
        is_primary: true,
        x: 60.,
        y: 14.,
        button: ui::MouseButton::Left,
        buttons: 0,
        pressure: 0.,
        width: 1.,
        height: 1.,
        modifiers: ui::Modifiers::NONE,
    }));
    w.pump();
    assert_eq!(w.mouse_capture_target(), None);

    w.dispatch(down);
    w.pump();
    assert_eq!(w.mouse_capture_target(), Some(host));
    let parent = w.document().dom().parent(host).unwrap();
    w.document().remove(host);
    assert_eq!(w.mouse_capture_target(), None);
    w.pump();
    w.document().append(parent, host);
    w.pump();
    assert_eq!(w.mouse_capture_target(), None);
}

#[test]
fn number_ignores_letters_and_keeps_partial_decimal_editable() {
    let (mut w, host) = fixture("type=number");
    w.focus(host);
    w.pump();
    for k in ["-", "2", ".", "a", "5"] {
        type_key(&mut w, k);
    }
    assert_eq!(value_of(&mut w, host), "-2.5");
    w.set_attribute(host, "readonly", "");
    type_key(&mut w, "ArrowUp");
    assert_eq!(value_of(&mut w, host), "-2.5");
}

#[test]
fn padded_range_keeps_thumb_centered_after_restyling() {
    let (mut w, host) = fixture(r#"type="range" value="50" style="display:block;width:240px""#);
    let shadow = w.document().dom().shadow_root(host).unwrap();
    let track = w.document().dom().children(shadow)[0];
    let carrier = w.document().dom().children(track)[1];
    let thumb = w.document().dom().children(carrier)[0];
    w.set_attribute(
        host,
        "style",
        "display:block;width:240px;padding:12px;border:2px solid blue;background:#ff00ff",
    );
    w.pump();
    let scene = w.scene();
    let rail = scene
        .rects
        .iter()
        .find(|r| r.color == [1., 0., 1., 1.])
        .unwrap();
    let center = (rail.x + rail.width / 2., rail.y + rail.height / 2.);
    assert_eq!(w.hit_test(center), Some(thumb));
}

#[test]
fn blurred_empty_input_keeps_line_height_without_placeholder() {
    let host_height = |window: &mut Window, host: ui::dom::NodeId| -> f32 {
        let _ = window.scene();
        let layout = window.document().layout_tree((800.0, 600.0)).clone();
        fn find<'a>(
            lb: &'a ui::layout::LayoutBox,
            node: ui::dom::NodeId,
        ) -> Option<&'a ui::layout::LayoutBox> {
            if lb.node == Some(node) {
                return Some(lb);
            }
            lb.children.iter().find_map(|c| find(c, node))
        }
        find(&layout, host).unwrap().height
    };
    let (mut empty, empty_host) = fixture("");
    let (mut filled, filled_host) = fixture(r#"value="x""#);
    empty.pump();
    filled.pump();
    assert_eq!(field_text(&mut empty, empty_host), "");
    let empty_h = host_height(&mut empty, empty_host);
    let filled_h = host_height(&mut filled, filled_host);
    assert!(
        (empty_h - filled_h).abs() < 1.0,
        "blurred empty field keeps the with-text height: {empty_h} vs {filled_h}"
    );
    assert!(empty_h > 20.0, "empty field does not collapse: {empty_h}");
}
