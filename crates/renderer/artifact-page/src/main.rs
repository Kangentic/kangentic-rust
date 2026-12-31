//! The program inside the viewer's page. `examples/build-page.rs` builds it for WebAssembly.

#[cfg(target_arch = "wasm32")]
fn main() {
    kangentic_artifact_page::viewer::start();
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    eprintln!("This runs in a browser. Build it with:");
    eprintln!("  cargo run -p kangentic-artifact-page --example build-page -- <folder>");
}
