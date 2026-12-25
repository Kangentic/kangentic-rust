//! The linked tasks: their plans, their links and what the Workflows page asks about them.
//!
//! What a workflow asks of a running agent is in `no_workflow_agents.rs`. So a plan can be made and changed here, and
//! nothing starts it: the messages that do, and the engine, come with the agents.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Instant;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_core::adapter::Feature;
use kangentic_agent_core::agent_list::AgentList;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_agent_launch::plan_approval::AgentChoice;
use kangentic_analytics_push::analytics::handled_report::is_expected_failure;
use kangentic_app_messages::board::ProfilesOfBoardFiles;
use kangentic_app_messages::register_all::messages::caught;
use kangentic_app_messages_sessions::workflows::WorkflowMessages;
use kangentic_app_services::app::Failure;
use kangentic_app_services::idle_pause_lift::WorkflowHolds;
use kangentic_app_services::task_delete::{TaskDeletion, WorkflowNews};
use kangentic_app_services::task_profile::{BoardProfileList, load_task_profile};
use kangentic_app_services::task_write_announce::{BoardEvents as _, TaskBoardChange, TaskWriteAnnouncer};
use kangentic_automations::ChokepointReports;
use kangentic_automations::app::Reports as _;
use kangentic_automations::workflows::RowRules;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{CappedColumnTask, TaskLinkRepository, TaskRepository};
use kangentic_mobile_protocol::events::event::BoardChange;
use kangentic_remote_hosts::workflow_engine_core::would_create_cycle;
use kangentic_shared_types::{
    BoardProfile, OrUnknown, SessionTarget, Swimlane, Task, WorkflowCompletedEvent,
    WorkflowReopenNoticeEvent, WorkflowStalledEvent, WorkflowStepPlan, ipc,
};
use kangentic_tool_commands::{find_profile, resolve_task};
use kangentic_tool_server::project_resolver::AgentValidationConfig;
use kangentic_tool_server::spawn_override_validation::{SpawnOverrides, validate_spawn_overrides};
use kangentic_transitions::agent_resolver::{AgentResolutionInput, resolve_target_agent};
use kangentic_transitions::column_capacity::column_room;
use kangentic_transitions::column_strategy::apply_profile_to_lane;
use kangentic_transitions::session_isolation::resolve_session_target;
use kangentic_workflow_core::app::{Agents, App, BoardProfiles, Notices, Reports};
use kangentic_workflow_core::engine_app::{
    ColumnLimits, ColumnRoom, CoreIntent, EngineCore, EventLoop, PassInput,
};
use kangentic_workflow_core::service_app::{PlannedAgents, PlannedOverrides, Selectors};
use kangentic_workflow_core::turn_app::{PhoneTaskNotice, TaskNotice};
use kangentic_workflow_core::{WorkflowError, Workflows};
use serde_json::json;

use super::agents::AgentSide;
use super::board::BoardSide;
use super::desk::Desk;
use super::git::GitSide;
use super::no_agents::NO_SESSION;
use super::no_workflow_agents::{NoTurns, NoWorkflowAgents};
use super::outside::Log;
use super::pushes::Pushes;
use super::shared::{BoardBus, OnTheDesk, Shared};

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
    fn is_workflow_paused(&self, task: &Task, project_id: &str) -> std::result::Result<bool, Failure> {
        self.made().map_or(Ok(false), |workflows| {
            WorkflowHolds::is_workflow_paused(&*workflows, task, project_id)
        })
    }

    fn is_under_recovery(&self, task_id: &str) -> bool {
        self.made()
            .is_some_and(|workflows| WorkflowHolds::is_under_recovery(&*workflows, task_id))
    }
}

impl kangentic_app_messages::backlog::outside::WorkflowOfTask for WorkflowsLater {
    fn title(&self, task: &Task, project_id: &str) -> Option<String> {
        self.made()?.title(task, project_id)
    }
}

/// The workflows of every project, made once for the whole app.
pub struct WorkflowSide {
    pub workflows: Rc<Workflows>,
    pub messages: Rc<WorkflowMessages>,
}

