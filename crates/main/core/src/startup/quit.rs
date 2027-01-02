//! What the program ends in the core as it quits: `syncShutdownCleanup` of the original, and the wait for the terminals.
//!
//! The rows of what runs are written before a terminal ends. The next start takes those agents back.

use std::cell::{Cell, OnceCell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::Timers;
use kangentic_agent_common::agent::cli::cli_print::CliRuns;
use kangentic_agent_common::process::{Processes, SystemProcesses};
use kangentic_agent_common::shared::process_liveness::is_process_alive;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_artifacts::artifacts::design_agent_usage::DesignAgentUsage;
use kangentic_config::config::{BoardConfigManager, ConfigManager};
use kangentic_config::disk::LocalDisk;
use kangentic_database::SystemStamps;
use kangentic_git_worktrees::create::spare_worktree::SpareWorktreePool;
use kangentic_ipc_handlers::sessions::session_metrics::SessionMetrics;
use kangentic_ipc_task_handlers::search::AnswerSessions;
use kangentic_ipc_task_lifecycle::app::OpenProject as _;
use kangentic_pty_sessions::manager::PtyKillReport;
use kangentic_pty_sessions::reports::abandoned::record_abandoned_launches;
use kangentic_shared_types::{Session, SessionRecord};
use kangentic_startup::program::Program;
use kangentic_startup::quit::QuitCause;
use kangentic_startup::quit::clean_up::{
    CleanUpApp, CleanUpOptions, CleanUpParts, CleanUpStep, EndingSessions, LastUsage, StepError,
    clean_up,
};
use kangentic_startup::quit::exit_drain::drain_pty_exits;
use kangentic_startup::running::ABANDONED_LAUNCHES_FILE;
use kangentic_transition_engine::messages::terminal_submit_scheduler::TerminalSubmitScheduler;
use kangentic_transition_engine::sessions::session_lifecycle::BrowserHolds;
use kangentic_updates::News;
use rusqlite::Connection;

use super::app_program::facts;
use crate::browser::browsers::BrowserUpkeep;
use crate::desk::Desk;
use crate::pty::handover::LeavesAgents;
use crate::pty::live::LiveAgents;
use crate::shared::{AppProjects, OpenNow};

/// See the module.
pub struct Quit {
    parts: CleanUpParts,
    app: Rc<CoreParts>,
    timers: Rc<Timers>,
    has_begun: Cell<bool>,
    /// What it ends stays whole until then. None where no agent runs.
    live: Option<LiveAgents>,
    /// The agents that work on when this version ends.
    leaves: RefCell<Option<LeavesAgents>>,
}

impl Quit {
    pub fn new(
        desk: &Desk,
        live: Option<LiveAgents>,
        usage: LastNumbers,
        (browser, upkeep): (&Rc<dyn BrowserHolds>, BrowserUpkeep),
        runs: EndingRuns,
        (news, quit_cause): (&Rc<News>, &Arc<QuitCause>),
    ) -> Self {
        let app = Rc::new(CoreParts {
            settings: desk.configs.clone(),
            board: desk.board_files.clone(),
            program: OnceCell::new(),
            news: Rc::clone(news),
            browser: upkeep,
            runs,
            typing: live.as_ref().map(|live| Rc::clone(&live.typing.scheduler)),
            open: desk.open_now.clone(),
            abandoned_launches: desk
                .databases
                .paths()
                .config_dir()
                .join(ABANDONED_LAUNCHES_FILE),
        });
        let sessions: Rc<dyn EndingSessions> = match &live {
            Some(live) => live.side.manager.clone(),
            None => Rc::new(NoSessions),
        };
        Self {
            parts: CleanUpParts {
                app: app.clone(),
                sessions,
                databases: Rc::new(AppProjects::new(desk)),
                stamps: Rc::new(SystemStamps),
                browser: Rc::clone(browser),
                usage: Rc::new(usage),
                quit_cause: Arc::clone(quit_cause),
                is_ephemeral: facts().is_preview(),
            },
            app,
            timers: Rc::clone(&desk.timers),
            has_begun: Cell::default(),
            live,
            leaves: RefCell::default(),
        }
    }

    pub fn has_begun(&self) -> bool {
        self.has_begun.get()
    }

    /// What may end the processes this core started. There are some only where agents start.
    pub fn processes(&self) -> Option<Arc<dyn Processes>> {
        self.live
            .is_some()
            .then(|| Arc::new(SystemProcesses) as Arc<dyn Processes>)
    }

    /// An update replaces the app. Lets go of the agents that can work on, before [`Self::clean_up`] ends the others.
    pub async fn begin_leaving(&self) {
        let Some(live) = &self.live else {
            return;
        };
        let leaves = LeavesAgents::begin(&live.side.manager, live.tools.for_relay()).await;
        self.leaves.replace(leaves);
    }

    /// The last thing of all: the host keeps the agents of [`Self::begin_leaving`] for the next version. Unless none comes,
    /// because the computer shuts down meanwhile.
    pub async fn leave(&self, next_comes: bool) {
        let leaves = self.leaves.take();
        let Some((live, leaves)) = self.live.as_ref().zip(leaves) else {
            return;
        };
        if next_comes {
            leaves.leave(&live.side.manager, &live.side.host).await;
        } else {
            live.side.manager.end_leaving().await;
        }
    }

    /// Ends all that runs, within the call.
    pub fn clean_up(&self, program: &Rc<Program>, options: CleanUpOptions) -> PtyKillReport {
        self.has_begun.set(true);
        // It is the same one each time.
        let _ = self.app.program.set(Rc::downgrade(program));
        clean_up(&self.parts, options)
    }

    /// Waits until the processes of the terminals are gone.
    pub fn drain(&self, report: PtyKillReport) -> LocalBoxFuture<'static, ()> {
        let timers = Rc::clone(&self.timers);
        Box::pin(async move {
            let is_alive = |pid| is_process_alive(&SystemProcesses, pid);
            drain_pty_exits(timers, report, is_alive, |line| tracing::info!("{line}")).await;
        })
    }
}

