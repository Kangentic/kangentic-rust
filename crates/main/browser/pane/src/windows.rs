//! Browser panes on Windows, with WebView2.
//!
//! Every WebView2 object belongs to the window's thread, so they live in [`LIVE`], and a [`WindowsPane`]
//! is only an id that posts work there. Two rules keep this from failing:
//!
//! - **Nothing in [`LIVE`] stays borrowed across a call to WebView2, Windows or the app.** Each of them can
//!   call back in before it returns.
//! - **Nothing here waits.** Answers arrive in callbacks. A nested message loop crashed the trial when the
//!   app closed.
//!
//! All `unsafe` of this crate is in this folder.

mod app_browser;
mod browser;
mod events;
mod own_page;
mod pane;
mod protocol_calls;
mod tint;
mod window;

use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kangentic_shared_domain::missing_file::{is_not_found, remove_tree};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::core::{PCWSTR, PWSTR};

use crate::deleted::{self, PROFILES_FOLDER};
use crate::queue::Queue;
use crate::turns::{BrowserUses, ProfileKey, ProfileTurns};
use crate::{
    Pane, PaneError, PaneProcess, PaneSetup, PaneSystem, ProcessKind, ProfileName, Reply, ReplyTo,
    SavedProfile, WindowThread, reply,
};
pub use app_browser::AppBrowser;
use browser::{BrowserSlots, ProfileData};
pub use own_page::{PageWork, WithPage, own_page};
use pane::{HeldPopup, LivePane, NewPane};

/// How long a browser that ended may still hold its files.
const FILES_LIMIT: Duration = Duration::from_secs(10);

/// Which browser the panes are in.
#[derive(Clone)]
struct Home {
    data_dir: PathBuf,
    /// It draws the app too, so it never ends while the app runs.
    is_of_the_app: bool,
}

#[derive(Default)]
struct Live {
    /// The browser that draws the app. Panes in one of their own do not have it.
    app: RefCell<Option<ICoreWebView2Environment10>>,
    browsers: RefCell<BrowserSlots>,
    uses: BrowserUses<ICoreWebView2Environment10>,
    profiles: ProfileTurns,
    panes: RefCell<HashMap<u64, Rc<LivePane>>>,
    popups: RefCell<HashMap<u64, HeldPopup>>,
}

thread_local! {
    /// Never dropped: at the end of the thread it is too late to call WebView2. `shut_down` empties it, but
    /// what still waits for a browser to end then never hears of it.
    static LIVE: ManuallyDrop<Live> = ManuallyDrop::new(Live::default());
}

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl From<windows::core::Error> for PaneError {
    fn from(error: windows::core::Error) -> Self {
        Self::System {
            code: error.code().0,
            // `error.message()` can be the text of an older error on this thread.
            message: error.code().message(),
        }
    }
}

impl From<io::Error> for PaneError {
    fn from(error: io::Error) -> Self {
        Self::System {
            code: error.raw_os_error().unwrap_or_default(),
            message: error.to_string(),
        }
    }
}

/// A text WebView2 hands over through an out argument, which this then frees.
fn text(
    read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>,
) -> windows::core::Result<String> {
    let mut value = PWSTR::null();
    read(&mut value)?;
    Ok(webview2_com::take_pwstr(value))
}

pub fn browser_version() -> Option<String> {
    // SAFETY: with no folder it looks for the installed WebView2, and `text` gives it a place for the answer.
    let version = text(|value| unsafe {
        GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), value)
    });
    version.ok().filter(|version| !version.is_empty())
}

/// The same path without the `\\?\` that resolving a path adds. WebView2 saves no download to a path that
/// has it.
fn plain_path(path: &Path) -> PathBuf {
    let Some(rest) = path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) else {
        return path.to_owned();
    };
    match rest.strip_prefix(r"UNC\") {
        Some(share) => PathBuf::from(format!(r"\\{share}")),
        None if rest.as_bytes().get(1..3) == Some(br":\") => PathBuf::from(rest),
        None => path.to_owned(),
    }
}

