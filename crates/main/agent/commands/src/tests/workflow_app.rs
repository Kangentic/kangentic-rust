//! The parts of the app around workflows, made up: two boards in memory and no agent. Each part answers that
//! there is nothing, but for what a change of a workflow reads or does.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet};
use std::error::Error;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_activity_tracking::{Clock, OpenWork, Timers};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::CliTarget;
use kangentic_agent_common::agent::prompt::agent_reply::AgentReply;
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_agent_launch::launch::{FreshAgentSessionId, ShimLaunch};
use kangentic_agent_launch::plan_approval::AgentChoice;
use kangentic_database::{Stamps, project_in_memory_of_0_74_0};
use kangentic_db_repositories::{
    AutomationRunRepository, CappedColumnTask, FailureLog, SoftAccess, SwimlaneRepository,
    TaskRepository,
};
use kangentic_git_core::worktree::worktree_head::WorktreeWork;
use kangentic_pty_lifecycle::turn_settled::SessionTurns;
use kangentic_shared_domain::workflows::Route;
use kangentic_shared_types::{
    ActivityReason, ActivityState, AgentDetectionInfo, AppConfig, BoardProfile, ColumnAutomation,
    ExitSequenceStep, Number, Project, Secret, Session, SpawnSessionInput, StoredCliTarget,
    SuspendedBy, Swimlane, Task, WorkflowCompletedEvent, WorkflowReopenNoticeEvent,
    WorkflowStalledEvent, WorkflowStepPlan,
};
use kangentic_workflows::agent::agent_app::{
    AccountResume, Accounts, AgentAdapters, AgentCommand, AgentFacts, AgentLogin, AgentMessage,
    Background, BuiltCommand, Folders, HistoryOf, HostFileSync, Hosts, LaunchRules, McpConnection,
    McpServer, Messages, OffTaskAgentTurns, PromptLaunch, Settings, SpawnCli, Spending,
};
use kangentic_workflows::app::{
    Agents, App, AutomationRules, BoardProfiles, Database, Databases, Deliveries, Notices,
    Projects, Reports, Sessions,
};
use kangentic_workflows::engine::engine_app::{
    ColumnLimits, ColumnRoom, CoreIntent, EngineCore, EventLoop, Fetches, PassInput, TaskStarts,
};
use kangentic_workflows::service::service_app::{
    Held, PauseOutcome, PlannedAgents, PlannedOverrides, Selectors, TaskAgents, TaskRemovals,
};
use kangentic_workflows::turn::turn_app::{
    Branches, ConditionAnswers, ConditionGap, ConditionGapCause, EndedTaskTurn, HungTurn, Judge,
    MovedMessage, Nudge, Nudges, PhoneTaskNotice, Replies, StepQuestions, TaskMove, TaskMoves,
    TaskNotice, UndeliveredNudge, UnreadReply,
};
use kangentic_workflows::{WorkflowError, Workflows};
use rusqlite::Connection;
use serde_json::json;
use tokio_util::sync::CancellationToken;

type Result<T> = std::result::Result<T, WorkflowError>;

/// Ids that count up, and one time for every row.
#[derive(Default)]
pub(super) struct CountingStamps(Cell<u32>);

impl Stamps for CountingStamps {
    fn now(&self) -> String {
        "2026-12-24T09:08:07.654Z".to_owned()
    }

    fn new_id(&self) -> String {
        self.0.set(self.0.get() + 1);
        format!("00000000-0000-4000-8000-{:012}", self.0.get())
    }
}

/// It stands still until a test lets time pass.
#[derive(Default)]
struct StillClock(Cell<Duration>);

impl Clock for StillClock {
    fn now_ms(&self) -> f64 {
        self.0.get().as_secs_f64() * 1000.0
    }

    fn elapsed(&self) -> Duration {
        self.0.get()
    }
}

pub(super) struct FakeApp {
    stamps: Rc<CountingStamps>,
    databases: BTreeMap<String, Rc<Connection>>,
    /// What the workflows asked the rest of the app to do.
    log: RefCell<Vec<String>>,
    /// What keeps steps from being judged, by the folder of the project.
    gaps: RefCell<BTreeMap<String, ConditionGapCause>>,
}

