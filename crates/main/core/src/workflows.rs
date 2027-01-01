//! The linked tasks: their plans, their links and what the Workflows page asks about them.
//!
//! What a workflow asks of a running agent is in `workflow_agents.rs`. In a core without agents
//! `kangentic-agent-no-agents` answers instead. There a plan can be made and changed, and nothing starts it: the messages
//! that do, and the engine, come with the agents.

pub mod workflow_agents;

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Instant;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_commands::{find_profile, resolve_task};
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_core::adapter::Feature;
use kangentic_agent_core::agent_list::AgentList;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_agent_launch::plan_approval::AgentChoice;
use kangentic_agent_mcp_http::request::project_resolver::AgentValidationConfig;
use kangentic_agent_mcp_http::tools::spawn_override_validation::{
    SpawnOverrides, validate_spawn_overrides,
};
use kangentic_analytics::analytics::handled_report::is_expected_failure;
use kangentic_analytics::analytics::usage::{AnalyticsFeature, UsageAnalytics};
use kangentic_automations::app::Reports as _;
use kangentic_automations::workflows::RowRules;
use kangentic_automations::{ChokepointReports, StoppedMarks};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{CappedColumnTask, TaskLinkRepository, TaskRepository};
use kangentic_ipc_handlers::board::ProfilesOfBoardFiles;
use kangentic_ipc_handlers::register_all::messages::caught;
use kangentic_ipc_session_handlers::workflows::{
    WorkflowAgentNews, WorkflowMessages, follow_workflow_agents,
};
use kangentic_ipc_task_lifecycle::agents::idle_pause_lift::WorkflowHolds;
use kangentic_ipc_task_lifecycle::agents::spawn_failure::{LaunchReports, PreflightFailure};
use kangentic_ipc_task_lifecycle::app::Failure;
use kangentic_ipc_task_lifecycle::cleanup::task_delete::{TaskDeletion, WorkflowNews};
use kangentic_ipc_task_lifecycle::tasks::task_profile::{BoardProfileList, load_task_profile};
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::{
    BoardEvents as _, TaskBoardChange, TaskWriteAnnouncer,
};
use kangentic_protocol::events::event::BoardChange;
use kangentic_pty_sessions::events::{EventKind, Subscription};
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_shared_types::{
    BoardProfile, LaunchStartPath, OrUnknown, SessionTarget, Swimlane, Task,
    WorkflowCompletedEvent, WorkflowReopenNoticeEvent, WorkflowStalledEvent, WorkflowStepPlan, ipc,
};
use kangentic_transition_engine::sessions::session_isolation::resolve_session_target;
use kangentic_transition_engine::spawn::agent_resolver::{
    AgentResolutionInput, resolve_target_agent,
};
use kangentic_transition_engine::spawn::column_capacity::column_room;
use kangentic_transition_engine::spawn::column_strategy::apply_profile_to_lane;
use kangentic_workflows::app::{Agents, App, BoardProfiles, Notices, Reports};
use kangentic_workflows::engine::engine_app::{
    ColumnLimits, ColumnRoom, CoreIntent, EngineCore, EventLoop, PassInput,
};
use kangentic_workflows::engine::workflow_engine_core::would_create_cycle;
use kangentic_workflows::engine::workflow_plan::plan_pass;
use kangentic_workflows::service::service_app::{PlannedAgents, PlannedOverrides, Selectors};
use kangentic_workflows::turn::turn_app::{PhoneTaskNotice, TaskNotice};
use kangentic_workflows::{ChangedWindow, WorkflowError, Workflows};
use serde_json::json;

use super::agent::agents::AgentSide;
use super::desk::Desk;
use super::git::GitSide;
use super::outside::Log;
use super::remote::phones::PhonesLater;
use super::shared::{BoardBus, OnTheDesk, Shared};
use super::transition_engine::board::BoardSide;
use super::window::desktop_side::NotifierLater;
use super::workflows::workflow_agents::{
    AfterWorkflows, WorkflowAgentsFrom, WorkflowParts, workflow_parts,
};
use kangentic_agent_no_agents::no_workflow_agents::{NoTurns, NoWorkflowAgents};
use kangentic_window::pushes::Pushes;

