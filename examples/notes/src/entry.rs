// Inkwell — a notes app on the weber framework.
//
// App architecture: a small store (Vec<Note>) behind Rc<RefCell>,
// listeners on the window as the entire "scripting" layer, and
// render helpers that rebuild the sidebar list via the DOM mutation
// surface. Saving is debounced with setTimeout (HTML §8.1 timers);
// the activity tab paints a canvas sparkline and a custom-paint
// component.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;
use ui::{Event, NodeId, Window};

const AUTOSAVE_DELAY: Duration = Duration::from_millis(700);
const WORD_GOAL: usize = 120;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Note {
    pub id: u64,
    pub title: String,
    pub body: String,
    pub updated: u64,
}

impl Note {
    fn words(&self) -> usize {
        self.body.split_whitespace().count()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Recent,
    Title,
    Longest,
}

struct App {
    notes: Vec<Note>,
    selected: Option<u64>,
    next_rev: u64,
    next_id: u64,
    store: Option<std::path::PathBuf>,
    filter: String,
    sort: Sort,
    dark: bool,
    autosave: Option<ui::TimerId>,
}

fn seed_notes() -> Vec<Note> {
    let seeds = [
        ("welcome to inkwell", "This is your notebook.\n\nEverything you type is autosaved — pause for a moment and watch the status bar flip from \"saving\" back to \"saved\".\n\nTry the sidebar: search filters the list, the sort menu reorders it, and the Activity tab draws a chart of your notes."),
        ("meeting notes", "Weekly sync, monday 10:00.\n\n- roadmap review: layout crate is stable\n- action item: write the release notes\n- question: do we ship the grid engine this cycle?\n\nNext week: demo day, bring a working build."),
        ("reading list", "Papers and articles to get through:\n\n1. \"You and Your Research\" — Hamming\n2. The CSS Transforms module level 1\n3. cosmic-text source, the shaping pipeline\n4. taffy: how the flex algorithm distributes space\n\nTake notes here as I read."),
        ("grocery run", "apples\nfigs\nrice\ncoffee beans\nolive oil\nbread flour\nyeast\nwalnuts\nhoney\nblack tea\n\nCheck the pantry for pasta before leaving."),
        ("trip planning", "Day 1: arrive, check in, evening walk by the river.\nDay 2: the old town, museum in the morning, market after lunch.\nDay 3: day trip to the mountains — pack water and the good boots.\nDay 4: slow morning, cafe with the view, fly home in the evening.\n\nBook the train early; prices jump the week before."),
        ("ideas", "A tiny note-taking app where the whole UI is a DOM rendered by Rust.\n\nWhat if the editor had focus mode — everything fades except the current paragraph?\n\nCould the activity chart animate between states when the sort order changes?"),
    ];
    seeds
        .iter()
        .enumerate()
        .map(|(i, (title, body))| Note {
            id: i as u64 + 1,
            title: title.to_string(),
            body: body.to_string(),
            updated: (seeds.len() - i) as u64,
        })
        .collect()
}

fn preview_of(body: &str) -> String {
    let one_line = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = one_line.chars().take(48).collect();
    if one_line.chars().count() > 48 {
        out.push('…');
    }
    out
}

fn by_id(w: &mut Window, id: &str) -> NodeId {
    w.document().by_id(id).unwrap_or_else(|| panic!("#{id} missing from the page"))
}

fn value_of(w: &mut Window, node: NodeId) -> String {
    w.document()
        .dom()
        .element(node)
        .and_then(|el| el.attr("value"))
        .unwrap_or("")
        .to_string()
}

fn set_save_state(w: &mut Window, text: &str, dirty: bool) {
    let node = by_id(w, "save-state");
    let doc = w.document();
    doc.set_text(node, text);
    if dirty {
        doc.add_class(node, "dirty");
    } else {
        doc.remove_class(node, "dirty");
    }
}

fn selected_note(app: &App) -> Option<&Note> {
    app.selected.and_then(|id| app.notes.iter().find(|n| n.id == id))
}

fn visible_notes(app: &App) -> Vec<Note> {
    let filter = app.filter.to_lowercase();
    let mut notes: Vec<Note> = app
        .notes
        .iter()
        .filter(|n| {
            filter.is_empty()
                || n.title.to_lowercase().contains(&filter)
                || n.body.to_lowercase().contains(&filter)
        })
        .cloned()
        .collect();
    match app.sort {
        Sort::Recent => notes.sort_by(|a, b| b.updated.cmp(&a.updated)),
        Sort::Title => notes.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase())),
        Sort::Longest => notes.sort_by_key(|n| std::cmp::Reverse(n.words())),
    }
    notes
}