fn database(connection: &Rc<Connection>) -> Database {
    let again = connection.clone();
    Database::new(connection.clone(), move || Ok(database(&again)))
}

/// The workflows of the projects `a`, called Alpha, and `b`, called Beta.
pub(super) struct Boards {
    pub(super) workflows: Rc<Workflows>,
    /// What the workflows planned for later.
    timers: Rc<Timers>,
    clock: Rc<StillClock>,
    fake: Rc<FakeApp>,
}

impl Boards {
    pub(super) fn new() -> Self {
        let stamps = Rc::new(CountingStamps::default());
        let databases = ["a", "b"].map(|id| {
            let connection = project_in_memory_of_0_74_0(&*stamps).unwrap();
            (id.to_owned(), Rc::new(connection))
        });
        let fake = Rc::new(FakeApp {
            stamps: stamps.clone(),
            databases: databases.into(),
            log: RefCell::default(),
            gaps: RefCell::default(),
        });
        let clock = Rc::new(StillClock::default());
        let timers = Rc::new(Timers::new(clock.clone()));
        let workflows = Workflows::new(App {
            timers: timers.clone(),
            stamps,
            failure_log: fake.clone(),
            reports: fake.clone(),
            projects: fake.clone(),
            databases: fake.clone(),
            sessions: fake.clone(),
            deliveries: fake.clone(),
            notices: fake.clone(),
            automation_rules: fake.clone(),
            board_profiles: fake.clone(),
            agents: fake.clone(),
            platform: Platform::Windows,
            background: fake.clone(),
            settings: fake.clone(),
            folders: fake.clone(),
            mcp_server: fake.clone(),
            adapters: fake.clone(),
            accounts: fake.clone(),
            hosts: fake.clone(),
            launch_rules: fake.clone(),
            spending: fake.clone(),
            messages: fake.clone(),
            judge: fake.clone(),
            moves: fake.clone(),
            branches: fake.clone(),
            replies: fake.clone(),
            nudges: fake.clone(),
            engine_core: fake.clone(),
            selectors: fake.clone(),
            planned_agents: fake.clone(),
            task_agents: fake.clone(),
            task_removals: fake.clone(),
            column_limits: fake.clone(),
            fetches: fake.clone(),
            task_starts: fake.clone(),
            event_loop: fake.clone(),
        });
        workflows.set_ready(true);
        Self {
            workflows,
            timers,
            clock,
            fake,
        }
    }

    /// Lets time pass, and does what was planned for it.
    #[allow(dead_code, reason = "only the tests of the automations wait")]
    pub(super) fn pass(&self, time: Duration) {
        self.clock.0.set(self.clock.0.get() + time);
        self.timers.run_due();
    }

    /// Keeps the steps of a project from being judged.
    pub(super) fn judge_is_missing(&self, project_id: &str, cause: ConditionGapCause) {
        let path = format!("/{project_id}");
        self.fake.gaps.borrow_mut().insert(path, cause);
    }

    /// What was asked of the rest of the app since the last look.
    pub(super) fn asked(&self) -> Vec<String> {
        self.fake.log.take()
    }

    pub(super) fn column_id(&self, project_id: &str, name: &str) -> String {
        let connection = &self.fake.databases[project_id];
        let columns = SwimlaneRepository::new(connection, &*self.fake.stamps)
            .list_home()
            .unwrap();
        let column = columns.into_iter().find(|column| column.name == name);
        column.unwrap().id
    }

    /// The task of a board with this title.
    pub(super) fn task(&self, project_id: &str, title: &str) -> Task {
        let connection = &self.fake.databases[project_id];
        let tasks = TaskRepository::new(connection, &*self.fake.stamps)
            .list(None)
            .unwrap();
        let task = tasks.into_iter().find(|task| task.title == title);
        task.unwrap_or_else(|| panic!("no task {title}"))
    }

    pub(super) fn sql(&self, project_id: &str, sql: &str) {
        self.fake.databases[project_id].execute_batch(sql).unwrap();
    }
}

