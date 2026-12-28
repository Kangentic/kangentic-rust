//! What each check needs of its app: the system's own handle of a Tauri window, which is what a pane is put in, the
//! thread of that window, and the helper that holds Chromium.

use std::error::Error;
use std::path::{Path, PathBuf};

use kangentic_browser_pane::{WindowHandle, WindowThread};
use kangentic_chromium_pane::HELPER;
use tauri::{AppHandle, WebviewWindow};

pub struct AppThread(pub AppHandle);

impl WindowThread for AppThread {
    fn run(&self, work: Box<dyn FnOnce() + Send>) {
        // Tauri runs it at once when this is the window's thread. The panes never call it from there. An
        // error means the app is closing, and the work is dropped.
        let _ = self.0.run_on_main_thread(work);
    }
}

/// The helper beside the programs. Cargo puts an example one folder below them.
pub fn helper_program() -> Result<PathBuf, Box<dyn Error + Send + Sync>> {
    let program = std::env::current_exe()?;
    let programs = program
        .parent()
        .and_then(Path::parent)
        .ok_or("no folder for the helper")?;
    let helper = programs.join(HELPER);
    if cfg!(windows) && !helper.exists() {
        std::fs::copy(programs.join("bootstrap.exe"), &helper)?;
    }
    Ok(helper)
}

#[cfg(windows)]
pub fn handle_of(window: &WebviewWindow) -> Result<WindowHandle, Box<dyn Error + Send + Sync>> {
    Ok(WindowHandle(window.hwnd()?.0 as isize))
}

#[cfg(target_os = "macos")]
pub fn handle_of(window: &WebviewWindow) -> Result<WindowHandle, Box<dyn Error + Send + Sync>> {
    Ok(WindowHandle(window.ns_window()? as isize))
}

#[cfg(target_os = "linux")]
pub fn handle_of(window: &WebviewWindow) -> Result<WindowHandle, Box<dyn Error + Send + Sync>> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    match window.window_handle()?.as_raw() {
        RawWindowHandle::Xlib(handle) => Ok(WindowHandle(isize::try_from(handle.window)?)),
        other => Err(format!("this window is none of X11: {other:?}").into()),
    }
}
