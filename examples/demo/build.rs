//! Compile the demo app at build time via the weber app builder:
//! the first page, the compiled components, image assets, the Rust
//! entry point, and the platform shell all come from the generated
//! boot module.

fn main() {
    app::Builder::new()
        .page("page.html")
        .sources("components")
        .assets("assets")
        .entry("src/entry.rs")
        .os_clipboard()
        .shell()
        .title("weber demo")
        .visible_dir("generated")
        .generate();
}