impl FakeApp {
    fn note(&self, line: String) {
        self.log.borrow_mut().push(line);
    }

    fn project(id: &str) -> Project {
        let name = if id == "a" { "Alpha" } else { "Beta" };
        serde_json::from_value(json!({
            "id": id, "name": name, "path": format!("/{id}"), "github_url": null,
            "default_agent": "claude", "default_model": null, "default_effort": null,
            "group_id": null, "position": 0, "last_opened": "t", "created_at": "t",
        }))
        .unwrap()
    }
}

impl Databases for FakeApp {
    fn get(&self, project_id: &str) -> Result<Database> {
        let found = self.existing(project_id)?;
        found.ok_or_else(|| WorkflowError::App("No database.".into()))
    }

    fn existing(&self, project_id: &str) -> Result<Option<Database>> {
        Ok(self.databases.get(project_id).map(database))
    }

    fn open(&self, project_id: &str) -> Option<Database> {
        self.databases.get(project_id).map(database)
    }

    fn peek(
        &self,
        project_id: &str,
        read: &mut dyn FnMut(&Connection) -> Result<()>,
    ) -> Result<()> {
        self.databases
            .get(project_id)
            .map_or(Ok(()), |connection| read(connection))
    }
}

impl FailureLog for FakeApp {
    fn report(&self, error: &(dyn Error + 'static), stage: &'static str) {
        self.note(format!("report {stage}: {error}"));
    }

    fn degraded(&self, error: &(dyn Error + 'static), _: SoftAccess) {
        self.note(format!("degraded: {error}"));
    }
}

impl Reports for FakeApp {
    fn report(&self, error: &WorkflowError, stage: &'static str) {
        self.note(format!("report {stage}: {error}"));
    }

    fn is_expected(&self, _: &WorkflowError) -> bool {
        false
    }

    fn report_preflight_failure(&self, _: &WorkflowError) {}
}

impl Projects for FakeApp {
    fn list(&self) -> Result<Vec<Project>> {
        Ok(vec![Self::project("a"), Self::project("b")])
    }

    fn list_hidden(&self) -> Result<Vec<Project>> {
        Ok(Vec::new())
    }

    fn get(&self, project_id: &str) -> Result<Option<Project>> {
        Ok(Projects::list(self)?
            .into_iter()
            .find(|project| project.id == project_id))
    }

    fn is_hidden(&self, _: &str) -> Result<bool> {
        Ok(false)
    }

    fn list_including_hidden(&self) -> Result<Vec<Project>> {
        Projects::list(self)
    }

    fn context_path(&self, project_id: &str) -> Result<Option<String>> {
        Ok(Projects::get(self, project_id)?.map(|project| project.path))
    }
}

impl SessionTurns for FakeApp {
    /// The session `resting` waits at its prompt. Nothing is known of any other.
    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        (session_id == "resting").then_some(ActivityState::Idle)
    }

    fn is_turn_held_by_background_work(&self, _: &str) -> bool {
        false
    }
}

impl Sessions for FakeApp {
    fn list(&self) -> Vec<Session> {
        Vec::new()
    }

    fn current_work_serial(&self, session_id: &str) -> Option<f64> {
        (session_id == "resting").then_some(1.0)
    }

    fn find_live_by_task(&self, _: &str) -> Option<Session> {
        None
    }

    fn has_live_or_starting(&self, _: &str) -> bool {
        false
    }

    fn is_blocked_for_automated_keys(&self, _: &str) -> bool {
        false
    }

    fn get(&self, _: &str) -> Option<Session> {
        None
    }

    fn agent_name(&self, _: &str) -> Option<String> {
        None
    }

    fn cli_target(&self, _: &str) -> Option<StoredCliTarget> {
        None
    }

    fn reported_transcript_path(&self, _: &str) -> Option<String> {
        None
    }

    fn shell(&self) -> LocalBoxFuture<'_, Result<String>> {
        Box::pin(async { Ok("sh".to_owned()) })
    }

