//! Tries [`kangentic_artifacts::page::browser`] on real browser panes, in one small window that never takes the keyboard. Run it by
//! hand, as `chromium_pane_check` says. It takes under a minute:
//!
//! ```text
//! cargo run -p kangentic-app-window --example chromium_page_check
//! ```
//!
//! It opens pages of its own from this computer only, keeps its data in a temporary folder that it deletes, and exits with 1 when a
//! check failed.

#[path = "../shared/app_window.rs"]
mod app_window;
mod checks;
mod pages;
#[expect(dead_code, reason = "the other example uses the rest of it")]
#[path = "../session_check/rig.rs"]
mod rig;

fn main() -> std::process::ExitCode {
    rig::main()
}
