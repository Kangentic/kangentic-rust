use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    Answer, CdpEvents, PaneClient, PaneError, PaneEvent, ProcessFailureReason, ProcessKind,
    ProfileName, Rect, Reply,
};

/// Runs work on the thread that owns the app's windows. In a Tauri app that is
/// `AppHandle::run_on_main_thread`.
///
/// The panes give it work from a thread of their own, one piece after another, and it runs them in that
/// order. So a pane call never runs inside the callback that made it. When the thread is gone, drop the
/// work: whoever waits for it then hears [`PaneError::Closed`].
pub trait WindowThread: Send + Sync {
    fn run(&self, work: Box<dyn FnOnce() + Send>);
}

/// A window of the app, by the system's own handle (an `HWND` on Windows).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WindowHandle(pub isize);

/// Where a pane goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub window: WindowHandle,
    /// Measured from the window's own corner, inside its frame.
    pub bounds: Rect,
    pub is_shown: bool,
}

/// A color over a pane. No opacity takes it away.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tint {
    /// Red, green and blue.
    pub color: [u8; 3],
    pub opacity: f64,
    /// How long it takes from what shows now.
    pub fade: Duration,
}

/// What a pane starts with.
#[derive(Clone)]
pub struct PaneSetup {
    pub place: Place,
    pub client: Arc<dyn PaneClient>,
    /// Replaces the browser's own user agent from the first request on.
    pub user_agent: Option<String>,
    /// Scripts that run in every page and frame before the page's own.
    pub start_scripts: Vec<String>,
    /// The person answers the page's `alert`, `confirm` and `prompt` in the browser's own box, and
    /// [`PaneClient::dialog`] is not asked. On macOS a page has no window for one, so the client is asked there.
    pub shows_dialogs: bool,
}

/// What a pane last said about itself. Reading it never waits.
#[derive(Debug, Clone, PartialEq)]
pub struct PaneState {
    pub url: String,
    pub title: String,
    pub is_loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub zoom: f64,
    /// The page's process ended and nothing has been loaded since.
    pub is_crashed: bool,
    pub is_closed: bool,
}

impl Default for PaneState {
    fn default() -> Self {
        Self {
            url: "about:blank".to_owned(),
            title: String::new(),
            is_loading: false,
            can_go_back: false,
            can_go_forward: false,
            zoom: 1.0,
            is_crashed: false,
            is_closed: false,
        }
    }
}

impl PaneState {
    /// Take in one event. Public so a fake pane keeps the same state as a real one.
    pub fn apply(&mut self, event: &PaneEvent) {
        match event {
            PaneEvent::NavigationStarted { .. } => self.is_loading = true,
            PaneEvent::NavigationCommitted { url, is_error_page } => {
                self.url.clone_from(url);
                // The browser loads an error page of its own after a crash. The page is still gone.
                self.is_crashed &= *is_error_page;
            }
            PaneEvent::AddressChanged { url } => self.url.clone_from(url),
            PaneEvent::NavigationFinished { still_loading, .. } => self.is_loading = *still_loading,
            PaneEvent::TitleChanged { title } => self.title.clone_from(title),
            PaneEvent::HistoryChanged {
                can_go_back,
                can_go_forward,
            } => {
                self.can_go_back = *can_go_back;
                self.can_go_forward = *can_go_forward;
            }
            PaneEvent::ZoomChanged { factor } => self.zoom = *factor,
            PaneEvent::ProcessFailed(failure) => {
                if failure.kind == ProcessKind::Page
                    && failure.reason != ProcessFailureReason::Unresponsive
                {
                    self.is_crashed = true;
                    self.is_loading = false;
                }
            }
            PaneEvent::Closed => {
                self.is_closed = true;
                self.is_loading = false;
            }
            PaneEvent::DomReady
            | PaneEvent::WheelZoomed { .. }
            | PaneEvent::Focused
            | PaneEvent::Blurred
            | PaneEvent::TabbedOut { .. }
            | PaneEvent::CloseRequested
            | PaneEvent::DownloadProgress { .. }
            | PaneEvent::DownloadFinished { .. } => {}
        }
    }
}

/// One process of the panes' browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneProcess {
    pub id: u32,
    pub kind: ProcessKind,
}

