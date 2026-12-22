fn main() {
    app::Builder::new()
        .page("page.html")
        .sources("components")
        .entry("src/entry.rs")
        .shell()
        .title("weber recently-added features")
        .visible_dir("generated")
        .generate();
}
