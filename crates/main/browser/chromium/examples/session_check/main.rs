//! What the tests of `browser-sessions` with a fake pane take for granted about the real one. Run by hand, as
//! `chromium_pane_check` says:
//!
//! ```text
//! cargo run -p kangentic-chromium-pane --example chromium_session_check
//! ```

#[path = "../shared/app_window.rs"]
mod app_window;
mod checks;
mod pages;
mod rig;

fn main() -> std::process::ExitCode {
    rig::main()
}
