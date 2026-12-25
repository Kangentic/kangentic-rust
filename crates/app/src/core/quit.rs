//! How the core ends when agents run in it: `syncShutdownCleanup` of the original, and then the wait for the terminals.
//!
//! The rows of what runs are written before a terminal ends. The next start takes those agents back.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_agent_common::process::SystemProcesses;
use kangentic_agent_common::shared::process_liveness::is_process_alive;
use kangentic_analytics_push::analytics::run_state::Tags;
use kangentic_app_config::config::{BoardConfigManager, ConfigManager};
use kangentic_app_config::disk::LocalDisk;
use kangentic_app_core::quit::clean_up::{
    CleanUpApp, CleanUpOptions, CleanUpParts, CleanUpStep, LastUsage, StepError, clean_up,
};
use kangentic_app_core::quit::exit_drain::drain_pty_exits;
use kangentic_app_core::running::ABANDONED_LAUNCHES_FILE;
use kangentic_app_messages::session_metrics::SessionMetrics;
use kangentic_app_services::app::OpenProject as _;
use kangentic_database::SystemStamps;
use kangentic_diagnostics::artifacts::design_agent_usage::DesignAgentUsage;
use kangentic_pty_sessions::reports::abandoned::record_abandoned_launches;
use kangentic_shared_types::{Session, SessionRecord};
use kangentic_transitions::terminal_submit_scheduler::TerminalSubmitScheduler;
use rusqlite::Connection;

use super::desk::Desk;
use super::live::LiveAgents;
use super::no_agents::NoPanes;
use super::shared::{AppProjects, OpenNow};

/// See the module.
pub struct Quit {
    parts: CleanUpParts,
    timers: Rc<Timers>,
    /// What it ends stays whole until then.
    _live: LiveAgents,
}

impl Quit {
    /// `others_wait` is the timer after which the other projects get their agents back.
    pub fn new(
        desk: &Desk,
        live: LiveAgents,
        usage: LastNumbers,
        others_wait: Rc<Cell<Option<TimerId>>>,
    ) -> Self {
        let app = CoreParts {
            settings: desk.configs.clone(),
            board: desk.board_files.clone(),
            timers: Rc::clone(&desk.timers),
            others_wait,
            typing: Rc::clone(&live.typing.scheduler),
            open: desk.open_now.clone(),
            abandoned_launches: desk.databases.paths().config_dir().join(ABANDONED_LAUNCHES_FILE),
        };
        Self {
            parts: CleanUpParts {
                app: Rc::new(app),
                sessions: live.side.manager.clone(),
                databases: Rc::new(AppProjects::new(desk)),
                stamps: Rc::new(SystemStamps),
                browser: Rc::new(NoPanes),
                usage: Rc::new(usage),
                quit_cause: Arc::default(),
                is_ephemeral: false,
            },
            timers: Rc::clone(&desk.timers),
            _live: live,
        }
    }

    /// Ends the terminals, and waits until their processes are gone. Call it once the desk says that it quits.
    pub async fn end(&self) {
        let options = CleanUpOptions {
            allow_grace: true,
            is_restart: false,
        };
        let report = clean_up(&self.parts, options);
        let is_alive = |pid| is_process_alive(&SystemProcesses, pid);
        drain_pty_exits(Rc::clone(&self.timers), report, is_alive, |line| {
            tracing::info!("{line}");
        })
        .await;
    }
}

/// The steps of the clean-up that the core has a part for.
struct CoreParts {
    settings: ConfigManager,
    board: BoardConfigManager,
    timers: Rc<Timers>,
    others_wait: Rc<Cell<Option<TimerId>>>,
    typing: Rc<TerminalSubmitScheduler>,
    open: OpenNow,
    abandoned_launches: PathBuf,
}

impl CleanUpApp for CoreParts {
    fn run(&self, step: CleanUpStep) -> Result<(), StepError> {
        match step {
            CleanUpStep::FlushProjectSettings => self.settings.flush_unwritten_project_overrides(),
            CleanUpStep::ClearPendingTimers => {
                if let Some(wait) = self.others_wait.take() {
                    self.timers.clear(wait);
                }
            }
            CleanUpStep::DetachBoardConfig => self.board.detach(),
            CleanUpStep::CancelTerminalSubmits => self.typing.cancel_all(),
            // `at_the_end` of `thread.rs` ends the others, and closes the databases after the wait for the terminals.
            _ => {}
        }
        Ok(())
    }

    fn record_abandoned_launches(&self, launches: &[Tags]) -> Result<(), StepError> {
        record_abandoned_launches(&LocalDisk, &self.abandoned_launches, launches)?;
        Ok(())
    }

    fn open_project_id(&self) -> Option<String> {
        self.open.id()
    }

    /// Only a preview takes its project with it, and the core is none.
    fn delete_project_from_index(&self, _project_id: &str) -> Result<(), StepError> {
        Ok(())
    }
}

/// `AppUsage` of `app-core` for a core that may have no Design agents.
pub struct LastNumbers {
    pub metrics: Rc<SessionMetrics>,
    pub design_agents: Option<Arc<DesignAgentUsage>>,
}

impl LastUsage for LastNumbers {
    fn capture_session(&self, session: &Session, record: &SessionRecord) {
        self.metrics.capture_session_metrics(
            &session.project_id,
            &session.id,
            &record.id,
            &record.started_at,
            Some(&record.session_type),
        );
    }

    fn capture_workflow_agent(&self, session: &Session) {
        self.metrics
            .capture_workflow_agent_usage(&session.project_id, session);
    }

    fn capture_design_agent(&self, database: &Connection, session: &Session) {
        if let Some(design_agents) = &self.design_agents {
            design_agents.capture(database, session);
        }
    }
}
