//! Whose plan the app approves. The boards of a test are in memory.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use indexmap::IndexSet;
use kangentic_agent_launch::plan_approval::*;
use kangentic_shared_domain::project_boards::board_of_column;
use kangentic_shared_types::{
    BoardProfile, OrUnknown, PermissionMode, PlanApproval, Project, Swimlane, Task, Workflow,
    WorkflowDraft, WorkflowStepPlan,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::approval::effective_mode;
use crate::each_case;

#[derive(Deserialize)]
struct PlanInput {
    lanes: Vec<Swimlane>,
    task: Task,
    legacy: Option<StoredApproval>,
    project: Option<Project>,
    profiles: Vec<BoardProfile>,
}

/// A database that fails, or a mistake in the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Locked,
    Mistake,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{self:?}")
    }
}

/// Every project of a test, by id.
#[derive(Default)]
pub struct Boards {
    pub projects: HashMap<String, Project>,
    profiles: Vec<BoardProfile>,
    pub columns: Vec<Swimlane>,
    pub tasks: RefCell<Vec<(String, Task)>>,
    pub workflow: RefCell<Option<Workflow>>,
    /// Projects whose database does not open.
    pub unread: HashSet<&'static str>,
    /// Projects whose database is gone once the tasks were read.
    gone: HashSet<&'static str>,
    /// What a write to a task, a draft or a workflow fails with.
    failing_write: Cell<Option<(&'static str, Failure)>>,
    board_waits: HashSet<String>,
    global_mode: Option<StoredMode>,
    calls: RefCell<Vec<String>>,
}

impl Boards {
    fn note(&self, call: impl Into<String>) {
        self.calls.borrow_mut().push(call.into());
    }

    fn write(&self, what: &'static str) -> Result<(), Failure> {
        self.note(what);
        match self.failing_write.get() {
            Some((failing, failure)) if failing == what => Err(failure),
            _ => Ok(()),
        }
    }

    pub fn count(&self, call: &str) -> usize {
        self.calls
            .borrow()
            .iter()
            .filter(|made| *made == call)
            .count()
    }

    fn approvals(&self) -> Vec<Option<String>> {
        let tasks = self.tasks.borrow();
        let approval = |(_, task): &(String, Task)| {
            task.plan_approval
                .as_ref()
                .map(|set| set.as_str().to_owned())
        };
        tasks.iter().map(approval).collect()
    }

    fn legacy(&self) -> Option<String> {
        let workflow = self.workflow.borrow();
        let legacy = workflow.as_ref().unwrap().plan_approval.as_ref();
        legacy.map(|legacy| legacy.as_str().to_owned())
    }

    /// Adopts the approval of the workflow as it is stored.
    fn adopt(&self) -> Result<Workflow, Failure> {
        let workflow = self.workflow.borrow().clone().unwrap();
        adopt_legacy_plan_approval(self, "home", workflow)
    }
}

impl PlanBoards for Boards {
    fn project(&self, project_id: &str) -> Option<Project> {
        self.projects.get(project_id).cloned()
    }

    /// `loadTaskProfile`, which another crate ports.
    fn task_profile(
        &self,
        _task_id: &str,
        profile_id: Option<&str>,
        _project_path: Option<&str>,
    ) -> Option<BoardProfile> {
        let profile_id = profile_id?;
        self.profiles
            .iter()
            .find(|profile| profile.id == profile_id)
            .cloned()
    }

    /// `applyProfileToLane`, which another crate ports.
    fn with_profile(
        &self,
        column: &Swimlane,
        profile: Option<&BoardProfile>,
        columns: &[Swimlane],
    ) -> Swimlane {
        let mut column = column.clone();
        let Some(entry) = profile.and_then(|profile| profile.columns.get(&column.id)) else {
            return column;
        };
        if let Some(mode) = &entry.permission_mode {
            column.permission_mode.clone_from(mode);
        }
        if let Some(agent) = &entry.agent_override {
            column.agent_override.clone_from(agent);
        }
        if let Some(name) = &entry.plan_exit_target {
            let target = columns.iter().find(|column| column.name == *name);
            column.plan_exit_target_id = target.map(|target| target.id.clone());
        }
        column
    }

    /// `resolveTargetAgent`, which another crate ports.
    fn target_agent(&self, choice: AgentChoice<'_>) -> String {
        let set = choice
            .task_override
            .or(choice.column)
            .or(choice.project_default);
        set.unwrap_or("claude").to_owned()
    }