    fn spawn(&self, _: SpawnSessionInput) -> LocalBoxFuture<'_, Result<Session>> {
        Box::pin(async { Err(WorkflowError::App("No agent starts here.".into())) })
    }

    fn suspend<'a>(&'a self, _: &'a str) -> LocalBoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn kill(&self, _: &str) {}

    fn await_exit(&self, _: &str) -> LocalBoxFuture<'static, ()> {
        Box::pin(async {})
    }

    fn remove(&self, _: &str) {}

    fn raw_scrollback<'a>(&'a self, _: &'a str) -> LocalBoxFuture<'a, Result<String>> {
        Box::pin(async { Ok(String::new()) })
    }

    fn mark_idle(&self, _: &str) {}

    fn is_latest_turn(&self, session_id: &str, work_serial: f64) -> bool {
        self.current_work_serial(session_id) == Some(work_serial)
    }

    fn open_work(&self, _: &str) -> OpenWork {
        OpenWork::default()
    }

    /// A session called `held by <id>` waits for that background command.
    fn held_background_shell_ids(&self, session_id: &str) -> Vec<String> {
        let shell = session_id.strip_prefix("held by ");
        shell.map(str::to_owned).into_iter().collect()
    }

    fn current_turn_anchor(&self, _: &str) -> Option<TranscriptAnchor> {
        None
    }

    fn pending_draft(&self, _: &str) -> Option<String> {
        None
    }

    fn last_user_input_at(&self, _: &str) -> Option<f64> {
        None
    }

    fn reports_background_commands(&self, _: &str) -> bool {
        false
    }

    fn background_shell_output_bytes<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> LocalBoxFuture<'a, Option<f64>> {
        Box::pin(async { None })
    }

    fn activity_reason(&self, _: &str) -> Option<ActivityReason> {
        None
    }

    fn write(&self, session_id: &str, keys: &str) {
        self.note(format!("write {session_id} {keys}"));
    }

    fn signal_user_interrupt(&self, _: &str) {}

    fn is_in_own_call(&self, _: &str) -> bool {
        false
    }

    fn refuses_automated_keys(&self, _: &str, _: &str) -> bool {
        false
    }

    fn free_agent_slots(&self) -> f64 {
        0.0
    }

    fn column_claims(&self, _: &str) -> HashSet<String> {
        HashSet::new()
    }
}

impl Deliveries for FakeApp {
    fn has_turn_end_group(&self, _: &str) -> bool {
        false
    }

    fn has_move_follow_up(&self, _: &str) -> bool {
        false
    }

    fn has_pending_message(&self, _: &str) -> bool {
        false
    }

    fn has_pending_submit(&self, _: &str) -> bool {
        false
    }

    fn is_starting(&self, _: &str) -> bool {
        false
    }

    fn supersede_turn_end_work(&self, _: &str) {}
}

impl Notices for FakeApp {
    fn workflow_started(&self) {
        self.note("counted a start".to_owned());
    }

    fn board_changed(&self, _: &str) -> Result<()> {
        Ok(())
    }

    fn task_moved_by_automation(&self, _: &str) {}

    fn workflow_completed(&self, _: &WorkflowCompletedEvent) {}

    fn stopped_mark_changed(&self, _: &str, _: &str) {}

    fn workflow_stalled(&self, _: &WorkflowStalledEvent) {}

    fn task_on_desktop(&self, _: &TaskNotice) -> Result<()> {
        Ok(())
    }

    fn task_on_phones(&self, _: &PhoneTaskNotice) -> Result<()> {
        Ok(())
    }

    fn tasks_deleted(&self, project_id: &str, task_ids: &[String]) {
        self.note(format!("deleted on {project_id}: {}", task_ids.len()));
    }

    fn workflow_reopened(&self, _: &WorkflowReopenNoticeEvent) {}
}

impl AutomationRules for FakeApp {
    fn has_final_line(&self, _: &ColumnAutomation) -> bool {
        false
    }

    fn has_condition(&self, _: &ColumnAutomation) -> bool {
        false
    }

