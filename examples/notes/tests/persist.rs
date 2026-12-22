//! Persistence: the notebook survives restarts, via a JSON file on
//! disk (`INKWELL_STORE` overrides the location).

include!(concat!(env!("OUT_DIR"), "/app.rs"));

fn app_window() -> ui::Window {
    window()
}

fn temp_store(tag: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("inkwell-test-{tag}-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

fn titles(window: &mut ui::Window) -> Vec<String> {
    let list = window.document().by_id("note-list").unwrap();
    let items = window.document().dom().children(list).to_vec();
    items
        .iter()
        .filter_map(|item| {
            let title = window.document().dom().children(*item).first().copied()?;
            let text = window.document().dom().children(title).first().copied()?;
            window.document().dom().text(text).map(str::to_string)
        })
        .collect()
}

// One test function: the store path is a process-global env var, so
// the scenarios run sequentially, never in parallel threads.
#[test]
fn boots_from_the_saved_notebook_and_persists_edits() {
    let store = temp_store("roundtrip");
    std::fs::write(
        &store,
        r#"[
  {"id": 1, "updated": 5, "title": "saved \"quoted\" note", "body": "line one\nline two with \\backslash"}
]
"#,
    )
    .unwrap();
    // Point the app at the fixture BEFORE booting.
    unsafe { std::env::set_var("INKWELL_STORE", &store) };

    let mut window = window();
    window.set_viewport(1000.0, 700.0);
    window.pump();
    window.scene();

    // The saved note boots instead of the seeds.
    let list = titles(&mut window);
    assert_eq!(list, vec!["saved \"quoted\" note".to_string()], "{list:?}");
    let editor = window.document().by_id("editor").unwrap();
    let body = window
        .document()
        .dom()
        .element(editor)
        .and_then(|el| el.attr("value"))
        .unwrap()
        .to_string();
    assert_eq!(
        body, "line one\nline two with \\backslash",
        "escapes round-trip"
    );

    // Edit + autosave: the file is rewritten with the change.
    window.focus(editor);
    window.pump();
    window.dispatch(ui::Event::KeyDown(ui::KeyData {
        target: Some(editor),
        key: "x".into(),
        code: String::new(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers::NONE,
        repeat: false,
    }));
    window.pump();
    window.advance_time(std::time::Duration::from_millis(900));
    window.pump();
    let saved = std::fs::read_to_string(&store).unwrap();
    assert!(
        saved.contains("line two with \\\\backslashx"),
        "edit persisted: {saved}"
    );
    assert!(
        saved.contains("\\\"quoted\\\""),
        "quotes stay escaped: {saved}"
    );

    // A second boot sees the edited notebook (no seed fallback).
    let mut window2 = app_window();
    window2.set_viewport(1000.0, 700.0);
    window2.pump();
    window2.scene();
    let editor2 = window2.document().by_id("editor").unwrap();
    let body2 = window2
        .document()
        .dom()
        .element(editor2)
        .and_then(|el| el.attr("value"))
        .unwrap()
        .to_string();
    assert!(body2.ends_with("backslashx"), "second boot loads the edit");

    unsafe { std::env::remove_var("INKWELL_STORE") };
    let _ = std::fs::remove_file(&store);

    // A missing store seeds and gets created.
    let store2 = temp_store("fresh");
    unsafe { std::env::set_var("INKWELL_STORE", &store2) };
    let mut window3 = app_window();
    window3.set_viewport(1000.0, 700.0);
    window3.pump();
    window3.scene();
    assert_eq!(titles(&mut window3).len(), 6, "seeded notebook");
    let saved2 = std::fs::read_to_string(&store2).expect("store created on first boot");
    assert!(
        saved2.contains("welcome to inkwell"),
        "seeds persisted: {saved2}"
    );
    unsafe { std::env::remove_var("INKWELL_STORE") };
    let _ = std::fs::remove_file(&store2);
}

#[test]
fn codec_directly() {
    let store = temp_store("codec");
    let notes = vec![entry::Note {
        id: 1,
        title: "saved \"quoted\" note".into(),
        body: "line one\nline two with \\backslash".into(),
        updated: 5,
    }];
    entry::save_notes(&store, &notes);
    let loaded = entry::load_notes(&store);
    println!("loaded: {loaded:?}");
    let loaded = loaded.expect("parse");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].title, notes[0].title);
    assert_eq!(loaded[0].body, notes[0].body);
    let _ = std::fs::remove_file(&store);
}
