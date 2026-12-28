//! The checks of `browser-sessions`, on the app's own Chromium. Run by hand, like `chromium_pane_check`:
//!
//! ```text
//! cargo build -p kangentic-chromium-pane --features engine
//! cargo run -p kangentic-chromium-pane --features engine --example chromium_session_check
//! ```
//!
//! The checks and the pages are the ones of `session_check`, so both engines answer the same questions.

#[path = "../shared/app_window.rs"]
mod app_window;
#[path = "../../../sessions/examples/session_check/checks.rs"]
mod checks;
mod numbered;
#[path = "../../../sessions/examples/session_check/pages.rs"]
mod pages;
mod rig;

fn main() -> std::process::ExitCode {
    rig::main()
}
