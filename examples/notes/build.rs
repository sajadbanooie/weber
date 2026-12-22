//! Build the Inkwell notes app at compile time via the weber app
//! builder: the first page, compiled components, the Rust entry
//! point, and the platform shell all come from the generated boot
//! module.

fn main() {
    app::Builder::new()
        .page("page.html")
        .sources("components")
        .entry("src/entry.rs")
        .os_clipboard()
        .shell()
        .title("Inkwell")
        .visible_dir("generated")
        .generate();
}
