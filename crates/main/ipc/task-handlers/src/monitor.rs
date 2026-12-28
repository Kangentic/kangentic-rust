//! `monitor.ts`: the Agent Monitor's rows, which come again when something in them changed, and its peeks at the
//! terminals.
//!
//! Everything here costs nothing while no window shows the monitor.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashSet};
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_boards_shared::outside::Clock;
use kangentic_browser_sessions::registry::PaneRegistry;
use kangentic_database::Stamps;
use kangentic_monitor::{
    MonitorPeekTracker, MonitorProjects, MonitorSessions, ProjectSettings, build_monitor_snapshot,
    build_task_detail_bundle,
};
use kangentic_shared_types::{MonitorSnapshot, TaskDetailBundle};
use tokio::sync::mpsc;

use crate::app::{
    Background, Failure, HANDLER_STEP, PageEvent, RaisedWindow, Reports, Timers, raise,
};

/// `MONITOR_PUSH_DEBOUNCE_MS`: a move changes several things one after the other.
pub const MONITOR_PUSH_DEBOUNCE: Duration = Duration::from_millis(250);

/// What the monitor reads.
pub trait MonitorReads {
    /// `buildMonitorSnapshot`
    fn snapshot(&self) -> LocalBoxFuture<'static, Result<MonitorSnapshot, Failure>>;

    /// `buildTaskDetailBundle`
    ///
    /// # Errors
    /// When the project's database cannot be read.
    fn task_detail(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<Option<TaskDetailBundle>, Failure>;

    /// `browserPaneRegistry.taskIds()`
    fn browser_tasks(&self) -> HashSet<String>;
}

/// The app's own projects, sessions and browsers.
#[derive(Clone)]
pub struct AppMonitorReads {
    pub projects: Arc<dyn MonitorProjects>,
    pub sessions: Arc<dyn MonitorSessions>,
    pub settings: Arc<dyn ProjectSettings>,
    pub browsers: Arc<PaneRegistry>,
    pub clock: Arc<dyn Clock>,
}

impl MonitorReads for AppMonitorReads {
    fn snapshot(&self) -> LocalBoxFuture<'static, Result<MonitorSnapshot, Failure>> {
        let app = self.clone();
        Box::pin(async move {
            let browsers = app.browsers.task_ids();
            Ok(build_monitor_snapshot(app.projects, app.sessions, browsers, &*app.clock).await?)
        })
    }

    fn task_detail(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<Option<TaskDetailBundle>, Failure> {
        let detail =
            build_task_detail_bundle(&*self.projects, &*self.settings, project_id, task_id);
        Ok(detail?)
    }

    fn browser_tasks(&self) -> HashSet<String> {
        self.browsers.task_ids()
    }
}

/// What windows hear. The first two go to every window that shows the monitor.
pub trait MonitorPushes {
    /// Broadcasts `IPC.MONITOR_CHANGED`.
    ///
    /// # Errors
    /// When a page is gone.
    fn changed(&self, snapshot: &MonitorSnapshot) -> Result<(), Failure>;

    /// Broadcasts `IPC.MONITOR_PEEK`.
    fn peeks(&self, peeks: &IndexMap<String, Vec<String>>);

    /// Sends `IPC.NOTIFICATION_CLICKED` to the main window.
    fn notification_clicked(&self, project_id: &str, task_id: &str);
}

/// `MonitorPeekTracker`
pub trait MonitorPeeks {
    /// `None` for every session.
    fn subscribe(&self, page_id: u32, session_ids: Option<HashSet<String>>);

    /// Nothing happens for a page that did not ask.
    fn unsubscribe(&self, page_id: u32);
}

impl MonitorPeeks for MonitorPeekTracker {
    fn subscribe(&self, page_id: u32, session_ids: Option<HashSet<String>>) {
        Self::subscribe(self, page_id.into(), session_ids);
    }

    fn unsubscribe(&self, page_id: u32) {
        Self::unsubscribe(self, page_id.into());
    }
}

/// The tracker of the app's sessions, whose peeks windows hear.
#[must_use]
pub fn track_peeks(
    sessions: Arc<dyn MonitorSessions>,
    window: Rc<dyn RaisedWindow>,
    pushes: Rc<dyn MonitorPushes>,
    background: &dyn Background,
) -> MonitorPeekTracker {
    let send = peek_sender(window, pushes, background);
    MonitorPeekTracker::new(sessions, Box::new(send))
}

/// Sends peeks while there is a main window. The tracker works on any thread, and windows are on one.
pub(crate) fn peek_sender(
    window: Rc<dyn RaisedWindow>,
    pushes: Rc<dyn MonitorPushes>,
    background: &dyn Background,
) -> impl Fn(IndexMap<String, Vec<String>>) + Send + Sync + 'static + use<> {
    let (seen, mut to_send) = mpsc::unbounded_channel();
    background.spawn(Box::pin(async move {
        while let Some(peeks) = to_send.recv().await {
            if !window.is_destroyed() {
                pushes.peeks(&peeks);
            }
        }
    }));
    // Nobody listens any more once the app ends.
    move |peeks| drop(seen.send(peeks))
}

#[derive(Clone)]
pub struct MonitorParts {
    pub reads: Rc<dyn MonitorReads>,
    pub peeks: Rc<dyn MonitorPeeks>,
    pub pushes: Rc<dyn MonitorPushes>,
    pub window: Rc<dyn RaisedWindow>,
    pub timers: Rc<Timers>,
    pub background: Rc<dyn Background>,
    pub stamps: Rc<dyn Stamps>,
    pub reports: Rc<dyn Reports>,
}

