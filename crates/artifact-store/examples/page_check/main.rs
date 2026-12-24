//! Tries [`kangentic_artifact_store::browser`] on real browser panes, in one small window that never takes the
//! keyboard. Run it by hand, it takes under a minute:
//!
//! ```text
//! cargo run -p kangentic-artifact-store --example page_check
//! ```
//!
//! It opens pages of its own from this computer only, keeps its data in a temporary folder that it deletes,
//! ends no process, and exits with 1 when a check failed.

#[cfg(windows)]
mod checks;
#[cfg(windows)]
mod pages;
#[cfg(windows)]
#[expect(dead_code, reason = "the other example uses the rest of it")]
#[path = "../../../browser-sessions/examples/session_check/rig.rs"]
mod rig;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    rig::main()
}

#[cfg(not(windows))]
fn main() {
    println!("browser panes are not available on this system yet");
}
