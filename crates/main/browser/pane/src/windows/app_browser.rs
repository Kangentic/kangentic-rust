//! The browser that draws the app, with the panes in it.
//!
//! WebView2 runs one browser for each data folder, and refuses a second environment whose options are others. So one
//! environment is made here, with what the app and the panes need, and every window and every pane takes it.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{CoreWebView2EnvironmentOptions, CreateCoreWebView2EnvironmentCompletedHandler};
use windows::Win32::Globalization::{
    GetUserDefaultUILanguage, LCIDToLocaleName, LOCALE_ALLOW_NEUTRAL_NAMES, MAX_LOCALE_NAME,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::core::{HSTRING, Interface as _, PCWSTR};

use super::browser::privacy;
use super::{Home, LIVE, WindowsPanes, plain_path};
use crate::{PaneError, PaneSystem, WindowThread, deleted};

/// The browser that draws the app. This only names it, so it can be anywhere. The browser itself belongs to the thread
/// of the windows.
#[derive(Debug, Clone)]
pub struct AppBrowser {
    data_dir: PathBuf,
}

/// An environment on its way from the thread of the windows into a window that is made there.
struct Handed(ICoreWebView2Environment);

// SAFETY: another thread only moves it on to Tauri, which uses it on the thread it came from. `LIVE` holds a reference
// for as long as that thread runs, so one that is dropped elsewhere on the way is never the last.
unsafe impl Send for Handed {}

impl AppBrowser {
    /// Start it. Once, on the thread of the windows and before the first of them, because it waits, and answers
    /// messages of the windows meanwhile.
    ///
    /// # Errors
    /// When Windows has no WebView2, or refuses the folder.
    pub fn start(data_dir: &Path, arguments: &str) -> Result<Self, PaneError> {
        let data_dir = plain_path(data_dir);
        // What stays behind waits for the next start.
        let _ = deleted::set_aside(&data_dir);
        let environment = make(&data_dir, arguments)?.cast()?;
        LIVE.with(|live| live.app.replace(Some(environment)));
        Ok(Self { data_dir })
    }

    /// What a window of the app is made with. Tauri takes it as it is.
    ///
    /// # Errors
    /// When the app is closing.
    pub fn environment(
        &self,
        thread: &dyn WindowThread,
    ) -> Result<ICoreWebView2Environment, PaneError> {
        let (to, from) = mpsc::channel();
        thread.run(Box::new(move || {
            let environment = LIVE.with(|live| live.app.borrow().clone());
            if let Some(environment) = environment.and_then(|environment| environment.cast().ok()) {
                // Nobody waits any more when this fails.
                let _ = to.send(Handed(environment));
            }
        }));
        let Handed(environment) = from.recv().map_err(|_| PaneError::Closed)?;
        Ok(environment)
    }

    /// The panes in this browser. It goes on when they are all closed, and a crash of it takes the app's windows too, as
    /// in the original.
    #[must_use]
    pub fn panes(&self, thread: Arc<dyn WindowThread>) -> Arc<dyn PaneSystem> {
        let home = Home {
            data_dir: self.data_dir.clone(),
            is_of_the_app: true,
        };
        Arc::new(WindowsPanes::new(thread, home))
    }

    /// Whether [`Self::remove_deleted_profiles`] has something to do.
    #[must_use]
    pub fn has_deleted_profiles(&self) -> bool {
        deleted::has_aside(&self.data_dir)
    }

    /// Delete the folders of the profiles that were deleted in an earlier run. It can take seconds, so call it on a
    /// thread of its own.
    ///
    /// # Errors
    /// When a file cannot be deleted. The next start tries again.
    pub fn remove_deleted_profiles(&self) -> io::Result<()> {
        deleted::remove_aside(&self.data_dir)
    }
}

/// The language of Windows, which `wry` gives a browser too. Without one a page could hear of another.
fn language() -> String {
    let mut name = [0; MAX_LOCALE_NAME as usize];
    // SAFETY: both only read settings of the user, and `name` outlives the call.
    let length = unsafe {
        LCIDToLocaleName(
            u32::from(GetUserDefaultUILanguage()),
            Some(&mut name),
            LOCALE_ALLOW_NEUTRAL_NAMES,
        )
    };
    // The length counts the zero at the end.
    let length = usize::try_from(length)
        .unwrap_or_default()
        .saturating_sub(1);
    String::from_utf16_lossy(&name[..length])
}

fn make(data_dir: &Path, arguments: &str) -> Result<ICoreWebView2Environment, PaneError> {
    let options = CoreWebView2EnvironmentOptions::default();
    // SAFETY: nothing else holds `options` yet, which is what these setters ask for.
    unsafe {
        options.set_additional_browser_arguments(arguments.to_owned());
        options.set_language(language());
    }
    privacy(&options);
    // SAFETY: this is the thread of the windows, which Tauri starts the same way. A second time does nothing.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
    let folder = HSTRING::from(data_dir);
    let (sender, made) = mpsc::channel();
    let asked = CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        // SAFETY: every argument outlives the call, and WebView2 keeps its own reference to the handler.
        Box::new(move |handler| unsafe {
            let options = ICoreWebView2EnvironmentOptions::from(options);
            CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &folder, &options, &handler)
                .map_err(webview2_com::Error::WindowsError)
        }),
        Box::new(move |code, environment| {
            let _ = sender.send(environment);
            code
        }),
    );
    match asked {
        Ok(()) => made.recv().ok().flatten().ok_or(PaneError::Unavailable),
        Err(webview2_com::Error::WindowsError(error)) => Err(error.into()),
        Err(_) => Err(PaneError::Closed),
    }
}