fn update_stats(w: &mut Window, app: &Rc<RefCell<App>>) {
    // Word count is live: it follows the editor contents as you type.
    let editor = by_id(w, "editor");
    let live = value_of(w, editor);
    let words = live.split_whitespace().count();
    let (title, updated, chars) = {
        let app = app.borrow();
        match selected_note(&app) {
            Some(n) => (n.title.clone(), n.updated, n.body.chars().count()),
            None => (String::new(), 0, 0),
        }
    };

    let wc = by_id(w, "word-count");
    w.document().set_text(wc, format!("{words} words"));
    let meter = by_id(w, "meter");
    w.document().set_text(meter, format!("{words},{WORD_GOAL}"));
    let info = by_id(w, "info-body");
    w.document().set_text(
        info,
        if updated == 0 {
            "no note selected".to_string()
        } else {
            format!("\"{title}\" — {chars} characters, revision {updated}")
        },
    );
}

fn render_list(w: &mut Window, app: &Rc<RefCell<App>>) {
    let list = by_id(w, "note-list");
    let (notes, selected) = {
        let app = app.borrow();
        (visible_notes(&app), app.selected)
    };
    let doc = w.document();
    doc.replace_children(list, &[]);
    if notes.is_empty() {
        let hint = doc.create_element("div");
        doc.add_class(hint, "empty-hint");
        doc.set_text(hint, "no notes match — press “+ new note”");
        doc.append(list, hint);
    }
    for note in &notes {
        let item = doc.create_element("div");
        doc.add_class(item, "note-item");
        if Some(note.id) == selected {
            doc.add_class(item, "active");
        }
        doc.set_attribute(item, "data-id", &note.id.to_string());
        let title = doc.create_element("div");
        doc.add_class(title, "note-title");
        doc.set_text(title, if note.title.is_empty() { "untitled note" } else { &note.title });
        let preview = doc.create_element("div");
        doc.add_class(preview, "note-preview");
        doc.set_text(preview, preview_of(&note.body));
        doc.append(item, title);
        doc.append(item, preview);
        doc.append(list, item);
    }
}

fn load_editor(w: &mut Window, app: &Rc<RefCell<App>>) {
    let (title, body) = {
        let app = app.borrow();
        selected_note(&app)
            .map(|n| (n.title.clone(), n.body.clone()))
            .unwrap_or_default()
    };
    let title_node = by_id(w, "note-title");
    let editor = by_id(w, "editor");
    for node in [title_node, editor] {
        if app.borrow().selected.is_none() {
            w.set_attribute(node, "disabled", "");
        } else {
            w.remove_attribute(node, "disabled");
        }
    }
    w.set_attribute(title_node, "value", &title);
    w.set_attribute(editor, "value", &body);
    update_stats(w, app);
}

/// Persist the notebook to disk (write-then-rename).
fn persist(w: &mut Window, app: &Rc<RefCell<App>>) {
    let app = app.borrow();
    let Some(path) = &app.store else {
        set_save_state(w, "load failed – not saved", true);
        return;
    };
    match save_notes(path, &app.notes) {
        Ok(()) => set_save_state(w, "saved", false),
        Err(error) => {
            eprintln!("Cannot save {}: {error}", path.display());
            set_save_state(w, "save failed", true);
        }
    }
}