    fn is_frequency_spent(
        &self,
        _: &ColumnAutomation,
        _: &AutomationRunRepository<'_>,
        _: &str,
    ) -> Result<bool> {
        Ok(false)
    }

    fn resolve_move_target(
        &self,
        _: &[Swimlane],
        _: &str,
        _: Option<&str>,
        _: Option<Route<'_>>,
    ) -> std::result::Result<Swimlane, String> {
        Err("No rows move a task here.".to_owned())
    }
}

impl BoardProfiles for FakeApp {
    fn list(&self, _: &str) -> Result<Vec<BoardProfile>> {
        Ok(Vec::new())
    }

    fn task_profile(&self, _: &str, _: Option<&str>, _: Option<&str>) -> Option<BoardProfile> {
        None
    }

    fn with_profile(
        &self,
        column: &Swimlane,
        _: Option<&BoardProfile>,
        _: &[Swimlane],
    ) -> Swimlane {
        column.clone()
    }

    fn is_isolated(&self, _: &Swimlane) -> bool {
        false
    }
}

impl Agents for FakeApp {
    fn target(&self, _: AgentChoice<'_>) -> String {
        "claude".to_owned()
    }

    fn plans(&self, _: &str) -> Option<WorkflowStepPlan> {
        None
    }
}

impl Background for FakeApp {
    fn spawn(&self, _: LocalBoxFuture<'static, ()>) {}
}

impl Settings for FakeApp {
    fn effective(&self, _: &str) -> Rc<AppConfig> {
        Rc::new(AppConfig::default())
    }

    fn global(&self) -> Rc<AppConfig> {
        Rc::new(AppConfig::default())
    }

    fn default_base_branch(&self, _: &str) -> String {
        "main".to_owned()
    }
}

impl Folders for FakeApp {
    fn exists(&self, _: &str) -> bool {
        true
    }

    fn create(&self, _: &str) -> std::io::Result<()> {
        Ok(())
    }

    fn remove(&self, _: &str) -> std::io::Result<()> {
        Ok(())
    }

    fn modified_at(&self, _: &str) -> Option<f64> {
        None
    }
}

impl McpServer for FakeApp {
    fn connection(&self, _: &str, _: &str) -> Option<McpConnection> {
        None
    }
}

impl AgentAdapters for FakeApp {
    fn facts(&self, _: &str) -> Option<AgentFacts> {
        None
    }

    fn list<'a>(
        &'a self,
        _: &'a IndexMap<String, Option<String>>,
    ) -> LocalBoxFuture<'a, Result<Vec<AgentDetectionInfo>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn mcp_blocked_reason(&self, _: &str, _: &str, _: Option<&CliTarget>) -> Option<String> {
        None
    }

    fn create_session_id<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: &'a str,
        _: Option<&'a CliTarget>,
    ) -> LocalBoxFuture<'a, Result<FreshAgentSessionId>> {
        Box::pin(async { Err(WorkflowError::App("No agent starts here.".into())) })
    }

    fn ensure_trust<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Option<&'a CliTarget>,
    ) -> LocalBoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn first_prompt_may_be_typed(&self, _: &str, _: &AgentCommand) -> bool {
        false
    }

    fn build_command(&self, _: &str, _: &AgentCommand) -> Result<String> {
        Err(WorkflowError::App("No agent starts here.".into()))
    }

    fn session_env(&self, _: &str, _: &AgentCommand) -> Result<Option<IndexMap<String, Secret>>> {
        Ok(None)
    }

    fn exit_sequence(&self, _: &str) -> Option<Vec<ExitSequenceStep>> {
        None
    }

    fn describe_startup_failure(&self, _: &str, _: &str, _: i64) -> Option<String> {
        None
    }

    fn release_command_hold(&self, _: &str, _: &str, _: &str) {}

    fn hung_turn(&self, _: &str) -> Option<HungTurn> {
        None
    }

    fn locate_history_file<'a>(
        &'a self,
        _: &'a str,
        _: HistoryOf<'a>,
    ) -> LocalBoxFuture<'a, Result<Option<String>>> {
        Box::pin(async { Ok(None) })
    }

    fn newest_subagent_write(&self, _: &str, _: HistoryOf<'_>) -> Option<f64> {
        None
    }
}