type Result<T> = std::result::Result<T, WorkflowError>;

/// The workflows, for the parts that are made before them. It does not keep them.
#[derive(Clone, Default)]
pub struct WorkflowsLater(Rc<RefCell<Weak<Workflows>>>);

impl WorkflowsLater {
    /// `None` until they are made, and once the core ends.
    pub fn made(&self) -> Option<Rc<Workflows>> {
        self.0.borrow().upgrade()
    }
}

impl WorkflowNews for WorkflowsLater {
    fn wake(&self) {
        if let Some(workflows) = self.made() {
            workflows.wake();
        }
    }

    fn task_changed(&self, task: Option<&Task>, project_id: Option<&str>) {
        if let Some(workflows) = self.made() {
            workflows.task_changed(task, project_id);
        }
    }
}

impl WorkflowHolds for WorkflowsLater {
    fn is_workflow_paused(
        &self,
        task: &Task,
        project_id: &str,
    ) -> std::result::Result<bool, Failure> {
        self.made().map_or(Ok(false), |workflows| {
            WorkflowHolds::is_workflow_paused(&*workflows, task, project_id)
        })
    }

    fn is_under_recovery(&self, task_id: &str) -> bool {
        self.made()
            .is_some_and(|workflows| WorkflowHolds::is_under_recovery(&*workflows, task_id))
    }
}

impl kangentic_ipc_handlers::backlog::outside::WorkflowOfTask for WorkflowsLater {
    fn title(&self, task: &Task, project_id: &str) -> Option<String> {
        self.made()?.title(task, project_id)
    }
}

/// What [`WorkflowSide::new`] is made of.
pub struct WorkflowsFrom<'a> {
    pub git: &'a GitSide,
    pub known: &'a AgentSide,
    pub board: &'a BoardSide,
    pub launches: &'a Rc<dyn LaunchReports>,
    /// Only where `may_start.rs` lets agents start.
    pub agents: Option<WorkflowAgentsFrom<'a>>,
}

/// The workflows of every project, made once for the whole app.
pub struct WorkflowSide {
    pub workflows: Rc<Workflows>,
    pub messages: Rc<WorkflowMessages>,
    /// Takes what is made of the workflows.
    pub after: AfterWorkflows,
    /// Only with agents, so only where `may_start.rs` lets them start.
    pub running: Option<RunningWorkflows>,
}

/// What starts the tasks of the workflows, and hears their agents.
pub struct RunningWorkflows {
    workflows: Rc<Workflows>,
    manager: Rc<SessionManager>,
    changed: ChangedWindow,
    heard: Rc<RefCell<Vec<Subscription>>>,
}

impl RunningWorkflows {
    /// `startWorkflowHangCheck` and `registerWorkflowEngine`. The original starts them before the window is there. Here
    /// they wait until the board can be used.
    pub fn start(&self) -> impl FnOnce() + use<> {
        let workflows = Rc::clone(&self.workflows);
        let (changed, heard) = (Rc::clone(&self.changed), Rc::clone(&self.heard));
        let freed = slots_freed(&self.manager, &workflows);
        heard.borrow_mut().extend(freed);
        move || {
            workflows.start_hang_check();
            workflows.register_engine(changed);
        }
    }

    /// `registerWorkflowAgentLifecycle`
    pub fn hear_agents(&self) {
        let news: Rc<dyn WorkflowAgentNews> = Rc::new(Rc::clone(&self.workflows));
        let heard = follow_workflow_agents(self.manager.events(), &news);
        self.heard.borrow_mut().extend(heard);
    }

    /// Starts nothing more, and hears no agent.
    pub fn ending(&self) -> impl FnOnce() + use<> {
        let (workflows, heard) = (Rc::clone(&self.workflows), Rc::clone(&self.heard));
        move || {
            drop(heard.take());
            workflows.stop_hang_check();
            if let Some(engine) = workflows.engine() {
                engine.dispose();
            }
        }
    }
}