    fn agent_plans(&self, agent: &str) -> Option<WorkflowStepPlan> {
        let (can_approve, agent_name) = match agent {
            "planner" => (true, "Planner"),
            "writer" => (false, "Writer"),
            _ => return None,
        };
        Some(WorkflowStepPlan {
            can_approve,
            agent_name: agent_name.to_owned(),
        })
    }
}

impl WorkflowStore for Boards {
    type Failure = Failure;

    fn is_database_failure(failure: &Failure) -> bool {
        *failure == Failure::Locked
    }

    fn has_database(&self, project_id: &str) -> Result<bool, Failure> {
        if self.unread.contains(project_id) {
            return Err(Failure::Locked);
        }
        Ok(!self.gone.contains(project_id))
    }

    fn columns(&self, _project_id: &str) -> Vec<Swimlane> {
        self.columns.clone()
    }

    fn workflow(
        &self,
        _home_project_id: &str,
        _workflow_id: &str,
    ) -> Result<Option<Workflow>, Failure> {
        Ok(self.workflow.borrow().clone())
    }

    fn workflow_tasks(
        &self,
        _home_project_id: &str,
        _workflow_id: &str,
    ) -> Result<WorkflowTasks, Failure> {
        self.note("tasks");
        let is_read = |project_id: &String| !self.unread.contains(project_id.as_str());
        let tasks = self.tasks.borrow().clone();
        let is_partial = !tasks.iter().all(|(project_id, _)| is_read(project_id));
        Ok(WorkflowTasks { tasks, is_partial })
    }

    fn write_adopted_draft(
        &self,
        _home_project_id: &str,
        _workflow_id: &str,
        draft: &WorkflowDraft,
    ) -> Result<bool, Failure> {
        self.write("draft")?;
        let mut workflow = self.workflow.borrow_mut();
        let workflow = workflow.as_mut().unwrap();
        let is_draft = workflow.state.as_str() == "draft";
        if is_draft {
            workflow.draft = Some(draft.clone());
        }
        Ok(is_draft)
    }

    fn clear_legacy_plan_approval(
        &self,
        _home_project_id: &str,
        _workflow_id: &str,
    ) -> Result<(), Failure> {
        self.write("clear")?;
        self.workflow.borrow_mut().as_mut().unwrap().plan_approval = None;
        Ok(())
    }

    fn set_task_plan_approval(
        &self,
        project_id: &str,
        task_id: &str,
        approval: &StoredApproval,
    ) -> Result<(), Failure> {
        self.write("task")?;
        for (board, task) in self.tasks.borrow_mut().iter_mut() {
            if board == project_id && task.id == task_id {
                task.plan_approval = Some(approval.clone());
            }
        }
        Ok(())
    }

    fn report_adoption(&self, failure: &Failure) {
        self.note(format!("report {failure}"));
    }
}

impl DecisionHost for Boards {
    fn task(&self, project_id: &str, task_id: &str) -> Result<Option<Task>, Failure> {
        if self.unread.contains(project_id) {
            return Err(Failure::Locked);
        }
        let tasks = self.tasks.borrow();
        let found = tasks
            .iter()
            .find(|(board, task)| board == project_id && task.id == task_id);
        Ok(found.map(|(_, task)| task.clone()))
    }

    fn project_columns(&self, _project_id: &str) -> Result<Vec<Swimlane>, Failure> {
        self.note("columns");
        Ok(self.columns.clone())
    }

    fn workflow_of_task(
        &self,
        task: &Task,
        _project_id: &str,
    ) -> Result<Option<Workflow>, Failure> {
        let workflow = self.workflow.borrow().clone();
        Ok(workflow.filter(|workflow| task.workflow_id.as_deref() == Some(&workflow.id)))
    }

    fn board_waits(
        &self,
        _project_id: &str,
        columns: &[Swimlane],
        _task: &Task,
    ) -> Result<HashSet<String>, Failure> {
        let ids: Vec<&str> = columns.iter().map(|column| column.id.as_str()).collect();
        self.note(format!("waits on {}", ids.join(", ")));
        Ok(self.board_waits.clone())
    }

