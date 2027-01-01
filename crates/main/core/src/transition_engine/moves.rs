//! Moving a card: the one mover of the app, with all that a move changes.
//!
//! Where no agent starts, a move makes the worktree and the branch ([`WorktreeOnly`]). Elsewhere the
//! starts of `spawns.rs` do both.

use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::OnboardingMilestone;
use kangentic_automations::{
    AbortSignal, AutomationFailureNotices, AutomationRunSummary, CheckConditions,
    ConditionsUnchecked, StoppedMarks,
};
use kangentic_database::SystemStamps;
use kangentic_ipc_handlers::sessions::session_metrics::SessionMetrics;
use kangentic_ipc_handlers::sessions::session_reconcile::{RestartRequest, SessionReconcile};
use kangentic_ipc_handlers::sessions::sessions_in_app::AppTaskSessions;
use kangentic_ipc_handlers::tasks::git_stats_capture::GitStatsCapture;
use kangentic_ipc_task_handlers::sessions::launches::{
    AgentLaunches, ConversationStart, EntryStart, TaskProject,
};
use kangentic_ipc_task_handlers::sessions::launches_in_app::AppLaunches;
use kangentic_ipc_task_handlers::sessions::own_call_turn_wait::OwnTurns;
use kangentic_ipc_task_handlers::task_move::outside::{
    ColumnGroup, ColumnGroups, EarlyLaunch, MoveAnalytics, MovePush, MoveStart, MoveStarts,
    MoveWindow, SessionNumbers, SettingsRestarts, StartTold, Work,
};
use kangentic_ipc_task_handlers::task_move::parts_in_app::{
    AppBelongings, AppMoveVariables, ShellPaneEnds,
};
use kangentic_ipc_task_handlers::task_move::task_move_controllers::MovesInFlight;
use kangentic_ipc_task_handlers::task_move::{MoveParts, TaskMover};
use kangentic_ipc_task_lifecycle::agents::agent_spawn::ProjectVerifiers;
use kangentic_ipc_task_lifecycle::agents::idle_restart::SettingsRestart;
use kangentic_ipc_task_lifecycle::agents::live_session_fate::LiveSessionFates;
use kangentic_ipc_task_lifecycle::agents::spawn_failure::{
    LaunchReports, report_move_spawn_failure,
};
use kangentic_ipc_task_lifecycle::app::Failure;
use kangentic_ipc_task_lifecycle::messages::auto_command_outcome::AutoCommandOutcomes;
use kangentic_ipc_task_lifecycle::messages::exit_message_carry::CarriedExitMessages;
use kangentic_ipc_task_lifecycle::tasks::task_profile::load_task_profile;
use kangentic_ipc_task_lifecycle::tasks::task_windows::TaskWindows;
use kangentic_ipc_task_lifecycle::worktrees::task_git::outside::EarlyStart;
use kangentic_ipc_task_lifecycle::worktrees::task_git::{
    CheckoutOptions, EnsureOptions, InitScriptMode, SharedTask, TaskGit,
};
use kangentic_shared_types::{
    BoardProfile, LaunchStartPath, Project, SessionRecord, Swimlane, Task, ipc,
};
use kangentic_transition_engine::main_thread::MainThread;
use kangentic_transition_engine::spawn::spawn_progress::SpawnPhase;
use kangentic_transition_engine::transition_engine::{SpawnOutcome, SpawnOverrides};
use serde_json::json;

use super::board::BoardSide;
use crate::agent::prompt_host::PromptHost;
use crate::agent::spawns::StartSide;
use crate::desk::Desk;
use crate::git::{GitSide, NoUsage};
use crate::shared::{MainPage, OnTheDesk, Shared};
use crate::workflows::WorkflowSide;
use kangentic_agent_no_agents::no_agents::NO_SESSION;
use kangentic_pty_session_access::typing::{Later, TokenOf};

