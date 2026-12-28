//! The program that holds Chromium on Linux. The app starts it at the first browser pane. On macOS the app holds Chromium
//! itself, and Chromium starts its other processes from this program.

#[cfg(not(windows))]
fn main() {
    // SAFETY: null is what a program without Chromium's starter gives.
    std::process::exit(unsafe { kangentic_chromium_pane::helper::run(std::ptr::null_mut()) });
}

#[cfg(windows)]
fn main() {
    println!("on Windows the helper is a DLL, started by Chromium's bootstrap.exe");
}