/// On this computer.
struct NoSessions;

impl EndingSessions for NoSessions {
    fn list(&self) -> Vec<Session> {
        Vec::new()
    }

    fn agent_never_ran(&self, _session_id: &str) -> bool {
        false
    }

    fn abandoned_launch_tags(&self, _quit_by: &str) -> Vec<Tags> {
        Vec::new()
    }

    fn kill_all(&self, _allow_grace: bool) -> PtyKillReport {
        PtyKillReport::default()
    }

    fn dispose(&self) {}
}

/// What runs in the background and would outlive the core.
pub struct EndingRuns {
    /// The worktrees that are made ahead of time.
    pub spares: SpareWorktreePool,
    /// The agents that wait for a question about the search.
    pub answers: Arc<AnswerSessions>,
    /// The agents' programs that were started for one answer.
    pub programs: Arc<CliRuns>,
}

/// How long the end waits for the last change of a board's files. The original writes it before it answers.
const BOARD_FILES_END: Duration = Duration::from_secs(2);

/// The steps of the clean-up that the core has a part for.
struct CoreParts {
    settings: ConfigManager,
    board: BoardConfigManager,
    /// It is made after this.
    program: OnceCell<Weak<Program>>,
    news: Rc<News>,
    browser: BrowserUpkeep,
    runs: EndingRuns,
    typing: Option<Rc<TerminalSubmitScheduler>>,
    open: OpenNow,
    abandoned_launches: PathBuf,
}

impl CleanUpApp for CoreParts {
    fn run(&self, step: CleanUpStep) -> Result<(), StepError> {
        match step {
            CleanUpStep::FlushProjectSettings => self.settings.flush_unwritten_project_overrides(),
            CleanUpStep::ClearPendingTimers => {
                if let Some(program) = self.program.get().and_then(Weak::upgrade) {
                    program.clear_pending_timers()?;
                }
            }
            CleanUpStep::StopUpdaterTimers => self.news.updater.stop_timers(),
            CleanUpStep::StopAnnouncementTimers => self.news.announcements.stop_timers(),
            CleanUpStep::DetachBoardConfig => {
                if !self.board.finish_and_detach(BOARD_FILES_END) {
                    tracing::warn!(
                        "[BOARD_CONFIG] The last change of a board's files may be lost: the disk is too slow"
                    );
                }
            }
            CleanUpStep::CancelTerminalSubmits => {
                if let Some(typing) = &self.typing {
                    typing.cancel_all();
                }
            }
            CleanUpStep::AbortSpareWorktrees => self.runs.spares.abort_all_builds(),
            CleanUpStep::DestroyLanes => self.browser.destroy_lanes(),
            CleanUpStep::DisposeAnswerSessions => self.runs.answers.dispose_all(),
            CleanUpStep::StopCliRuns => self.runs.programs.stop_all_cli_runs(),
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

/// Keeps the usage of what runs at the end, for a core that may have no Design agents.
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