/// Makes the mover. The app has one, because it knows which moves are under way.
pub fn mover(
    desk: &Desk,
    shared: &Shared,
    git: &GitSide,
    starts: &StartSide,
    board: &BoardSide,
    workflows: &WorkflowSide,
) -> TaskMover {
    let agents = &shared.agents;
    let window = Rc::new(shared.window.clone());
    let reconcile = &board.settings.reconcile;
    let begin = Begin::new(desk, starts);
    let gitlab = Later::default();
    // It is new, so nobody has set it.
    let _ = gitlab.set(git.clients.gitlab.clone());
    TaskMover::new(MoveParts {
        repos: shared.repos(),
        app: Rc::new(shared.running.clone()),
        settings: Rc::new(shared.settings.clone()),
        timers: Rc::clone(&desk.timers),
        platform: Platform::current(),
        background: Rc::new(OnTheDesk),
        reports: shared.reports.clone(),
        announcer: shared.announcer(),
        window: window.clone(),
        analytics: Rc::new(NoUsage),
        workflows: Rc::clone(&workflows.workflows) as _,

        moves: MovesInFlight::default(),
        tasks: Rc::new(AppTaskSessions {
            locks: shared.locks.clone(),
            reconcile: reconcile.clone(),
        }),
        sessions: Rc::clone(&agents.of_moves),
        browser: Rc::clone(&agents.browser_holds),
        numbers: Rc::new(Numbers {
            metrics: Rc::clone(&board.metrics),
            churn: Rc::clone(&board.churn),
        }),
        own_calls: agents.own_calls.clone(),
        own_turns: own_turns(desk, shared),
        progress: Rc::clone(&starts.git.progress),
        launches: begin.launches,
        starts: begin.starts,
        worktrees: Rc::new(git.worktrees.clone()),
        cleanups: Rc::new(board.deletion.cleanup.clone()),
        belongings: Rc::new(belongings(shared, git, board, begin.shells)),

        fates: Rc::new(LiveSessionFates {
            repos: shared.repos(),
            sessions: Rc::clone(&agents.sessions),
            efforts: Rc::clone(&agents.efforts),
            slots: Rc::clone(&agents.slots),
            agents: Rc::clone(&agents.agents),
            timers: Rc::clone(&desk.timers),
        }),
        agents: Rc::clone(&agents.agents),
        efforts: Rc::clone(&agents.efforts),
        variables: Rc::new(AppMoveVariables {
            host: Rc::new(PromptHost {
                projects: shared.projects.clone(),
                settings: shared.settings.clone(),
                workflows: shared.workflows.clone(),
                gitlab,
                hosts: desk.hosts.clone(),
            }),
            repos: shared.repos(),
            hosts: desk.hosts.project_hosts(),
            disk: Arc::new(SystemFiles),
        }),
        restarts: Rc::new(Resends(reconcile.clone())),

        groups: begin.groups,
        turn_ends: Rc::clone(&shared.messaging.passes),
        stopped: StoppedMarks {
            databases: Rc::new(shared.projects.clone()),
            stamps: Rc::new(SystemStamps),
            tasks: Rc::clone(&agents.stopped),
        },
        notices: Rc::new(shared.notices.clone()),
        failures: begin.failures,
        failure_window: Some(window.clone()),
        sent_runs: Rc::clone(&shared.sent_runs),

        held: Rc::clone(&shared.messaging.held),
        carried: CarriedExitMessages {
            holder: Rc::new(Rc::clone(&shared.messaging.held)),
            repos: shared.repos(),
            reports: shared.reports.clone(),
        },
        messages: Rc::clone(&shared.messaging.messages),
        in_background: Rc::clone(&agents.background_messages),
        keystrokes: Rc::clone(&agents.keystrokes),
        verifiers: Rc::new(ProjectVerifiers {
            repos: shared.repos(),
            agents: Rc::clone(&agents.agents),
            timers: Rc::clone(&desk.timers),
        }),
        outcomes: Rc::new(AutoCommandOutcomes {
            repos: shared.repos(),
            window,
            reports: shared.reports.clone(),
        }),

        expired: Rc::clone(&shared.expired),
    })
}

/// What waits for the turn of an agent that asked for something itself.
pub fn own_turns(desk: &Desk, shared: &Shared) -> OwnTurns {
    OwnTurns {
        main: MainThread {
            timers: Rc::clone(&desk.timers),
            spawn: Rc::new(|work| {
                tokio::task::spawn_local(work);
            }),
        },
        sessions: Rc::clone(&shared.agents.sessions),
        turns: Rc::clone(&shared.agents.turns),
    }
}

/// What starts something for a move.
struct Begin {
    launches: Rc<dyn AgentLaunches>,
    starts: Rc<dyn MoveStarts>,
    groups: Rc<dyn ColumnGroups>,
    /// The ones of the starts, because both keep one card from telling a failure twice.
    failures: Rc<AutomationFailureNotices>,
    /// Ends the plain shells of a task.
    shells: ShellPaneEnds,
}

