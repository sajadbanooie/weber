//! weber app builder — the build.rs platform.
//!
//! Apps call [`Builder`] from their `build.rs` to generate the boot
//! module (`$OUT_DIR/app.rs` by default): the first page, the
//! component/document compiles, image assets, and the Rust entry
//! point. With `.shell()`, the module also gets `run()` — the whole
//! platform event loop ([`mod@run`], the `run` feature), so the app's
//! `src/main.rs` is three lines:
//!
//! ```no_run
//! // build.rs
//! app::Builder::new()
//!     .page("ui/index.html")       // the first page
//!     .sources("ui/components")    // *.component.html / *.document.html, recursive
//!     .assets("assets")            // each file is an <img src="stem"> key
//!     .entry("src/entry.rs")       // a Rust file with `pub fn main(window: &mut ui::Window)`
//!     .generate();
//! ```
//!
//! ```ignore
//! // src/main.rs — with `.shell()` in build.rs, this is the whole file:
//! include!(concat!(env!("OUT_DIR"), "/app.rs"));
//!
//! fn main() {
//!     run(); // generated: window() + the platform shell (app/run feature)
//! }
//! ```
//!
//! Without the shell, the generated `window()` constructor hands the
//! booted window to whatever event loop the embedder writes.
//!
//! The generated module assumes the app depends on `ui` and `widgets`,
//! and — with the shell — `app` with the `run` feature.

use std::path::{Path, PathBuf};

pub use compiler::Backend;
#[cfg(feature = "run")]
pub use run::{RunConfig, run};
#[cfg(feature = "run")]
mod accessibility;
#[cfg(feature = "run")]
mod run;

/// The app builder. See the crate docs for the contract.
pub struct Builder {
    page: Option<PathBuf>,
    entry: Option<PathBuf>,
    sources: Vec<PathBuf>,
    assets: Vec<PathBuf>,
    backend: Backend,
    os_clipboard: bool,
    visible_dir: Option<PathBuf>,
    out_name: String,
    title: String,
    shell: bool,
}

impl Builder {
    pub fn new() -> Self {
        Builder {
            page: None,
            entry: None,
            sources: Vec::new(),
            assets: Vec::new(),
            backend: Backend::Engine,
            os_clipboard: false,
            visible_dir: None,
            out_name: "app.rs".to_string(),
            title: "weber app".to_string(),
            shell: false,
        }
    }

    /// The HTML file that is the app's first page.
    pub fn page(mut self, path: impl Into<PathBuf>) -> Self {
        self.page = Some(path.into());
        self
    }

    /// The Rust entry-point file: must define
    /// `pub fn main(window: &mut ui::Window)`. It runs at boot, after
    /// widgets/components/scripts/assets are in place, and typically
    /// registers event listeners (`window.add_event_listener`).
    pub fn entry(mut self, path: impl Into<PathBuf>) -> Self {
        self.entry = Some(path.into());
        self
    }

    /// A directory (scanned recursively) or single file with
    /// `*.component.html` / `*.document.html` sources to compile.
    /// Repeatable.
    pub fn sources(mut self, path: impl Into<PathBuf>) -> Self {
        self.sources.push(path.into());
        self
    }

    /// A directory (or single file) of image assets; each file
    /// becomes available to `<img src="…">` under its file STEM
    /// (`assets/logo.png` → `src="logo"`). Repeatable.
    pub fn assets(mut self, path: impl Into<PathBuf>) -> Self {
        self.assets.push(path.into());
        self
    }

    /// The component compilation backend (engine / code / macro).
    pub fn backend(mut self, backend: Backend) -> Self {
        self.backend = backend;
        self
    }

    /// Have `boot` plug in the OS clipboard when available. Requires
    /// the `clipboard` feature of the `ui` crate in the app.
    pub fn os_clipboard(mut self) -> Self {
        self.os_clipboard = true;
        self
    }

