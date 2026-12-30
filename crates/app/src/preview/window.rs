//! The window of a preview, as far as it differs from the app's.

use std::io::BufRead;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use kangentic_config::platform::{MinimizableWindow, show_minimized_inactive};

use crate::shell::{WebviewWindow, WindowEvent};
use crate::window::TITLE;
use crate::window_calls::show_without_focus;

/// The word that opens it, for the supervisor only.
pub const WINDOW: &str = "preview-window";
/// What the supervisor writes to close it.
pub const QUIT: &str = "quit";
/// What it writes when there is a newer program to start the core from.
pub const NEW_CORE: &str = "core";

/// What it writes when the app has to start again, as if a person asked for it.
pub const RESTART: &str = "restart";
/// What it writes while the page is of an earlier build, and once it is not any more.
pub const EARLIER_PAGE: &str = "earlier-page";
pub const NEWEST_PAGE: &str = "newest-page";

/// The exit code of a window that did not open, because the app has one that nobody here started. The core is that one's.
pub const OPEN_ELSEWHERE: u8 = 75;

/// Tells the page that its data goes with it.
pub const EPHEMERAL_ARGUMENT: &str = "--kangentic-ephemeral";

/// What the title says beside the name of the app.
const OF_EARLIER_PAGE: &str = "earlier page, the new one is being built";

/// What the supervisor can ask of the core.
pub struct OfTheCore {
    pub renew: Box<dyn Fn() + Send>,
    pub restart: Box<dyn Fn() + Send>,
}

/// Takes a new core when the supervisor says so. Closes the window when it says that, or is gone. It closes as if a person
/// did it, so the page has its last word.
pub fn hear_the_supervisor(window: &WebviewWindow, core: OfTheCore) {
    let window = window.clone();
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            let named = match line.trim() {
                QUIT => break,
                NEW_CORE => {
                    (core.renew)();
                    continue;
                }
                RESTART => {
                    (core.restart)();
                    continue;
                }
                EARLIER_PAGE => window.set_title(&format!("{TITLE} ({OF_EARLIER_PAGE})")),
                NEWEST_PAGE => window.set_title(TITLE),
                _ => continue,
            };
            if let Err(error) = named {
                eprintln!("kangentic-app: the window keeps its title: {error}");
            }
        }
        if let Err(error) = window.close() {
            eprintln!("kangentic-app: the window does not close: {error}");
        }
    });
}

/// Opens it in the taskbar, and the program in front keeps the keyboard.
pub fn show_minimized(window: &WebviewWindow) {
    show_minimized_inactive(&Arc::new(Hidden(window.clone())));
}

struct Hidden(WebviewWindow);

impl MinimizableWindow for Hidden {
    fn is_destroyed(&self) -> bool {
        false
    }

    #[cfg(windows)]
    fn native_handle(&self) -> Option<isize> {
        self.0.hwnd().ok().map(|handle| handle.0 as isize)
    }

    #[cfg(not(windows))]
    fn native_handle(&self) -> Option<isize> {
        None
    }

    /// For a system that cannot do it in one step. The library's own `show` could give it the keyboard.
    fn minimize(&self) {
        if let Err(error) = show_without_focus(&self.0, false, true) {
            eprintln!("kangentic-app: the window was not shown: {error}");
        }
    }

    /// After it was restored. The library's own `show` would give it the keyboard whoever restored it.
    fn show_inactive(&self) {
        if let Err(error) = show_without_focus(&self.0, false, false) {
            eprintln!("kangentic-app: the window was not shown: {error}");
        }
    }

    fn once_restored(&self, work: Box<dyn FnOnce() + Send>) {
        // The work holds the window weakly, and this keeps it.
        let (window, work) = (self.0.clone(), Mutex::new(Some(work)));
        self.0.on_window_event(move |event| {
            let changed = matches!(event, WindowEvent::Resized(_) | WindowEvent::Focused(true));
            if !changed || window.is_minimized().unwrap_or(true) {
                return;
            }
            let work = work.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(work) = work {
                work();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use kangentic_artifact_viewer::bridge::window_start::WindowStart;

    use super::*;
    use crate::dev::IS_DEV;

    /// Without the tools for developers no page is one, and the launcher opens none.
    #[test]
    fn the_page_knows_that_it_is_a_preview() {
        let is_preview = WindowStart::read(&[EPHEMERAL_ARGUMENT]).is_ephemeral_preview;
        assert_eq!(is_preview, IS_DEV);
        assert!(!WindowStart::read::<&str>(&[]).is_ephemeral_preview);
    }
}