/// Write the editor contents back into the selected note.
fn save_now(w: &mut Window, app: &Rc<RefCell<App>>) {
    if app.borrow().selected.is_none() {
        // Retry a failed deletion of the last note.
        persist(w, app);
        return;
    }
    let title_node = by_id(w, "note-title");
    let editor = by_id(w, "editor");
    let title = value_of(w, title_node);
    let body = value_of(w, editor);
    let changed = {
        let mut app = app.borrow_mut();
        let Some(id) = app.selected else { return };
        let changed = {
            let Some(note) = app.notes.iter_mut().find(|n| n.id == id) else { return };
            let changed = note.title != title || note.body != body;
            if changed {
                note.title = title;
                note.body = body;
            }
            changed
        };
        if changed {
            app.next_rev = app.next_rev.saturating_add(1);
            let rev = app.next_rev;
            app.notes.iter_mut().find(|n| n.id == id).unwrap().updated = rev;
        }
        changed
    };
    if changed {
        render_list(w, app);
    }
    // Ctrl+S must also retry an unchanged edit after a failed write.
    persist(w, app);
    update_stats(w, app);
}

fn schedule_autosave(w: &mut Window, app: &Rc<RefCell<App>>) {
    let pending = app.borrow_mut().autosave.take();
    if let Some(timer) = pending {
        w.clear_timer(timer);
    }
    set_save_state(w, "saving…", true);
    update_stats(w, app);
    let app2 = app.clone();
    let timer = w.set_timeout(
        move |w| {
            app2.borrow_mut().autosave = None;
            save_now(w, &app2);
        },
        AUTOSAVE_DELAY,
    );
    app.borrow_mut().autosave = Some(timer);
}

fn select_note(w: &mut Window, app: &Rc<RefCell<App>>, id: u64) {
    if app.borrow().selected == Some(id) {
        return;
    }
    // Preserve unsaved edits in the note being left.
    let pending = app.borrow_mut().autosave.take();
    if let Some(timer) = pending {
        w.clear_timer(timer);
        save_now(w, app);
    }
    app.borrow_mut().selected = Some(id);
    load_editor(w, app);
    render_list(w, app);
}

fn new_note(w: &mut Window, app: &Rc<RefCell<App>>) {
    let pending = app.borrow_mut().autosave.take();
    if let Some(timer) = pending {
        w.clear_timer(timer);
        save_now(w, app);
    }
    {
        let mut app = app.borrow_mut();
        app.next_id = app.next_id.wrapping_add(1);
        while app.notes.iter().any(|note| note.id == app.next_id) {
            app.next_id = app.next_id.wrapping_add(1);
        }
        let id = app.next_id;
        app.next_rev = app.next_rev.saturating_add(1);
        let rev = app.next_rev;
        app.notes.insert(
            0,
            Note { id, title: String::new(), body: String::new(), updated: rev },
        );
        app.selected = Some(id);
    }
    load_editor(w, app);
    render_list(w, app);
    persist(w, app);
    let title = by_id(w, "note-title");
    w.focus(title);
}

fn delete_selected(w: &mut Window, app: &Rc<RefCell<App>>) {
    {
        let mut app = app.borrow_mut();
        let Some(id) = app.selected else { return };
        if let Some(timer) = app.autosave.take() {
            w.clear_timer(timer);
        }
        app.notes.retain(|n| n.id != id);
        app.selected = app.notes.first().map(|n| n.id);
    }
    persist(w, app);
    load_editor(w, app);
    render_list(w, app);
}

// ---- persistence -------------------------------------------------------------

#[cfg(not(test))]
fn store_path() -> std::path::PathBuf {
    std::env::var_os("INKWELL_STORE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "inkwell-notes.json".into())
}

#[cfg(test)]
thread_local! {
    pub static TEST_STORE: RefCell<Option<std::path::PathBuf>> = const { RefCell::new(None) };
}

#[cfg(test)]
fn store_path() -> std::path::PathBuf {
    TEST_STORE.take().expect("supply a temporary notebook before boot")
}

pub fn save_notes(path: &std::path::Path, notes: &[Note]) -> std::io::Result<()> {
    // Keep the staging file on the same filesystem for atomic replacement.
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(std::path::Path::new(".")))?;
    serde_json::to_writer_pretty(&mut tmp, notes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

pub fn load_notes(path: &std::path::Path) -> std::io::Result<Vec<Note>> {
    let bytes = std::fs::read(path)?;
    let notes: Vec<Note> = serde_json::from_slice(&bytes)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
    let mut ids = std::collections::HashSet::new();
    if notes.iter().any(|note| !ids.insert(note.id)) {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "duplicate note ID"));
    }
    Ok(notes)
}

