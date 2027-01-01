//! What the core does for the sessions that run, with nobody asking: it writes what each has used, so a crash loses
//! little, it tells the Agent Monitor and the sidebar of each change, it checks the tools' connection once an agent has
//! started, and it knows which tasks are open in a window, so none of those is paused for being idle. Only where
//! `may_start.rs` lets agents start.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_analytics::analytics::handled_report::ChokepointReporter;
use kangentic_artifacts::artifacts::design_agent_usage::DesignAgentUsage;
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use kangentic_ipc_handlers::project_boards::ProjectBoardMessages;
use kangentic_ipc_handlers::register_all::answers::OpenTaskWindows;
use kangentic_ipc_handlers::sessions::session_metrics::SessionMetrics;
use kangentic_ipc_handlers::sessions::sessions_in_app::AppUsageCaptures;
use kangentic_ipc_handlers::tasks::task_detail_ownership::TaskDetails;
use kangentic_ipc_task_handlers::mcp_server::McpServerMessages;
use kangentic_ipc_task_handlers::metrics_snapshot_timer::{
    METRICS_SNAPSHOT, MetricsSnapshotParts, MetricsSnapshots,
};
use kangentic_ipc_task_handlers::monitor::MonitorMessages;
use kangentic_ipc_task_handlers::projects::project_paused_tasks::PausedTaskMessages;
use kangentic_pty_sessions::events::{EventKind, ManagerEvent};
use kangentic_pty_sessions::manager::SessionManager;

use crate::desk::Desk;
use crate::outside::Log;
use crate::pty::live::LiveAgents;
use crate::shared::{Facts, Shared};
use kangentic_pty_session_access::monitor::hear_for_the_monitor;

/// See the module.
pub struct UpkeepSide {
    manager: Rc<SessionManager>,
    windows: Rc<OpenTaskWindows>,
    snapshots: Rc<MetricsSnapshots>,
}

impl UpkeepSide {
    pub fn new(
        desk: &Desk,
        shared: &Shared,
        live: &LiveAgents,
        (details, metrics, design_agents): (
            &Rc<TaskDetails>,
            &Rc<SessionMetrics>,
            Option<Arc<DesignAgentUsage>>,
        ),
    ) -> Self {
        let configs = shared.settings.configs.clone();
        let windows = OpenTaskWindows {
            details: Rc::clone(details),
            pop_outs: shared.pop_outs.clone(),
            settings: Rc::new(move || configs.load()),
            open: Rc::new(shared.projects.open.clone()),
        };
        let snapshots = MetricsSnapshots::new(MetricsSnapshotParts {
            timers: Rc::clone(&desk.timers),
            sessions: Rc::new(live.sessions.terminals.clone()),
            repos: shared.repos(),
            captures: Rc::new(AppUsageCaptures {
                metrics: Rc::clone(metrics),
                design_agents,
            }),
            lag: Arc::clone(LagMonitor::global()),
            reports: Rc::new(ChokepointReporter::new(METRICS_SNAPSHOT, Arc::new(Log))),
            facts: Rc::new(Facts),
        });
        Self {
            manager: Rc::clone(&live.side.manager),
            windows: Rc::new(windows),
            snapshots: Rc::new(snapshots),
        }
    }

    /// `sessionManager.setTaskWindowLookup`
    pub fn look_at_windows(&self) {
        let windows = Rc::clone(&self.windows);
        self.manager
            .set_task_window_lookup(move |project_id, task_id| {
                windows.is_open(project_id, task_id)
            });
    }

    /// What it gives back stops it.
    pub fn tell_the_monitor(&self, monitor: &MonitorMessages) -> impl FnOnce() + use<> {
        let heard = hear_for_the_monitor(&self.manager, monitor);
        move || drop(heard)
    }

    /// The sidebar counts the paused cards of every project. What it gives back stops it.
    pub fn count_paused(&self, paused: &PausedTaskMessages) -> impl FnOnce() + use<> {
        let hear = |kind| {
            let paused = paused.clone();
            let events = self.manager.events();
            events.on(kind, move |_| paused.sessions_changed())
        };
        let heard = [
            EventKind::SessionChanged,
            EventKind::SessionRemoved,
            EventKind::Exit,
        ]
        .map(hear);
        move || drop(heard)
    }

    /// The sidebar shows which board an agent is on. What it gives back stops it.
    pub fn count_boards(&self, boards: &ProjectBoardMessages) -> impl FnOnce() + use<> {
        let heard = [EventKind::SessionChanged, EventKind::SessionRemoved].map(|kind| {
            let boards = boards.clone();
            let events = self.manager.events();
            events.on(kind, move |_| boards.sessions_changed())
        });
        move || drop(heard)
    }

    /// `McpConnectionWatch.start`. What it gives back is its `dispose`.
    pub fn check_connections(&self, server: &McpServerMessages) -> impl FnOnce() + use<> {
        let server = server.clone();
        let heard = self
            .manager
            .events()
            .on(EventKind::FirstOutput, move |event| {
                if let ManagerEvent::FirstOutput { session_id } = event {
                    server.first_output(session_id);
                }
            });
        move || drop(heard)
    }

    /// `startMetricsSnapshotTimer`. What it gives back stops it.
    pub fn write_usage(&self) -> impl FnOnce() + use<> {
        self.snapshots.start();
        let snapshots = Rc::clone(&self.snapshots);
        move || snapshots.stop()
    }
}