    fn plan_exit_target(
        &self,
        task: &Task,
        columns: &[Swimlane],
        _path: Option<&str>,
    ) -> Option<Swimlane> {
        let columns = &*board_of_column(columns, Some(&task.swimlane_id));
        let by_id = |id: &str| columns.iter().find(|column| column.id == id);
        let profile = self.task_profile(&task.id, task.profile_id.as_deref(), None);
        let column = self.with_profile(by_id(&task.swimlane_id)?, profile.as_ref(), columns);
        by_id(column.plan_exit_target_id.as_deref()?).cloned()
    }

    fn global_permission_mode(&self, project_path: Option<&str>) -> StoredMode {
        self.note(format!("mode of {project_path:?}"));
        self.global_mode.clone().unwrap()
    }

    fn effective_mode(&self) -> ResolveEffectiveMode {
        effective_mode
    }
}

fn sorted(ids: HashSet<String>) -> Vec<String> {
    let mut ids: Vec<String> = ids.into_iter().collect();
    ids.sort();
    ids
}

/// A recorded read, with the ids of the plan columns in the order the port gives them.
fn plan_read(
    approval: &Option<kangentic_shared_types::TaskPlanApproval>,
    read: &TaskPlanRead,
    ids: HashSet<String>,
) -> Value {
    let ids = sorted(ids);
    let mut in_board_order: Vec<&String> = read.plan_steps.keys().collect();
    in_board_order.sort();
    assert!(in_board_order.into_iter().eq(&ids));
    let steps: Vec<_> = read.plan_steps.iter().collect();
    let ids: Vec<_> = read.plan_steps.keys().collect();
    json!([approval, read.plan_approval, steps, ids])
}

#[test]
fn reads_the_plan_approval_of_a_task() {
    each_case("read-task-plans", |case| {
        let input: PlanInput = case.argument(0);
        let boards = Boards {
            projects: input
                .project
                .into_iter()
                .map(|project| ("home".to_owned(), project))
                .collect(),
            profiles: input.profiles,
            ..Boards::default()
        };
        let (task, columns, legacy) = (&input.task, &input.lanes, input.legacy.as_ref());
        let planned = PlannedTask {
            key: "api",
            project_id: None,
            route: task.into(),
            profile_id: task.profile_id.as_deref(),
            agent_override: task.agent_override.as_deref(),
            plan_approval: task.plan_approval.as_ref(),
        };
        let elsewhere = PlannedTask {
            project_id: Some("gone"),
            ..planned.clone()
        };
        case.assert_returns(&json!({
            "started": plan_read(
                &read_task_plan_approval(&boards, "home", task, legacy, columns),
                &read_task_plan(&boards, "home", task, legacy, columns),
                read_task_plan_step_ids(&boards, "home", task, columns),
            ),
            "planned": plan_read(
                &read_planned_task_plan_approval(&boards, "home", &planned, legacy, columns),
                &read_planned_task_plan(&boards, "home", &planned, legacy, columns),
                read_planned_plan_step_ids(&boards, "home", &planned, columns),
            ),
            "elsewhere": read_planned_task_plan_approval(&boards, "home", &elsewhere, legacy, columns),
        }));
    });
}

/// The first recorded board: To Do, an Automatic plan column, work, review and Done.
fn recorded() -> PlanInput {
    let cases = kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "read-task-plans");
    cases[0].argument(0)
}

pub fn workflow(state: &str, legacy: Option<&str>, draft: Value) -> Workflow {
    serde_json::from_value(json!({
        "id": "w1", "title": "Two boards", "brief": null, "source_task_id": null, "state": state, "draft": draft,
        "color_slot": 1, "revision": 1, "created_at": "2026-08-01T00:00:00.000Z", "started_at": null,
        "finished_at": null, "paused_at": null, "reopened_tasks": null, "agent_name": null, "agent_session_id": null,
        "agent_cwd": null, "agent_cli_target": null, "agent_read_project_ids": [], "plan_approval": legacy,
    }))
    .unwrap()
}

/// A workflow with two tasks on one board and one on another, which had one approval for all of them.
fn started_across_boards(legacy: &str) -> Boards {
    let input = recorded();
    let task = |id: &str| Task {
        id: id.to_owned(),
        workflow_id: Some("w1".to_owned()),
        ..input.task.clone()
    };
    let projects = input
        .project
        .into_iter()
        .map(|project| ("home".to_owned(), project));
    Boards {
        projects: projects.collect(),
        columns: input.lanes,
        tasks: RefCell::new(vec![
            ("home".to_owned(), task("api")),
            ("home".to_owned(), task("ui")),
            ("mobile".to_owned(), task("phone")),
        ]),
        workflow: RefCell::new(Some(workflow("running", Some(legacy), Value::Null))),
        ..Boards::default()
    }
}

