//! Tries this crate's pages in real browser panes, in one small window that never takes the keyboard. Run it
//! by hand, it takes under a minute:
//!
//! ```text
//! cargo run -p kangentic-browser-sessions --example session_check
//! ```
//!
//! With `jars` behind it, it only fills five new jars, and says how long each took. With `opening` it only opens panes
//! of new tasks as the app does, and says how long each took until its page had loaded.
//!
//! It opens pages of its own from this computer only, keeps its data in a temporary folder that it deletes,
//! ends no process, and exits with 1 when a check failed.

#[cfg(windows)]
mod checks;
#[cfg(windows)]
mod pages;
#[cfg(windows)]
mod rig;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    rig::main()
}

#[cfg(not(windows))]
fn main() {
    println!("browser panes are not available on this system yet");
}