impl Begin {
    fn new(desk: &Desk, starts: &StartSide) -> Self {
        let Some(live) = &starts.live else {
            let only = Rc::new(WorktreeOnly {
                git: starts.git.clone(),
                launches: Rc::clone(&starts.launches),
            });
            return Self {
                launches: only.clone(),
                starts: only.clone(),
                groups: only,
                failures: Rc::new(AutomationFailureNotices::new(Rc::clone(&desk.timers))),
                shells: Rc::new(|_: &str| Box::pin(async { Ok(()) })),
            };
        };
        let app = Rc::new(AppLaunches {
            spawns: live.spawns.clone(),
            git: starts.git.clone(),
            autos: live.autos.clone(),
        });
        Self {
            launches: app.clone(),
            starts: app.clone(),
            groups: app,
            failures: Rc::clone(&live.spawns.failures),
            shells: {
                let shells = live.shells.clone();
                Rc::new(move |task_id: &str| {
                    let (shells, task_id) = (shells.clone(), task_id.to_owned());
                    Box::pin(async move { Ok(shells.end_of_task(&task_id).await?) })
                })
            },
        }
    }
}

/// What belongs to a task beside its agent.
fn belongings(
    shared: &Shared,
    git: &GitSide,
    board: &BoardSide,
    shell_panes: ShellPaneEnds,
) -> AppBelongings {
    let promotions = board.backlog.promotions.clone();
    AppBelongings {
        repos: shared.repos(),
        windows: TaskWindows {
            pop_outs: shared.pop_outs.clone(),
            browsers: Rc::clone(&shared.agents.task_browsers),
            reports: shared.reports.clone(),
        },
        serves: board.serves.clone(),
        designers: Rc::clone(&shared.agents.design_agents),
        artifacts: board.artifacts.clone(),
        databases: Arc::new(shared.projects.clone()),
        links: git.links.clone(),
        abort_promotion: Rc::new(move |task_id: &str| promotions.abort(task_id)),
        shell_panes,
    }
}

impl MoveWindow for MainPage {
    fn push(&self, project_id: &str, push: MovePush<'_>) -> Result<(), Failure> {
        match push {
            MovePush::UpdatedByAgent { task_id, title } => {
                let values = [json!(task_id), json!(title), json!(project_id)];
                self.pushes.send_on(ipc::TASK_UPDATED_BY_AGENT, &values);
            }
            MovePush::AutoMoved {
                task_id,
                to_swimlane_id,
                title,
            } => {
                let values = [
                    json!(task_id),
                    json!(to_swimlane_id),
                    json!(title),
                    json!(project_id),
                ];
                self.pushes.send_on(ipc::TASK_AUTO_MOVED, &values);
            }
            MovePush::MovedByMobile => {
                self.pushes
                    .send_on(ipc::TASK_MOVED_BY_MOBILE, &[json!(project_id)]);
            }
            MovePush::MovedByAutomation => {
                self.pushes
                    .send_on(ipc::TASK_MOVED_BY_AUTOMATION, &[json!(project_id)]);
            }
            MovePush::Reload => {
                self.pushes
                    .send_on(ipc::TASK_SESSION_RESYNC, &[json!(project_id)]);
            }
        }
        Ok(())
    }
}

impl MoveAnalytics for NoUsage {
    fn track_event(&self, _name: &str, _props: UmamiProps) {}

    fn track_milestone(&self, _step: OnboardingMilestone) {}
}

/// What a session used and what its branch changed, kept before it ends.
struct Numbers {
    metrics: Rc<SessionMetrics>,
    churn: Rc<GitStatsCapture>,
}

impl SessionNumbers for Numbers {
    /// It reports its own failure, as in the original, so it has none to give back.
    fn capture(
        &self,
        project_id: &str,
        session_id: &str,
        record: &SessionRecord,
    ) -> Result<(), Failure> {
        self.metrics.capture_session_metrics(
            project_id,
            session_id,
            &record.id,
            &record.started_at,
            Some(&record.session_type),
        );
        Ok(())
    }

    fn refine_tokens(&self, project_id: &str, session_id: &str, record_id: &str) {
        self.metrics
            .refine_transcript_tokens(project_id, session_id, record_id);
    }

    fn refine_tool_counts(&self, project_id: &str, session_id: &str, record_id: &str) {
        self.metrics
            .refine_transcript_tool_counts(project_id, session_id, record_id);
    }

    fn capture_churn(
        &self,
        project: &TaskProject,
        task: &Task,
        record_id: &str,
        base_branch: &str,
    ) {
        let path = project.path.as_deref();
        self.churn
            .capture_git_churn(task, &project.id, record_id, path, Some(base_branch));
    }
}