/// An agent that ended left a place free, so the engine looks again.
fn slots_freed(manager: &SessionManager, workflows: &Rc<Workflows>) -> [Subscription; 2] {
    [EventKind::SessionRemoved, EventKind::Exit].map(|kind| {
        let workflows = Rc::downgrade(workflows);
        manager.events().on(kind, move |_| {
            if let Some(workflows) = workflows.upgrade() {
                workflows.wake_engine(None);
            }
        })
    })
}

/// The parts of a core that runs no agent.
fn without_agents(shared: &Shared, board: &BoardSide) -> WorkflowParts {
    let turns = Rc::new(NoTurns);
    let starts = Rc::new(NoWorkflowAgents {
        reconcile: board.settings.reconcile.clone(),
        locks: shared.locks.clone(),
    });
    WorkflowParts {
        deliveries: turns.clone(),
        judge: turns.clone(),
        moves: turns.clone(),
        replies: turns.clone(),
        nudges: turns,
        mcp_server: starts.clone(),
        adapters: starts.clone(),
        accounts: starts.clone(),
        hosts: starts.clone(),
        launch_rules: starts.clone(),
        spending: starts.clone(),
        messages: starts.clone(),
        task_agents: starts.clone(),
        task_starts: starts,
    }
}

impl WorkflowSide {
    pub fn new(desk: &Desk, shared: &Shared, from: &WorkflowsFrom<'_>) -> Self {
        let (git, agents, board) = (from.git, from.known, from.board);
        let after = AfterWorkflows::default();
        let parts = match &from.agents {
            Some(agents) => workflow_parts(desk, shared, agents, &after),
            None => without_agents(shared, board),
        };
        let known = Rc::new(KnownAgents {
            registry: agents.registry.clone(),
            list: agents.list.clone(),
        });
        let rules = Rc::new(Rules {
            profiles: Rc::new(ProfilesOfBoardFiles(Rc::new(desk.board_files.clone()))),
            started: Instant::now(),
        });
        let worktrees = Rc::new(git.worktrees.git().clone());
        let deletion: Rc<TaskDeletion> = Rc::clone(&board.deletion);
        let workflows = Workflows::new(App {
            timers: Rc::clone(&desk.timers),
            stamps: Rc::new(SystemStamps),
            failure_log: Rc::new(Log),
            reports: Rc::new(EngineReports {
                reports: Rc::clone(&shared.reports),
                launches: Rc::clone(from.launches),
            }),
            projects: Rc::new(shared.projects.clone()),
            databases: Rc::new(shared.projects.clone()),
            sessions: Rc::clone(&shared.agents.of_workflows),
            deliveries: parts.deliveries,
            notices: Rc::new(NoticesToWindows::new(desk, shared, &git.usage_of_parts)),
            automation_rules: Rc::new(RowRules),
            board_profiles: rules.clone(),
            agents: known.clone(),
            platform: Platform::current(),
            background: Rc::new(OnTheDesk),
            settings: Rc::new(shared.settings.clone()),
            folders: Rc::new(SystemFiles),
            mcp_server: parts.mcp_server,
            adapters: parts.adapters,
            accounts: parts.accounts,
            hosts: parts.hosts,
            launch_rules: parts.launch_rules,
            spending: parts.spending,
            messages: parts.messages,
            judge: parts.judge,
            moves: parts.moves,
            branches: worktrees.clone(),
            replies: parts.replies,
            nudges: parts.nudges,
            engine_core: rules.clone(),
            selectors: rules.clone(),
            planned_agents: known,
            task_agents: parts.task_agents,
            task_removals: deletion,
            column_limits: rules.clone(),
            fetches: worktrees,
            task_starts: parts.task_starts,
            event_loop: rules,
        });
        let pushes = desk.pushes.clone();
        let changed: ChangedWindow = Rc::new(move |event| {
            pushes.send_on(ipc::WORKFLOW_CHANGED, &[json!(event)]);
        });
        workflows.set_changed_window(Some(Rc::clone(&changed)));
        workflows.set_ready(true);
        // The two things that `registerWorkflowEngine` does for a core without its engine too.
        let databases = Arc::clone(&shared.projects.databases);
        desk.home_links.set_remover(move |task| {
            let Some(home) = &task.workflow_project_id else {
                return Ok(());
            };
            if let Some(database) = databases.existing_project(home)? {
                TaskLinkRepository::new(&database, &SystemStamps).delete_for_task(&task.id)?;
            }
            Ok(())
        });
        // The workflows have the bus, so it does not keep them.
        let told = Rc::downgrade(&workflows);
        shared.board.listen(move |project_id, change| {
            if let Some(workflows) = told.upgrade() {
                workflows.board_changed(project_id, change.change == BoardChange::TaskDeleted);
            }
        });
        *shared.workflows.0.borrow_mut() = Rc::downgrade(&workflows);
        Self {
            messages: Rc::new(WorkflowMessages {
                workflows: Rc::new(Rc::clone(&workflows)),
            }),
            running: from.agents.as_ref().map(|agents| RunningWorkflows {
                workflows: Rc::clone(&workflows),
                manager: Rc::clone(&agents.live.side.manager),
                changed,
                heard: Rc::default(),
            }),
            workflows,
            after,
        }
    }
}

