//! What the app shows of itself: the Agent Monitor, what a finished task left running, and which window shows a task's
//! details.

pub mod memory_census;
pub mod stretches;

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::AnalyticsFeature;
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::outside::SystemClock;
use kangentic_browser_sessions::registry::MembershipSubscription;
use kangentic_config::config::app_config;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{
    RepositoryError, SessionRepository, SwimlaneRepository, TaskRepository, WorkflowRepository,
};
use kangentic_ipc_handlers::main_thread::MainThread;
use kangentic_ipc_handlers::register_all::renderer_reports::UsageCounts;
use kangentic_ipc_handlers::task_detail_ownership::{self as details, DetailPages, TaskDetails};
use kangentic_ipc_helpers::app::Failure;
use kangentic_ipc_session_handlers::system::windows::AppWindow as _;
use kangentic_ipc_task_handlers::app::PageEvent;
use kangentic_ipc_task_handlers::leftover_processes::{
    LeftoverProcessMessages, LeftoverProcessParts, OnLateOutcome, ReportedProcesses,
};
use kangentic_ipc_task_handlers::monitor::{
    AppMonitorReads, MonitorMessages, MonitorParts, MonitorPushes, track_peeks,
};
use kangentic_monitor::{
    ManagedSession, MonitorProjects, MonitorSessions, ProjectSettings, SessionSignal, shortcuts_of,
};
use kangentic_pop_out::MessageTarget as _;
use kangentic_pty_output::process_tag::scan::ProcessIdentity;
use kangentic_shared_types::{
    ActivityReason, ActivityState, AppConfig, LeftoverStopOutcome, MonitorSnapshot, Number,
    Project, SessionEvent, SessionRecord, SessionUsage, Swimlane, Task, TaskDetailBundleShortcut,
    Workflow, ipc,
};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::{Databases, Projects};
use rusqlite::Connection;
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use super::agent::no_agents::NoAgents;
use super::browser::browsers::BrowserSide;
use super::desk::Desk;
use super::git::NoUsage;
use super::outside::Log;
use super::shared::{AppProjects, AppSettings, MainPage, OnTheDesk, Shared};
use super::transition_engine::parts::Sides;
use super::window::desktop::{Desktop, OneWindow};

/// Made once for the whole app.
pub struct DiagnosticSide {
    pub monitor: Rc<MonitorMessages>,
    _browsers: MembershipSubscription,
    pub leftovers: Rc<LeftoverProcessMessages>,
    pub details: Rc<TaskDetails>,
}

impl DiagnosticSide {
    /// Has to be called on the desk's thread.
    pub fn new(desk: &Desk, shared: &Shared, sides: &Sides<'_>, browsers: &BrowserSide) -> Self {
        let windows = Rc::new(DetailWindows(shared.desktop.clone()));
        let cleanup = &sides.board.deletion.cleanup;
        let settled = desk.pushes.clone();
        let leftovers = LeftoverProcessMessages::new(LeftoverProcessParts {
            reports: Rc::clone(&cleanup.leftovers),
            processes: Rc::clone(&shared.agents.leftovers),
            removals: Rc::new(cleanup.clone()),
            settled: Rc::new(move |stopped| {
                settled.send_on(ipc::LEFTOVER_PROCESSES_STOP_SETTLED, &[json!(stopped)]);
            }),
            usage: Arc::new(NoUsage),
            background: Rc::new(OnTheDesk),
        });
        let monitor = Rc::new(monitor(desk, shared, sides, browsers));
        let of_browsers = MainThread::of(&monitor, &OnTheDesk);
        let changed = move || of_browsers.tell(|monitor| monitor.browsers_changed());
        Self {
            _browsers: browsers.registry.on_membership_change(changed),
            monitor,
            leftovers: Rc::new(leftovers),
            details: Rc::new(TaskDetails::new(windows, desk.developer.detail_owners())),
        }
    }

    /// What has to hear that a page is gone.
    pub fn page_left(&self) -> impl Fn(u32) + 'static {
        let (monitor, details) = (self.monitor.clone(), self.details.clone());
        move |page| {
            monitor.page_event(page, PageEvent::Destroyed);
            details.page_event(Number::new(f64::from(page)), details::PageEvent::Closed);
        }
    }
}

