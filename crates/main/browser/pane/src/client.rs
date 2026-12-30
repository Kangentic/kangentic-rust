//! What a pane tells the app, and what it asks the app to decide.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::{Pane, PaneSetup, Reply};

/// The app's side of a pane. Every method runs on the window's thread and holds up the app's screen until
/// it returns, so it decides at once and hands longer work elsewhere. It may call the pane. It must not
/// wait for the answer.
///
/// Each decision has the answer that lets the page do the least.
pub trait PaneClient: Send + Sync {
    fn event(&self, event: PaneEvent);

    /// Whether the page may go to this address. Asked for the app's own [`Pane::navigate`] too.
    fn navigation(&self, request: &NavigationRequest) -> bool {
        request.is_web_page()
    }

    /// The page wants a new window. Keep the request and call [`PopupRequest::open`], now or later, or
    /// drop it to refuse. The page's script waits until then. When the page's pane closes first, opening it
    /// answers [`PaneError::Closed`](crate::PaneError::Closed). A middle click on a link asks here too, and
    /// nothing in the request says so.
    fn popup(&self, request: PopupRequest) {
        drop(request);
    }

    fn permission(&self, _request: &PermissionRequest) -> bool {
        false
    }

    /// The answer to a page's `alert`, `confirm`, `prompt` or "leave this page?". No box is ever shown, and
    /// the page's script waits, so an agent says beforehand what it wants answered. A driver also hears
    /// `Page.javascriptDialogOpening`, but its own `Page.handleJavaScriptDialog` comes too late.
    fn dialog(&self, _request: &DialogRequest) -> DialogAnswer {
        DialogAnswer::Dismiss
    }

    /// Where to save a file, or `None` to cancel the download. No dialog is shown either way.
    fn download(&self, _request: &DownloadRequest) -> Option<PathBuf> {
        None
    }