/// `workflowEngineReporter`
struct EngineReports {
    reports: Rc<ChokepointReports>,
    launches: Rc<dyn LaunchReports>,
}

impl Reports for EngineReports {
    fn report(&self, error: &WorkflowError, stage: &'static str) {
        self.reports
            .report("workflow_engine", error, &[("stage", stage)], &[]);
    }

    fn is_expected(&self, error: &WorkflowError) -> bool {
        is_expected_failure(&caught(error), false)
    }

    fn report_preflight_failure(&self, error: &WorkflowError) {
        self.launches.preflight(PreflightFailure {
            cause: "workflow_agent",
            error,
            agent: None,
            start_path: LaunchStartPath::Workflow,
            already_counted: false,
        });
    }
}

/// Who hears what a workflow did: the windows, the desktop, the phones, whoever follows the boards, and the count of
/// what is used.
struct NoticesToWindows {
    usage: Arc<UsageAnalytics>,
    pushes: Pushes,
    board: BoardBus,
    announcer: TaskWriteAnnouncer,
    notifier: NotifierLater,
    phones: PhonesLater,
    stopped: StoppedMarks,
}

impl NoticesToWindows {
    fn new(desk: &Desk, shared: &Shared, usage: &Arc<UsageAnalytics>) -> Self {
        Self {
            usage: Arc::clone(usage),
            pushes: desk.pushes.clone(),
            board: shared.board.clone(),
            announcer: shared.announcer(),
            notifier: shared.notifier.clone(),
            phones: shared.phones.clone(),
            stopped: StoppedMarks {
                databases: Rc::new(shared.projects.clone()),
                stamps: Rc::new(SystemStamps),
                tasks: Rc::clone(&shared.agents.stopped),
            },
        }
    }
}

impl Notices for NoticesToWindows {
    fn workflow_started(&self) {
        self.usage.track_feature_used(AnalyticsFeature::Workflow);
    }

    fn board_changed(&self, project_id: &str) -> Result<()> {
        let change = TaskBoardChange {
            change: BoardChange::TaskUpdated,
            ids: Vec::new(),
        };
        self.board
            .board_changed(project_id, &change)
            .map_err(WorkflowError::App)
    }

    fn task_moved_by_automation(&self, project_id: &str) {
        self.pushes
            .send_on(ipc::TASK_MOVED_BY_AUTOMATION, &[json!(project_id)]);
    }

    fn workflow_completed(&self, event: &WorkflowCompletedEvent) {
        self.pushes
            .send_on(ipc::WORKFLOW_COMPLETED, &[json!(event)]);
        self.phones.workflow_completed(event);
    }

