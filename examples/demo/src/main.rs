//! Demo: parse HTML, lay it out, paint it with wgpu.
//!
//! Everything the app needs is generated at build time (see
//! `build.rs` — the weber app builder): the first page (`page.html`),
//! the compiled components, image assets, the Rust entry point
//! (`src/entry.rs`), and the platform shell (`run()` — the winit/wgpu
//! event loop from the `app` crate's `run` feature). No JS anywhere —
//! the "scripts" are Rust.

include!(concat!(env!("OUT_DIR"), "/app.rs"));

fn main() {
    run();
}
