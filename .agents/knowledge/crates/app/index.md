# app — crate knowledge

## Desktop shutdown

The optional winit/wgpu shell in `crates/app/src/run.rs` releases the
accessibility adapter, renderer, and native window in that order from
`ApplicationHandler::exiting`. The wgpu EGL backend can call into Mesa
and Wayland during destruction, so the renderer must be dropped while
the native window and Wayland connection are still alive. Dropping the
shell after `run_app` returned caused a segfault in `eglTerminate`.