fn all(value: &str) -> Vec<Option<String>> {
    vec![Some(value.to_owned()); 3]
}

/// The cases of the original's `plan-approval-legacy-adoption.test.ts`.
#[test]
fn moves_the_approval_of_a_workflow_onto_its_tasks() {
    let boards = started_across_boards("automatic");
    let adopted = boards.adopt().unwrap();
    assert_eq!(adopted.plan_approval, None);
    assert_eq!(boards.approvals(), all("automatic"));
    assert_eq!(boards.count("tasks"), 1);
    assert_eq!(boards.adopt().unwrap(), adopted);
    assert_eq!(boards.count("tasks"), 1);

    let boards = started_across_boards("automatic");
    boards.tasks.borrow_mut()[0].1.swimlane_id = "done".to_owned();
    boards.tasks.borrow_mut()[1].1.plan_approval = Some(PlanApproval::Manual.into());
    boards.adopt().unwrap();
    let approvals = [None, Some("manual"), Some("automatic")];
    assert_eq!(
        boards.approvals(),
        approvals.map(|set| set.map(str::to_owned))
    );
}

fn draft_task(key: &str, plan_approval: Option<&str>) -> Value {
    json!({
        "key": key, "title": key, "description": "", "project_id": null, "existing_task_id": null,
        "route_start_swimlane_id": null, "route_last_swimlane_id": null, "skipped_swimlane_ids": [],
        "wait_swimlane_ids": [], "labels": [], "priority": 0, "canvas_x": null, "canvas_y": null,
        "plan_approval": plan_approval, "base_branch": null, "use_worktree": null, "run_mode": "column_settings",
        "profile_id": null, "agent_override": null, "model_override": null, "effort_override": null,
        "permission_mode": null,
    })
}

#[test]
fn moves_the_approval_of_a_planned_workflow_onto_its_plan() {
    let draft = json!({ "tasks": [draft_task("api", Some("automatic")), draft_task("ui", None)], "links": [] });
    let boards = Boards {
        workflow: RefCell::new(Some(workflow("draft", Some("manual"), draft))),
        ..Boards::default()
    };
    let adopted = boards.adopt().unwrap();
    let approvals: Vec<_> = adopted
        .draft
        .unwrap()
        .tasks
        .into_iter()
        .map(|task| task.plan_approval.unwrap().as_str().to_owned())
        .collect();
    assert_eq!(approvals, ["automatic", "manual"]);
    assert_eq!(boards.legacy(), None);
    assert_eq!(*boards.calls.borrow(), ["draft", "clear"]);
}

#[test]
fn keeps_the_approval_of_a_workflow_until_every_task_has_it() {
    let locked = Boards {
        unread: HashSet::from(["mobile"]),
        ..started_across_boards("automatic")
    };
    locked.adopt().unwrap();
    assert_eq!(locked.legacy().as_deref(), Some("automatic"));
    assert_eq!(locked.approvals(), [None, None, None]);

    let gone = Boards {
        gone: HashSet::from(["mobile"]),
        ..started_across_boards("automatic")
    };
    gone.adopt().unwrap();
    assert_eq!(gone.legacy().as_deref(), Some("automatic"));
    assert_eq!(gone.approvals()[2], None);

    let no_home = Boards {
        gone: HashSet::from(["home"]),
        ..started_across_boards("automatic")
    };
    no_home.adopt().unwrap();
    assert!(no_home.calls.borrow().is_empty());

    // A caller that still has the row from before Start.
    let started = started_across_boards("manual");
    let stale = workflow("draft", Some("manual"), Value::Null);
    adopt_legacy_plan_approval(&started, "home", stale).unwrap();
    assert_eq!(started.legacy().as_deref(), Some("manual"));
}

