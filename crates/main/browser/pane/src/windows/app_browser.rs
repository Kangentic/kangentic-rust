//! The browser that draws the app, with the panes in it.
//!
//! WebView2 runs one browser for each data folder, and refuses a second environment whose options are others. So one
//! environment is made here, with what the app and the panes need, and every window and every pane takes it.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler,
};
use windows::Win32::Foundation::{E_POINTER, ERROR_BUSY, ERROR_INVALID_STATE, HWND};
use windows::Win32::Globalization::{
    GetUserDefaultUILanguage, LCIDToLocaleName, LOCALE_ALLOW_NEUTRAL_NAMES, MAX_LOCALE_NAME,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;
use windows::core::{HRESULT, HSTRING, Interface as _, PCWSTR};

use super::browser::privacy;
use super::window::create_offscreen;
use super::{Home, LIVE, WindowsPanes, plain_path};
use crate::{PaneError, PaneSystem, WindowThread, deleted};

/// The browser that draws the app. This only names it, so it can be anywhere. The browser itself belongs to the thread
/// of the windows.
#[derive(Debug, Clone)]
pub struct AppBrowser {
    data_dir: PathBuf,
}

/// How long the browser of an earlier start gets to end. It took under a second on a busy computer.
const LAST_ONE_ENDS_WITHIN: Duration = Duration::from_secs(10);

/// Between two looks whether it has.
const LOOK_AGAIN: Duration = Duration::from_millis(100);

/// Keeps the browser running until it is dropped, with a page that nobody sees.
#[derive(Debug)]
pub struct KeptRunning {
    host: HWND,
    page: Option<ICoreWebView2Controller>,
}

impl Drop for KeptRunning {
    fn drop(&mut self) {
        // SAFETY: both belong to this thread, since neither can be sent to another. A failure means that it is gone.
        unsafe {
            if let Some(page) = &self.page {
                // It fails when the browser is gone, and then nothing is left to close.
                let _ = page.Close();
            }
            let _ = DestroyWindow(self.host);
        }
    }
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

    /// After a window could not be made. The browser of an earlier start can still be ending, and when that one had other
    /// options, WebView2 refuses this one until it is gone. This waits until this one gives a page, on the thread of the
    /// windows, whatever the reason was. A window can be made again while what it gives is held.
    ///
    /// # Errors
    /// When this one gives no page in that time.
    pub fn wait_for_the_last_one(&self) -> Result<KeptRunning, PaneError> {
        self.wait_until(Instant::now() + LAST_ONE_ENDS_WITHIN)
    }

    #[expect(
        clippy::unused_self,
        reason = "the browser that LIVE holds is this one's"
    )]
    fn wait_until(&self, until: Instant) -> Result<KeptRunning, PaneError> {
        let environment = LIVE
            .with(|live| live.app.borrow().clone())
            .ok_or(PaneError::Closed)?;
        let mut kept = KeptRunning {
            host: create_offscreen()?,
            page: None,
        };
        let page = once_free(
            || hidden_page(&environment, kept.host),
            || {
                let waits = Instant::now() < until;
                if waits {
                    thread::sleep(LOOK_AGAIN);
                }
                waits
            },
        )?;
        kept.page = Some(page);
        Ok(kept)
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

/// Whether another browser has the folder. WebView2 names the second one in its documents, and gave the first one here.
fn is_taken(error: &windows::core::Error) -> bool {
    [ERROR_BUSY, ERROR_INVALID_STATE]
        .map(|code| HRESULT::from_win32(code.0))
        .contains(&error.code())
}

/// Makes it again for as long as another browser has the folder and `waits` says to go on.
fn once_free<T>(
    mut make: impl FnMut() -> windows::core::Result<T>,
    mut waits: impl FnMut() -> bool,
) -> windows::core::Result<T> {
    loop {
        match make() {
            Err(error) if is_taken(&error) && waits() => {}
            made => return made,
        }
    }
}

fn hidden_page(
    environment: &ICoreWebView2Environment10,
    host: HWND,
) -> windows::core::Result<ICoreWebView2Controller> {
    let (sender, made) = mpsc::channel();
    let handler =
        CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |code, page| {
            let page = code.and_then(|()| page.ok_or_else(|| E_POINTER.into()));
            // Nobody waits any more when this fails.
            let _ = sender.send(page);
            Ok(())
        }));
    // SAFETY: this is the environment's thread, `host` is a live window of it, and WebView2 keeps its own reference to the
    // handler, which runs here too.
    unsafe { environment.CreateCoreWebView2Controller(host, &handler) }?;
    match webview2_com::wait_with_pump(made) {
        Ok(page) => page,
        Err(webview2_com::Error::WindowsError(error)) => Err(error),
        // The program ends.
        Err(_) => Err(E_POINTER.into()),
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

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::E_ACCESSDENIED;

    use super::*;

    fn refused(code: u32) -> windows::core::Error {
        HRESULT::from_win32(code).into()
    }

    #[test]
    fn a_folder_that_another_browser_has_is_asked_for_again() {
        assert_eq!(refused(ERROR_BUSY.0).code().0.cast_unsigned(), 0x8007_00AA);
        let mut answers = vec![
            Ok("a page"),
            Err(refused(ERROR_INVALID_STATE.0)),
            Err(refused(ERROR_BUSY.0)),
        ];
        let mut waited = 0;
        let made = once_free(
            || answers.pop().unwrap(),
            || {
                waited += 1;
                true
            },
        );
        assert_eq!((made.unwrap(), waited), ("a page", 2));
    }

    #[test]
    fn it_ends_when_the_time_is_over_and_at_any_other_refusal() {
        let never = once_free(|| Err::<(), _>(refused(ERROR_BUSY.0)), || false);
        assert!(is_taken(&never.unwrap_err()));
        let denied = once_free(
            || Err::<(), _>(E_ACCESSDENIED.into()),
            || panic!("nothing to wait for"),
        );
        assert_eq!(denied.unwrap_err().code(), E_ACCESSDENIED);
    }

    // runs-here: a browser that nobody sees, in a temp folder, and it ends by itself
    #[test]
    fn a_browser_with_other_options_starts_once_the_last_one_is_gone() {
        let folder = tempfile::tempdir().unwrap();
        let last = make(folder.path(), "--disable-gpu")
            .unwrap()
            .cast()
            .unwrap();
        let host = create_offscreen().unwrap();
        let page = hidden_page(&last, host).unwrap();
        let mut last = Some((
            KeptRunning {
                host,
                page: Some(page),
            },
            last,
        ));

        let next = make(folder.path(), "--disable-gpu --mute-audio")
            .unwrap()
            .cast()
            .unwrap();
        let host = create_offscreen().unwrap();
        let mut refusals = 0;
        let page = once_free(
            || hidden_page(&next, host),
            || {
                refusals += 1;
                last = None;
                thread::sleep(LOOK_AGAIN);
                refusals < 100
            },
        );
        let _next = KeptRunning {
            host,
            page: Some(page.unwrap()),
        };
        assert!(refusals > 0, "WebView2 let two browsers have one folder");
    }

    // runs-here: a browser that nobody sees, in a temp folder, and it ends by itself
    #[test]
    fn a_start_waits_while_the_last_browser_is_still_there() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().to_owned();
        let (is_there, runs) = mpsc::channel();
        let (is_refused, refused) = mpsc::channel();
        let last = thread::spawn(move || {
            let last = make(&path, "--disable-gpu").unwrap().cast().unwrap();
            let host = create_offscreen().unwrap();
            let page = Some(hidden_page(&last, host).unwrap());
            let page = KeptRunning { host, page };
            is_there.send(()).unwrap();
            refused.recv().unwrap();
            thread::sleep(3 * LOOK_AGAIN);
            drop(page);
            Instant::now()
        });
        runs.recv().unwrap();
        let browser = AppBrowser::start(folder.path(), "--disable-gpu --mute-audio").unwrap();
        let environment = LIVE.with(|live| live.app.borrow().clone()).unwrap();
        let host = create_offscreen().unwrap();
        assert!(hidden_page(&environment, host).is_err());
        drop(KeptRunning { host, page: None });
        assert!(browser.wait_until(Instant::now()).is_err());
        is_refused.send(()).unwrap();
        let kept = browser.wait_for_the_last_one().unwrap();
        let there_at = Instant::now();
        assert!(there_at > last.join().unwrap(), "it did not wait");
        assert!(kept.page.is_some());
        drop(kept);
        LIVE.with(|live| live.app.take());
        let closing = browser.wait_for_the_last_one();
        assert!(matches!(closing, Err(PaneError::Closed)));
    }
}
