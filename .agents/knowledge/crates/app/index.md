# app — crate knowledge

## Desktop window configuration

With the `run` feature, pass a custom `app::RunConfig` to
`app::run(window(), config)` using the generated module's `window()`.
The generated `run()` convenience function sets only the title.
`initial_size(width, height)` and `min_size(width, height)` take logical
pixels for the content area. Both default to platform sizing.
`fullscreen(true)` requests borderless fullscreen and `resizable(false)`
disables interactive resizing. Windows default to windowed and resizable.

## Desktop shutdown

The optional winit/wgpu shell in `crates/app/src/run.rs` releases the
accessibility adapter, renderer, and native window in that order from
`ApplicationHandler::exiting`. The wgpu EGL backend can call into Mesa
and Wayland during destruction, so the renderer must be dropped while
the native window and Wayland connection are still alive. Dropping the
shell after `run_app` returned caused a segfault in `eglTerminate`.