/// `restartSessionForSettingsChange`. The move that asks holds the task's lock, and a second wait for it never ends.
struct Resends(SessionReconcile);

impl SettingsRestarts for Resends {
    fn resend<'a>(
        &'a self,
        project: &'a TaskProject,
        task_id: &'a str,
        resume_prompt: String,
    ) -> LocalBoxFuture<'a, Result<bool, Caught>> {
        Box::pin(async move {
            let Some(path) = project.path.as_deref() else {
                return Ok(false);
            };
            let request = RestartRequest {
                resume_prompt: Some(resume_prompt),
                ..RestartRequest::idle(SpawnPhase::ResendingCommand)
            };
            let restarting =
                self.0
                    .restart_for_settings_change(&project.id, path, task_id, request);
            Ok(restarting.await == SettingsRestart::Restarted)
        })
    }
}

/// The starts of a core that runs no agent. The task gets its worktree and its branch, and nothing runs in them.
struct WorktreeOnly {
    git: TaskGit,
    launches: Rc<dyn LaunchReports>,
}

impl WorktreeOnly {
    fn worktree(
        &self,
        project: &TaskProject,
        task: &SharedTask,
        init_script: Option<InitScriptMode>,
        told: StartTold,
    ) -> Work<'static, EarlyStart> {
        let (git, project, task) = (self.git.clone(), project.clone(), task.clone());
        Box::pin(async move {
            let stop = TokenOf::from(&told.signal);
            let options = EnsureOptions {
                signal: Some(stop.token.clone()),
                on_progress: Some(told.on_progress),
                on_wait_progress: Some(told.on_wait_progress),
                project_id: Some(project.id.clone()),
                init_script,
            };
            // As in `AppLaunches`: it opens a project that was closed since the move.
            drop(git.repos.of(Some(&project.id))?);
            let rows = git.repos.rows(&project.id);
            let making = git.ensure_worktree(&task, &rows, project.path.as_deref(), options);
            Ok(making.await?)
        })
    }
}

impl MoveStarts for WorktreeOnly {
    fn init_script_mode(&self, _launch: EarlyLaunch) -> Result<Option<InitScriptMode>, Failure> {
        Ok(None)
    }

    fn ensure_worktree(
        &self,
        project: &TaskProject,
        task: &SharedTask,
        init_script: Option<InitScriptMode>,
        told: StartTold,
    ) -> Work<'static, EarlyStart> {
        self.worktree(project, task, init_script, told)
    }

    fn setup_still_running(
        &self,
        _project_path: Option<&str>,
        _init_script: Option<&InitScriptMode>,
        _new_worktree: Option<&str>,
    ) -> Option<String> {
        None
    }

    fn ensure_branch(
        &self,
        project: &TaskProject,
        task: &SharedTask,
        told: StartTold,
    ) -> Work<'static, ()> {
        let (git, project, task) = (self.git.clone(), project.clone(), task.borrow().clone());
        Box::pin(async move {
            let stop = TokenOf::from(&told.signal);
            let options = CheckoutOptions {
                signal: Some(stop.token.clone()),
                on_progress: Some(told.on_progress),
                on_wait_progress: Some(told.on_wait_progress),
                project_id: Some(project.id.clone()),
            };
            let checking_out = git.ensure_branch_checkout(&task, project.path.as_deref(), &options);
            Ok(checking_out.await?)
        })
    }

    fn start(&self, _start: MoveStart) -> Work<'static, ()> {
        Box::pin(async { Ok(()) })
    }

    fn report_failure(&self, task: &Task, error: &(dyn Error + 'static)) {
        report_move_spawn_failure(&*self.launches, task, error, LaunchStartPath::Board);
    }
}

impl AgentLaunches for WorktreeOnly {
    fn ensure_worktree(
        &self,
        project: &TaskProject,
        task: &Task,
        on_progress: Rc<dyn Fn(&str)>,
        signal: &AbortSignal,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let task = Rc::new(RefCell::new(task.clone()));
        let told = StartTold {
            signal: signal.clone(),
            on_progress,
            on_wait_progress: Rc::new(|_| {}),
        };
        let making = self.worktree(project, &task, None, told);
        Box::pin(async move { making.await.map(drop) })
    }

    fn profile(&self, project: &TaskProject, task: &Task) -> Option<BoardProfile> {
        let profile_id = task.profile_id.as_deref();
        load_task_profile(
            &*self.git.profiles,
            &task.id,
            profile_id,
            project.path.as_deref(),
        )
    }

