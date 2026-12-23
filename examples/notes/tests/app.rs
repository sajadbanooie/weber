//! Inkwell end-to-end tests: boot, editing + autosave (virtual
//! clock), sidebar interactions (click/search/sort/new/delete), the
//! theme toggle, and the shortcuts dialog.

use std::time::Duration;

mod common;

include!(concat!(env!("OUT_DIR"), "/app.rs"));

const VIEWPORT: (f32, f32) = (1000.0, 700.0);

fn boot_isolated() -> (ui::Window, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    (boot_app(dir.path()), dir)
}

fn boot_app(dir: &std::path::Path) -> ui::Window {
    let mut window = common::boot(&dir.join("notes.json"));
    window.set_viewport(VIEWPORT.0, VIEWPORT.1);
    window.pump();
    window.scene();
    window
}

fn list_children(window: &mut ui::Window) -> Vec<ui::NodeId> {
    let list = window.document().by_id("note-list").unwrap();
    window.document().dom().children(list).to_vec()
}

fn item_titles(window: &mut ui::Window) -> Vec<String> {
    let list = window.document().by_id("note-list").unwrap();
    let items = window.document().dom().children(list).to_vec();
    let mut titles = Vec::new();
    for item in items {
        let dom = window.document().dom();
        let Some(title) = dom.children(item).first().copied() else {
            continue;
        };
        let Some(text) = dom.children(title).first().copied() else {
            continue;
        };
        if let Some(t) = dom.text(text) {
            titles.push(t.to_string());
        }
    }
    titles
}

fn value_of(window: &mut ui::Window, id: &str) -> String {
    let node = window.document().by_id(id).unwrap();
    window
        .document()
        .dom()
        .element(node)
        .and_then(|el| el.attr("value"))
        .unwrap_or("")
        .to_string()
}

fn text_of(window: &mut ui::Window, id: &str) -> String {
    let node = window.document().by_id(id).unwrap();
    window.document().text_content(node)
}

/// Find the layout box carrying exactly `needle` as its text.
fn find_text(lb: &ui::layout::LayoutBox, needle: &str, out: &mut Option<ui::layout::LayoutBox>) {
    if lb.text.as_ref().is_some_and(|t| t.content == needle) {
        *out = Some(lb.clone());
    }
    for c in &lb.children {
        find_text(c, needle, out);
    }
}

/// Click the first layout box whose text contains `needle`.
fn click_text(window: &mut ui::Window, needle: &str) {
    click_impl(window, needle, false);
}

/// Click the layout box whose text is exactly `needle`.
fn click_exact(window: &mut ui::Window, needle: &str) {
    click_impl(window, needle, true);
}

fn click_impl(window: &mut ui::Window, needle: &str, exact: bool) {
    let layout = window.document().layout_tree(VIEWPORT).clone();
    let mut hit = None;
    if exact {
        find_text(&layout, needle, &mut hit);
    } else {
        find_text_contains(&layout, needle, &mut hit);
    }
    let b = hit.unwrap_or_else(|| panic!("no layout box containing {needle:?}"));
    let point = (b.x + 4.0, b.y + b.height / 2.0);
    let target = window
        .hit_test(point)
        .unwrap_or_else(|| panic!("hit at {point:?}"));
    let data = |buttons: u16| ui::MouseData {
        target: Some(target),
        x: point.0,
        y: point.1,
        button: ui::MouseButton::Left,
        buttons,
        modifiers: ui::Modifiers::NONE,
        detail: 1,
        related_target: None,
    };
    for ev in [
        ui::Event::MouseDown(data(1)),
        ui::Event::MouseUp(data(0)),
        ui::Event::Click(data(0)),
    ] {
        window.dispatch(ev);
        window.pump();
    }
}

fn find_text_contains(
    lb: &ui::layout::LayoutBox,
    needle: &str,
    out: &mut Option<ui::layout::LayoutBox>,
) {
    if out.is_none() && lb.text.as_ref().is_some_and(|t| t.content.contains(needle)) {
        *out = Some(lb.clone());
    }
    for c in &lb.children {
        if out.is_none() {
            find_text_contains(c, needle, out);
        }
    }
}

/// Type `text` into `id` as real key events against the focused
/// widget, the way winit would deliver them.
fn type_text(window: &mut ui::Window, id: &str, text: &str) {
    let node = window.document().by_id(id).unwrap();
    window.focus(node);
    window.pump();
    for ch in text.chars() {
        let key = ch.to_string();
        window.dispatch(ui::Event::KeyDown(ui::KeyData {
            target: Some(node),
            key,
            code: String::new(),
            location: ui::KeyLocation::Standard,
            modifiers: ui::Modifiers::NONE,
            repeat: false,
        }));
        window.pump();
    }
}

#[test]
fn boots_with_seeded_notes() {
    let (mut window, _guard) = boot_isolated();
    // Six seeded notes, most-recent first.
    let titles = item_titles(&mut window);
    assert_eq!(titles.len(), 6, "seeded list: {titles:?}");
    assert_eq!(titles[0], "welcome to inkwell");
    // The first note is loaded into the editor.
    assert!(value_of(&mut window, "editor").contains("your notebook"));
    assert_eq!(value_of(&mut window, "note-title"), "welcome to inkwell");
    // Stats row is populated.
    assert!(text_of(&mut window, "word-count").contains("words"));
    assert_eq!(text_of(&mut window, "save-state"), "saved");
}