/// A profile that has data on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedProfile {
    pub name: ProfileName,
    /// When its folder last changed. The original's cleanup leaves a jar alone for 10 minutes after that,
    /// and one whose time it cannot read.
    pub modified: Option<SystemTime>,
}

/// Every browser pane of the app. One browser serves them all, and each profile has its own cookies.
pub trait PaneSystem: Send + Sync {
    /// Whether this computer can show panes at all.
    fn is_available(&self) -> bool;

    /// The version of the browser that draws the panes, such as `159.0.4012.36`. Its first number is Chromium's. `None`
    /// where this computer has none, or it does not say. It starts nothing.
    fn browser_version(&self) -> Option<String> {
        None
    }

    /// Create a blank pane. The pane closes when its last handle is dropped, so a caller that stops
    /// waiting leaves nothing behind.
    fn create(&self, profile: &ProfileName, setup: PaneSetup) -> Reply<Arc<dyn Pane>>;

    /// The profiles that have data on disk. Reads the folder now, on the caller's thread.
    ///
    /// # Errors
    /// When the folder is there and cannot be read.
    fn saved_profiles(&self) -> Result<Vec<SavedProfile>, PaneError>;

    /// Delete a profile's cookies, storage and cache. Its panes stay open.
    fn clear_profile(&self, profile: &ProfileName) -> Reply<()>;

    /// Close a profile's panes, the ones still being created too, and delete it. A pane asked for after this
    /// opens once the profile is deleted.
    ///
    /// While the browser runs, this clears everything in the profile and leaves its folder. In the browser that
    /// draws the app the folder goes at the next start, and [`PaneSystem::saved_profiles`] does not name it any
    /// more. In a browser of the panes' own it is still named, and goes when it is deleted with no browser
    /// running.
    ///
    /// Only the browser of this system counts. No other one may use the same data folder.
    fn delete_profile(&self, profile: &ProfileName) -> Reply<()>;

    /// The browser's processes, for measuring what panes cost. Empty before the first pane, and while none runs. The
    /// browser that draws the app names the app's own too.
    fn processes(&self) -> Reply<Vec<PaneProcess>>;

    /// Close every pane, the ones still being created too, and let the browser end. Call it before the app's
    /// windows go.
    ///
    /// The browser that draws the app goes on, and this answers once every pane is closed. A browser of the panes'
    /// own ends, and this answers once it has let go of its files. That takes a moment, so an app that quits
    /// need not wait for it. One whose window thread ends first must not: it never hears.
    fn shut_down(&self) -> Reply<()>;
}

/// One browser pane.
pub trait Pane: Send + Sync {
    fn state(&self) -> PaneState;

    /// Move and size the pane. A cut stays where it is in the window.
    fn place(&self, bounds: Rect) -> Reply<()>;

    /// Leave these parts of the window uncovered, so the app's own menu shows through them and gets the
    /// mouse. Measured from the window's corner. An empty list shows the whole pane.
    fn cut(&self, holes: Vec<Rect>) -> Reply<()>;

    /// Show the pane, without taking the keyboard.
    fn show(&self) -> Reply<()>;

    /// Whether the user's mouse and keys reach the page. Without, they go to what is under the pane. An agent's
    /// always do. A browser that cannot do it leaves the page as it is.
    fn take_input(&self, _takes: bool) -> Reply<()> {
        Reply::ready(Ok(()))
    }

    /// Put a color over the page, where the user sees it and no picture of the page has it. A browser that cannot do it
    /// leaves the page as it is.
    fn tint(&self, _tint: Tint) -> Reply<()> {
        Reply::ready(Ok(()))
    }

    /// The number that names this pane in the program that has the windows, when that is not this program.
    fn number(&self) -> Option<u64> {
        None
    }

    /// Hide the pane. Its page keeps running, and an agent can still drive it.
    fn hide(&self) -> Reply<()>;

    /// Let the page rest while nobody can see its window. It hears that it is hidden and draws nothing, and its scripts go on. Its
    /// last picture stays in the window. A browser that cannot do it leaves the page as it is.
    fn rest(&self, _rests: bool) -> Reply<()> {
        Reply::ready(Ok(()))
    }

    /// Put the pane above every other pane of its window.
    fn raise(&self) -> Reply<()>;

    /// Give the page the keyboard. Only for something the user did, never for an agent.
    fn focus(&self) -> Reply<()>;