impl Accounts for FakeApp {
    fn for_spawn<'a>(
        &'a self,
        _: &'a str,
        _: Option<&'a str>,
        _: Option<AccountResume<'a>>,
    ) -> LocalBoxFuture<'a, Option<AgentLogin>> {
        Box::pin(async { None })
    }
}

impl Hosts for FakeApp {
    fn resolve_cli<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: &'a str,
        _: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<Option<SpawnCli>>> {
        Box::pin(async { Ok(None) })
    }

    fn pull_files<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Option<&'a CliTarget>,
    ) -> LocalBoxFuture<'a, Result<Option<Box<dyn HostFileSync>>>> {
        Box::pin(async { Ok(None) })
    }

    fn local_folder(&self, _: &Project, folder: &str) -> String {
        folder.to_owned()
    }
}

impl LaunchRules for FakeApp {
    fn shim<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Option<&'a str>,
    ) -> LocalBoxFuture<'a, ShimLaunch> {
        Box::pin(async { unreachable!("no agent starts here") })
    }

    fn rides_command_line(&self, _: PromptLaunch<'_>) -> bool {
        false
    }

    fn may_be_typed_instead(&self, _: &str, _: bool, _: bool) -> bool {
        false
    }

    fn is_cut_short(&self, _: BuiltCommand<'_>) -> Result<bool> {
        Ok(false)
    }
}

impl Spending for FakeApp {
    fn capture(&self, _: &Session) -> Result<()> {
        Ok(())
    }

    fn index_turns(&self, _: OffTaskAgentTurns) -> LocalBoxFuture<'static, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

impl Messages for FakeApp {
    fn paste(&self, message: AgentMessage, _: Box<dyn FnOnce(&str)>) {
        self.note(format!("paste {}", message.message));
    }
}

impl Judge for FakeApp {
    fn gap<'a>(
        &'a self,
        project_path: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Option<ConditionGapCause>> {
        let gap = project_path.and_then(|path| self.gaps.borrow().get(path).copied());
        Box::pin(async move { gap })
    }

    fn check<'a>(
        &'a self,
        _: StepQuestions<'a>,
        _: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, std::result::Result<ConditionAnswers, ConditionGap>> {
        Box::pin(async {
            Err(ConditionGap {
                reason: "No agent judges here.".to_owned(),
                cause: ConditionGapCause::Unavailable,
                call_id: None,
            })
        })
    }
}

impl TaskMoves for FakeApp {
    fn move_task<'a>(&'a self, task_move: TaskMove<'a>) -> LocalBoxFuture<'a, Result<()>> {
        self.note(format!(
            "move {} on {}: {}",
            task_move.task_id, task_move.project_id, task_move.reason
        ));
        let moved = self.databases[task_move.project_id].execute(
            "UPDATE tasks SET swimlane_id = ?1 WHERE id = ?2",
            [task_move.to_swimlane_id, task_move.task_id],
        );
        assert_eq!(moved.unwrap(), 1);
        Box::pin(async { Ok(()) })
    }
}

impl Branches for FakeApp {
    fn work<'a>(&'a self, _: &'a str, _: &'a str) -> LocalBoxFuture<'a, Option<WorktreeWork>> {
        Box::pin(async { None })
    }
}

impl Replies for FakeApp {
    fn final_reply<'a>(
        &'a self,
        _: &'a EndedTaskTurn,
    ) -> LocalBoxFuture<'a, std::result::Result<Option<AgentReply>, UnreadReply>> {
        Box::pin(async { Ok(None) })
    }
}

impl Nudges for FakeApp {
    fn deliver<'a>(
        &'a self,
        _: Nudge<'a>,
        _: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, std::result::Result<(), UndeliveredNudge>> {
        Box::pin(async { Ok(()) })
    }

    fn take_moved_message(&self, _: &str) -> Option<Box<dyn MovedMessage>> {
        None
    }
}