    /// Also write generated files into this directory (relative to
    /// the app crate root) — the compiled form of each component is a
    /// first-class, readable artifact.
    pub fn visible_dir(mut self, path: impl Into<PathBuf>) -> Self {
        self.visible_dir = Some(path.into());
        self
    }

    /// The boot module's file name in `OUT_DIR` (default `app.rs`).
    pub fn out_name(mut self, name: impl Into<String>) -> Self {
        self.out_name = name.into();
        self
    }

    /// The app window's title (used by the generated shell `run()`).
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// Generate a `run()` function: `window()` plus the platform shell
    /// (`app::run`, the winit/wgpu event loop). The app must then depend
    /// on `app` with the `run` feature; `src/main.rs` becomes just
    /// `include!(...)` + `fn main() { run(); }`. Requires a page.
    pub fn shell(mut self) -> Self {
        self.shell = true;
        self
    }

    /// Generate everything. Call from `build.rs`.
    pub fn generate(self) {
        let out_dir =
            PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR is only set for build scripts"));
        self.generate_into(&out_dir);
    }

    /// Generate into an explicit directory (the engine of
    /// [`Builder::generate`]; useful for tests).
    pub fn generate_into(self, out_dir: &Path) {
        assert!(
            !self.shell || self.page.is_some(),
            "the shell needs a page (the generated run() calls window())"
        );
        // Compile the component/document sources.
        let mut inputs = Vec::new();
        for src in &self.sources {
            let src = src.as_path();
            if src.is_dir() {
                scan(src, &mut inputs);
            } else {
                inputs.push(src.to_path_buf());
            }
        }
        inputs.sort();
        let mut compiled: Vec<String> = Vec::new(); // names
        for path in &inputs {
            let Some(kind) = compiler::classify(path) else {
                continue;
            };
            println!("cargo:rerun-if-changed={}", path.display());
            let source =
                std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let (name, emitted) = match &kind {
                compiler::Kind::Component(name) => (
                    name.clone(),
                    compiler::compile_component(name, &source, self.backend),
                ),
                compiler::Kind::Document(name) => {
                    (name.clone(), compiler::compile_document(name, &source))
                }
            };
            let emitted = emitted.unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let ident = compiler::rust_ident(&name);
            if compiled.contains(&ident) {
                panic!("{}: duplicate module name {name:?}", path.display());
            }
            compiled.push(ident.clone());
            write_out(
                out_dir,
                self.visible_dir.as_deref(),
                &format!("{ident}.rs"),
                &emitted,
            );
        }

        // The boot module.
        let app = self.emit_boot_module(&compiled);
        write_out(out_dir, self.visible_dir.as_deref(), &self.out_name, &app);
    }

