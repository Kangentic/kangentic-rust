//! What the core tells every window by itself.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError};

use kangentic_browser_pane::{ProcessFailure, ProcessFailureReason, ProcessKind};
use kangentic_browser_sessions::pane::pane_page::crash_word;
use kangentic_config::config::BoardWindow;
use kangentic_core_link::SharedState;
use kangentic_diagnostics::crashes::crash_capture::MainFailure;
use kangentic_diagnostics::install::Diagnostics;
use kangentic_shared_types::{Number, ipc};
use kangentic_window_api::messages::{Push, PushShape, board_config, config, pushes};
use serde_json::Value;
use tokio::sync::watch;

use kangentic_app_link::messages::{AppPushes, AppStarted, SentPush};

/// By their channels.
static SHAPES: LazyLock<HashMap<&str, PushShape>> = LazyLock::new(|| {
    pushes()
        .into_iter()
        .map(|shape| (shape.channel, shape))
        .collect()
});

/// What the original sends with `webContents.send` itself. Its log of messages has only what goes through
/// `sendToRenderer` and `broadcast`.
const NOT_WRITTEN_DOWN: [&str; 28] = [
    ipc::PROJECT_AUTO_OPENED,
    ipc::PROJECT_MOVE_PROGRESS,
    ipc::PROJECT_PATH_MISSING,
    ipc::PROJECT_LIST_CHANGED,
    ipc::PROJECT_PAUSED_TASKS_CHANGED,
    ipc::PROJECT_BOARDS_CHANGED,
    ipc::TASK_BULK_DELETE_PROGRESS,
    ipc::ARTIFACTS_IMPORT_PROGRESS,
    ipc::ARTIFACTS_SETTINGS_REQUESTED,
    ipc::TASK_SPAWN_BLOCKED,
    ipc::STOP_SCRIPT_FAILED,
    ipc::TASK_SPAWN_WARNING,
    ipc::TASK_AUTO_COMMAND_RESULT,
    ipc::AUTOMATION_RUN_FAILED,
    ipc::AUTOMATION_RUNS_INTERRUPTED,
    ipc::SESSION_EVENT,
    ipc::POPOUT_COMMAND_TERMINAL_REVEAL,
    ipc::NOTIFICATION_CLICKED,
    ipc::NOTIFICATION_PLAY_SOUND,
    ipc::BOARD_CONFIG_CHANGED,
    ipc::BOARD_CONFIG_WARNINGS,
    ipc::BOARD_CONFIG_LOCAL_APPLIED,
    ipc::BROWSER_PANE_OPEN_REQUEST,
    ipc::BROWSER_NAVIGATE_REQUEST,
    ipc::BROWSER_DOWNLOAD_DONE,
    ipc::UPDATE_STATUS,
    ipc::ACCOUNTS_LOGIN_OUTPUT,
    ipc::ANNOUNCEMENTS_CHANGED,
];

/// Electron's word for why a page is gone. `None` when it is still there.
pub fn gone_word(failure: &ProcessFailure) -> Option<&'static str> {
    match failure.kind {
        // All pages went with it.
        ProcessKind::Browser if failure.reason != ProcessFailureReason::Unresponsive => {
            Some("crashed")
        }
        kind => crash_word(kind, failure.reason),
    }
}

