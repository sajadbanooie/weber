use app::{Backend, Builder};

fn main() {
    Builder::new()
        .page("page.html")
        .sources("components")
        .entry("src/entry.rs")
        .shell()
        .title("Weber cards")
        .generate();

    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    for (name, backend) in [
        ("engine", Backend::Engine),
        ("code", Backend::Code),
        ("macros", Backend::Macro),
    ] {
        Builder::new()
            .sources("components")
            .sources("tests/fixtures")
            .backend(backend)
            .generate_into(&out.join(name));
    }
}