    fn overrides(&self, _: &Task, _: Option<&Swimlane>, _: Option<&Project>) -> SpawnOverrides {
        SpawnOverrides::default()
    }

    fn condition_check(&self, _: &TaskProject, _: &Task, _: &Swimlane) -> CheckConditions {
        Rc::new(|_, _| {
            let unchecked = ConditionsUnchecked {
                reason: NO_SESSION.to_owned(),
                call_id: None,
            };
            Box::pin(async { Ok(Err(unchecked)) })
        })
    }

    fn resume_suspended(
        &self,
        _start: ConversationStart,
    ) -> LocalBoxFuture<'static, Result<SpawnOutcome, Failure>> {
        Box::pin(async { Err(NO_SESSION.into()) })
    }

    fn enter(&self, _start: EntryStart) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(async { Ok(()) })
    }

    fn start_explicitly(
        &self,
        _project_id: &str,
        _task: &Task,
        _swimlane_id: &str,
        _start_path: LaunchStartPath,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        Box::pin(async { Ok(()) })
    }
}

/// A row can start a program of the user's, so none runs here.
impl ColumnGroups for WorktreeOnly {
    fn run(&self, _group: ColumnGroup) -> Work<'static, AutomationRunSummary> {
        Box::pin(async { Ok(AutomationRunSummary::default()) })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use kangentic_activity_tracking::{SystemClock, Timers};
    use kangentic_db_repositories::{SwimlaneRepository, TaskRepository};
    use kangentic_ipc_task_lifecycle::worktrees::worktree_setup_error::WorktreeSetupError;
    use kangentic_run_guard::RunGuard;
    use kangentic_workflows::app::Databases as _;
    use tokio::runtime::Handle;
    use tokio::task::LocalSet;
    use tokio::time::timeout;

    use super::*;
    use crate::agent::starting::Starting;
    use crate::artifacts::design_app::gone::gone;
    use crate::transition_engine::parts::for_tests::restarts;
    use crate::transition_engine::task_side::task_git;
    use crate::workflows::tests::Launches;

    #[tokio::test]
    async fn a_move_that_holds_its_task_can_send_its_command_again() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let work = async {
            let timers = Rc::new(Timers::new(Rc::new(SystemClock::default())));
            let desk = Rc::new(Desk::new(&guard, Handle::current(), timers).unwrap());
            let project = desk.first_project().unwrap().unwrap();
            let (shared, reconcile) = restarts(&desk, &guard);
            let _held = shared.locks.place("task").await;
            let project = TaskProject {
                id: project.id,
                path: Some(project.path),
            };
            let resends = Resends(reconcile);
            let sent = resends.resend(&project, "task", "Go on".to_owned());
            timeout(Duration::from_secs(5), sent)
                .await
                .unwrap()
                .unwrap()
        };
        // The task has no session, so nothing stands in the way of its next start.
        assert!(LocalSet::new().run_until(work).await);
    }

    /// Any other failure is told by the start that it stopped, so it would be there twice.
    // runs-here: it makes the parts that know the agents, and starts none of them.
    #[tokio::test]
    async fn a_move_reports_the_worktree_that_failed_and_no_other_failure() {
        let gone = gone().await;
        let launches = Rc::new(Launches::default());
        let reports: Rc<dyn LaunchReports> = launches.clone();
        let starting = Starting::new(&gone.guard, gone.folder.path()).unwrap();
        let makes = async {
            let git = GitSide::new(&gone.desk, &gone.shared, &starting).unwrap();
            task_git(&gone.desk, &gone.shared, &git, &reports)
        };
        let git = LocalSet::new().run_until(makes).await;
        let starts = WorktreeOnly {
            git,
            launches: Rc::clone(&reports),
        };
        let database = gone.shared.projects.get(&gone.project.id).unwrap();
        let columns = SwimlaneRepository::new(&database, &SystemStamps);
        let column = columns.list_home().unwrap().remove(0);
        let input = json!({ "title": "Paint", "description": "", "swimlane_id": column.id });
        let input = serde_json::from_value(input).unwrap();
        let task = TaskRepository::new(&database, &SystemStamps)
            .create(input)
            .unwrap();

        starts.report_failure(&task, &std::io::Error::other("no agent"));
        assert!(launches.0.borrow().is_empty());
        starts.report_failure(&task, &WorktreeSetupError::new("no space".into()));
        let expected = ["worktree_other no space None board false"];
        assert_eq!(*launches.0.borrow(), expected);
    }
}