/// Reports a page that is not the app's and is gone: whose it is, Electron's word for why, and what the browser said.
pub type ReportsGone = fn(&'static str, &str, &ProcessFailure);

/// The line to the windows. A copy is the same line.
#[derive(Clone)]
pub struct Pushes {
    line: Arc<SharedState<AppPushes>>,
    /// Writes each push down, when the setting for it is on.
    records: Arc<OnceLock<Arc<Diagnostics>>>,
    /// Changes with each page of the main window whose board can be used.
    boards: watch::Sender<()>,
    held: Arc<Mutex<Held>>,
    reports_gone: ReportsGone,
}

/// What is said once, and so waits until somebody can read it.
#[derive(Default)]
struct Held {
    /// The page that loaded last can show its board.
    has_board: bool,
    pushes: Vec<SentPush>,
}

/// Nobody reports a page that is gone.
impl Default for Pushes {
    fn default() -> Self {
        Self::new(|_, _, _| {})
    }
}

impl Pushes {
    pub fn new(reports_gone: ReportsGone) -> Self {
        Self {
            line: Arc::new(SharedState::new(AppStarted::default())),
            records: Arc::default(),
            boards: watch::Sender::default(),
            held: Arc::default(),
            reports_gone,
        }
    }

    /// What the windows follow.
    pub fn state(&self) -> Arc<SharedState<AppPushes>> {
        Arc::clone(&self.line)
    }

    pub fn write_down(&self, records: Arc<Diagnostics>) {
        // Only the first one counts, and there is one.
        let _ = self.records.set(records);
    }

    /// `render-process-gone` of a page that is not the app's: a file for the crash, as for the app's own pages, and a report
    /// that names no page. `whose` is `browser-guest` or `artifact-viewer`.
    pub fn page_failed(&self, whose: &'static str, failure: &ProcessFailure, url: &str) {
        let Some(reason) = gone_word(failure) else {
            return;
        };
        (self.reports_gone)(whose, reason, failure);
        if let Some(records) = self.records.get() {
            let exit_code = failure.exit_code.map_or(Number::ZERO, Number::from);
            records
                .crashes
                .render_process_gone(reason, exit_code, Some(url.to_owned()));
        }
    }

    /// A file for a failure of the core that nobody caught.
    pub fn core_failed(&self, failure: MainFailure, message: &str) {
        if let Some(records) = self.records.get() {
            records.crashes.main_process_failed(failure, message, None);
        }
    }

    pub fn send(&self, push: &impl Push) {
        match SentPush::of(push) {
            Some(push) => self.put(push),
            None => tracing::error!("[push] a message could not be written"),
        }
    }

    /// For what is said only once. Without a page whose board can be used it waits for the next one: the core goes on
    /// with no window, and a page that still loads hears nothing.
    pub fn send_once_seen(&self, push: &impl Push) {
        let Some(push) = SentPush::of(push) else {
            return tracing::error!("[push] a message could not be written");
        };
        let mut held = self.held();
        held.pushes.push(push);
        self.send_held(&mut held);
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn send_held(&self, held: &mut Held) {
        if held.has_board && self.line.is_followed() {
            held.pushes.drain(..).for_each(|push| self.put(push));
        }
    }

    /// To one page alone, for what the original has no channel for.
    pub fn send_push_to(&self, page: u32, push: &impl Push) {
        match SentPush::of(push) {
            Some(push) => self.put(SentPush {
                to: Some(page),
                ..push
            }),
            None => tracing::error!("[push] a message could not be written"),
        }
    }

    fn put(&self, push: SentPush) {
        // One to a single page is a direct send too, or has no channel in the original.
        let is_written_down =
            push.to.is_none() && !NOT_WRITTEN_DOWN.contains(&push.channel.as_str());
        if let Some(records) = self.records.get().filter(|_| is_written_down) {
            let is_dropped = !self.line.is_followed();
            records
                .recorder
                .record_push(&push.channel, || values_of(&push.params), is_dropped);
        }
        self.line.change(|started| {
            started.sent += 1;
            (vec![push], ())
        });
    }

    /// How many were sent so far. A window that follows hears this number as the state's revision.
    pub fn count(&self) -> u64 {
        self.line.read(|started| started.sent)
    }

    /// To every window whose kind hears this channel, for the parts that name a push by it.
    pub fn send_on(&self, channel: &str, values: &[Value]) {
        self.send_as(None, channel, values);
    }

    /// `webContents.send`, to one page alone. The main window's is `MAIN_PAGE`.
    pub fn send_to(&self, page: u32, channel: &str, values: &[Value]) {
        self.send_as(Some(page), channel, values);
    }

    fn send_as(&self, to: Option<u32>, channel: &str, values: &[Value]) {
        let Some(shape) = SHAPES.get(channel) else {
            tracing::error!("[push] no window knows {channel}");
            return;
        };
        let push = SentPush {
            channel: channel.to_owned(),
            method: shape.method.to_owned(),
            params: shape.params(values),
            to,
        };
        self.put(push);
    }

    /// For a window that connects later. Only the start says it, before any window is there.
    pub fn no_project(&self, why: String) {
        self.line.change(|started| {
            started.trouble = Some(why);
            (Vec::new(), ())
        });
    }

    /// The same when the start could not read which project was open last.
    pub fn unread(&self, why: String) {
        self.line.change(|started| {
            started.trouble = Some(why);
            started.is_unread = true;
            (Vec::new(), ())
        });
    }

    /// Whether the start could not read which project was open last. It is asked once, by who can mend it.
    pub fn take_unread(&self) -> bool {
        self.line.change(|started| {
            let is_unread = std::mem::take(&mut started.is_unread);
            if is_unread {
                started.trouble = None;
            }
            (Vec::new(), is_unread)
        })
    }

    /// A page begins to load, and hears nothing until its board can be used.
    pub fn page_loads(&self) {
        self.held().has_board = false;
    }

    /// A page has loaded, and its board can be used.
    pub fn board_can_be_used(&self) {
        self.boards.send_replace(());
        let mut held = self.held();
        held.has_board = true;
        self.send_held(&mut held);
    }

    /// Changes with the next page whose board can be used.
    pub fn boards(&self) -> watch::Receiver<()> {
        self.boards.subscribe()
    }

    /// False when no window is there to hear it.
    pub fn write_failed(&self, message: &str) -> bool {
        let is_heard = self.line.is_followed();
        if is_heard {
            self.send(&config::OnWriteFailed {
                message: message.to_owned(),
            });
        }
        is_heard
    }
}

/// The parameters in their order, as the original has them. Here they go by their names.
pub fn values_of(params: &Value) -> Vec<Value> {
    match params {
        Value::Object(params) => params.values().cloned().collect(),
        _ => Vec::new(),
    }
}

impl BoardWindow for Pushes {
    fn config_changed(&self, project_id: &str) {
        self.send(&board_config::OnChanged {
            project_id: project_id.to_owned(),
        });
    }

    fn local_config_applied(&self, project_id: &str) {
        self.send(&board_config::OnLocalApplied {
            project_id: project_id.to_owned(),
        });
    }

    fn config_warnings(&self, project_id: &str, warnings: &[String]) {
        self.send(&board_config::OnWarnings {
            project_id: project_id.to_owned(),
            warnings: warnings.to_vec(),
        });
    }
}

#[cfg(test)]
mod tests {
    use kangentic_core_link::{Follower, Role, Services, Update, Window, claim};
    use kangentic_run_guard::RunGuard;
    use kangentic_shared_types::ProjectFolderLeft;
    use kangentic_window_api::messages::projects;
    use serde_json::json;

    use super::*;
    use crate::testing::logged;

    #[test]
    fn a_push_that_no_window_knows_is_logged_and_not_sent() {
        let pushes = Pushes::default();
        let line = logged(|| pushes.send_on("no:channel", &[]));
        assert_eq!(line, "[push] no window knows no:channel\n");
        assert_eq!(pushes.count(), 0);
        pushes.send_to(3, ipc::PROJECT_LIST_CHANGED, &[]);
        assert_eq!(pushes.count(), 1);
    }

    fn folder_left(path: &str) -> projects::OnWorktreeFolderLeft {
        let (path, reported, blocked_path) = (path.to_owned(), false, None);
        projects::OnWorktreeFolderLeft {
            folder_left: ProjectFolderLeft {
                path,
                reported,
                blocked_path,
            },
        }
    }

    /// The paths of the folders a window hears of in its next pushes.
    async fn heard(window: &mut Follower<AppPushes>, count: usize) -> Vec<Value> {
        let mut paths = Vec::new();
        for _ in 0..count {
            let Update::Change { change, .. } = window.next().await.unwrap() else {
                panic!("nothing was missed");
            };
            paths.push(change.params["folderLeft"]["path"].clone());
        }
        paths
    }

    // runs-here: the window is only a connection, in a temp folder
    #[tokio::test]
    async fn what_is_said_once_waits_for_a_page_that_can_show_it() {
        let pushes = Pushes::default();
        pushes.board_can_be_used();
        pushes.send_once_seen(&folder_left("a"));
        assert_eq!(pushes.count(), 0, "the window has closed");

        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let mut services = Services::new();
        services.share(pushes.state()).unwrap();
        let claim = claim(&guard, Role::Core).unwrap();
        tokio::spawn(claim.serve(services, std::future::pending()));
        let connection = Window::connect(&guard, Role::Core).await.unwrap();
        pushes.page_loads();
        let mut window = connection.follow::<AppPushes>().await.unwrap();
        assert!(matches!(window.next().await.unwrap(), Update::Whole { .. }));
        pushes.send_once_seen(&folder_left("b"));
        assert_eq!(pushes.count(), 0, "its page still loads");
        pushes.board_can_be_used();
        assert_eq!(heard(&mut window, 2).await, ["a", "b"]);
        pushes.send_once_seen(&folder_left("c"));
        assert_eq!(heard(&mut window, 1).await, ["c"]);
        pushes.board_can_be_used();
        assert_eq!(pushes.count(), 3, "each is said once");

        // The same window loads its page again.
        pushes.page_loads();
        pushes.send_once_seen(&folder_left("d"));
        assert_eq!(pushes.count(), 3);
        pushes.board_can_be_used();
        assert_eq!(heard(&mut window, 1).await, ["d"]);
    }

    #[test]
    fn the_values_of_a_push_keep_their_order() {
        let params = json!({ "second": [2], "first": 1 });
        assert_eq!(values_of(&params), [json!([2]), json!(1)]);
        assert!(values_of(&json!([1])).is_empty(), "it has no names");
    }
}
