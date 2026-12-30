//! The browser of the panes, as a program without windows has it.

use std::sync::Arc;

use kangentic_browser_pane::{PaneSystem, WindowThread};
use kangentic_run_guard::RunGuard;

/// The folder of the browser that draws the app, in the data folder. Live updates have the same one, because the core
/// looks in it for what the panes have kept, and does not know which of the two opened the window.
pub const BROWSER_FOLDER: &str = "browser";

/// The folder of the browser that draws the panes, and the app too but where WebKit does.
pub const PANES_FOLDER: &str = if cfg!(windows) {
    BROWSER_FOLDER
} else {
    "panes"
};

#[cfg(target_os = "macos")]
pub fn chromium_panes(
    guard: &RunGuard,
    thread: Arc<dyn WindowThread>,
    without_graphics_card: bool,
) -> Arc<dyn PaneSystem> {
    let folder = guard.data_dir().join(PANES_FOLDER);
    kangentic_chromium_pane::app_panes(thread, folder, without_graphics_card)
}

#[cfg(target_os = "linux")]
pub fn chromium_panes(
    guard: &RunGuard,
    thread: Arc<dyn WindowThread>,
    without_graphics_card: bool,
) -> Arc<dyn PaneSystem> {
    let folder = guard.data_dir().join(PANES_FOLDER);
    let program = crate::shipped::chromium_program();
    kangentic_chromium_pane::chromium_panes_with(thread, folder, program, without_graphics_card)
}

/// For a program that has no windows. A pane cannot be made there.
struct NoWindows;

impl WindowThread for NoWindows {
    fn run(&self, _: Box<dyn FnOnce() + Send>) {}
}

/// What the core knows of the panes by itself: whether this computer can show one, and which data they have kept.
pub fn panes_without_windows(guard: &RunGuard) -> Arc<dyn PaneSystem> {
    #[cfg(windows)]
    {
        kangentic_browser_pane::browser_panes(
            Arc::new(NoWindows),
            guard.data_dir().join(PANES_FOLDER),
        )
    }
    #[cfg(not(windows))]
    chromium_panes(guard, Arc::new(NoWindows), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_done_on_the_thread_of_a_window_that_is_not_there() {
        let (done, is_done) = std::sync::mpsc::channel::<()>();
        NoWindows.run(Box::new(move || done.send(()).unwrap()));
        // It let go of the work without doing it.
        assert!(is_done.recv().is_err());
    }
}