/// The monitor, which hears of each change of a board and of a workflow.
fn monitor(
    desk: &Desk,
    shared: &Shared,
    sides: &Sides<'_>,
    browsers: &BrowserSide,
) -> MonitorMessages {
    let sessions = Arc::clone(&shared.agents.monitored);
    let window = Rc::new(shared.window.clone());
    let peeks = track_peeks(sessions.clone(), window.clone(), window.clone(), &OnTheDesk);
    let monitor = MonitorMessages::new(MonitorParts {
        reads: Rc::new(AppMonitorReads {
            projects: Arc::new(shared.projects.clone()),
            sessions,
            settings: Arc::new(shared.settings.clone()),
            browsers: Arc::clone(&browsers.registry),
            clock: Arc::new(SystemClock),
        }),
        peeks: Rc::new(peeks),
        pushes: window.clone(),
        window,
        timers: Rc::clone(&desk.timers),
        background: Rc::new(OnTheDesk),
        stamps: Rc::new(SystemStamps),
        reports: shared.reports.clone(),
    });
    let changed = monitor.clone();
    shared.board.listen(move |_, _| changed.changed());
    let changed = monitor.clone();
    sides.workflows.workflows.on_changed(Rc::new(move || {
        changed.changed();
        Ok(())
    }));
    monitor
}

/// The error with its text. No caller looks at its class.
fn unread(error: &WorkflowError) -> BoardError {
    BoardError::Other(error.to_string())
}

impl AppProjects {
    fn read<T>(
        &self,
        project_id: &str,
        read: impl FnOnce(&Connection) -> Result<T, RepositoryError>,
    ) -> Result<T, BoardError> {
        let database = Databases::get(self, project_id).map_err(|error| unread(&error))?;
        read(&database).map_err(|error| BoardError::Other(error.to_string()))
    }
}

impl MonitorProjects for AppProjects {
    fn project(&self, project_id: &str) -> Result<Option<Project>, BoardError> {
        Projects::get(self, project_id).map_err(|error| unread(&error))
    }

    fn columns(&self, project_id: &str) -> Result<Vec<Swimlane>, BoardError> {
        self.read(project_id, |database| {
            SwimlaneRepository::new(database, &SystemStamps).list()
        })
    }

    fn task(&self, project_id: &str, task_id: &str) -> Result<Option<Task>, BoardError> {
        self.read(project_id, |database| {
            TaskRepository::new(database, &SystemStamps).get_by_id(task_id)
        })
    }

    fn session_record(
        &self,
        project_id: &str,
        session_id: &str,
    ) -> Result<Option<SessionRecord>, BoardError> {
        self.read(project_id, |database| {
            SessionRepository::new(database, &SystemStamps).find_by_any_id(session_id)
        })
    }

    fn workflow(
        &self,
        project_id: &str,
        workflow_id: &str,
    ) -> Result<Option<Workflow>, BoardError> {
        let existing = Databases::existing(self, project_id).map_err(|error| unread(&error))?;
        let Some(database) = existing else {
            return Ok(None);
        };
        WorkflowRepository::new(&database, &SystemStamps, &Log)
            .get_by_id(workflow_id)
            .map_err(|error| BoardError::Other(error.to_string()))
    }
}

impl ProjectSettings for AppSettings {
    fn effective_config(&self, project_path: &str) -> AppConfig {
        app_config(&self.configs.effective_config(Some(Path::new(project_path))))
    }

    fn shortcuts(&self, project_path: &str) -> Vec<TaskDetailBundleShortcut> {
        shortcuts_of(&self.board_files.shortcuts_for_path(Path::new(project_path)))
    }

    fn default_base_branch(&self, project_path: &str) -> Option<String> {
        self.board_files
            .default_base_branch_for_path(Path::new(project_path))
    }
}

#[async_trait]
impl MonitorSessions for NoAgents {
    fn list(&self) -> Vec<ManagedSession> {
        Vec::new()
    }

    fn activity(&self, _session_id: &str) -> Option<ActivityState> {
        None
    }

    fn activity_reason(&self, _session_id: &str) -> Option<ActivityReason> {
        None
    }

    fn last_event(&self, _session_id: &str) -> Option<SessionEvent> {
        None
    }

    fn usage(&self, _session_id: &str) -> Option<SessionUsage> {
        None
    }

    async fn output_peek(&self, _session_id: &str) -> Result<Vec<String>, BoardError> {
        Ok(Vec::new())
    }

    fn signals(&self) -> UnboundedReceiver<SessionSignal> {
        unbounded_channel().1
    }
}

impl MonitorPushes for MainPage {
    fn changed(&self, snapshot: &MonitorSnapshot) -> Result<(), Failure> {
        self.pushes
            .send_on(ipc::MONITOR_CHANGED, &[json!(snapshot)]);
        Ok(())
    }

