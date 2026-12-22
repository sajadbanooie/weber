//! The clipboard. The engine and widgets never touch the OS directly:
//! they go through the [`Clipboard`] trait, and the embedder plugs in
//! the platform clipboard (or keeps the in-memory default). With the
//! `clipboard` feature, [`os_clipboard`] adapts the OS clipboard via
//! arboard.
//!
//! Text only for now; richer `DataTransfer` MIME types are a
//! documented gap (docs/spec-coverage.md).

/// The embedder-owned clipboard. Methods take `&mut self`: platform
/// clipboards are stateful.
pub trait Clipboard {
    /// The current clipboard text, if any.
    fn get_text(&mut self) -> Option<String>;
    /// Replace the clipboard contents.
    fn set_text(&mut self, text: String);
}

/// In-memory clipboard — the default, and the right choice for tests
/// and headless embedding. Works within the app: copy from a
/// paragraph, paste into a field.
#[derive(Default)]
pub struct MemoryClipboard(String);

impl Clipboard for MemoryClipboard {
    fn get_text(&mut self) -> Option<String> {
        Some(self.0.clone()).filter(|s| !s.is_empty())
    }

    fn set_text(&mut self, text: String) {
        self.0 = text;
    }
}

/// The OS clipboard via arboard, or `None` when unavailable (no
/// display, missing platform support) — callers fall back to
/// [`MemoryClipboard`].
#[cfg(feature = "clipboard")]
pub fn os_clipboard() -> Option<Box<dyn Clipboard>> {
    struct Arboard(arboard::Clipboard);
    impl Clipboard for Arboard {
        fn get_text(&mut self) -> Option<String> {
            self.0.get_text().ok().filter(|s| !s.is_empty())
        }
        fn set_text(&mut self, text: String) {
            let _ = self.0.set_text(text);
        }
    }
    arboard::Clipboard::new()
        .ok()
        .map(|c| Box::new(Arboard(c)) as Box<dyn Clipboard>)
}
