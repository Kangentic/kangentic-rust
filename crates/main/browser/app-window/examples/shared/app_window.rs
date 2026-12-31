//! The app around the checks: a window that takes no focus, the browser that draws it and the panes in it, the system's own
//! handle of the window, and the folder of it all.
//!
//! On Windows and Linux that is the window of the app itself (`crates/main/browser/app-window`), so the panes share its browser
//! as they do in the app. On macOS it is Tauri's own window, as in a checkout there, and the panes have a browser of their own.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

#[cfg(not(target_os = "macos"))]
use kangentic_browser_pane::ProfileName;
use kangentic_browser_pane::{PaneSystem, WindowHandle};
use kangentic_chromium_pane::HELPER;
use kangentic_run_guard::RunGuard;

type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

#[cfg(not(target_os = "macos"))]
pub type Wry = kangentic_app_window::Windows<tauri::EventLoopMessage>;
#[cfg(target_os = "macos")]
pub type Wry = tauri::Wry;
pub type App = tauri::App<Wry>;
pub type WebviewWindow = tauri::WebviewWindow<Wry>;
#[cfg(target_os = "macos")]
pub type AppHandle = tauri::AppHandle<Wry>;

/// How long a browser that ended may hold its files.
const FILES_LIMIT: Duration = Duration::from_secs(20);
/// The word with which a check starts itself once more, to take its folder away.
const REMOVES: &str = "remove-the-folder";

/// The folder of one run. It takes itself away when the program is gone.
pub struct RunFolder(PathBuf);

impl RunFolder {
    /// Asks the guard first, so that no run can be in the folder of a real app. None when this program is only here to take one
    /// away, and has done so.
    pub fn new() -> Outcome<Option<Self>> {
        let mut words = std::env::args_os().skip(1);
        if words.next().is_some_and(|word| word == REMOVES) {
            if let Some(folder) = words.next() {
                remove(Path::new(&folder));
            }
            return Ok(None);
        }
        let folder = tempfile::Builder::new().prefix(PREFIX).tempdir()?.keep();
        RunGuard::new(&folder)?;
        Ok(Some(Self(folder)))
    }

    /// With its links resolved.
    pub fn data(&self) -> Outcome<PathBuf> {
        Ok(RunGuard::new(&self.0)?.data_dir().to_owned())
    }
}

impl Drop for RunFolder {
    /// The browser of the window ends with this program, and holds its files until then. So another one waits for that.
    fn drop(&mut self) {
        let remover = std::env::current_exe()
            .and_then(|program| Command::new(program).arg(REMOVES).arg(&self.0).spawn());
        if let Err(error) = remover {
            println!("left behind: {}: {error}", self.0.display());
        }
    }
}

const PREFIX: &str = "browser-check-";

fn remove(folder: &Path) {
    let is_one_of_ours = folder.starts_with(std::env::temp_dir())
        && folder
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with(PREFIX));
    if !is_one_of_ours {
        return println!("no folder of a check: {}", folder.display());
    }
    let until = Instant::now() + FILES_LIMIT;
    while std::fs::remove_dir_all(folder).is_err() && folder.exists() {
        if Instant::now() > until {
            return println!("left behind: {}", folder.display());
        }
        thread::sleep(Duration::from_millis(250));
    }
}

/// Starts the browser that draws the window and its panes. Call it before the window is made. `data` holds what it keeps.
#[cfg(not(target_os = "macos"))]
pub fn start_browser(_: &App, data: PathBuf) -> Outcome<Arc<dyn PaneSystem>> {
    let chromium = kangentic_chromium_pane::AppChromium::start(
        kangentic_app_window::window_thread(),
        data,
        helper_program()?,
        false,
    );
    let panes = chromium.panes();
    kangentic_app_window::draw_with(chromium, ProfileName::from_jar("kng-app")?);
    Ok(panes)
}

/// The browser of the panes alone.
#[cfg(target_os = "macos")]
pub fn start_browser(app: &App, data: PathBuf) -> Outcome<Arc<dyn PaneSystem>> {
    Ok(kangentic_chromium_pane::chromium_panes_with(
        Arc::new(AppThread(app.handle().clone())),
        data,
        helper_program()?,
        false,
    ))
}

#[cfg(target_os = "macos")]
struct AppThread(AppHandle);

#[cfg(target_os = "macos")]
impl kangentic_browser_pane::WindowThread for AppThread {
    fn run(&self, work: Box<dyn FnOnce() + Send>) {
        // Tauri runs it at once when this is the window's thread. The panes never call it from there. An
        // error means the app is closing, and the work is dropped.
        let _ = self.0.run_on_main_thread(work);
    }
}

/// The helper beside the programs. Cargo puts an example one folder below them. On Windows the helper lies with Chromium's files,
/// in the folder that `scripts/port-chromium.mjs ready` named there.
fn helper_program() -> Outcome<PathBuf> {
    let program = std::env::current_exe()?;
    let programs = program
        .parent()
        .and_then(Path::parent)
        .ok_or("no folder for the helper")?;
    if cfg!(windows) {
        let named = std::fs::read_to_string(programs.join("chromium-folder.txt"))
            .map_err(|_| "no browser yet. Run: node scripts/port-chromium.mjs ready")?;
        return Ok(Path::new(named.trim()).join(HELPER));
    }
    Ok(programs.join(HELPER))
}

#[cfg(windows)]
pub fn handle_of(window: &WebviewWindow) -> Outcome<WindowHandle> {
    Ok(WindowHandle(window.hwnd()?.0 as isize))
}

#[cfg(target_os = "macos")]
pub fn handle_of(window: &WebviewWindow) -> Outcome<WindowHandle> {
    Ok(WindowHandle(window.ns_window()? as isize))
}

#[cfg(target_os = "linux")]
pub fn handle_of(window: &WebviewWindow) -> Outcome<WindowHandle> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    match window.window_handle()?.as_raw() {
        RawWindowHandle::Xlib(handle) => Ok(WindowHandle(isize::try_from(handle.window)?)),
        other => Err(format!("this window is none of X11: {other:?}").into()),
    }
}
