//! The ready-made Chromium of the CEF project, which draws the app's own pages and the Browser panes.
//!
//! Chromium (the Chromium Embedded Framework, through the `cef` crate) runs in a program of its own,
//! `kangentic-chromium`. The app starts it and talks to it over its standard input and output. So a browser that crashes
//! leaves the app alive, and it can end and start again while the app runs, which Chromium cannot do inside one process.
//!
//! macOS is the exception. No window of another program can sit inside one of the app there, so Chromium runs in the
//! app itself, and stays until the app ends: see `in_app`.
//!
//! - [`AppChromium`] draws the app and its panes. [`app_panes`] gives panes alone, to a program that something else draws.
//! - `app_side` is the app's half. It links nothing of Chromium.
//! - `helper` is the other half, behind the feature `engine`.
//!
//! Chromium takes 250 to 500 ms to start and some 170 MB. So panes alone start it with the first of them.

mod app_side;
#[cfg(any(feature = "engine", test))]
mod compile_ahead;
#[cfg(any(all(windows, feature = "engine"), test))]
mod first_color;
#[cfg(feature = "engine")]
pub mod helper;
#[cfg(any(all(target_os = "macos", feature = "engine"), test))]
mod in_app;
mod link;
#[cfg(any(feature = "engine", test))]
mod loads;
mod own_page;
#[cfg(any(feature = "engine", test))]
mod rights;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kangentic_browser_pane::{
    Pane, PaneSetup, PaneSystem, ProfileName, Reply, UnavailablePanes, WindowThread,
};

pub use own_page::{OWN_ORIGIN, OwnFile, OwnPage, OwnPageClient, Speaker, Word, origin_of};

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

/// Browser panes in a browser of their own, for a program whose windows something else draws. On macOS that program has to be
/// built with the feature `engine`. Without it panes say there that they are not available.
#[must_use]
pub fn app_panes(
    thread: Arc<dyn WindowThread>,
    data_dir: PathBuf,
    without_graphics_card: bool,
) -> Arc<dyn PaneSystem> {
    if cfg!(any(not(target_os = "macos"), feature = "engine")) {
        chromium_panes(thread, data_dir, without_graphics_card)
    } else {
        Arc::new(UnavailablePanes)
    }
}

/// Panes of the ready-made Chromium, whatever the system. The helper is the one beside this program. On macOS there is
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

/// The Chromium that draws the app's own page and its panes. It starts at once and stays.
pub struct AppChromium(Arc<app_side::ChromiumPanes>);

impl AppChromium {
    #[must_use]
    pub fn start(
        thread: Arc<dyn WindowThread>,
        data_dir: PathBuf,
        helper: PathBuf,
        without_graphics_card: bool,
    ) -> Self {
        let panes = app_side::ChromiumPanes::new(thread, data_dir, helper, without_graphics_card);
        panes.keep_warm();
        Self(Arc::new(panes))
    }

    #[must_use]
    pub fn panes(&self) -> Arc<dyn PaneSystem> {
        Arc::clone(&self.0) as Arc<dyn PaneSystem>
    }

    /// Open the app's own page. Its profile is for no pane.
    #[must_use]
    pub fn open(
        &self,
        profile: &ProfileName,
        setup: PaneSetup,
        page: OwnPage,
    ) -> Reply<Arc<dyn Pane>> {
        self.0.open_own(profile, setup, page)
    }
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
    use kangentic_browser_pane::{PaneClient, PaneEvent, Place, Rect, WindowHandle};

    use super::*;

    struct AtOnce;

    impl WindowThread for AtOnce {
        fn run(&self, work: Box<dyn FnOnce() + Send>) {
            work();
        }
    }

    struct Nobody;

    impl PaneClient for Nobody {
        fn event(&self, _: PaneEvent) {}
    }

    impl OwnPageClient for Nobody {
        fn file(&self, _: &str) -> Option<OwnFile> {
            None
        }
        fn called(&self, _: &str, _: &Speaker) {}
        fn dragged(&self, _: Vec<PathBuf>) {}
    }

    // runs-here: the program it would start is not there, and no window has this number.
    #[cfg(not(target_os = "macos"))]
    #[tokio::test]
    async fn an_app_without_its_browser_hears_that_and_does_not_wait() {
        let data = tempfile::tempdir().unwrap();
        let (folder, helper) = (data.path().join("panes"), data.path().join("none"));
        let chromium = AppChromium::start(Arc::new(AtOnce), folder, helper, false);
        let setup = PaneSetup {
            place: Place {
                window: WindowHandle(0),
                bounds: Rect::new(0, 0, 40, 30),
                is_shown: false,
            },
            client: Arc::new(Nobody),
            user_agent: None,
            start_scripts: Vec::new(),
            shows_dialogs: false,
        };
        let page = OwnPage {
            url: OWN_ORIGIN.to_owned(),
            bridge: String::new(),
            background: None,
            client: Arc::new(Nobody),
        };
        let profile = ProfileName::from_jar("kng-app").unwrap();
        assert!(chromium.open(&profile, setup, page).await.is_err());
        assert_eq!(chromium.panes().processes().await, Ok(Vec::new()));
    }

    // runs-here: nothing starts before the first pane.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_program_without_windows_of_its_own_can_show_panes() {
        let data = tempfile::tempdir().unwrap();
        let panes = app_panes(Arc::new(AtOnce), data.path().to_owned(), false);
        assert!(panes.is_available());
    }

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