#[test]
fn tries_again_after_a_write_that_fails() {
    for what in ["task", "clear"] {
        let boards = started_across_boards("automatic");
        boards.failing_write.set(Some((what, Failure::Locked)));
        let kept = boards.adopt().unwrap();
        assert_eq!(kept.plan_approval, Some(PlanApproval::Automatic.into()));
        assert_eq!(boards.count("report Locked"), 1);
        boards.failing_write.set(None);
        boards.adopt().unwrap();
        assert_eq!(boards.legacy(), None);
        assert_eq!(boards.approvals(), all("automatic"));
    }
    let boards = started_across_boards("automatic");
    boards.failing_write.set(Some(("task", Failure::Mistake)));
    assert_eq!(boards.adopt(), Err(Failure::Mistake));
    assert_eq!(boards.count("report Mistake"), 0);
    let locked = Boards {
        unread: HashSet::from(["home"]),
        ..started_across_boards("automatic")
    };
    assert_eq!(locked.adopt(), Err(Failure::Locked));
}

/// A board with one task in its plan column, which goes on to `work`.
pub fn planning() -> Boards {
    let mut boards = started_across_boards("automatic");
    boards.workflow = RefCell::default();
    boards.columns[1].plan_exit_target_id = Some("work".to_owned());
    boards.columns[2].permission_mode = Some(PermissionMode::AcceptEdits.into());
    for (_, task) in boards.tasks.get_mut() {
        task.swimlane_id = "plan".to_owned();
    }
    boards.global_mode = Some(PermissionMode::Default.into());
    boards
}

const SESSION: DecisionSession<'_> = DecisionSession {
    project_id: "home",
    task_id: "api",
    agent_can_approve: true,
    bypass_available: false,
    ignore_disabled_automations: false,
};

/// Whether the plan is approved, the mode it goes on in, and what the activity log says.
fn decided(boards: &Boards, session: &DecisionSession<'_>) -> Option<(bool, String, String)> {
    let decision =
        read_plan_approval_decision(boards, session, &mut DecisionReadCache::new()).unwrap()?;
    Some((
        decision.approve,
        decision.mode.as_str().to_owned(),
        decision.detail.unwrap(),
    ))
}

fn decision(approve: bool, mode: &str, detail: &str) -> Option<(bool, String, String)> {
    Some((approve, mode.to_owned(), detail.to_owned()))
}

/// The cases of the original's `plan-approval-read-decision.test.ts`.
#[test]
fn decides_from_the_board_as_it_is() {
    let boards = planning();
    assert_eq!(
        decided(&boards, &SESSION),
        decision(true, "acceptEdits", "Moved to Column work")
    );

    let mut manual = planning();
    manual.columns[1].plan_approval = PlanApproval::Manual.into();
    assert_eq!(
        decided(&manual, &SESSION),
        decision(false, "acceptEdits", "Moved to Column work")
    );

    let mut staying = planning();
    staying.columns[1].plan_exit_target_id = None;
    staying.global_mode = Some(PermissionMode::Auto.into());
    assert_eq!(
        decided(&staying, &SESSION),
        decision(true, "auto", "Stayed in Column plan")
    );
    assert_eq!(staying.count("mode of Some(\"/mock/home\")"), 1);

    let mut own_mode = planning();
    own_mode.tasks.get_mut()[0].1.permission_mode = Some(PermissionMode::Auto.into());
    assert_eq!(decided(&own_mode, &SESSION).unwrap().1, "auto");

    let cannot = DecisionSession {
        agent_can_approve: false,
        ..SESSION
    };
    assert!(!decided(&boards, &cannot).unwrap().0);
}

#[test]
fn decides_nothing_without_a_task_in_a_column() {
    let boards = planning();
    let gone = DecisionSession {
        task_id: "gone",
        ..SESSION
    };
    assert_eq!(decided(&boards, &gone), None);
    let mut archived = planning();
    archived.tasks.get_mut()[0].1.archived_at = Some("2026-08-01T00:00:00.000Z".to_owned());
    assert_eq!(decided(&archived, &SESSION), None);
    let mut orphaned = planning();
    orphaned.tasks.get_mut()[0].1.swimlane_id = "deleted-column".to_owned();
    assert_eq!(decided(&orphaned, &SESSION), None);
}

#[test]
fn leaves_the_plan_to_the_user_while_automations_are_off() {
    let mut boards = planning();
    boards.tasks.get_mut()[0].1.automations_disabled = true;
    assert!(!decided(&boards, &SESSION).unwrap().0);
    let before_the_start = DecisionSession {
        ignore_disabled_automations: true,
        ..SESSION
    };
    assert!(decided(&boards, &before_the_start).unwrap().0);
}