    /// Whether the app takes this key, so the page never gets it. Only shortcut keys are asked about: the
    /// function keys, Escape, Tab, arrows and the like, and any key held with Ctrl or Alt. Plain letters
    /// go to the page unseen, and so does everything a driver sends.
    fn key(&self, _key: &KeyPress) -> bool {
        false
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PaneEvent {
    NavigationStarted {
        url: String,
    },
    /// The page changed. Anything a driver knew about the last one is stale.
    NavigationCommitted {
        url: String,
        is_error_page: bool,
    },
    /// The address changed and the page did not, as a single-page app does.
    AddressChanged {
        url: String,
    },
    DomReady,
    NavigationFinished {
        url: String,
        error: Option<NavigationError>,
        /// This one lost to a newer navigation, which is still loading.
        still_loading: bool,
    },
    TitleChanged {
        title: String,
    },
    HistoryChanged {
        can_go_back: bool,
        can_go_forward: bool,
    },
    ZoomChanged {
        factor: f64,
    },
    /// The user turned the wheel by one step with Ctrl held, and the page left that to the browser. The page has the zoom it
    /// had, and the app decides on another. macOS never says it.
    WheelZoomed {
        is_in: bool,
    },
    /// The page has the keyboard.
    Focused,
    Blurred,
    /// The user went past the page's last control with Tab, or before its first with Shift+Tab. The page still has the
    /// keyboard, and the app gives it to a control of its own.
    TabbedOut {
        backward: bool,
    },
    /// The page called `window.close()`. The pane stays until the app closes it.
    CloseRequested,
    ProcessFailed(ProcessFailure),
    DownloadProgress {
        path: PathBuf,
        received: u64,
        /// `None` when the server did not say.
        total: Option<u64>,
    },
    /// Comes once for every download the app gave a path. A pane that closes cancels the ones that still
    /// run, so hide it and close it later to let them finish.
    DownloadFinished {
        path: PathBuf,
        completed: bool,
    },
    /// The last event of a pane, however it closed.
    Closed,
}

/// Why a page did not load, in a few kinds. [`NavigationError::Other`] is all that has no kind here. DevTools' `Page.navigate` answers with the browser's own name for the error
/// (`net::ERR_CONNECTION_REFUSED`), and asks [`PaneClient::navigation`] first like any other navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NavigationError {
    /// Another navigation took over, or the app refused this one.
    Canceled,
    HostNotFound,
    CannotConnect,
    ConnectionLost,
    TimedOut,
    BadCertificate,
    SignInRequired,
    Other,
}

/// A process of the browser ended or stopped answering.
///
/// - [`ProcessKind::Browser`]: every pane is closed. Create them again.
/// - [`ProcessKind::Page`]: the pane is blank until [`Pane::reload`] or [`Pane::navigate`]. When the
///   reason is [`ProcessFailureReason::Unresponsive`] the page still runs, and this event repeats until
///   it answers again. It takes about 16 seconds after the user or an agent clicks or types, and does not
///   always come, so a driver needs time limits of its own.
/// - The others recover by themselves, or cost one frame of the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessFailure {
    pub kind: ProcessKind,
    pub reason: ProcessFailureReason,
    pub exit_code: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ProcessKind {
    Browser,
    /// The process that runs a page.
    Page,
    Gpu,
    Utility,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProcessFailureReason {
    Unresponsive,
    Terminated,
    Crashed,
    LaunchFailed,
    OutOfMemory,
    Unexpected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavigationRequest {
    pub url: String,
    pub is_user_initiated: bool,
    pub is_redirect: bool,
}

impl NavigationRequest {
    /// Whether this is an address the original's pane opens: http, https, or the blank page.
    #[must_use]
    pub fn is_web_page(&self) -> bool {
        let scheme = |name: &str| {
            self.url
                .get(..name.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(name))
        };
        scheme("http://") || scheme("https://") || self.url.eq_ignore_ascii_case("about:blank")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionRequest {
    pub url: String,
    pub kind: PermissionKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PermissionKind {
    Microphone,
    Camera,
    Geolocation,
    Notifications,
    OtherSensors,
    ClipboardRead,
    MultipleDownloads,
    FileAccess,
    Autoplay,
    LocalFonts,
    Midi,
    WindowManagement,
    /// The page did not ask. Its server wants a client certificate, and the browser would show its box to pick one.
    /// Say yes only where a person sees the page and no agent drives it.
    CertificateBox,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogRequest {
    pub url: String,
    pub kind: DialogKind,
    pub message: String,
    /// What a `prompt` suggests.
    pub default_text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DialogKind {
    Alert,
    Confirm,
    Prompt,
    /// The page asks before it is left. Dismissing it stays on the page.
    BeforeUnload,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DialogAnswer {
    Dismiss,
    /// `text` is what a `prompt` returns.
    Accept {
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadRequest {
    pub url: String,
    /// The browser's name for the file, without a folder. The server had a say in it.
    pub file_name: String,
    pub mime_type: String,
    pub total: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyPress {
    /// The Windows virtual key code.
    pub virtual_key: u32,
    pub control: bool,
    pub shift: bool,
    pub alt: bool,
    /// Cmd on a Mac, and the Windows key elsewhere.
    pub meta: bool,
    /// The key is held down, and this is not its first press.
    pub is_repeat: bool,
}

/// A page's `window.open`, or a link that wants a window of its own.
pub struct PopupRequest {
    pub url: String,
    pub is_user_initiated: bool,
    /// The width and height the page asked for.
    pub size: Option<(u32, u32)>,
    opener: Box<dyn PopupOpener>,
}

/// What a [`PopupRequest`] does when the app says yes. Dropped, it refuses.
pub trait PopupOpener: Send {
    fn open(self: Box<Self>, setup: PaneSetup) -> Reply<Arc<dyn Pane>>;
}

impl PopupRequest {
    /// Public so a fake pane can ask too.
    #[must_use]
    pub fn new(
        url: String,
        is_user_initiated: bool,
        size: Option<(u32, u32)>,
        opener: Box<dyn PopupOpener>,
    ) -> Self {
        Self {
            url,
            is_user_initiated,
            size,
            opener,
        }
    }

    /// Open the popup as a pane in the window `setup` names, with the profile of the page that asked, so
    /// the two share cookies and `window.opener` works. The popup loads its address by itself.
    pub fn open(self, setup: PaneSetup) -> Reply<Arc<dyn Pane>> {
        self.opener.open(setup)
    }
}

impl fmt::Debug for PopupRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PopupRequest")
            .field("url", &self.url)
            .field("is_user_initiated", &self.is_user_initiated)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DecidesNothing;

    impl PaneClient for DecidesNothing {
        fn event(&self, _event: PaneEvent) {}
    }

    /// A client that forgets to answer must not give a page the camera, a file on the disk or a key of the app.
    #[test]
    fn a_page_may_do_the_least_where_nobody_decides() {
        let url = String::new;
        let permission = PermissionRequest {
            url: url(),
            kind: PermissionKind::Camera,
        };
        assert!(!DecidesNothing.permission(&permission));
        let dialog = DialogRequest {
            url: url(),
            kind: DialogKind::Confirm,
            message: String::new(),
            default_text: String::new(),
        };
        assert_eq!(DecidesNothing.dialog(&dialog), DialogAnswer::Dismiss);
        let download = DownloadRequest {
            url: url(),
            file_name: "a.exe".to_owned(),
            mime_type: String::new(),
            total: None,
        };
        assert_eq!(DecidesNothing.download(&download), None);
        let key = KeyPress {
            virtual_key: 0x1B,
            control: false,
            shift: false,
            alt: false,
            meta: false,
            is_repeat: false,
        };
        assert!(!DecidesNothing.key(&key), "the page gets it");
    }

    /// Says when it was dropped, which refuses its window.
    struct Opener(Arc<std::sync::atomic::AtomicBool>);

    impl crate::PopupOpener for Opener {
        fn open(self: Box<Self>, _: PaneSetup) -> Reply<Arc<dyn Pane>> {
            Reply::ready(Err(crate::PaneError::Closed))
        }
    }

    impl Drop for Opener {
        fn drop(&mut self) {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    #[test]
    fn a_new_window_is_refused_where_nobody_decides() {
        let is_refused = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let opener = Box::new(Opener(Arc::clone(&is_refused)));
        let request = PopupRequest::new(String::new(), true, None, opener);
        DecidesNothing.popup(request);
        assert!(is_refused.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn a_pane_opens_web_pages_and_nothing_else_by_default() {
        let is_web_page = |url: &str| {
            NavigationRequest {
                url: url.to_owned(),
                is_user_initiated: false,
                is_redirect: false,
            }
            .is_web_page()
        };
        for url in [
            "http://localhost:3000/",
            "HTTPS://example.com",
            "about:blank",
        ] {
            assert!(is_web_page(url), "{url}");
        }
        for url in [
            "file:///C:/secret.txt",
            "chrome://settings",
            "javascript:alert(1)",
            "data:text/html,x",
            "http",
            "",
        ] {
            assert!(!is_web_page(url), "{url}");
        }
    }
}