pub fn main(window: &mut Window) {
    let path = store_path();
    let (notes, store, seed) = match load_notes(&path) {
        Ok(notes) => (notes, Some(path), false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            (seed_notes(), Some(path), true)
        }
        Err(error) => {
            // Never replace a notebook we could not read, even on a later autosave.
            eprintln!("Cannot load {}: {error}", path.display());
            (Vec::new(), None, false)
        }
    };
    let next_id = notes.iter().map(|n| n.id).max().unwrap_or(0);
    let next_rev = notes.iter().map(|n| n.updated).max().unwrap_or(0);
    let selected = notes.first().map(|n| n.id);
    let app = Rc::new(RefCell::new(App {
        notes,
        selected,
        next_rev,
        next_id,
        store,
        filter: String::new(),
        sort: Sort::Recent,
        dark: false,
        autosave: None,
    }));

    // The word-meter: a custom-paint component whose tag text is the
    // data ("words,goal") — painted as a progress bar with a label.
    window.register_component("word-meter", |host, window| {
        struct Meter {
            host: NodeId,
            words: usize,
            goal: usize,
        }
        impl Meter {
            fn sync(&mut self, window: &mut Window) {
                let text = window.document().text_content(self.host);
                let mut parts = text.split(',');
                self.words = parts.next().and_then(|p| p.trim().parse().ok()).unwrap_or(0);
                self.goal = parts.next().and_then(|p| p.trim().parse().ok()).unwrap_or(1).max(1);
            }
        }
        impl ui::Component for Meter {
            fn paint(&self, ctx: &mut ui::Canvas2d, width: f32, height: f32) -> bool {
                let frac = (self.words as f32 / self.goal as f32).min(1.0);
                let bar_h = 10.0;
                let bar_y = (height - bar_h) / 2.0 + 4.0;
                ctx.fill_rect(8.0, bar_y, width - 16.0, bar_h, [0.85, 0.87, 0.92, 1.0]);
                ctx.fill_rect(8.0, bar_y, (width - 16.0) * frac, bar_h, [0.29, 0.42, 0.97, 1.0]);
                ctx.fill_text(
                    8.0,
                    12.0,
                    &format!("{} / {} words", self.words, self.goal),
                    11.0,
                    [0.42, 0.45, 0.55, 1.0],
                );
                true
            }
            fn on_text_changed(&mut self, window: &mut Window) {
                self.sync(window);
                window.request_repaint();
            }
        }
        let mut meter = Meter { host, words: 0, goal: 1 };
        meter.sync(window);
        Box::new(meter)
    });

    // The activity sparkline: one bar per note, word count on the
    // vertical axis. Re-paints with the scene, so it always reflects
    // the store.
    if let Some(spark) = window.document().by_id("spark") {
        let app = app.clone();
        window.document().set_canvas_painter(spark, move |ctx| {
            let app = app.borrow();
            let max = app.notes.iter().map(|n| n.words()).max().unwrap_or(1).max(1) as f32;
            let n = app.notes.len().max(1) as f32;
            ctx.fill_rect(0.0, 0.0, 196.0, 48.0, [0.0, 0.0, 0.0, 0.0]);
            for (i, note) in app.notes.iter().enumerate() {
                let bw = 196.0 / n;
                let h = 44.0 * note.words() as f32 / max;
                let selected = app.selected == Some(note.id);
                let color = if selected { [0.29, 0.42, 0.97, 1.0] } else { [0.62, 0.69, 0.9, 1.0] };
                ctx.fill_rect(i as f32 * bw + 1.5, 46.0 - h, (bw - 3.0).max(2.0), h, color);
            }
        });
    }

    // One delegated listener on the list: walk up from the click
    // target to the .note-item carrying data-id.
    let list = by_id(window, "note-list");
    {
        let app = app.clone();
        window.add_event_listener(list, move |w, ev| {
            let Event::Click(_) = &ev.event else { return };
            let mut node = ev.target();
            let id = loop {
                let Some(n) = node else { return };
                let doc = w.document();
                if doc.has_class(n, "note-item") {
                    let id = doc
                        .dom()
                        .element(n)
                        .and_then(|el| el.attr("data-id"))
                        .and_then(|v| v.parse().ok());
                    break id;
                }
                node = doc.dom().parent(n);
                if node == Some(list) {
                    break None;
                }
            };
            if let Some(id) = id {
                select_note(w, &app, id);
            }
        });
    }

    // Editor input → debounce autosave + live stats.
    for id in ["note-title", "editor"] {
        let node = by_id(window, id);
        let app = app.clone();
        window.add_event_listener(node, move |w, ev| {
            let Event::Input(_) = &ev.event else { return };
            schedule_autosave(w, &app);
        });
    }

    // Search filters the list as you type.
    let search = by_id(window, "search");
    {
        let app = app.clone();
        window.add_event_listener(search, move |w, ev| {
            let Event::Input(_) = &ev.event else { return };
            app.borrow_mut().filter = value_of(w, search);
            render_list(w, &app);
        });
    }

    // The sort select reorders the list.
    let sort = by_id(window, "sort");
    {
        let app = app.clone();
        window.add_event_listener(sort, move |w, ev| {
            let Event::Input(_) = &ev.event else { return };
            let value = value_of(w, sort);
            app.borrow_mut().sort = match value.as_str() {
                "title" => Sort::Title,
                "longest" => Sort::Longest,
                _ => Sort::Recent,
            };
            render_list(w, &app);
        });
    }

    let new_note_btn = by_id(window, "new-note");
    {
        let app = app.clone();
        window.add_event_listener(new_note_btn, move |w, ev| {
            let Event::Click(_) = &ev.event else { return };
            new_note(w, &app);
        });
    }

    let delete = by_id(window, "delete");
    {
        let app = app.clone();
        window.add_event_listener(delete, move |w, ev| {
            let Event::Click(_) = &ev.event else { return };
            delete_selected(w, &app);
        });
    }

    // Theme toggle on the app root.
    let theme = by_id(window, "theme");
    {
        let app = app.clone();
        window.add_event_listener(theme, move |w, ev| {
            let Event::Click(_) = &ev.event else { return };
            let dark = {
                let mut app = app.borrow_mut();
                app.dark = !app.dark;
                app.dark
            };
            let root = by_id(w, "app");
            let doc = w.document();
            if dark {
                doc.add_class(root, "dark");
            } else {
                doc.remove_class(root, "dark");
            }
            doc.set_text(theme, if dark { "light" } else { "dark" });
        });
    }

    // Shortcuts dialog.
    let dialog = by_id(window, "shortcuts");
    let help = by_id(window, "help");
    window.add_event_listener(help, move |w, ev| {
        let Event::Click(_) = &ev.event else { return };
        w.set_attribute(dialog, "open", "true");
    });
    let close = by_id(window, "close-shortcuts");
    window.add_event_listener(close, move |w, ev| {
        let Event::Click(_) = &ev.event else { return };
        w.set_attribute(dialog, "open", "false");
    });

    // App-level shortcuts: Ctrl+N new note, Ctrl+S save now.
    let root = window.document().root();
    {
        let app = app.clone();
        window.add_event_listener(root, move |w, ev| {
            let Event::KeyDown(d) = &ev.event else { return };
            if !d.modifiers.ctrl {
                return;
            }
            match d.key.as_str() {
                "n" | "N" => {
                    ev.prevent_default();
                    new_note(w, &app);
                }
                "s" | "S" => {
                    ev.prevent_default();
                    let pending = app.borrow_mut().autosave.take();
                    if let Some(timer) = pending {
                        w.clear_timer(timer);
                    }
                    save_now(w, &app);
                }
                _ => {}
            }
        });
    }

    if seed {
        persist(window, &app);
    } else if app.borrow().store.is_none() {
        set_save_state(window, "load failed – not saved", true);
    } else {
        set_save_state(window, "saved", false);
    }
    // Initial paint: select the first note.
    load_editor(window, &app);
    render_list(window, &app);
}