    fn stopped_mark_changed(&self, project_id: &str, task_id: &str) {
        self.stopped.refresh(project_id, task_id);
    }

    fn workflow_stalled(&self, event: &WorkflowStalledEvent) {
        self.pushes.send_on(ipc::WORKFLOW_STALLED, &[json!(event)]);
    }

    fn task_on_desktop(&self, notice: &TaskNotice) -> Result<()> {
        self.notifier.notify(notice).map_err(WorkflowError::App)
    }

    fn task_on_phones(&self, notice: &PhoneTaskNotice) -> Result<()> {
        self.phones.workflow_task(notice);
        Ok(())
    }

    fn tasks_deleted(&self, project_id: &str, task_ids: &[String]) {
        let change = TaskBoardChange {
            change: BoardChange::TaskDeleted,
            ids: task_ids.to_vec(),
        };
        self.announcer.board_change(Some(project_id), &change);
    }

    fn workflow_reopened(&self, event: &WorkflowReopenNoticeEvent) {
        self.pushes
            .send_on(ipc::WORKFLOW_REOPEN_NOTICE, &[json!(event)]);
    }
}

/// `agentRegistry`, as far as a plan needs it.
struct KnownAgents {
    registry: Arc<AgentRegistry>,
    list: AgentList,
}

impl Agents for KnownAgents {
    fn target(&self, choice: AgentChoice<'_>) -> String {
        let resolution = resolve_target_agent(&AgentResolutionInput {
            task_agent_override: choice.task_override,
            column_agent: choice.column,
            task_agent: choice.task,
            project_default_agent: choice.project_default,
        });
        resolution.agent
    }

    fn plans(&self, agent: &str) -> Option<WorkflowStepPlan> {
        let adapter = self.registry.get(agent)?;
        Some(WorkflowStepPlan {
            can_approve: adapter.has(Feature::SupportsPlanAutoApproval),
            agent_name: adapter.facts().display_name.to_owned(),
        })
    }
}

impl PlannedAgents for KnownAgents {
    fn is_registered(&self, agent: &str) -> bool {
        self.registry.has(agent)
    }

    fn names(&self) -> Vec<String> {
        let names = self.registry.list();
        names.into_iter().map(str::to_owned).collect()
    }

    fn rejection<'a>(
        &'a self,
        overrides: PlannedOverrides<'a>,
    ) -> LocalBoxFuture<'a, Option<String>> {
        let config = AgentValidationConfig {
            cli_path_overrides: overrides.cli_paths.clone(),
            discovered_models_by_agent: overrides.discovered_models.clone(),
        };
        let overrides = SpawnOverrides {
            agent: overrides.agent,
            model: overrides.model,
            effort: overrides.effort,
            task_agent: None,
            column_agent: overrides.column_agent,
            project_agent: overrides.project_agent,
        };
        Box::pin(async move { validate_spawn_overrides(&overrides, &config, &self.list).await })
    }
}

/// What other crates decide from what they are given.
struct Rules {
    profiles: Rc<ProfilesOfBoardFiles>,
    started: Instant,
}

impl BoardProfiles for Rules {
    fn list(&self, project_path: &str) -> Result<Vec<BoardProfile>> {
        let listed = BoardProfileList::list(&*self.profiles, Some(project_path));
        listed.map_err(WorkflowError::App)
    }

    fn task_profile(
        &self,
        task_id: &str,
        profile_id: Option<&str>,
        project_path: Option<&str>,
    ) -> Option<BoardProfile> {
        load_task_profile(&*self.profiles, task_id, profile_id, project_path)
    }

    fn with_profile(
        &self,
        column: &Swimlane,
        profile: Option<&BoardProfile>,
        columns: &[Swimlane],
    ) -> Swimlane {
        let applied = apply_profile_to_lane(Some(column), profile, Some(columns));
        applied.map_or_else(|| column.clone(), std::borrow::Cow::into_owned)
    }

