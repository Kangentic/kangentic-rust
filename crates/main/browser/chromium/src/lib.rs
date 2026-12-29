//! Browser panes drawn by a Chromium of the app's own, so macOS and Linux get the pane Windows has.
//!
//! Chromium (the Chromium Embedded Framework, through the `cef` crate) runs in a program of its own,
//! `kangentic-chromium`. The app starts it at the first pane and talks to it over its standard input and output.
//! So nothing of Chromium loads before the first pane, a browser that crashes leaves the app alive, and the
//! browser can end and start again while the app runs, which Chromium cannot do inside one process.
//!
//! macOS is the exception. No window of another program can sit inside one of the app there, so Chromium runs in the
//! app itself. It loads at the first pane too, and stays until the app ends: see `in_app`.
//!
//! - [`app_panes`] picks the engine of this computer.
//! - `app_side` is the app's half. It links nothing of Chromium.
//! - `helper` is the other half, behind the feature `engine`.
//!
//! Chromium takes 250 to 500 ms to start and some 170 MB. That is why it waits for the first pane.

mod app_side;
#[cfg(feature = "engine")]
pub mod helper;
#[cfg(any(all(target_os = "macos", feature = "engine"), test))]
mod in_app;
mod link;
#[cfg(any(feature = "engine", test))]
mod loads;
#[cfg(any(feature = "engine", test))]
mod rights;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kangentic_browser_pane::{PaneSystem, WindowThread};

/// The file name of the program that holds Chromium. It lies beside the app's own. On Windows it is a copy of
/// Chromium's `bootstrap.exe` with the name of this crate's DLL, which it loads.
pub const HELPER: &str = if cfg!(windows) {
    "kangentic_chromium_pane.exe"
} else {
    "kangentic-chromium"
};

/// What Chromium gets when the app draws without the graphics card. The original gives its whole browser both. The second
/// leaves out the process for graphics, which ends the browser when it keeps crashing.
pub(crate) const WITHOUT_GRAPHICS_CARD: [&str; 2] = ["disable-gpu", "in-process-gpu"];

/// The Chromium that the crate `cef` is made for. This side links nothing of it, so the number stands here, and `helper`
/// compiles with no other.
const CHROMIUM: [i32; 4] = [156, 0, 8078, 100];

/// The browser panes of this computer, as [`kangentic_browser_pane::browser_panes`] gives them. This one line
/// picks the engine: the app's own Chromium on Linux and macOS, and WebView2 on Windows. On macOS the app has to be
/// built with the feature `engine`. Without it panes say there that they are not available.
#[must_use]
pub fn app_panes(
    thread: Arc<dyn WindowThread>,
    data_dir: PathBuf,
    without_graphics_card: bool,
) -> Arc<dyn PaneSystem> {
    if cfg!(any(
        target_os = "linux",
        all(target_os = "macos", feature = "engine")
    )) {
        chromium_panes(thread, data_dir, without_graphics_card)
    } else {
        kangentic_browser_pane::browser_panes(thread, data_dir)
    }
}

/// Panes of the app's own Chromium, whatever the system. The helper is the one beside this program. On macOS there is
/// none, and Chromium's own parts are found in the app's bundle.
#[must_use]
pub fn chromium_panes(
    thread: Arc<dyn WindowThread>,
    data_dir: PathBuf,
    without_graphics_card: bool,
) -> Arc<dyn PaneSystem> {
    let helper = std::env::current_exe()
        .map_or_else(|_| HELPER.into(), |program| program.with_file_name(HELPER));
    chromium_panes_with(thread, data_dir, helper, without_graphics_card)
}

/// The same with a helper that lies somewhere else.
#[must_use]
pub fn chromium_panes_with(
    thread: Arc<dyn WindowThread>,
    data_dir: PathBuf,
    helper: PathBuf,
    without_graphics_card: bool,
) -> Arc<dyn PaneSystem> {
    Arc::new(app_side::ChromiumPanes::new(
        thread,
        data_dir,
        helper,
        without_graphics_card,
    ))
}

/// The app ends, so its Chromium does. Call it on the main thread when the app's loop is over (Tauri's
/// `RunEvent::Exit`), after [`PaneSystem::shut_down`] if there was time for that. It takes two seconds at most, and
/// nothing when no pane was ever open. No pane opens after it.
///
/// Only macOS needs it, where Chromium runs in the app. Without it Chromium may crash while the process ends.
pub fn end_with_app() {
    #[cfg(all(target_os = "macos", feature = "engine"))]
    in_app::mac::engine::end_with_app();
}

/// The same path without the `\\?\` that resolving a path adds on Windows. Chromium takes no such path.
pub(crate) fn plain_path(path: &Path) -> PathBuf {
    let Some(rest) = path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) else {
        return path.to_owned();
    };
    match rest.strip_prefix(r"UNC\") {
        Some(share) => PathBuf::from(format!(r"\\{share}")),
        None if rest.as_bytes().get(1..3) == Some(br":\") => PathBuf::from(rest),
        None => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resolved_path_is_written_the_plain_way() {
        for (resolved, plain) in [
            (r"\\?\C:\data\panes", r"C:\data\panes"),
            (r"\\?\UNC\server\share\panes", r"\\server\share\panes"),
            (r"C:\data", r"C:\data"),
            ("/home/dev/panes", "/home/dev/panes"),
        ] {
            assert_eq!(plain_path(Path::new(resolved)), Path::new(plain));
        }
    }
}
