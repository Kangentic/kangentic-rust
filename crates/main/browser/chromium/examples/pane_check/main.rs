//! The checks of `browser-pane`, on the app's own Chromium. Run by hand:
//!
//! ```text
//! cargo build -p kangentic-chromium-pane --features engine
//! cargo run -p kangentic-chromium-pane --features engine --example chromium_pane_check -- basics
//! ```
//!
//! The modes are those of `pane_check`: basics, edges, profiles, overlaps, covered, hang, crash and soak. The checks, the
//! pages and the soak are that example's own files, so both engines answer the same questions. The mode `own` asks
//! what only this engine has to answer, and `numbers` stops with none, one and ten panes for another program to count
//! the memory. `speed` times what an agent does on a page. `certificate` is for Linux, and answers the box that asks for
//! a client certificate.
//!
//! More words after the mode: `webview2` takes the other engine. `webview2 in-app` puts its panes into the browser that
//! draws the app. `crash` is for Windows and Linux: on macOS the browser is the app. There the checks run in a bundle,
//! which `mac_bundle.sh` makes. `warm` starts the panes' browser before the first pane that counts, with either engine.

#[path = "../shared/app_window.rs"]
mod app_window;
#[cfg(target_os = "linux")]
mod certificate;
#[path = "../../../pane/examples/pane_check/checks.rs"]
mod checks;
mod desktop;
mod numbers;
mod own;
#[path = "../../../pane/examples/pane_check/pages.rs"]
mod pages;
mod rig;
#[path = "../../../pane/examples/pane_check/soak.rs"]
mod soak;
mod speed;

fn main() -> std::process::ExitCode {
    rig::main()
}