    fn is_isolated(&self, column: &Swimlane) -> bool {
        resolve_session_target(Some(column)) == OrUnknown::Known(SessionTarget::Isolated)
    }
}

impl Selectors for Rules {
    fn task(&self, tasks: &TaskRepository<'_>, selector: &str) -> Result<Option<Task>> {
        Ok(resolve_task(tasks, selector)?)
    }

    fn profile<'a>(
        &self,
        profiles: &'a [BoardProfile],
        selector: &str,
    ) -> Option<&'a BoardProfile> {
        find_profile(profiles, selector)
    }
}

impl EngineCore for Rules {
    fn would_create_cycle(
        &self,
        links: &[(&str, &str)],
        blocker_id: &str,
        blocked_id: &str,
    ) -> bool {
        would_create_cycle(links.iter().copied(), blocker_id, blocked_id)
    }

    fn plan_pass(
        &self,
        input: PassInput<'_>,
        room: &mut ColumnRoom<'_>,
    ) -> Result<Vec<CoreIntent>> {
        plan_pass(input, room)
    }
}

impl ColumnLimits for Rules {
    fn room(
        &self,
        column: &Swimlane,
        capped: &[CappedColumnTask],
        claimed: &HashSet<String>,
    ) -> f64 {
        column_room(&column.id, column.max_agents, capped, claimed)
    }
}

impl EventLoop for Rules {
    fn next_turn(&self) -> LocalBoxFuture<'static, ()> {
        Box::pin(tokio::task::yield_now())
    }

    fn precise_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1e3
    }
}

#[cfg(test)]
pub mod tests {
    use std::cell::Cell;
    use std::sync::Mutex;

    use indexmap::IndexMap;
    use kangentic_activity_tracking::{SystemClock, Timers};
    use kangentic_analytics::analytics::caught::Caught;
    use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
    use kangentic_analytics::analytics::umami::UmamiProps;
    use kangentic_analytics::analytics::usage::UsageEvents;
    use kangentic_automations::app::{StoppedTasks, TaskStop};
    use kangentic_db_repositories::{AutomationRunRepository, WorkflowTask};
    use kangentic_run_guard::RunGuard;
    use kangentic_workflows::app::Databases as _;
    use tokio::runtime::Handle;
    use tokio::task::LocalSet;

    use super::*;
    use crate::agent::agent_parts::AgentParts;
    use crate::artifacts::design_app::gone::gone;
    use crate::git::NoUsage;
    use crate::shared::Facts;
    use crate::tests::pushes_heard::heard;
    use kangentic_agent_no_agents::no_agents::NoAgents;
    use kangentic_window::desktop::PageNumbers;

    /// Keeps what is counted, which the core itself drops.
    #[derive(Default)]
    struct Counted(Mutex<Vec<String>>);

    impl UsageEvents for Counted {
        fn track_event(&self, name: &str, props: Option<UmamiProps>) {
            let line = format!("{name} {}", json!(props));
            self.0.lock().unwrap().push(line);
        }

        fn client_id(&self) -> Option<String> {
            None
        }
    }

    fn counting(counted: &Arc<Counted>) -> Arc<UsageAnalytics> {
        Arc::new(UsageAnalytics::new(
            counted.clone(),
            Arc::new(kangentic_analytics::outside::SystemClock),
            Arc::new(kangentic_analytics::outside::SystemFiles),
            Box::new(NoUsage),
        ))
    }

    #[derive(Default)]
    struct Marks(RefCell<Vec<(String, Option<TaskStop>)>>);

    impl StoppedTasks for Marks {
        fn set_stopped(&self, task_id: &str, stop: Option<TaskStop>) {
            self.0.borrow_mut().push((task_id.to_owned(), stop));
        }
    }

