//! Form submission: entry-list collection, submit/reset events,
//! programmatic `request_submit`/`request_reset`, and implicit
//! submission from Enter.

use std::cell::RefCell;
use std::rc::Rc;

use ui::{
    Event, FormData, KeyData, KeyLocation, Modifiers, MouseButton, MouseData, SubmitData, Window,
};
use widgets::register_all;

fn fixture(html: &str) -> Window {
    let mut window = Window::from_html(html);
    register_all(&mut window);
    window.pump();
    window
}

fn click(window: &mut Window, target: ui::dom::NodeId) {
    window.dispatch(Event::Click(MouseData {
        target: Some(target),
        x: 0.0,
        y: 0.0,
        button: MouseButton::Left,
        buttons: 0,
        modifiers: Modifiers::NONE,
        detail: 1,
        related_target: None,
    }));
    window.pump();
}

fn key(window: &mut Window, k: &str) {
    let target = window.active_element();
    window.dispatch(Event::KeyDown(KeyData {
        target: Some(target),
        key: k.into(),
        code: String::new(),
        location: KeyLocation::Standard,
        modifiers: Modifiers::NONE,
        repeat: false,
    }));
    window.pump();
}

fn attr(window: &mut Window, node: ui::dom::NodeId, name: &str) -> Option<String> {
    window
        .document()
        .dom()
        .element(node)
        .and_then(|el| el.attr(name))
        .map(str::to_string)
}

fn checked(window: &mut Window, node: ui::dom::NodeId) -> bool {
    attr(window, node, "checked").is_some_and(|v| v != "false")
}

fn submit_log(window: &mut Window, form: ui::dom::NodeId) -> Rc<RefCell<Vec<SubmitData>>> {
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    window.add_event_listener(form, move |_w, ev| {
        if let Event::Submit(data) = &ev.event {
            sink.borrow_mut().push(data.clone());
        }
    });
    log
}

#[test]
fn submit_collects_successful_controls_in_tree_order() {
    let mut window = fixture(
        r#"<form id="f">
             <input id="user" name="user" value="ada">
             <input name="skip-disabled" value="x" disabled>
             <input value="no-name">
             <input id="agree" type="checkbox" name="agree" value="yes" checked>
             <input id="nope" type="checkbox" name="nope" value="no">
             <textarea id="bio" name="bio">hello</textarea>
             <select id="color" name="color">
               <option value="r">Red</option>
               <option value="g" selected>Green</option>
             </select>
             <button id="go" type="submit" name="action" value="save">Save</button>
           </form>"#,
    );
    let form = window.document().by_id("f").unwrap();
    let go = window.document().by_id("go").unwrap();
    let log = submit_log(&mut window, form);

    click(&mut window, go);

    let submits = log.borrow();
    assert_eq!(submits.len(), 1, "one Submit event");
    let event = &submits[0];
    assert_eq!(event.submitter, Some(go));
    let data = &event.data;
    assert_eq!(data.get("user"), Some("ada"));
    assert_eq!(data.get("agree"), Some("yes"));
    assert_eq!(
        data.get("nope"),
        None,
        "unchecked checkbox is not successful"
    );
    assert_eq!(
        data.get("skip-disabled"),
        None,
        "disabled control is skipped"
    );
    assert_eq!(data.get("no-name"), None, "controls need a name");
    assert_eq!(data.get("bio"), Some("hello"));
    assert_eq!(data.get("color"), Some("g"), "selected option's value");
    assert_eq!(
        data.get("action"),
        Some("save"),
        "the submitter contributes"
    );
    assert_eq!(
        data.entries()
            .iter()
            .map(|(n, _)| n.as_str())
            .collect::<Vec<_>>(),
        vec!["user", "agree", "bio", "color", "action"],
        "document order, minus unsuccessful controls"
    );
}