struct Shared {
    parts: MonitorParts,
    /// The pages that show the monitor.
    subscribers: RefCell<HashSet<u32>>,
    is_push_due: Cell<bool>,
    /// Each push has a number, because a slow one can end after a newer one.
    builds: Cell<u64>,
    newest_sent: Cell<u64>,
    browser_tasks: RefCell<BTreeSet<String>>,
}

/// `registerMonitorHandlers`. A clone is the same one.
#[derive(Clone)]
pub struct MonitorMessages(Rc<Shared>);

impl MonitorMessages {
    #[must_use]
    pub fn new(parts: MonitorParts) -> Self {
        let browser_tasks = parts.reads.browser_tasks().into_iter().collect();
        Self(Rc::new(Shared {
            parts,
            subscribers: RefCell::default(),
            is_push_due: Cell::default(),
            builds: Cell::default(),
            newest_sent: Cell::default(),
            browser_tasks: RefCell::new(browser_tasks),
        }))
    }

    /// `IPC.MONITOR_GET_SNAPSHOT`. It has no rows when they cannot be read.
    pub async fn snapshot(&self) -> MonitorSnapshot {
        let parts = &self.0.parts;
        parts.reads.snapshot().await.unwrap_or_else(|error| {
            let tags = [("area", "monitor"), ("step", "snapshot_fetch")];
            parts.reports.report(HANDLER_STEP, &*error, &tags, &[]);
            tracing::error!("[monitor] Failed to build snapshot for fetch: {error}");
            MonitorSnapshot {
                rows: Vec::new(),
                generated_at: parts.stamps.now(),
            }
        })
    }

    /// `IPC.MONITOR_SUBSCRIBE`: the first rows of a page that shows the monitor. It counts from this call on, and
    /// not from the first poll of the answer.
    pub fn subscribe(
        &self,
        page_id: u32,
    ) -> impl Future<Output = MonitorSnapshot> + 'static + use<> {
        self.0.subscribers.borrow_mut().insert(page_id);
        let monitor = self.clone();
        async move { monitor.snapshot().await }
    }

    /// `IPC.MONITOR_UNSUBSCRIBE`
    pub fn unsubscribe(&self, page_id: u32) {
        self.0.subscribers.borrow_mut().remove(&page_id);
    }

    /// `IPC.MONITOR_GET_TASK_DETAIL`
    ///
    /// # Errors
    /// When the project's database cannot be read.
    pub fn task_detail(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<Option<TaskDetailBundle>, Failure> {
        self.0.parts.reads.task_detail(project_id, task_id)
    }

    /// `IPC.MONITOR_REVEAL_TASK`: the main window opens the task as if its notification was clicked.
    pub fn reveal_task(&self, project_id: &str, task_id: &str) {
        let parts = &self.0.parts;
        if parts.window.is_destroyed() {
            return;
        }
        raise(&*parts.window);
        parts.pushes.notification_clicked(project_id, task_id);
    }

    /// `IPC.MONITOR_SET_PEEK_SUBSCRIBED`. No `session_ids` means all of them.
    pub fn set_peek_subscribed(
        &self,
        page_id: u32,
        is_subscribed: bool,
        session_ids: Option<HashSet<String>>,
    ) {
        if is_subscribed {
            self.0.parts.peeks.subscribe(page_id, session_ids);
        } else {
            self.0.parts.peeks.unsubscribe(page_id);
        }
    }

    /// The app calls this for every page. One that reloads or dies takes nothing back itself.
    pub fn page_event(&self, page_id: u32, event: PageEvent) {
        if event.ends_page() {
            self.unsubscribe(page_id);
            self.0.parts.peeks.unsubscribe(page_id);
        }
    }

    /// `schedulePush`: the app calls this for `session-changed`, `session-removed` and `exit` of the session
    /// manager, for `boardEvents.onBoardChanged` and for `onWorkflowChanged`.
    pub fn changed(&self) {
        let shared = &self.0;
        if shared.subscribers.borrow().is_empty() || shared.is_push_due.replace(true) {
            return;
        }
        let pushing = Rc::clone(shared);
        let timers = &shared.parts.timers;
        timers.after(MONITOR_PUSH_DEBOUNCE, move || pushing.push());
    }

    /// The app calls this for `browserPaneRegistry.onMembershipChange`. Only which tasks have a browser counts.
    pub fn browsers_changed(&self) {
        let tasks: BTreeSet<String> = self.0.parts.reads.browser_tasks().into_iter().collect();
        if *self.0.browser_tasks.borrow() != tasks {
            self.0.browser_tasks.replace(tasks);
            self.changed();
        }
    }
}

impl Shared {
    fn push(self: Rc<Self>) {
        self.is_push_due.set(false);
        if self.subscribers.borrow().is_empty() || self.parts.window.is_destroyed() {
            return;
        }
        let build = self.builds.get() + 1;
        self.builds.set(build);
        let snapshot = self.parts.reads.snapshot();
        let background = self.parts.background.clone();
        background.spawn(Box::pin(async move {
            let snapshot = snapshot.await;
            if let Err(error) = snapshot.and_then(|snapshot| self.send(build, &snapshot)) {
                let tags = [("area", "monitor"), ("step", "snapshot_push")];
                self.parts.reports.report(HANDLER_STEP, &*error, &tags, &[]);
                tracing::error!("[monitor] Failed to build snapshot for push: {error}");
            }
        }));
    }

    fn send(&self, build: u64, snapshot: &MonitorSnapshot) -> Result<(), Failure> {
        if self.parts.window.is_destroyed() || build < self.newest_sent.get() {
            return Ok(());
        }
        self.newest_sent.set(build);
        self.parts.pushes.changed(snapshot)
    }
}

macro_rules! opaque {
    ($($name:ident),+) => {
        $(impl fmt::Debug for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        })+
    };
}
opaque!(AppMonitorReads, MonitorParts, MonitorMessages);