    #[tokio::test]
    async fn a_task_of_a_workflow_that_stalls_is_marked_as_stopped() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let timers = Rc::new(Timers::new(Rc::new(SystemClock::default())));
        let desk = LocalSet::new()
            .run_until(async { Desk::new(&guard, Handle::current(), timers) })
            .await
            .unwrap();
        let marks = Rc::new(Marks::default());
        let mut parts = AgentParts::none(NoAgents);
        parts.stopped = marks.clone();
        let project = desk.first_project().unwrap().unwrap().id;
        let (shared, notices) = LocalSet::new()
            .run_until(async {
                let shared = Shared::new(&desk, PageNumbers::default(), parts);
                let notices = NoticesToWindows::new(&desk, &shared, &counting(&Arc::default()));
                (shared, notices)
            })
            .await;
        let database = shared.projects.get(&project).unwrap();
        let column: String = database
            .query_row(
                "SELECT id FROM swimlanes WHERE name = 'Executing'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let input = json!({ "title": "Paint it", "description": "", "swimlane_id": column });
        let input = serde_json::from_value(input).unwrap();
        let task = TaskRepository::new(&database, &SystemStamps)
            .create(input)
            .unwrap();
        database
            .execute(
                "UPDATE tasks SET workflow_id = 'workflow' WHERE id = ?1",
                [&task.id],
            )
            .unwrap();
        let place = WorkflowTask {
            workflow_id: "workflow",
            task_id: &task.id,
            swimlane_id: &column,
        };
        let runs = AutomationRunRepository::new(&database, &SystemStamps);
        runs.record_workflow_stall(place, "It did not answer.", 4.into())
            .unwrap();

        notices.stopped_mark_changed(&project, &task.id);
        assert_eq!(*marks.0.borrow(), [(task.id, Some(TaskStop::Turn))]);
    }