#[test]
fn form_data_includes_controls_outside_the_form_via_form_attribute() {
    let mut window = fixture(
        r#"<form id="f">
             <input id="inside" name="inside" value="1">
             <button id="go" type="submit" name="go" value="Go">Go</button>
           </form>
           <input id="outside" name="outside" value="2" form="f">"#,
    );
    let form = window.document().by_id("f").unwrap();
    let data = window.form_data(form);
    assert_eq!(data.get("inside"), Some("1"));
    assert_eq!(data.get("outside"), Some("2"), "form= associates it");
    assert_eq!(data.get("go"), None, "submit buttons need a submitter");
}

#[test]
fn form_data_preserves_duplicate_names() {
    let mut window = fixture(
        r#"<form id="f">
             <input name="tag" value="a">
             <input name="tag" value="b">
           </form>"#,
    );
    let form = window.document().by_id("f").unwrap();
    let data = window.form_data(form);
    assert_eq!(data.get("tag"), Some("a"), "get returns the first");
    assert_eq!(data.get_all("tag"), vec!["a", "b"]);
    assert_eq!(data.len(), 2);
}

#[test]
fn request_submit_fires_the_event_programmatically() {
    let mut window = fixture(r#"<form id="f"><input name="x" value="1"></form>"#);
    let form = window.document().by_id("f").unwrap();
    let log = submit_log(&mut window, form);

    window.request_submit(form);
    window.pump();

    let submits = log.borrow();
    assert_eq!(submits.len(), 1);
    assert_eq!(submits[0].submitter, None);
    assert_eq!(submits[0].data.get("x"), Some("1"));
}

#[test]
fn enter_in_a_text_input_uses_the_default_submit_button() {
    let mut window = fixture(
        r#"<form id="f">
             <input id="x" name="x" value="1">
             <button id="go" type="submit">Go</button>
           </form>"#,
    );
    let form = window.document().by_id("f").unwrap();
    let x = window.document().by_id("x").unwrap();
    let go = window.document().by_id("go").unwrap();
    let log = submit_log(&mut window, form);

    window.focus(x);
    window.pump();
    key(&mut window, "Enter");

    let submits = log.borrow();
    assert_eq!(submits.len(), 1);
    assert_eq!(submits[0].submitter, Some(go));
}

#[test]
fn enter_submits_a_buttonless_form_with_one_text_entry() {
    let mut window = fixture(r#"<form id="f"><input id="x" name="x"></form>"#);
    let form = window.document().by_id("f").unwrap();
    let x = window.document().by_id("x").unwrap();
    let log = submit_log(&mut window, form);

    window.focus(x);
    window.pump();
    key(&mut window, "Enter");

    let submits = log.borrow();
    assert_eq!(submits.len(), 1);
    assert_eq!(submits[0].submitter, None);
}

#[test]
fn enter_does_not_submit_a_buttonless_form_with_two_text_entries() {
    let mut window = fixture(
        r#"<form id="f">
             <input id="x" name="x">
             <input id="y" name="y">
           </form>"#,
    );
    let form = window.document().by_id("f").unwrap();
    let x = window.document().by_id("x").unwrap();
    let log = submit_log(&mut window, form);

    window.focus(x);
    window.pump();
    key(&mut window, "Enter");

    assert!(
        log.borrow().is_empty(),
        "implicit submission needs one entry or a button"
    );
}

#[test]
fn enter_in_a_textarea_does_not_submit() {
    let mut window = fixture(
        r#"<form id="f">
             <textarea id="t" name="t"></textarea>
             <button type="submit">Go</button>
           </form>"#,
    );
    let form = window.document().by_id("f").unwrap();
    let t = window.document().by_id("t").unwrap();
    let log = submit_log(&mut window, form);

    window.focus(t);
    window.pump();
    key(&mut window, "Enter");

    assert!(log.borrow().is_empty(), "Enter splits textarea lines");
}

#[test]
fn preventing_click_default_prevents_submission() {
    let mut window = fixture(
        r#"<form id="f">
             <input name="x" value="1">
             <button id="go" type="submit">Go</button>
           </form>"#,
    );
    let form = window.document().by_id("f").unwrap();
    let go = window.document().by_id("go").unwrap();
    let log = submit_log(&mut window, form);
    window.add_event_listener(go, |_w, ev| {
        if matches!(&ev.event, Event::Click(_)) {
            ev.prevent_default();
        }
    });

    click(&mut window, go);

    assert!(
        log.borrow().is_empty(),
        "the click's default action was canceled"
    );
}

#[test]
fn reset_button_restores_mount_time_defaults() {
    let mut window = fixture(
        r#"<form id="f">
             <input id="x" name="x" value="a">
             <input id="c" type="checkbox" name="c" checked>
             <button id="r" type="reset">Reset</button>
           </form>"#,
    );
    let form = window.document().by_id("f").unwrap();
    let x = window.document().by_id("x").unwrap();
    let c = window.document().by_id("c").unwrap();
    let r = window.document().by_id("r").unwrap();
    let resets = Rc::new(RefCell::new(0u32));
    {
        let resets = resets.clone();
        window.add_event_listener(form, move |_w, ev| {
            if matches!(&ev.event, Event::Reset(_)) {
                *resets.borrow_mut() += 1;
            }
        });
    }

    window.set_attribute(x, "value", "b");
    click(&mut window, c);
    assert!(!checked(&mut window, c), "checkbox toggled off");

    click(&mut window, r);

    assert_eq!(*resets.borrow(), 1, "one Reset event");
    assert_eq!(attr(&mut window, x, "value").as_deref(), Some("a"));
    assert!(checked(&mut window, c), "checkbox back to its default");
}

#[test]
fn preventing_reset_keeps_current_values() {
    let mut window = fixture(
        r#"<form id="f">
             <input id="x" name="x" value="a">
             <button id="r" type="reset">Reset</button>
           </form>"#,
    );
    let form = window.document().by_id("f").unwrap();
    let x = window.document().by_id("x").unwrap();
    let r = window.document().by_id("r").unwrap();
    window.add_event_listener(form, |_w, ev| {
        if matches!(&ev.event, Event::Reset(_)) {
            ev.prevent_default();
        }
    });

    window.set_attribute(x, "value", "b");
    click(&mut window, r);

    assert_eq!(attr(&mut window, x, "value").as_deref(), Some("b"));
}

#[test]
fn reset_restores_the_select_default_option() {
    let mut window = fixture(
        r#"<form id="f">
             <select id="s" name="s">
               <option value="r">Red</option>
               <option value="g" selected>Green</option>
               <option value="b">Blue</option>
             </select>
             <button id="r" type="reset">Reset</button>
           </form>"#,
    );
    let s = window.document().by_id("s").unwrap();
    let r = window.document().by_id("r").unwrap();
    let kids = window.document().dom().children(s).to_vec();
    let mut options = Vec::new();
    for c in kids {
        if window
            .document()
            .dom()
            .element(c)
            .is_some_and(|el| el.tag == "option")
        {
            options.push(c);
        }
    }
    let (red, green) = (options[0], options[1]);

    // Simulate choosing Red: the widget's selection channel is the
    // `selected` attribute plus the host's displayed `value`.
    window.set_attribute(green, "selected", "false");
    window.set_attribute(red, "selected", "true");
    window.set_attribute(s, "value", "r");

    click(&mut window, r);

    assert_eq!(
        attr(&mut window, green, "selected").as_deref(),
        Some("true"),
        "Green is selected again"
    );
    assert_eq!(attr(&mut window, red, "selected").as_deref(), Some("false"));
    assert_eq!(attr(&mut window, s, "value").as_deref(), Some("g"));
}

#[test]
fn reset_restores_each_radio_to_its_mount_time_state() {
    let mut window = fixture(
        r#"<form id="f">
             <input id="a" type="radio" name="pick" value="a" checked>
             <input id="b" type="radio" name="pick" value="b">
             <button id="r" type="reset">Reset</button>
           </form>"#,
    );
    let a = window.document().by_id("a").unwrap();
    let b = window.document().by_id("b").unwrap();
    let r = window.document().by_id("r").unwrap();

    click(&mut window, b);
    assert!(checked(&mut window, b) && !checked(&mut window, a));

    click(&mut window, r);

    assert!(checked(&mut window, a), "the mount-time choice returns");
    assert!(!checked(&mut window, b));
}

#[test]
fn disabled_submit_button_does_not_submit() {
    let mut window = fixture(
        r#"<form id="f">
             <input name="x" value="1">
             <button id="go" type="submit" disabled>Go</button>
           </form>"#,
    );
    let form = window.document().by_id("f").unwrap();
    let go = window.document().by_id("go").unwrap();
    let log = submit_log(&mut window, form);

    click(&mut window, go);

    assert!(log.borrow().is_empty(), "a disabled submit button is inert");
}

#[test]
fn form_inside_a_shadow_tree_collects_and_submits() {
    let mut window = Window::from_html(r#"<div id="host"></div>"#);
    let host = window.document().by_id("host").unwrap();
    let shadow = window.document().dom_mut().attach_shadow(host);
    let form = window.document().create_element("form");
    window.document().append(shadow, form);
    let input = window.document().create_element("input");
    window.document().set_attribute(input, "name", "x");
    window.document().set_attribute(input, "value", "1");
    window.document().append(form, input);

    let data = window.form_data(form);
    assert_eq!(
        data.get("x"),
        Some("1"),
        "shadow-tree controls are collected"
    );

    let seen = Rc::new(RefCell::new(0u32));
    {
        let seen = seen.clone();
        window.add_event_listener(host, move |_w, ev| {
            if matches!(&ev.event, Event::Submit(_)) {
                *seen.borrow_mut() += 1;
            }
        });
    }
    window.request_submit(form);
    window.pump();
    assert_eq!(*seen.borrow(), 1, "the composed submit reaches the host");
}

#[test]
fn submit_event_bubbles_to_the_document() {
    let mut window = fixture(
        r#"<form id="f">
             <input name="x" value="1">
             <button id="go" type="submit">Go</button>
           </form>"#,
    );
    let root = window.document().root();
    let go = window.document().by_id("go").unwrap();
    let seen = Rc::new(RefCell::new(Vec::<FormData>::new()));
    {
        let seen = seen.clone();
        window.add_event_listener(root, move |_w, ev| {
            if let Event::Submit(data) = &ev.event {
                seen.borrow_mut().push(data.data.clone());
            }
        });
    }

    click(&mut window, go);

    assert_eq!(seen.borrow().len(), 1);
    assert_eq!(seen.borrow()[0].get("x"), Some("1"));
}

#[test]
fn file_requests_selection_and_resets_alongside_slider() {
    let mut w = fixture(
        r#"<form><input name="upload" type="file" value="ignored"><input id="level" name="level" type="range" min="1" max="10" step="2"></form>"#,
    );
    let form = w.document().query_selector("form").unwrap();
    let file = w.document().query_selector("input").unwrap();
    let range = w.document().query_selector("#level").unwrap();
    assert_eq!(w.form_data(form).get("level"), Some("5"));
    assert_eq!(w.form_data(form).get("upload"), None);
    w.add_event_listener(file, move |w, ev| {
        if let Event::Custom { name, .. } = &ev.event
            && name == "file-request"
        {
            widgets::set_file_name(w, file, "/private/example.txt");
        }
    });
    click(&mut w, file);
    assert_eq!(w.form_data(form).get("upload"), Some("example.txt"));
    w.focus(range);
    w.pump();
    key(&mut w, "End");
    assert_eq!(w.form_data(form).get("level"), Some("9"));
    w.request_reset(form);
    w.pump();
    assert_eq!(w.form_data(form).get("upload"), None);
    assert_eq!(w.form_data(form).get("level"), Some("5"));
}