impl EngineCore for FakeApp {
    fn would_create_cycle(
        &self,
        links: &[(&str, &str)],
        blocker_id: &str,
        blocked_id: &str,
    ) -> bool {
        links.contains(&(blocked_id, blocker_id))
    }

    fn plan_pass(&self, _: PassInput<'_>, _: &mut ColumnRoom<'_>) -> Result<Vec<CoreIntent>> {
        Ok(Vec::new())
    }
}

impl Selectors for FakeApp {
    fn task(&self, tasks: &TaskRepository<'_>, selector: &str) -> Result<Option<Task>> {
        Ok(match selector.trim_start_matches('#').parse::<u32>() {
            Ok(number) => tasks.get_by_display_id(Number::new(f64::from(number)))?,
            Err(_) => tasks.get_by_id(selector)?,
        })
    }

    fn profile<'a>(&self, _: &'a [BoardProfile], _: &str) -> Option<&'a BoardProfile> {
        None
    }
}

impl PlannedAgents for FakeApp {
    fn is_registered(&self, agent: &str) -> bool {
        agent == "claude"
    }

    fn names(&self) -> Vec<String> {
        vec!["claude".to_owned()]
    }

    fn rejection<'a>(
        &'a self,
        overrides: PlannedOverrides<'a>,
    ) -> LocalBoxFuture<'a, Option<String>> {
        let refused = overrides.model.filter(|model| *model == "no-such");
        let refused = refused.map(|model| format!("no model {model}"));
        Box::pin(async move { refused })
    }
}

impl TaskAgents for FakeApp {
    fn pause<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
        only_session_id: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Result<PauseOutcome>> {
        self.note(format!(
            "pause {task_id} on {project_id}, only {only_session_id:?}"
        ));
        Box::pin(async { Ok(PauseOutcome::NotLive) })
    }

    fn resume<'a>(&'a self, _: &'a str, _: &'a str) -> LocalBoxFuture<'a, Result<Option<Session>>> {
        Box::pin(async { Ok(None) })
    }

    fn start(&self, _: &str, _: &Task, _: &str) -> LocalBoxFuture<'static, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn reconcile(&self, _: &str, _: &str) -> Result<(Task, Option<Session>)> {
        Err(WorkflowError::App("No agent runs here.".into()))
    }

    fn lock<'a>(&'a self, _: &'a str) -> LocalBoxFuture<'a, Held> {
        Box::pin(async { Box::new(()) as Held })
    }

    fn is_held_pause(&self, _: SuspendedBy) -> bool {
        false
    }

    fn mark_own_call(&self, session_id: &str) -> Held {
        self.note(format!("own call of {session_id}"));
        Box::new(())
    }

    fn wait_for_own_turn<'a>(&'a self, _: &'a str, _: &'a str) -> LocalBoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

impl TaskRemovals for FakeApp {
    fn delete<'a>(
        &'a self,
        project_id: &'a str,
        _: Option<&'a str>,
        task_id: &'a str,
        only_if: &'a dyn Fn(&Task) -> bool,
    ) -> LocalBoxFuture<'a, Result<bool>> {
        let task = TaskRepository::new(&self.databases[project_id], &*self.stamps)
            .get_by_id(task_id)
            .unwrap()
            .unwrap();
        let is_deleted = only_if(&task);
        Box::pin(async move { Ok(is_deleted) })
    }

    fn delete_row(&self, _: &Connection, _: &str) -> Result<()> {
        Ok(())
    }
}

impl ColumnLimits for FakeApp {
    fn room(&self, _: &Swimlane, _: &[CappedColumnTask], _: &HashSet<String>) -> f64 {
        f64::INFINITY
    }
}

impl Fetches for FakeApp {
    fn forget_recent(&self, _: &str) {}
}

impl TaskStarts for FakeApp {
    fn start_blocked(&self, _: &str, _: &Task, _: &WorkflowError) -> Result<()> {
        Ok(())
    }
}

impl EventLoop for FakeApp {
    fn next_turn(&self) -> LocalBoxFuture<'static, ()> {
        Box::pin(async {})
    }

    fn precise_ms(&self) -> f64 {
        0.0
    }
}
