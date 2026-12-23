//! Each boot explicitly consumes a private notebook path.
pub fn boot(path: &std::path::Path) -> ui::Window {
    super::entry::TEST_STORE.set(Some(path.to_owned()));
    super::window()
}