    /// Give the page the keyboard at its first control, or at its last, because the user came to it with Tab. Where a
    /// browser cannot say which, the page has the keyboard as [`focus`](Self::focus) gives it.
    fn tab_into(&self, _backward: bool) -> Reply<()> {
        self.focus()
    }

    /// Move the live pane to another window. The page is not reloaded. Any cut is dropped.
    fn move_to(&self, place: Place) -> Reply<()>;

    /// Say that the window moved on the screen, so a page's own dropdowns open in the right spot.
    fn window_moved(&self) -> Reply<()>;

    /// Close the pane. Commands still waiting answer [`PaneError::Closed`].
    fn close(&self) -> Reply<()>;

    /// Send one DevTools command to the page, or to the frame `session` names. A page that hangs or has
    /// crashed may never answer, so the caller sets the time limit.
    ///
    /// `Runtime.terminateExecution` ends a script that loops for ever, and is answered while it loops.
    fn send(&self, session: Option<&str>, method: &str, params: Value) -> Answer;

    /// Hear these DevTools events from the page and from every session under it. The events arrive once
    /// this has answered. The caller turns the domain on (`Network.enable`) with [`Pane::send`].
    fn events(&self, methods: &[&str]) -> Reply<CdpEvents>;

    /// Answers once the browser was asked. [`PaneEvent::NavigationFinished`] says how it went. A page that
    /// hangs only leaves for another site. Within its own site, end the script first.
    fn navigate(&self, url: &str) -> Reply<()>;
    fn reload(&self) -> Reply<()>;
    fn stop(&self) -> Reply<()>;
    fn go_back(&self) -> Reply<()>;
    fn go_forward(&self) -> Reply<()>;
    /// 1.0 is the page's own size. The zoom belongs to the pane, and stays when the page changes.
    fn set_zoom(&self, factor: f64) -> Reply<()>;
    fn set_muted(&self, is_muted: bool) -> Reply<()>;
    /// From the next navigation on.
    fn set_user_agent(&self, user_agent: &str) -> Reply<()>;
}

