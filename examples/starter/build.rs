fn main() {
    app::Builder::new()
        .page("page.html")
        .entry("src/entry.rs")
        .shell()
        .title("Weber starter")
        .generate();
}