/// Remove a folder, waiting for a browser that has just ended to let go of it. One that is not there is
/// not an error.
fn remove_folder(folder: &Path) -> Result<(), PaneError> {
    let end = Instant::now() + FILES_LIMIT;
    loop {
        match remove_tree(folder) {
            Ok(()) => return Ok(()),
            Err(error) if Instant::now() > end => return Err(error.into()),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// A profile that is being deleted. Everything else that wants it waits until this is dropped.
struct ProfileHold {
    key: ProfileKey,
    home: Home,
    thread: Arc<dyn WindowThread>,
}

impl ProfileHold {
    fn new(key: ProfileKey, home: Home, thread: Arc<dyn WindowThread>) -> Self {
        LIVE.with(|live| live.profiles.hold(key.clone()));
        Self { key, home, thread }
    }

    /// The profile is empty now. Its folder goes at the next start when the browser cannot end before.
    fn note(&self) -> Result<(), PaneError> {
        if self.home.is_of_the_app {
            deleted::note(&self.home.data_dir, &self.key.1)?;
        }
        Ok(())
    }
}

impl Drop for ProfileHold {
    fn drop(&mut self) {
        let key = self.key.clone();
        self.thread.run(Box::new(move || {
            LIVE.with(|live| live.profiles.release(&key))
        }));
    }
}

fn process_kind(kind: COREWEBVIEW2_PROCESS_KIND) -> ProcessKind {
    match kind {
        COREWEBVIEW2_PROCESS_KIND_BROWSER => ProcessKind::Browser,
        COREWEBVIEW2_PROCESS_KIND_RENDERER => ProcessKind::Page,
        COREWEBVIEW2_PROCESS_KIND_GPU => ProcessKind::Gpu,
        COREWEBVIEW2_PROCESS_KIND_UTILITY => ProcessKind::Utility,
        _ => ProcessKind::Other,
    }
}

pub(crate) struct WindowsPanes {
    id: u64,
    thread: Arc<dyn WindowThread>,
    home: Home,
}

impl WindowsPanes {
    /// Panes in a browser of their own.
    pub(crate) fn apart(thread: Arc<dyn WindowThread>, data_dir: &Path) -> Self {
        let home = Home {
            data_dir: plain_path(data_dir),
            is_of_the_app: false,
        };
        Self::new(thread, home)
    }

    fn new(thread: Arc<dyn WindowThread>, home: Home) -> Self {
        Self {
            id: next_id(),
            thread: Arc::new(Queue::new(thread)),
            home,
        }
    }

    /// Runs on the window's thread.
    fn clear(
        (system, profile): ProfileKey,
        home: &Home,
        thread: &Arc<dyn WindowThread>,
        data: ProfileData,
        hold: Option<ProfileHold>,
        to: ReplyTo<()>,
    ) {
        let then = move |browser| match browser {
            Ok(browser) => browser::clear_profile(&browser, &profile, data, hold, to),
            Err(error) => to.send(Err(error)),
        };
        browser::with_browser(system, home, thread, Box::new(then));
    }

    /// Runs on the window's thread, once the profile's panes are closed.
    fn delete(key: ProfileKey, home: &Home, thread: &Arc<dyn WindowThread>, to: ReplyTo<()>) {
        let hold = ProfileHold::new(key.clone(), home.clone(), Arc::clone(thread));
        let system = key.0;
        if home.is_of_the_app || browser::is_running(system) {
            return Self::clear(key, home, thread, ProfileData::All, Some(hold), to);
        }
        let folder = home.data_dir.join(PROFILES_FOLDER).join(key.1.folder());
        // A browser that was shut down may still be ending.
        let remove = move || {
            // Off the window's thread, because a profile can hold thousands of cache files.
            std::thread::spawn(move || {
                let removed = remove_folder(&folder);
                drop(hold);
                to.send(removed);
            });
        };
        LIVE.with(|live| live.uses.after_end(system, Box::new(remove)));
    }
}

impl PaneSystem for WindowsPanes {
    fn is_available(&self) -> bool {
        true
    }

    fn browser_version(&self) -> Option<String> {
        browser_version()
    }

    fn create(&self, profile: &ProfileName, setup: PaneSetup) -> Reply<Arc<dyn Pane>> {
        let (to, answer) = reply();
        let new = NewPane {
            system: self.id,
            home: self.home.clone(),
            thread: Arc::clone(&self.thread),
            profile: profile.clone(),
            setup,
        };
        self.thread
            .run(Box::new(move || pane::create(new, None, to)));
        answer
    }

    fn saved_profiles(&self) -> Result<Vec<SavedProfile>, PaneError> {
        let unreadable = |error: io::Error| PaneError::ProfilesUnreadable {
            message: error.to_string(),
        };
        let root = self.home.data_dir.join(PROFILES_FOLDER);
        let folders = match root.read_dir() {
            Ok(folders) => folders,
            // Windows says of a file in the folder's place that nothing is there.
            Err(error) if is_not_found(&error) && !root.is_file() => return Ok(Vec::new()),
            Err(error) => return Err(unreadable(error)),
        };
        let is_deleted = deleted::is_noted(&self.home.data_dir).map_err(unreadable)?;
        let mut profiles = Vec::new();
        for folder in folders {
            let folder = folder.map_err(unreadable)?;
            let Some(name) = folder
                .file_name()
                .to_str()
                .and_then(ProfileName::from_folder)
            else {
                continue;
            };
            if is_deleted(&name) {
                continue;
            }
            let modified = folder.metadata().and_then(|folder| folder.modified()).ok();
            profiles.push(SavedProfile { name, modified });
        }
        Ok(profiles)
    }

    fn clear_profile(&self, profile: &ProfileName) -> Reply<()> {
        let (to, answer) = reply();
        let (key, home) = ((self.id, profile.clone()), self.home.clone());
        let thread = Arc::clone(&self.thread);
        self.thread.run(Box::new(move || {
            let of = key.clone();
            let clear = move || Self::clear(key, &home, &thread, ProfileData::Site, None, to);
            LIVE.with(|live| live.profiles.when_free(&of, Box::new(clear)));
        }));
        answer
    }

    fn delete_profile(&self, profile: &ProfileName) -> Reply<()> {
        let (to, answer) = reply();
        let (key, home) = ((self.id, profile.clone()), self.home.clone());
        let thread = Arc::clone(&self.thread);
        self.thread.run(Box::new(move || {
            pane::close_all(|pane| pane.belongs_to(key.0, Some(&key.1)));
            LIVE.with(|live| live.profiles.close_making(&key));
            let of = key.clone();
            let delete = move || Self::delete(key, &home, &thread, to);
            LIVE.with(|live| live.profiles.when_free(&of, Box::new(delete)));
        }));
        answer
    }

    fn processes(&self) -> Reply<Vec<PaneProcess>> {
        let (to, answer) = reply();
        let system = self.id;
        self.thread
            .run(Box::new(move || to.send(browser::processes(system))));
        answer
    }

    fn shut_down(&self) -> Reply<()> {
        let (to, answer) = reply();
        let (system, is_of_the_app) = (self.id, self.home.is_of_the_app);
        self.thread.run(Box::new(move || {
            pane::close_all(|pane| pane.belongs_to(system, None));
            LIVE.with(|live| live.profiles.shut_down(system));
            browser::end_browser(system, is_of_the_app, to);
        }));
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removing_a_profile_folder_leaves_the_others() {
        let profiles = tempfile::tempdir().unwrap();
        let (gone, kept) = (profiles.path().join("gone"), profiles.path().join("kept"));
        std::fs::create_dir_all(gone.join("Network")).unwrap();
        std::fs::create_dir(&kept).unwrap();
        assert_eq!(remove_folder(&gone), Ok(()));
        assert_eq!(remove_folder(&gone), Ok(()));
        assert!(!gone.exists() && kept.exists());
    }

    /// A browser that has just ended still holds its files for a moment.
    #[test]
    fn a_folder_goes_once_its_files_are_let_go() {
        use std::os::windows::fs::OpenOptionsExt;
        let profiles = tempfile::tempdir().unwrap();
        let gone = profiles.path().join("gone");
        std::fs::create_dir(&gone).unwrap();
        let mut only_here = std::fs::OpenOptions::new();
        only_here.write(true).create(true).share_mode(0);
        let held = only_here.open(gone.join("Cookies")).unwrap();
        let lets_go = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            drop(held);
        });
        assert_eq!(remove_folder(&gone), Ok(()));
        assert!(!gone.exists());
        lets_go.join().unwrap();
    }

    /// The numbers are those of WebView2's own pages.
    #[test]
    fn a_process_of_the_browser_is_told_by_its_number() {
        let kinds = [0, 1, 2, 3, 4, 5].map(|kind| process_kind(COREWEBVIEW2_PROCESS_KIND(kind)));
        use ProcessKind::{Browser, Gpu, Other, Page, Utility};
        assert_eq!(kinds, [Browser, Page, Utility, Other, Gpu, Other]);
    }

    #[test]
    fn an_error_of_windows_keeps_its_number_and_its_words() {
        const DENIED: windows::core::HRESULT =
            windows::core::HRESULT(0x8007_0005_u32.cast_signed());
        let from_windows = PaneError::from(windows::core::Error::from_hresult(DENIED));
        let from_a_file = PaneError::from(io::Error::from_raw_os_error(5));
        for (error, number) in [(from_windows, DENIED.0), (from_a_file, 5)] {
            let PaneError::System { code, message } = error else {
                panic!("{error:?}");
            };
            assert_eq!(code, number);
            assert!(!message.is_empty());
        }
    }

    /// Asking for the profiles needs no window.
    struct NoThread;

    impl WindowThread for NoThread {
        fn run(&self, _work: Box<dyn FnOnce() + Send>) {}
    }

    #[test]
    fn a_folder_that_no_browser_has_used_has_no_profiles() {
        let data = tempfile::tempdir().unwrap();
        let panes = WindowsPanes::apart(Arc::new(NoThread), data.path());
        assert_eq!(panes.saved_profiles(), Ok(Vec::new()));
        // What cannot be read is no empty list.
        std::fs::write(data.path().join(PROFILES_FOLDER), "").unwrap();
        assert!(matches!(
            panes.saved_profiles(),
            Err(PaneError::ProfilesUnreadable { .. })
        ));
    }

    #[test]
    fn a_resolved_path_is_written_the_plain_way() {
        for (resolved, plain) in [
            (r"\\?\C:\data\report.txt", r"C:\data\report.txt"),
            (
                r"\\?\UNC\server\share\report.txt",
                r"\\server\share\report.txt",
            ),
            (r"C:\data", r"C:\data"),
            (r"\\server\share", r"\\server\share"),
            (r"\\?\Volume{0}\data", r"\\?\Volume{0}\data"),
        ] {
            assert_eq!(plain_path(Path::new(resolved)), Path::new(plain));
        }
    }
}
