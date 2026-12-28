//! Tries browser panes for real, in one small window that never takes the keyboard. Run by hand:
//!
//! ```text
//! cargo run -p kangentic-browser-pane --example pane_check -- basics
//! cargo run -p kangentic-browser-pane --example pane_check -- profiles
//! cargo run -p kangentic-browser-pane --example pane_check -- edges
//! cargo run -p kangentic-browser-pane --example pane_check -- overlaps
//! cargo run -p kangentic-browser-pane --example pane_check -- covered
//! cargo run -p kangentic-browser-pane --example pane_check -- hang
//! cargo run -p kangentic-browser-pane --example pane_check -- crash
//! cargo run -p kangentic-browser-pane --example pane_check -- restart
//! cargo run -p kangentic-browser-pane --example pane_check -- soak [minutes] [half|shown|hidden] [panes]
//! ```
//!
//! The panes are in the browser that draws the window, as in the app. The word `apart` at the end gives them one of their
//! own.
//!
//! It opens pages of its own from this computer only, keeps its data in a temporary folder that it deletes,
//! and ends with exit code 1 when a check failed. It ends no process: `crash` asks the browser it started to
//! crash itself.

#[cfg(windows)]
mod checks;
#[cfg(windows)]
mod desktop;
#[cfg(windows)]
mod pages;
#[cfg(windows)]
mod restart;
#[cfg(windows)]
mod rig;
#[cfg(windows)]
mod soak;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    rig::main()
}

#[cfg(not(windows))]
fn main() {
    println!("browser panes are not available on this system yet");
}