/// A picture of what the pane shows, as a PNG in base64. For a dialog with a shadow or a dimmed background,
/// which a cut cannot do: draw this where the pane is, then [`Pane::hide`] it.
///
/// # Errors
/// [`PaneError::NoAnswer`] when the page hangs. Hide the pane without a picture then.
pub async fn still_picture(pane: &dyn Pane, limit: Duration) -> Result<String, PaneError> {
    let picture = pane.send(None, "Page.captureScreenshot", json!({"format": "png"}));
    let mut answer = tokio::time::timeout(limit, picture)
        .await
        .map_err(|_| PaneError::NoAnswer { limit })??;
    match answer.get_mut("data").map(Value::take) {
        Some(Value::String(data)) => Ok(data),
        _ => Err(PaneError::Unreadable {
            message: "the browser sent no picture".to_owned(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{NavigationError, ProcessFailure};

    fn after(events: &[PaneEvent]) -> PaneState {
        let mut state = PaneState::default();
        for event in events {
            state.apply(event);
        }
        state
    }

    fn started() -> PaneEvent {
        PaneEvent::NavigationStarted {
            url: "http://localhost/".into(),
        }
    }

    fn committed(is_error_page: bool) -> PaneEvent {
        PaneEvent::NavigationCommitted {
            url: "http://localhost/".into(),
            is_error_page,
        }
    }

    fn finished(error: Option<NavigationError>, still_loading: bool) -> PaneEvent {
        PaneEvent::NavigationFinished {
            url: "http://localhost/".into(),
            error,
            still_loading,
        }
    }

    fn page_failed(reason: ProcessFailureReason) -> PaneEvent {
        PaneEvent::ProcessFailed(ProcessFailure {
            kind: ProcessKind::Page,
            reason,
            exit_code: None,
        })
    }

    #[test]
    fn a_load_starts_commits_and_finishes() {
        assert!(after(&[started()]).is_loading);
        let loaded = after(&[started(), committed(false), finished(None, false)]);
        assert_eq!(loaded.url, "http://localhost/");
        assert!(!loaded.is_loading);
    }

    #[test]
    fn the_bar_above_a_page_shows_what_the_browser_said_last() {
        let state = after(&[
            committed(false),
            PaneEvent::AddressChanged {
                url: "http://localhost/#two".into(),
            },
            PaneEvent::TitleChanged {
                title: "Two".into(),
            },
            PaneEvent::HistoryChanged {
                can_go_back: true,
                can_go_forward: false,
            },
            PaneEvent::ZoomChanged { factor: 1.25 },
        ]);
        let shown = PaneState {
            url: "http://localhost/#two".into(),
            title: "Two".into(),
            can_go_back: true,
            zoom: 1.25,
            ..PaneState::default()
        };
        assert_eq!(state, shown);
    }

    #[test]
    fn a_navigation_that_lost_leaves_the_newer_one_loading() {
        let canceled = |still_loading| finished(Some(NavigationError::Canceled), still_loading);
        assert!(after(&[started(), started(), canceled(true)]).is_loading);
        assert!(!after(&[started(), canceled(false)]).is_loading);
        assert!(
            !after(&[
                started(),
                finished(Some(NavigationError::CannotConnect), false)
            ])
            .is_loading
        );
    }

    #[test]
    fn a_crash_lasts_until_a_real_page_loads_and_a_hang_is_no_crash() {
        assert!(!after(&[page_failed(ProcessFailureReason::Unresponsive)]).is_crashed);
        let crashed = [
            started(),
            page_failed(ProcessFailureReason::Crashed),
            committed(true),
        ];
        assert!(after(&crashed).is_crashed);
        assert!(!after(&crashed).is_loading);
        let mut state = after(&crashed);
        state.apply(&committed(false));
        assert!(!state.is_crashed);
    }

    /// Has what every browser has to have, and notes when it was given the keyboard.
    #[derive(Default)]
    struct Plain(std::sync::atomic::AtomicU32);

    fn done() -> Reply<()> {
        Reply::ready(Ok(()))
    }

    impl Pane for Plain {
        fn state(&self) -> PaneState {
            PaneState::default()
        }
        fn place(&self, _: Rect) -> Reply<()> {
            done()
        }
        fn cut(&self, _: Vec<Rect>) -> Reply<()> {
            done()
        }
        fn show(&self) -> Reply<()> {
            done()
        }
        fn hide(&self) -> Reply<()> {
            done()
        }
        fn raise(&self) -> Reply<()> {
            done()
        }
        fn focus(&self) -> Reply<()> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            done()
        }
        fn move_to(&self, _: Place) -> Reply<()> {
            done()
        }
        fn window_moved(&self) -> Reply<()> {
            done()
        }
        fn close(&self) -> Reply<()> {
            done()
        }
        fn send(&self, _: Option<&str>, _: &str, _: Value) -> Answer {
            Answer::from_text(Reply::ready(Err(PaneError::Closed)))
        }
        fn events(&self, _: &[&str]) -> Reply<CdpEvents> {
            Reply::ready(Err(PaneError::Closed))
        }
        fn navigate(&self, _: &str) -> Reply<()> {
            done()
        }
        fn reload(&self) -> Reply<()> {
            done()
        }
        fn stop(&self) -> Reply<()> {
            done()
        }
        fn go_back(&self) -> Reply<()> {
            done()
        }
        fn go_forward(&self) -> Reply<()> {
            done()
        }
        fn set_zoom(&self, _: f64) -> Reply<()> {
            done()
        }
        fn set_muted(&self, _: bool) -> Reply<()> {
            done()
        }
        fn set_user_agent(&self, _: &str) -> Reply<()> {
            done()
        }
    }

    #[tokio::test]
    async fn a_browser_that_can_do_no_more_leaves_the_page_as_it_is() {
        let pane = Plain::default();
        let tint = Tint {
            color: [0, 0, 0],
            opacity: 0.5,
            fade: Duration::ZERO,
        };
        assert_eq!(pane.take_input(false).await, Ok(()));
        assert_eq!(pane.tint(tint).await, Ok(()));
        assert_eq!(pane.rest(true).await, Ok(()));
        assert_eq!(pane.number(), None);
        assert_eq!(pane.0.load(std::sync::atomic::Ordering::SeqCst), 0);
        // Where it cannot say at which end Tab came in, the page gets the keyboard all the same.
        assert_eq!(pane.tab_into(true).await, Ok(()));
        assert_eq!(pane.0.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
}