#[test]
fn goes_on_in_bypass_only_where_the_session_can() {
    let mut boards = planning();
    boards.columns[2].permission_mode = Some(PermissionMode::BypassPermissions.into());
    boards.global_mode = Some(PermissionMode::AcceptEdits.into());
    let able = DecisionSession {
        bypass_available: true,
        ..SESSION
    };
    assert_eq!(decided(&boards, &able).unwrap().1, "bypassPermissions");
    assert_eq!(decided(&boards, &SESSION).unwrap().1, "acceptEdits");
}

#[test]
fn follows_the_board_profile_of_a_task() {
    let with_profile = |columns: Value| {
        let mut boards = planning();
        let profile = json!({ "id": "cheap", "name": "Cheap", "columns": columns });
        boards.profiles = vec![serde_json::from_value(profile).unwrap()];
        boards.tasks.get_mut()[0].1.profile_id = Some("cheap".to_owned());
        decided(&boards, &SESSION).unwrap()
    };
    assert!(!with_profile(json!({ "plan": { "permissionMode": "acceptEdits" } })).0);
    let exits = with_profile(json!({ "plan": { "planExitTarget": "Column review" } }));
    assert_eq!(exits.2, "Moved to Column review");
    let mode = with_profile(json!({ "work": { "permissionMode": "auto" } }));
    assert_eq!(mode.1, "auto");
}

#[test]
fn follows_a_workflow_task_over_its_column() {
    let in_workflow = |set: Option<PlanApproval>, legacy: Option<&str>, waits: &[&str]| {
        let mut boards = planning();
        boards.workflow = RefCell::new(Some(workflow("paused", legacy, Value::Null)));
        boards.tasks.get_mut()[0].1.plan_approval = set.map(OrUnknown::from);
        boards.board_waits = waits.iter().map(|&id| id.to_owned()).collect();
        let approves = decided(&boards, &SESSION).unwrap().0;
        (approves, boards)
    };
    assert!(in_workflow(None, None, &[]).0);
    assert!(!in_workflow(Some(PlanApproval::Manual), None, &[]).0);
    assert!(!in_workflow(Some(PlanApproval::Automatic), None, &["plan"]).0);
    assert!(in_workflow(Some(PlanApproval::Automatic), None, &["work"]).0);

    let (approves, boards) = in_workflow(None, Some("manual"), &[]);
    assert!(!approves);
    assert_eq!(boards.legacy(), None);
    assert_eq!(boards.approvals(), all("manual"));
    assert!(!decided(&boards, &SESSION).unwrap().0);
}

/// Both boards have a column of the same name. The mode and the columns that wait are those of the task's own board.
#[test]
fn a_plan_goes_to_the_named_column_of_its_own_board() {
    let mut boards = planning();
    let there = boards.columns[1..3].to_vec();
    for column in &mut boards.columns {
        column.board_id = "home".to_owned();
    }
    boards
        .columns
        .extend(there.into_iter().map(|column| Swimlane {
            id: format!("bugs-{}", column.id),
            board_id: "bugs".to_owned(),
            plan_exit_target_id: None,
            permission_mode: Some(match column.id.as_str() {
                "plan" => PermissionMode::Plan.into(),
                _ => PermissionMode::Auto.into(),
            }),
            ..column
        }));
    let goes_on = json!({ "planExitTarget": "Column work" });
    let profile = json!({ "id": "cheap", "name": "Cheap", "columns": { "plan": goes_on, "bugs-plan": goes_on } });
    boards.profiles = vec![serde_json::from_value(profile).unwrap()];
    for (_, task) in boards.tasks.get_mut() {
        task.profile_id = Some("cheap".to_owned());
        task.plan_approval = Some(PlanApproval::Automatic.into());
    }
    boards.workflow = RefCell::new(Some(workflow("running", None, Value::Null)));
    boards.tasks.get_mut()[1].1.swimlane_id = "bugs-plan".to_owned();

    let mut cache = DecisionReadCache::new();
    let mut mode = |task_id| {
        let session = DecisionSession { task_id, ..SESSION };
        let decision = read_plan_approval_decision(&boards, &session, &mut cache).unwrap();
        decision.unwrap().mode.as_str().to_owned()
    };
    assert_eq!([mode("api"), mode("ui")], ["acceptEdits", "auto"]);
    assert_eq!(boards.count("waits on bugs-plan, bugs-work"), 1);
    assert_eq!(boards.count("columns"), 1);
}