    fn emit_boot_module(&self, modules: &[String]) -> String {
        let mut out = String::from(
            "// Generated by weber-app (the build.rs platform). Do not edit.\n\
             #[allow(clippy::all, unused_variables, unused_imports)]\n\n",
        );

        // The first page.
        if let Some(page) = &self.page {
            let abs = absolute(page);
            println!("cargo:rerun-if-changed={}", abs.display());
            out.push_str(&format!(
                "/// The app's first page.\npub const PAGE: &str = include_str!(\"{}\");\n\n",
                abs.display()
            ));
        }

        // Compiled components/documents: each file defines `pub mod
        // <name>` (register via `name::register(window)`).
        for name in modules {
            out.push_str(&format!(
                "include!(concat!(env!(\"OUT_DIR\"), \"/{name}.rs\"));\n"
            ));
        }
        if !modules.is_empty() {
            out.push('\n');
        }

        // The Rust entry point.
        if let Some(entry) = &self.entry {
            let abs = absolute(entry);
            println!("cargo:rerun-if-changed={}", abs.display());
            out.push_str(&format!(
                "/// The app's Rust entry point.\npub mod entry {{\n    include!(\"{}\");\n}}\n\n",
                abs.display()
            ));
        }

        // The constructor.
        if self.page.is_some() {
            out.push_str(
                "/// Create the window: parse the page, boot everything, run the entry point.\npub fn window() -> ui::Window {\n    let mut window = ui::Window::from_html(PAGE);\n    boot(&mut window);\n    window\n}\n\n"
            );
        }

        // The platform shell entry point.
        if self.shell {
            out.push_str(&format!(
                "/// The app window's title.\npub const TITLE: &str = {:?};\n\n\
                 /// Build the window and run the platform shell (the winit/wgpu\n\
                 /// event loop — requires the app's `app` dependency with the\n\
                 /// `run` feature).\npub fn run() {{\n    app::run(window(), app::RunConfig::default().title(TITLE));\n}}\n\n",
                self.title
            ));
        }

        // boot().
        out.push_str(
            "/// Register widgets, components, scripts, and assets on a window, then\n\
             /// run the entry point. (Split from `window()` so embedders can supply\n\
             /// their own document/engine.)\npub fn boot(window: &mut ui::Window) {\n",
        );
        out.push_str("    widgets::register_all(window);\n");
        for name in modules {
            out.push_str(&format!("    {name}::register(window);\n"));
        }
        for asset in self.asset_files() {
            println!("cargo:rerun-if-changed={}", asset.display());
            let abs = absolute(&asset);
            let key = asset
                .file_stem()
                .and_then(|s| s.to_str())
                .expect("asset file stem")
                .to_string();
            out.push_str(&format!(
                "    window.provide_image({key:?}, include_bytes!(\"{}\").to_vec());\n",
                abs.display()
            ));
        }
        if self.os_clipboard {
            out.push_str(
                "    if let Some(os) = ui::os_clipboard() {\n        window.set_clipboard(os);\n    }\n",
            );
        }
        if self.entry.is_some() {
            out.push_str("    entry::main(window);\n");
        }
        out.push_str("}\n");
        out
    }

    fn asset_files(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for dir in &self.assets {
            let dir = dir.as_path();
            if dir.is_dir() {
                for entry in std::fs::read_dir(dir).expect("read assets dir") {
                    let path = entry.expect("dir entry").path();
                    if path.is_file() {
                        out.push(path);
                    }
                }
            } else {
                out.push(dir.to_path_buf());
            }
        }
        out.sort();
        out
    }
}

/// Recursive scan for compilable sources.
fn scan(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read sources dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            scan(&path, out);
        } else if compiler::classify(&path).is_some() {
            out.push(path);
        }
    }
}