    #[tokio::test]
    async fn the_windows_and_the_board_hear_what_a_workflow_did() {
        let gone = gone().await;
        let counted = Arc::<Counted>::default();
        let notices = NoticesToWindows::new(&gone.desk, &gone.shared, &counting(&counted));
        notices.workflow_started();
        let used = r#"feature_used {"feature":"workflow"}"#;
        assert_eq!(*counted.0.lock().unwrap(), [used]);
        let completed = json!({
            "workflowId": "w", "title": "Paint", "taskCount": 2, "projectId": "p",
        });
        let stalled = json!({
            "workflowId": "w", "projectId": "p", "taskId": "t", "taskTitle": "Paint it",
            "reason": "It did not answer.",
        });
        let reopened = json!({
            "projectId": "p", "workflowId": "w", "kind": "paused", "taskDisplayIds": [15],
        });
        let tell = || {
            notices.workflow_completed(&serde_json::from_value(completed.clone()).unwrap());
            notices.workflow_stalled(&serde_json::from_value(stalled.clone()).unwrap());
            notices.workflow_reopened(&serde_json::from_value(reopened.clone()).unwrap());
            notices.task_moved_by_automation("p");
        };
        let expected = [
            ("workflow:completed", json!({ "event": completed })),
            ("workflow:stalled", json!({ "event": stalled })),
            ("workflow:reopenNotice", json!({ "event": reopened })),
            ("task:movedByAutomation", json!({ "projectId": "p" })),
        ];
        let expected = expected.map(|(channel, params)| (channel.to_owned(), params));
        assert_eq!(heard(&gone.desk.pushes, 4, tell).await, expected);

        let heard = Rc::new(RefCell::new(Vec::new()));
        let hears = Rc::clone(&heard);
        gone.shared.board.listen(move |project, change| {
            hears
                .borrow_mut()
                .push(format!("{project} {:?} {:?}", change.change, change.ids));
        });
        notices.tasks_deleted("p", &["a".to_owned(), "b".to_owned()]);
        notices.board_changed("q").unwrap();
        let expected = [r#"p TaskDeleted ["a", "b"]"#, "q TaskUpdated []"];
        assert_eq!(*heard.borrow(), expected);
    }

    /// Writes down each start that failed before it had a terminal.
    #[derive(Default)]
    pub struct Launches(pub RefCell<Vec<String>>);

    impl LaunchReports for Launches {
        fn preflight(&self, failure: PreflightFailure<'_>) {
            let start = failure.start_path.as_str();
            self.0.borrow_mut().push(format!(
                "{} {} {:?} {start} {}",
                failure.cause, failure.error, failure.agent, failure.already_counted
            ));
        }
    }

    /// A refusal is told to the user. Reported as a defect, it would hide the real ones.
    // runs-here: it makes the parts that know the agents, and starts none of them.
    #[tokio::test]
    async fn a_refusal_of_the_engine_is_expected_and_a_failed_start_is_reported_as_a_workflows() {
        let gone = gone().await;
        let launches = Rc::new(Launches::default());
        let reports = EngineReports {
            reports: Rc::clone(&gone.shared.reports),
            launches: launches.clone(),
        };
        let text = || "It is full.".to_owned();
        assert!(reports.is_expected(&WorkflowError::Refused(text())));
        assert!(reports.is_expected(&WorkflowError::Request(text())));
        assert!(!reports.is_expected(&WorkflowError::App(text().into())));

        reports.report_preflight_failure(&WorkflowError::Refused(text()));
        let expected = ["workflow_agent It is full. None workflow false"];
        assert_eq!(*launches.0.borrow(), expected);
    }

    // runs-here: it makes the parts that know the agents, and starts none of them.
    #[tokio::test]
    async fn a_plan_may_name_only_an_agent_that_the_app_knows() {
        let gone = gone().await;
        let known = KnownAgents {
            registry: gone.known.registry,
            list: gone.known.list,
        };
        let names = known.names();
        assert!(!names.is_empty());
        assert!(names.iter().all(|name| known.is_registered(name)));
        assert!(!known.is_registered("nobody"));

        let (cli_paths, discovered_models) = (IndexMap::new(), IndexMap::new());
        let planned = |agent| PlannedOverrides {
            agent: Some(agent),
            model: None,
            effort: None,
            column_agent: None,
            project_agent: None,
            cli_paths: &cli_paths,
            discovered_models: &discovered_models,
        };
        assert_eq!(known.rejection(planned(names[0].as_str())).await, None);
        let expected = format!(
            "agentOverride \"nobody\" is not a registered agent. Valid values: {}. \
            Retrying this call unchanged will fail identically.",
            names.join(", ")
        );
        assert_eq!(known.rejection(planned("nobody")).await, Some(expected));
    }

    #[derive(Default)]
    struct Kept(Mutex<Vec<String>>);

    impl ErrorReports for Kept {
        fn report_handled_error(&self, _: &Caught, details: ReportDetails) -> bool {
            let words = ["source", "stage"].map(|name| details.tags[name].clone());
            self.0.lock().unwrap().push(words.join(" "));
            true
        }

        fn is_shutting_down(&self) -> bool {
            false
        }
    }

    #[test]
    fn a_failure_of_the_engine_is_reported_with_the_step_it_failed_in() {
        let kept = Arc::new(Kept::default());
        let reports = EngineReports {
            reports: Rc::new(ChokepointReports::new(kept.clone(), Rc::new(Facts))),
            launches: Rc::new(Launches::default()),
        };
        for stage in ["pass", "settle"] {
            reports.report(&WorkflowError::App("no room".into()), stage);
        }
        let expected = ["workflow_engine pass", "workflow_engine settle"];
        assert_eq!(*kept.0.lock().unwrap(), expected);
    }

    /// A pass over a long board would hold every message until its end.
    // runs-here: it makes the parts that know the agents, and starts none of them.
    #[tokio::test]
    async fn the_engine_lets_other_work_run_between_two_turns() {
        let gone = gone().await;
        let board_files = Rc::new(gone.desk.board_files.clone());
        let rules = Rules {
            profiles: Rc::new(ProfilesOfBoardFiles(board_files)),
            started: Instant::now(),
        };
        let others_ran = async {
            let ran = Rc::new(Cell::new(false));
            let runs = Rc::clone(&ran);
            tokio::task::spawn_local(async move { runs.set(true) });
            rules.next_turn().await;
            ran.get()
        };
        assert!(LocalSet::new().run_until(others_ran).await);
    }
}