    fn peeks(&self, peeks: &IndexMap<String, Vec<String>>) {
        self.pushes.send_on(ipc::MONITOR_PEEK, &[json!(peeks)]);
    }

    fn notification_clicked(&self, project_id: &str, task_id: &str) {
        self.pushes.send_on(
            ipc::NOTIFICATION_CLICKED,
            &[json!(project_id), json!(task_id)],
        );
    }
}

/// The core ends no process and looks at none. So a Stop answers that it failed, and nothing is known of the others.
impl ReportedProcesses for NoAgents {
    fn stop(
        &self,
        _process: &ProcessIdentity,
        _on_late: OnLateOutcome,
    ) -> LocalBoxFuture<'static, LeftoverStopOutcome> {
        Box::pin(async { LeftoverStopOutcome::Failed })
    }

    fn check(&self, processes: Vec<ProcessIdentity>) -> LocalBoxFuture<'static, Vec<Option<bool>>> {
        Box::pin(async move { vec![None; processes.len()] })
    }
}

/// The port sends no usage counts, so what a page counts ends here.
impl UsageCounts for NoUsage {
    fn track_event(&self, _name: &str, _props: UmamiProps) {}

    fn track_feature_used(&self, _feature: AnalyticsFeature) {}

    fn client_id(&self) -> Option<String> {
        None
    }
}

/// The windows, for the details of a task.
pub struct DetailWindows(pub Desktop);

impl DetailWindows {
    fn window(&self, page: Number) -> Option<OneWindow> {
        Some(self.0.window_showing(number_of(page)?))
    }
}

/// The number that `page_left` and the senders have.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a number that is not a page's gives none"
)]
fn number_of(page: Number) -> Option<u32> {
    let number = page.get() as u32;
    (Number::new(f64::from(number)) == page).then_some(number)
}

impl DetailPages for DetailWindows {
    fn open(&self) -> Vec<Number> {
        let pages = self.0.pages().into_iter();
        pages.map(|page| Number::new(f64::from(page))).collect()
    }

    fn send(&self, page: Number, channel: &str, values: &[Value]) {
        if let Some(page) = number_of(page) {
            self.0.send_to_page(page, channel, values);
        }
    }

    fn has_window(&self, page: Number) -> bool {
        self.window(page)
            .is_some_and(|window| !window.is_destroyed())
    }

    /// The program of the windows knows whether it may take the keyboard, and leaves a focus out by itself.
    fn stays_in_background(&self) -> bool {
        false
    }

    fn is_minimized(&self, page: Number) -> bool {
        self.window(page)
            .is_some_and(|window| window.is_minimized())
    }

    fn restore(&self, page: Number) {
        if let Some(window) = self.window(page) {
            window.restore();
        }
    }

    fn focus(&self, page: Number) {
        if let Some(window) = self.window(page) {
            window.focus();
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::mpsc::error::TryRecvError;

    use super::*;
    use crate::artifacts::design_app::gone::{Gone, gone};

    // runs-here: it makes the parts that know the agents, and starts none of them.
    #[tokio::test]
    async fn the_monitor_is_told_why_a_project_cannot_be_read() {
        let gone = gone().await;
        let Gone { desk, shared, .. } = &gone;
        let (projects, id) = (&shared.projects, gone.project.id.as_str());
        drop(Databases::get(projects, id).unwrap());
        desk.databases.close_project(id);
        let folder = gone.guard.data_dir().join("projects");
        let no_database = "no database ".repeat(400);
        std::fs::write(folder.join(format!("{id}.db")), no_database).unwrap();
        for failed in [
            MonitorProjects::columns(projects, id).err(),
            MonitorProjects::task(projects, id, "task").err(),
            MonitorProjects::session_record(projects, id, "session").err(),
            MonitorProjects::workflow(projects, id, "workflow").err(),
        ] {
            let why = failed.unwrap().to_string();
            assert!(why.contains("not a database"), "{why}");
        }

        let moves = "UPDATE projects SET path = '/elsewhere'";
        let global = desk.databases.global().unwrap();
        global.execute_batch(moves).unwrap();
        let refused = MonitorProjects::project(projects, id).unwrap_err();
        let why = Projects::get(projects, id).unwrap_err();
        assert_eq!(refused.to_string(), why.to_string());
    }

    /// Whoever waits for a sign of an agent hears that none will come.
    #[test]
    fn without_agents_the_signals_of_the_sessions_are_over() {
        let mut signals = MonitorSessions::signals(&NoAgents);
        assert_eq!(signals.try_recv(), Err(TryRecvError::Disconnected));
    }
}