impl WorkflowSide {
    pub fn new(desk: &Desk, shared: &Shared, git: &GitSide, agents: &AgentSide, board: &BoardSide) -> Self {
        let turns = Rc::new(NoTurns);
        let starts = Rc::new(NoWorkflowAgents {
            reconcile: board.settings.reconcile.clone(),
            locks: shared.locks.clone(),
        });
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
            reports: Rc::new(EngineReports(Rc::clone(&shared.reports))),
            projects: Rc::new(shared.projects.clone()),
            databases: Rc::new(shared.projects.clone()),
            sessions: Rc::clone(&shared.agents.of_workflows),
            deliveries: turns.clone(),
            notices: Rc::new(NoticesToWindows {
                pushes: desk.pushes.clone(),
                board: shared.board.clone(),
                announcer: shared.announcer(),
            }),
            automation_rules: Rc::new(RowRules),
            board_profiles: rules.clone(),
            agents: known.clone(),
            platform: Platform::current(),
            background: Rc::new(OnTheDesk),
            settings: Rc::new(shared.settings.clone()),
            folders: Rc::new(SystemFiles),
            mcp_server: starts.clone(),
            adapters: starts.clone(),
            accounts: starts.clone(),
            hosts: starts.clone(),
            launch_rules: starts.clone(),
            spending: starts.clone(),
            messages: starts.clone(),
            judge: turns.clone(),
            moves: turns.clone(),
            branches: worktrees.clone(),
            replies: turns.clone(),
            nudges: turns,
            engine_core: rules.clone(),
            selectors: rules.clone(),
            planned_agents: known,
            task_agents: starts.clone(),
            task_removals: deletion,
            column_limits: rules.clone(),
            fetches: worktrees,
            task_starts: starts,
            event_loop: rules,
        });
        let pushes = desk.pushes.clone();
        workflows.set_changed_window(Some(Rc::new(move |event| {
            pushes.send_on(ipc::WORKFLOW_CHANGED, &[json!(event)]);
        })));
        workflows.set_ready(true);
        // The two things that `registerWorkflowEngine` does without its engine.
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
            workflows,
        }
    }
}

/// `workflowEngineReporter`
struct EngineReports(Rc<ChokepointReports>);

impl Reports for EngineReports {
    fn report(&self, error: &WorkflowError, stage: &'static str) {
        self.0.report("workflow_engine", error, &[("stage", stage)], &[]);
    }

    fn is_expected(&self, error: &WorkflowError) -> bool {
        is_expected_failure(&caught(error), false)
    }

    /// No agent starts, so none fails to.
    fn report_preflight_failure(&self, error: &WorkflowError) {
        tracing::error!("[workflow] {error}");
    }
}

/// Who hears what a workflow did: the windows, and whoever follows the boards. No phone is linked and the core shows
/// no notices of the system, which `join-all` connects.
struct NoticesToWindows {
    pushes: Pushes,
    board: BoardBus,
    announcer: TaskWriteAnnouncer,
}

impl Notices for NoticesToWindows {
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
        self.pushes.send_on(ipc::WORKFLOW_COMPLETED, &[json!(event)]);
    }

    fn stopped_mark_changed(&self, _project_id: &str, _task_id: &str) {}

    fn workflow_stalled(&self, event: &WorkflowStalledEvent) {
        self.pushes.send_on(ipc::WORKFLOW_STALLED, &[json!(event)]);
    }

    fn task_on_desktop(&self, _notice: &TaskNotice) -> Result<()> {
        Ok(())
    }

    fn task_on_phones(&self, _notice: &PhoneTaskNotice) -> Result<()> {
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
        self.pushes.send_on(ipc::WORKFLOW_REOPEN_NOTICE, &[json!(event)]);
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

    fn rejection<'a>(&'a self, overrides: PlannedOverrides<'a>) -> LocalBoxFuture<'a, Option<String>> {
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

    fn profile<'a>(&self, profiles: &'a [BoardProfile], selector: &str) -> Option<&'a BoardProfile> {
        find_profile(profiles, selector)
    }
}

impl EngineCore for Rules {
    fn would_create_cycle(&self, links: &[(&str, &str)], blocker_id: &str, blocked_id: &str) -> bool {
        would_create_cycle(links.iter().copied(), blocker_id, blocked_id)
    }

    /// The engine starts agents, so nothing runs it here.
    fn plan_pass(&self, _: PassInput<'_>, _: &mut ColumnRoom<'_>) -> Result<Vec<CoreIntent>> {
        Err(WorkflowError::App(NO_SESSION.into()))
    }
}

impl ColumnLimits for Rules {
    fn room(&self, column: &Swimlane, capped: &[CappedColumnTask], claimed: &HashSet<String>) -> f64 {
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