fn absolute(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn write_out(out_dir: &Path, visible: Option<&Path>, name: &str, contents: &str) {
    std::fs::create_dir_all(out_dir).expect("create OUT_DIR");
    std::fs::write(out_dir.join(name), contents).expect("write generated file");
    if let Some(dir) = visible {
        std::fs::create_dir_all(dir).expect("create visible dir");
        std::fs::write(dir.join(name), contents).expect("write visible copy");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake app in a temp dir: page + one component + a document +
    /// an asset + an entry file.
    fn fixture() -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "weber-app-test-{}-{}",
            std::process::id(),
            unique()
        ));
        let out = root.join("out");
        std::fs::create_dir_all(root.join("ui/components")).unwrap();
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("ui/index.html"), "<p>hello</p>").unwrap();
        std::fs::write(
            root.join("ui/components/todo.component.html"),
            "<script>count: u32 = 0;</script><p>{=self.count}</p>",
        )
        .unwrap();
        std::fs::write(
            root.join("ui/components/setup.document.html"),
            "<script>let a = 1;</script>",
        )
        .unwrap();
        std::fs::write(root.join("assets/logo.png"), b"png").unwrap();
        std::fs::write(
            root.join("src/entry.rs"),
            "pub fn main(window: &mut ui::Window) {}",
        )
        .unwrap();
        (root, out)
    }

    fn unique() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    }

    #[test]
    fn generates_the_boot_module() {
        let (root, out) = fixture();
        Builder::new()
            .page(root.join("ui/index.html"))
            .sources(root.join("ui/components"))
            .assets(root.join("assets"))
            .entry(root.join("src/entry.rs"))
            .os_clipboard()
            .generate_into(&out);

        let app = std::fs::read_to_string(out.join("app.rs")).unwrap();
        assert!(
            app.contains("pub const PAGE: &str = include_str!"),
            "page embedded"
        );
        assert!(app.contains("index.html"), "page path");
        assert!(
            app.contains("concat!(env!(\"OUT_DIR\"), \"/todo.rs\")"),
            "component included"
        );
        assert!(app.contains("\"/setup.rs\""), "document included");
        assert!(app.contains("pub mod entry"), "entry module");
        assert!(
            app.contains("widgets::register_all(window);"),
            "widgets registered"
        );
        assert!(app.contains("todo::register(window);"));
        assert!(app.contains("setup::register(window);"));
        assert!(
            app.contains("window.provide_image(\"logo\""),
            "asset by stem"
        );
        assert!(app.contains("ui::os_clipboard()"), "os clipboard opted in");
        assert!(app.contains("entry::main(window);"));
        assert!(
            app.contains("ui::Window::from_html(PAGE)"),
            "default constructor"
        );
        assert!(app.contains("pub fn window() -> ui::Window"));

        // Per-module files written too.
        let todo = std::fs::read_to_string(out.join("todo.rs")).unwrap();
        assert!(todo.contains("pub mod todo"));
        let setup = std::fs::read_to_string(out.join("setup.rs")).unwrap();
        assert!(setup.contains("register_script"));
    }

    #[test]
    fn no_page_no_constructor() {
        let (root, out) = fixture();
        Builder::new()
            .entry(root.join("src/entry.rs"))
            .generate_into(&out);
        let app = std::fs::read_to_string(out.join("app.rs")).unwrap();
        assert!(!app.contains("pub fn window()"), "no page, no constructor");
        assert!(!app.contains("os_clipboard"), "clipboard not opted in");
        assert!(app.contains("pub fn boot(window: &mut ui::Window)"));
    }

    #[test]
    fn page_uses_the_default_engine() {
        let (root, out) = fixture();
        Builder::new()
            .page(root.join("ui/index.html"))
            .generate_into(&out);
        let app = std::fs::read_to_string(out.join("app.rs")).unwrap();
        assert!(
            app.contains("ui::Window::from_html(PAGE)"),
            "default constructor"
        );
    }

    #[test]
    fn visible_dir_gets_copies() {
        let (root, out) = fixture();
        let visible = root.join("generated");
        Builder::new()
            .sources(root.join("ui/components"))
            .visible_dir(visible.clone())
            .generate_into(&out);
        assert!(visible.join("todo.rs").exists(), "visible copy written");
    }

    #[test]
    fn shell_emits_run_and_title() {
        let (root, out) = fixture();
        Builder::new()
            .page(root.join("ui/index.html"))
            .shell()
            .title("my app")
            .generate_into(&out);
        let app = std::fs::read_to_string(out.join("app.rs")).unwrap();
        assert!(
            app.contains("pub const TITLE: &str = \"my app\";"),
            "title emitted"
        );
        assert!(app.contains("pub fn run()"), "run() emitted");
        assert!(app.contains("app::run(window(), app::RunConfig::default().title(TITLE))"));

        // Without .shell(), no shell code (apps need no run dependency).
        let (root, out) = fixture();
        Builder::new()
            .page(root.join("ui/index.html"))
            .generate_into(&out);
        let app = std::fs::read_to_string(out.join("app.rs")).unwrap();
        assert!(!app.contains("pub fn run()"));
        assert!(!app.contains("TITLE"));
    }

    #[test]
    #[should_panic(expected = "the shell needs a page")]
    fn shell_requires_a_page() {
        let (root, out) = fixture();
        Builder::new()
            .entry(root.join("src/entry.rs"))
            .shell()
            .generate_into(&out);
    }
}