#[test]
fn typing_autosaves_after_the_debounce() {
    let (mut window, _guard) = boot_isolated();
    let before = item_titles(&mut window);
    let title = window.document().by_id("note-title").unwrap();
    window.focus(title);
    window.pump();
    window.dispatch(ui::Event::KeyDown(ui::KeyData {
        target: Some(title),
        key: "Home".into(),
        code: "Home".into(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers::NONE,
        repeat: false,
    }));
    window.pump();
    type_text(&mut window, "note-title", "my ");
    // Immediately: dirty state, not yet saved into the list.
    assert_eq!(text_of(&mut window, "save-state"), "saving…");
    assert_eq!(item_titles(&mut window), before, "list not re-rendered yet");
    // After the debounce the note is written back.
    window.advance_time(Duration::from_millis(900));
    window.pump();
    assert_eq!(text_of(&mut window, "save-state"), "saved");
    assert_eq!(item_titles(&mut window)[0], "my welcome to inkwell");
}

#[test]
fn clicking_a_note_loads_it() {
    let (mut window, _guard) = boot_isolated();
    click_text(&mut window, "grocery run");
    assert_eq!(value_of(&mut window, "note-title"), "grocery run");
    assert!(value_of(&mut window, "editor").contains("olive oil"));
}

#[test]
fn unsaved_edits_survive_switching_notes() {
    let (mut window, _guard) = boot_isolated();
    type_text(&mut window, "editor", "draft words ");
    // Switch away before the autosave fires: the pending save is
    // flushed first.
    click_text(&mut window, "grocery run");
    click_text(&mut window, "welcome to inkwell");
    assert!(value_of(&mut window, "editor").contains("draft words"));
}

#[test]
fn search_filters_the_list() {
    let (mut window, _guard) = boot_isolated();
    type_text(&mut window, "search", "grocery");
    let titles = item_titles(&mut window);
    assert_eq!(
        titles,
        vec!["grocery run".to_string()],
        "filtered: {titles:?}"
    );
    // Clearing the search restores the list.
    let search = window.document().by_id("search").unwrap();
    window.set_attribute(search, "value", "");
    window.dispatch(ui::Event::Input(ui::InputData {
        target: Some(search),
        kind: ui::InputKind::DeleteContentBackward,
        data: None,
        is_composing: false,
    }));
    window.pump();
    assert_eq!(item_titles(&mut window).len(), 6);
}

#[test]
fn sort_select_reorders_the_list() {
    let (mut window, _guard) = boot_isolated();
    let sort = window.document().by_id("sort").unwrap();
    window.set_attribute(sort, "value", "title");
    window.dispatch(ui::Event::Input(ui::InputData {
        target: Some(sort),
        kind: ui::InputKind::Other("select".into()),
        data: None,
        is_composing: false,
    }));
    window.pump();
    let titles = item_titles(&mut window);
    let mut sorted = titles.clone();
    sorted.sort_by_key(|t| t.to_lowercase());
    assert_eq!(titles, sorted, "alphabetical order: {titles:?}");
}

#[test]
fn release_smoke_creates_edits_and_reopens_a_note() {
    let (mut window, _guard) = boot_isolated();
    click_text(&mut window, "+ new note");
    let titles = item_titles(&mut window);
    assert_eq!(titles.len(), 7);
    assert_eq!(titles[0], "untitled note");
    type_text(&mut window, "note-title", "fresh idea");
    type_text(&mut window, "editor", "Write the release notes.");
    window.advance_time(Duration::from_millis(900));
    window.pump();
    assert_eq!(item_titles(&mut window)[0], "fresh idea");
    drop(window);

    let mut reopened = boot_app(_guard.path());
    assert_eq!(item_titles(&mut reopened).len(), 7);
    assert_eq!(value_of(&mut reopened, "note-title"), "fresh idea");
    assert_eq!(
        value_of(&mut reopened, "editor"),
        "Write the release notes."
    );
}

#[test]
fn delete_removes_the_selected_note() {
    let (mut window, _guard) = boot_isolated();
    click_text(&mut window, "grocery run");
    click_text(&mut window, "delete note");
    let titles = item_titles(&mut window);
    assert_eq!(titles.len(), 5, "{titles:?}");
    assert!(!titles.contains(&"grocery run".to_string()));
    // The selection fell back to another note, loaded in the editor.
    assert!(!value_of(&mut window, "editor").is_empty());
}

#[test]
fn theme_toggle_switches_dark_mode() {
    let (mut window, _guard) = boot_isolated();
    let app = window.document().by_id("app").unwrap();
    assert!(!window.document().has_class(app, "dark"));
    click_text(&mut window, "dark");
    assert!(window.document().has_class(app, "dark"));
    click_text(&mut window, "light");
    assert!(!window.document().has_class(app, "dark"));
}

#[test]
fn shortcuts_dialog_opens_and_closes() {
    let (mut window, _guard) = boot_isolated();
    let dialog = window.document().by_id("shortcuts").unwrap();
    click_text(&mut window, "shortcuts");
    let open = window
        .document()
        .dom()
        .element(dialog)
        .and_then(|el| el.attr("open"))
        .map(str::to_string);
    assert_eq!(open.as_deref(), Some("true"));
    // The compiled component rendered its shortcut list inside.
    let texts: Vec<_> = window
        .scene()
        .texts
        .iter()
        .map(|t| t.content.clone())
        .collect();
    assert!(
        texts.iter().any(|t| t.contains("Ctrl+N")),
        "shortcuts rendered: {texts:?}"
    );
    click_exact(&mut window, "close");
    let open = window
        .document()
        .dom()
        .element(dialog)
        .and_then(|el| el.attr("open"))
        .map(str::to_string);
    assert_eq!(open.as_deref(), Some("false"));
}

#[test]
fn activity_tab_shows_the_sparkline() {
    let (mut window, _guard) = boot_isolated();
    click_text(&mut window, "Activity");
    let texts: Vec<_> = window
        .scene()
        .texts
        .iter()
        .map(|t| t.content.clone())
        .collect();
    assert!(
        texts.iter().any(|t| t.contains("words per note")),
        "activity panel visible: {texts:?}"
    );
}

#[test]
fn hovering_a_note_items_child_matches_item_hover() {
    // CSS: `:hover` applies to the element under the cursor AND its
    // ancestors — hovering the title text inside a .note-item must
    // fire the item's hover border.
    let (mut window, _guard) = boot_isolated();
    let layout = window.document().layout_tree(VIEWPORT).clone();
    let mut hit = None;
    find_text(&layout, "welcome to inkwell", &mut hit);
    let b = hit.expect("note title in layout");
    let point = (b.x + 4.0, b.y + b.height / 2.0);
    let target = window.hit_test(point).expect("hit the title");
    window.dispatch(ui::Event::MouseMove(ui::MouseData {
        target: Some(target),
        x: point.0,
        y: point.1,
        button: ui::MouseButton::Left,
        buttons: 0,
        modifiers: ui::Modifiers::NONE,
        detail: 0,
        related_target: None,
    }));
    window.pump();
    let scene = window.scene();
    // #4a6cf7 is the .note-item:hover border color.
    let hover_blue = [0.29, 0.42, 0.97, 1.0];
    let matches = scene
        .rects
        .iter()
        .filter(|r| {
            r.border_color[0]
                .iter()
                .zip(hover_blue)
                .all(|(a, b)| (a - b).abs() < 0.02)
        })
        .count();
    assert!(matches > 0, "a .note-item shows its :hover border");
}

#[test]
fn failed_autosave_can_be_retried_without_another_edit() {
    let (mut window, dir) = boot_isolated();
    let path = dir.path().join("notes.json");
    // A directory at the destination reliably blocks replacement even as root.
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    type_text(&mut window, "editor", "retry me");
    window.advance_time(Duration::from_millis(900));
    window.pump();
    assert_eq!(text_of(&mut window, "save-state"), "save failed");
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    std::fs::remove_dir(&path).unwrap();
    let editor = window.document().by_id("editor").unwrap();
    window.dispatch(ui::Event::KeyDown(ui::KeyData {
        target: Some(editor),
        key: "s".into(),
        code: "KeyS".into(),
        location: ui::KeyLocation::Standard,
        modifiers: ui::Modifiers {
            ctrl: true,
            ..ui::Modifiers::NONE
        },
        repeat: false,
    }));
    window.pump();
    assert_eq!(text_of(&mut window, "save-state"), "saved");
    assert!(
        entry::load_notes(&path).unwrap()[0]
            .body
            .contains("retry me")
    );
}

#[test]
fn invalid_notebook_is_preserved_even_after_creating_a_note() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.json");
    let broken = r#"[{"id":1,"updated":1,"body":"","title":"intact"},"#;
    std::fs::write(&path, broken).unwrap();
    let mut window = boot_app(dir.path());
    assert_eq!(
        text_of(&mut window, "save-state"),
        "load failed – not saved"
    );
    click_text(&mut window, "+ new note");
    assert_eq!(
        text_of(&mut window, "save-state"),
        "load failed – not saved"
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), broken);
}

#[test]
fn seed_write_failure_is_visible() {
    let dir = tempfile::tempdir().unwrap();
    let mut window = boot_app(&dir.path().join("missing"));
    assert_eq!(text_of(&mut window, "save-state"), "save failed");
}

#[test]
fn empty_notebook_stays_empty_on_restart() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("notes.json"), "[]").unwrap();
    let mut window = boot_app(dir.path());
    assert!(item_titles(&mut window).is_empty());
    click_text(&mut window, "+ new note");
    type_text(&mut window, "editor", "first");
    window.advance_time(Duration::from_millis(900));
    window.pump();
    assert_eq!(value_of(&mut boot_app(dir.path()), "editor"), "first");
}
