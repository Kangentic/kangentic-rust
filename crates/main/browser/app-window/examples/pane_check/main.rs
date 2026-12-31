//! What the tests with a fake browser take for granted about the real one. Run by hand:
//!
//! ```text
//! node scripts/port-chromium.mjs ready
//! cargo run -p kangentic-app-window --example chromium_pane_check -- basics
//! ```
//!
//! On Linux and macOS the first line is `cargo build -p kangentic-chromium-pane --features engine`. On macOS the second one takes
//! `--features kangentic-chromium-pane/engine` too, because the browser is in the example itself there. `main.rs` of
//! `session_check` and `page_check` are started the same way.
//!
//! The modes: `basics`, `edges`, `profiles`, `overlaps`, `covered`, `hang`, `crash` and `soak` are what a pane has to do with any
//! browser. `own` asks what this one has to answer beyond that. `numbers` stops with none, one and ten panes for another
//! program to count the memory. `speed` times what an agent does on a page. `certificate` is for Linux, and answers the box
//! that asks for a client certificate. `restart` is for Windows, and looks at what the next start finds of the sign-ins and of
//! the deleted ones. `quiet` fails when the browser asks for anything that no page asked for. It is for Windows and Linux, and
//! needs a browser that takes switches from a test: the one of `ready`, or any in the test container. `crash` is for Windows and
//! Linux: on macOS the browser is the app. There the checks run in a bundle, which `mac_bundle.sh` makes.
//!
//! The window never takes the keyboard, and closes itself.

#[path = "../shared/app_window.rs"]
mod app_window;
#[cfg(target_os = "linux")]
mod certificate;
mod checks;
mod desktop;
mod numbers;
mod own;
mod pages;
mod quiet;
mod restart;
mod rig;
mod soak;
mod speed;

fn main() -> std::process::ExitCode {
    rig::main()
}