#[test]
fn reads_a_board_once_for_all_its_sessions() {
    let mut boards = planning();
    boards.workflow = RefCell::new(Some(workflow("running", Some("automatic"), Value::Null)));
    boards.failing_write.set(Some(("task", Failure::Locked)));
    let mut cache = DecisionReadCache::new();
    let mut approvals = IndexSet::new();
    for task_id in ["api", "ui"] {
        let session = DecisionSession { task_id, ..SESSION };
        let decision = read_plan_approval_decision(&boards, &session, &mut cache).unwrap();
        approvals.insert(decision.unwrap().approve);
    }
    assert_eq!(approvals, IndexSet::from([true]));
    assert_eq!(boards.count("columns"), 1);
    assert_eq!(boards.count("mode of Some(\"/mock/home\")"), 1);
    assert_eq!(boards.count("tasks"), 1);

    let locked = Boards {
        unread: HashSet::from(["home"]),
        ..planning()
    };
    let read = read_plan_approval_decision(&locked, &SESSION, &mut cache);
    assert_eq!(read, Err(Failure::Locked));
}

/// The projects a change on a board is told to.
#[derive(Default)]
struct Notices {
    memberships: Vec<(&'static str, Option<&'static str>)>,
    projects: Vec<(&'static str, Result<Vec<Workflow>, Failure>)>,
    is_board_unread: bool,
    is_list_unread: bool,
    told: RefCell<Vec<String>>,
}

impl WorkflowNotices for Notices {
    type Failure = Failure;

    fn memberships(&self, _project_id: &str) -> Result<Vec<WorkflowMembership>, Failure> {
        if self.is_board_unread {
            return Err(Failure::Locked);
        }
        let membership = |(workflow_id, home): &(&str, Option<&str>)| WorkflowMembership {
            workflow_id: (*workflow_id).to_owned(),
            workflow_project_id: home.map(str::to_owned),
        };
        Ok(self.memberships.iter().map(membership).collect())
    }

    fn project_ids(&self) -> Result<Vec<String>, Failure> {
        if self.is_list_unread {
            return Err(Failure::Locked);
        }
        Ok(self
            .projects
            .iter()
            .map(|(id, _)| (*id).to_owned())
            .collect())
    }

    fn open_workflows(&self, project_id: &str) -> Result<Vec<Workflow>, Failure> {
        let found = self.projects.iter().find(|(id, _)| *id == project_id);
        found.map_or(Ok(Vec::new()), |(_, workflows)| workflows.clone())
    }

    fn notify_changed(&self, home_project_id: &str, workflow_id: &str) {
        self.told
            .borrow_mut()
            .push(format!("{home_project_id} {workflow_id}"));
    }
}

/// The cases of the original's `workflow-plan-approval-running.test.ts`.
#[test]
fn tells_every_workflow_that_reads_a_board() {
    let planned = |id: &str, state: &str, board: Option<&str>| {
        let mut task = draft_task("api", None);
        task["project_id"] = json!(board);
        let mut workflow = workflow(state, None, json!({ "tasks": [task], "links": [] }));
        workflow.id = id.to_owned();
        workflow
    };
    let told = |notices: Notices| {
        notify_workflows_reading_board(&notices, "mobile");
        notices.told.into_inner()
    };
    let projects = || {
        vec![
            ("broken", Err(Failure::Locked)),
            (
                "home",
                Ok(vec![
                    planned("draft-here", "draft", Some("mobile")),
                    planned("draft-elsewhere", "draft", None),
                    planned("running", "running", Some("mobile")),
                    planned("both", "draft", Some("mobile")),
                ]),
            ),
            ("mobile", Ok(vec![planned("own", "draft", None)])),
        ]
    };
    let memberships = vec![("both", Some("home")), ("on-board", None), ("both", None)];
    let every = Notices {
        memberships: memberships.clone(),
        projects: projects(),
        ..Notices::default()
    };
    assert_eq!(
        told(every),
        [
            "home both",
            "mobile on-board",
            "home draft-here",
            "mobile own"
        ]
    );
    let board_unread = Notices {
        memberships: memberships.clone(),
        projects: projects(),
        is_board_unread: true,
        ..Notices::default()
    };
    assert_eq!(
        told(board_unread),
        ["home draft-here", "home both", "mobile own"]
    );
    let list_unread = Notices {
        memberships,
        projects: projects(),
        is_list_unread: true,
        ..Notices::default()
    };
    assert_eq!(told(list_unread), ["home both", "mobile on-board"]);
}
