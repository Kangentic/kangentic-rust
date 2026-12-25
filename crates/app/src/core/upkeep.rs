//! What the core does for the sessions that run, with nobody asking: it writes what each has used, so a crash loses
//! little, it tells the Agent Monitor of each change, and it knows which tasks are open in a window, so none of those is
//! paused for being idle. Only in the test container, because only there an agent runs.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_analytics_push::analytics::handled_report::ChokepointReporter;
use kangentic_app_messages::register_all::answers::OpenTaskWindows;
use kangentic_app_messages::session_metrics::SessionMetrics;
use kangentic_app_messages::sessions_in_app::AppUsageCaptures;
use kangentic_app_messages::task_detail_ownership::TaskDetails;
use kangentic_app_messages_tasks::metrics_snapshot_timer::{
    METRICS_SNAPSHOT, MetricsSnapshotParts, MetricsSnapshots,
};
use kangentic_app_messages_tasks::monitor::MonitorMessages;
use kangentic_diagnostics::artifacts::design_agent_usage::DesignAgentUsage;
use kangentic_diagnostics::event_loop_lag::LagMonitor;
use kangentic_pty_sessions::manager::SessionManager;

use super::desk::Desk;
use super::live::LiveAgents;
use super::live_monitor::hear_for_the_monitor;
use super::no_agents::NoPanes;
use super::outside::Log;
use super::shared::{Facts, Shared};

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
            pop_outs: Rc::new(NoPanes),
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
            .set_task_window_lookup(move |project_id, task_id| windows.is_open(project_id, task_id));
    }

    /// What it gives back stops it.
    pub fn tell_the_monitor(&self, monitor: &MonitorMessages) -> impl FnOnce() + use<> {
        let heard = hear_for_the_monitor(&self.manager, monitor);
        move || drop(heard)
    }

    /// `startMetricsSnapshotTimer`. What it gives back stops it.
    pub fn write_usage(&self) -> impl FnOnce() + use<> {
        self.snapshots.start();
        let snapshots = Rc::clone(&self.snapshots);
        move || snapshots.stop()
    }
}
