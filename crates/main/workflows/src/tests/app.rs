//! Repeats a list of calls on the port with a made-up app around it: real tables in memory, and a list of what
//! the calls asked of everything else. `fixtures/record/app.ts` has the same for the original.

mod engine;
mod failures;
mod launch;
mod service;
mod turns;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::error::Error;
use std::ops::Deref;
use std::pin::pin;
use std::ptr::from_ref;
use std::rc::{Rc, Weak};
use std::task::Poll;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{Clock, OpenWork, Timers};
use kangentic_agent_common::Platform;
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_agent_launch::plan_approval::AgentChoice;
use kangentic_database::{Stamps, project_in_memory_of_0_74_0};
use kangentic_db_repositories::{AutomationRunRepository, FailureLog, RepositoryError, SoftAccess};
use kangentic_shared_domain::js;
use kangentic_shared_domain::workflows::{Route, is_forward_of, is_on_route, next_on_route};
use kangentic_shared_types::{
    ActivityReason, ActivityState, AutomationTrigger, BoardProfile, ColumnAutomation, Project,
    Session, SessionStatus, SessionTarget, SpawnSessionInput, StoredCliTarget, Swimlane,
    SwimlaneRole, Task, WorkflowChangedEvent, WorkflowCompletedEvent, WorkflowReopenNoticeEvent,
    WorkflowStalledEvent, WorkflowStepPlan,
};
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use self::engine::{EngineWorld, recorded_plans};
use self::launch::{AgentChanges, Jobs, MemoryFolders, WorldAccount, WorldConfig, soon};
use self::turns::{Controller, Turns};
use super::{TestClock, cases, whole_milliseconds};
use crate::app::{
    Agents, App, AutomationRules, BoardProfiles, Databases, Deliveries, Notices, Projects, Reports,
    Sessions,
};
use crate::error::Result;
use crate::turn::turn_app::{PhoneTaskNotice, TaskNotice};
use crate::{SessionRefresh, WorkflowError, Workflows};

const NOW: &str = "2026-12-23T09:08:07.654Z";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorldProject {
    id: String,
    at: Option<String>,
    #[serde(default)]
    hidden: bool,
    remote: Option<Value>,
    path: Option<String>,
    /// It is gone from the disk.
    #[serde(default)]
    no_folder: bool,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Pending {
    turn_end: Vec<String>,
    follow_up: Vec<String>,
    message: Vec<String>,
    submit: Vec<String>,
    spawn: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct World {
    projects: Option<Vec<WorldProject>>,
    unlisted: Vec<String>,
    rows: HashMap<String, Vec<String>>,
    sessions: Vec<Session>,
    activity: HashMap<String, ActivityState>,
    work_serials: HashMap<String, f64>,
    blocked_keys: Vec<String>,
    starting: Vec<String>,
    pending: Pending,
    profiles: Vec<BoardProfile>,
    board_listener_fails: bool,
    not_ready: bool,
    agents: HashMap<String, AgentChanges>,
    config: WorldConfig,
    no_mcp_server: bool,
    folders: Vec<String>,
    session_agents: HashMap<String, String>,
    transcripts: HashMap<String, String>,
    accounts: HashMap<String, WorldAccount>,
    host_fails: Option<String>,
    /// The start brings files from a host. `push fails` when they cannot go back.
    host_files: Option<String>,
    fails: Vec<String>,
    /// Calls made while the app waits for something. Each once.
    during: HashMap<String, Vec<Vec<Value>>>,
    turns: Map<String, Value>,
}

/// The time of the test's clock, and ids that count up from 1.
struct TestStamps {
    clock: Rc<TestClock>,
    ids: Cell<u32>,
}

impl Stamps for TestStamps {
    fn now(&self) -> String {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a whole number of milliseconds"
        )]
        let now = self.clock.now_ms() as i64;
        js::to_iso_string(jiff::Timestamp::from_millisecond(now).unwrap())
    }

    fn new_id(&self) -> String {
        self.ids.set(self.ids.get() + 1);
        format!("00000000-0000-4000-8000-{:012}", self.ids.get())
    }
}

/// What the calls asked of the rest of the app, in order, and where the error of the last failed start lay.
#[derive(Default)]
struct Log(RefCell<Vec<Value>>, Cell<usize>);

impl Log {
    fn push(&self, event: Value) {
        self.0.borrow_mut().push(event);
    }
}

impl FailureLog for Log {
    fn report(&self, error: &(dyn Error + 'static), stage: &'static str) {
        // Each JSON reader words its errors its own way.
        let message = match error.downcast_ref::<serde_json::Error>() {
            Some(_) => "not JSON".to_owned(),
            None => error.to_string(),
        };
        self.push(json!(["report", stage, message]));
    }

    fn degraded(&self, error: &(dyn Error + 'static), _: SoftAccess) {
        FailureLog::report(self, error, "soft_read");
    }
}

impl Reports for Log {
    fn report(&self, error: &WorkflowError, stage: &'static str) {
        self.push(json!(["report", stage, error.to_string()]));
    }

    fn is_expected(&self, error: &WorkflowError) -> bool {
        matches!(
            name_of(error),
            "WorkflowRequestError" | "RefusalError" | "StaleWorkflowRevisionError"
        )
    }

    fn report_preflight_failure(&self, error: &WorkflowError) {
        self.1.set(from_ref(error).addr());
        self.push(json!(["preflight", error.to_string()]));
    }
}

/// Where a project's database is.
enum Database {
    Open(Rc<Connection>),
    Closed,
    /// The app closed it.
    Shut,
    /// The app has not opened it, until it does.
    Unopened(Rc<Connection>, Cell<bool>),
}

struct FakeApp {
    log: Rc<Log>,
    counted_starts: Cell<usize>,
    world: World,
    databases: BTreeMap<String, Database>,
    timers: Rc<Timers>,
    stamps: Rc<TestStamps>,
    sessions: RefCell<Vec<Session>>,
    activity: RefCell<HashMap<String, ActivityState>>,
    session_agents: RefCell<HashMap<String, String>>,
    during: RefCell<HashMap<String, Vec<Vec<Value>>>>,
    jobs: Jobs,
    turns: Rc<Turns>,
    controller: Controller,
    is_judged: Cell<bool>,
    engine: EngineWorld,
    workflows: OnceCell<Weak<Workflows>>,
}

/// A project as the recording has it.
fn project(entry: &WorldProject) -> Project {
    let id = &entry.id;
    let mut project = json!({
        "id": id, "name": format!("Project {id}"), "path": entry.path.clone().unwrap_or_else(|| format!("/{id}")), "github_url": null,
        "default_agent": "planner", "default_model": null, "default_effort": null, "group_id": null,
        "position": 0, "last_opened": "t", "created_at": "t",
    });
    if let Some(remote) = &entry.remote {
        project["remote"] = remote.clone();
    }
    serde_json::from_value(project).unwrap()
}

impl FakeApp {
    fn projects_that(&self, is_wanted: impl Fn(&WorldProject) -> bool) -> Vec<Project> {
        let projects = self.world.projects.iter().flatten();
        let wanted = projects.filter(|entry| is_wanted(entry));
        wanted.map(project).collect()
    }

    fn open(&self, project_id: &str) -> Rc<Connection> {
        match self.databases.get(project_id) {
            Some(Database::Open(connection) | Database::Unopened(connection, _)) => {
                connection.clone()
            }
            _ => panic!("no open database for {project_id}"),
        }
    }

    fn run_sql(&self, values: &Values<'_>) {
        let database = self.open(&values.text(0));
        for index in 1..values.0.len() {
            database.execute_batch(&values.text(index)).unwrap();
        }
    }

    /// The calls that come in while the app waits at this point.
    fn meanwhile(&self, point: &str) {
        let calls = self.during.borrow_mut().remove(point);
        for call in calls.into_iter().flatten() {
            let values = Values(&call[1..]);
            let method = call[0].as_str().unwrap();
            match method {
                "sql" => {
                    self.run_sql(&values);
                    continue;
                }
                "set" => {
                    self.set(&call[1]);
                    continue;
                }
                // The app opens a database while the engine waits.
                "open" => {
                    drop(Databases::existing(self, &values.text(0)));
                    continue;
                }
                "tick" => {
                    tick(&self.stamps.clock, &self.timers, values.get(0));
                    continue;
                }
                "abort" => {
                    self.abort();
                    continue;
                }
                _ => {}
            }
            let workflows = self.workflows.get().and_then(Weak::upgrade).unwrap();
            match method {
                "dispose" => {
                    workflows.engine().unwrap().dispose();
                    continue;
                }
                "wake" => {
                    workflows.wake_engine(None);
                    continue;
                }
                "resume" => {
                    workflows.resume_recovery(&super::turns::target(None), None);
                    continue;
                }
                "drained" => {
                    workflows.note_held_turn_drained(&super::turns::target(None));
                    continue;
                }
                "idle" => {
                    workflows.arm_recovery_on_idle(&values.text(0));
                    continue;
                }
                _ => {}
            }
            let (caller, id, method) = (workflows.clone(), values.text(0), method.to_owned());
            workflows.detach(async move {
                match method.as_str() {
                    "pause" => drop(caller.pause_agent(&id).await),
                    "end" => caller.end_agent(&id).await,
                    "endProject" => caller.end_agents_of_project(&id).await,
                    "forget" => caller.recovery().forget(&id),
                    "resumeAgain" => drop(caller.resume_workflow("a", &id, "a test").await),
                    _ => panic!("no method {method}"),
                }
            });
        }
    }
}

impl Projects for FakeApp {
    fn list(&self) -> Result<Vec<Project>> {
        let mut projects =
            self.projects_that(|entry| !entry.hidden && !self.world.unlisted.contains(&entry.id));
        projects.extend(
            self.projects_that(|entry| entry.hidden && self.turns.lists("shown", &entry.id)),
        );
        Ok(projects)
    }

    fn list_hidden(&self) -> Result<Vec<Project>> {
        Ok(self.projects_that(|entry| entry.hidden && !self.turns.lists("shown", &entry.id)))
    }

    fn get(&self, project_id: &str) -> Result<Option<Project>> {
        self.fail_if_told("project")?;
        Ok(Projects::list(self)?
            .into_iter()
            .find(|project| project.id == project_id))
    }

    fn is_hidden(&self, project_id: &str) -> Result<bool> {
        Ok(self
            .list_hidden()?
            .iter()
            .any(|project| project.id == project_id))
    }

    fn list_including_hidden(&self) -> Result<Vec<Project>> {
        let mut projects = Projects::list(self)?;
        projects.extend(self.list_hidden()?);
        Ok(projects)
    }

    fn context_path(&self, project_id: &str) -> Result<Option<String>> {
        Ok(Projects::get(self, project_id)?.map(|project| project.path))
    }
}

/// A database while someone has it. The holds are counted, because nobody may have one over a wait.
struct Hold {
    connection: Rc<Connection>,
    holds: Rc<Cell<usize>>,
}

impl Deref for Hold {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.connection
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.holds.set(self.holds.get() - 1);
    }
}

fn hold(connection: &Rc<Connection>, holds: &Rc<Cell<usize>>) -> crate::app::Database {
    holds.set(holds.get() + 1);
    let (connection, holds) = (connection.clone(), holds.clone());
    let held = Hold {
        connection: connection.clone(),
        holds: holds.clone(),
    };
    crate::app::Database::new(held, move || Ok(hold(&connection, &holds)))
}

impl FakeApp {
    fn hold(&self, connection: &Rc<Connection>) -> crate::app::Database {
        hold(connection, &self.jobs.holds)
    }
}

impl Databases for FakeApp {
    fn get(&self, project_id: &str) -> Result<crate::app::Database> {
        let database = self.existing(project_id)?;
        Ok(database.unwrap_or_else(|| panic!("a new database for {project_id}")))
    }

    fn existing(&self, project_id: &str) -> Result<Option<crate::app::Database>> {
        // Set by a test while it runs: the project is gone, the app has closed its database, or the database
        // cannot be asked for.
        if self.turns.lists("gone", project_id) {
            return Ok(None);
        }
        if self.turns.lists("shut", project_id) {
            return Err(WorkflowError::DatabaseClosed);
        }
        if self.turns.lists("closed", project_id) {
            return Err(WorkflowError::App(
                "The database connection is not open".into(),
            ));
        }
        match self.databases.get(project_id) {
            Some(Database::Open(connection)) => Ok(Some(self.hold(connection))),
            Some(Database::Closed) => Err(WorkflowError::App(
                "The database connection is not open".into(),
            )),
            Some(Database::Shut) => Err(WorkflowError::DatabaseClosed),
            Some(Database::Unopened(connection, is_open)) if is_open.get() => {
                Ok(Some(self.hold(connection)))
            }
            Some(Database::Unopened(connection, is_open)) => {
                self.log.push(json!(["open", project_id]));
                let database = self.read_unopened(project_id, connection)?;
                is_open.set(true);
                Ok(Some(self.hold(&database)))
            }
            None => Ok(None),
        }
    }

    fn peek(
        &self,
        project_id: &str,
        read: &mut dyn FnMut(&Connection) -> Result<()>,
    ) -> Result<()> {
        if let Some(Database::Unopened(connection, is_open)) = self.databases.get(project_id)
            && !is_open.get()
        {
            self.log.push(json!(["peek", project_id]));
            return read(&*self.read_unopened(project_id, connection)?);
        }
        self.existing(project_id)?
            .map_or(Ok(()), |database| read(&database))
    }

    fn open(&self, project_id: &str) -> Option<crate::app::Database> {
        match self.databases.get(project_id)? {
            Database::Open(connection) => Some(self.hold(connection)),
            Database::Unopened(connection, is_open) => is_open.get().then(|| self.hold(connection)),
            Database::Closed | Database::Shut => None,
        }
    }
}

impl FakeApp {
    fn set_status(&self, session_id: &str, status: SessionStatus) {
        for session in self.sessions.borrow_mut().iter_mut() {
            if session.id == session_id {
                session.status = status;
            }
        }
    }
}

impl kangentic_pty_lifecycle::turn_settled::SessionTurns for FakeApp {
    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        self.activity.borrow().get(session_id).copied()
    }

    fn is_turn_held_by_background_work(&self, session_id: &str) -> bool {
        self.turns.lists("held", session_id)
    }
}

impl Sessions for FakeApp {
    fn free_agent_slots(&self) -> f64 {
        self.slots()
    }

    fn column_claims(&self, project_id: &str) -> HashSet<String> {
        self.claims(project_id)
    }

    fn list(&self) -> Vec<Session> {
        self.sessions.borrow().clone()
    }

    fn current_work_serial(&self, session_id: &str) -> Option<f64> {
        let changed = self.turns.get::<HashMap<String, f64>>("workSerials");
        changed
            .as_ref()
            .unwrap_or(&self.world.work_serials)
            .get(session_id)
            .copied()
    }

    fn find_live_by_task(&self, task_id: &str) -> Option<Session> {
        let is_live = |session: &&Session| {
            session.task_id == task_id
                && matches!(
                    session.status,
                    SessionStatus::Running | SessionStatus::Queued
                )
        };
        self.sessions.borrow().iter().find(is_live).cloned()
    }

    fn has_live_or_starting(&self, task_id: &str) -> bool {
        self.world.starting.iter().any(|id| id == task_id)
    }

    fn is_blocked_for_automated_keys(&self, session_id: &str) -> bool {
        self.world.blocked_keys.iter().any(|id| id == session_id)
    }

    fn get(&self, session_id: &str) -> Option<Session> {
        let sessions = self.sessions.borrow();
        sessions
            .iter()
            .find(|session| session.id == session_id)
            .cloned()
    }

    fn agent_name(&self, session_id: &str) -> Option<String> {
        self.session_agents.borrow().get(session_id).cloned()
    }

    fn cli_target(&self, _: &str) -> Option<StoredCliTarget> {
        None
    }

    fn reported_transcript_path(&self, session_id: &str) -> Option<String> {
        self.world.transcripts.get(session_id).cloned()
    }

    fn shell(&self) -> LocalBoxFuture<'_, Result<String>> {
        self.meanwhile("shell");
        soon(self.fail_if_told("shell").map(|()| "sh".to_owned()))
    }

    fn spawn(&self, input: SpawnSessionInput) -> LocalBoxFuture<'_, Result<Session>> {
        let recorded = serde_json::to_value(&input).unwrap();
        let mut started = json!({
            "id": input.id, "pid": 1, "status": "running", "startedAt": self.stamps.now(), "exitCode": null,
            "transient": true,
        });
        let kept = [
            "taskId",
            "projectId",
            "workflowId",
            "cwd",
            "shell",
            "agentSessionId",
            "resuming",
            "accountId",
        ];
        for key in kept {
            started[key] = recorded[key].clone();
        }
        self.log.push(json!(["spawn", recorded]));
        self.meanwhile("spawn");
        if let Err(error) = self.fail_if_told("spawn") {
            return soon(Err(error));
        }
        // Set by a test: the agent ends before its start is answered.
        if self.turns.get::<bool>("spawnExits") == Some(true) {
            started["status"] = json!("exited");
        }
        let started: Session = serde_json::from_value(started).unwrap();
        self.sessions.borrow_mut().push(started.clone());
        let agent = input.agent_name.unwrap();
        self.session_agents
            .borrow_mut()
            .insert(started.id.clone(), agent);
        soon(Ok(started))
    }

    fn suspend<'a>(&'a self, session_id: &'a str) -> LocalBoxFuture<'a, Result<()>> {
        self.log.push(json!(["suspend", session_id]));
        self.meanwhile("suspend");
        if let Err(error) = self.fail_if_told("suspend") {
            return soon(Err(error));
        }
        self.set_status(session_id, SessionStatus::Suspended);
        soon(Ok(()))
    }

    fn kill(&self, session_id: &str) {
        self.log.push(json!(["kill", session_id]));
    }

    fn await_exit(&self, session_id: &str) -> LocalBoxFuture<'static, ()> {
        self.log.push(json!(["await-exit", session_id]));
        soon(())
    }

    fn remove(&self, session_id: &str) {
        self.log.push(json!(["remove", session_id]));
        self.sessions
            .borrow_mut()
            .retain(|session| session.id != session_id);
    }

    fn raw_scrollback<'a>(&'a self, session_id: &'a str) -> LocalBoxFuture<'a, Result<String>> {
        // Set by a test: the output of a session cannot be read.
        if self.turns.get::<bool>("scrollbackFails") == Some(true) {
            return soon(Err(WorkflowError::App("no output".into())));
        }
        soon(Ok(format!("output of {session_id}")))
    }

    fn mark_idle(&self, session_id: &str) {
        self.log.push(json!(["mark-idle", session_id]));
        self.activity
            .borrow_mut()
            .insert(session_id.to_owned(), ActivityState::Idle);
    }

    fn is_latest_turn(&self, session_id: &str, work_serial: f64) -> bool {
        Sessions::current_work_serial(self, session_id) == Some(work_serial)
    }

    fn open_work(&self, session_id: &str) -> OpenWork {
        self.open_work_of(session_id)
    }

    fn held_background_shell_ids(&self, session_id: &str) -> Vec<String> {
        self.turns.of("heldShells", session_id).unwrap_or_default()
    }

    fn current_turn_anchor(&self, _: &str) -> Option<TranscriptAnchor> {
        None
    }

    fn pending_draft(&self, session_id: &str) -> Option<String> {
        self.turns.of("drafts", session_id)
    }

    fn last_user_input_at(&self, session_id: &str) -> Option<f64> {
        self.turns.of("typedAt", session_id)
    }

    fn reports_background_commands(&self, session_id: &str) -> bool {
        self.turns.lists("marksServices", session_id)
    }

    fn background_shell_output_bytes<'a>(
        &'a self,
        session_id: &'a str,
        shell_id: &'a str,
    ) -> LocalBoxFuture<'a, Option<f64>> {
        self.log.push(json!(["output", session_id, shell_id]));
        self.meanwhile("output");
        soon(self.turns.of("output", shell_id))
    }

    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason> {
        self.turns.of("reasons", session_id)
    }

    fn write(&self, session_id: &str, keys: &str) {
        self.log.push(json!(["write", session_id, keys]));
    }

    fn signal_user_interrupt(&self, session_id: &str) {
        self.log.push(json!(["interrupt", session_id]));
    }

    fn is_in_own_call(&self, session_id: &str) -> bool {
        self.turns.lists("ownCalls", session_id)
    }

    fn refuses_automated_keys(&self, session_id: &str, _: &str) -> bool {
        self.is_blocked_for_automated_keys(session_id)
    }
}

impl Deliveries for FakeApp {
    fn has_turn_end_group(&self, task_id: &str) -> bool {
        self.world.pending.turn_end.iter().any(|id| id == task_id)
    }

    fn has_move_follow_up(&self, task_id: &str) -> bool {
        self.world.pending.follow_up.iter().any(|id| id == task_id)
    }

    fn has_pending_message(&self, task_id: &str) -> bool {
        self.world.pending.message.iter().any(|id| id == task_id)
    }

    fn has_pending_submit(&self, task_id: &str) -> bool {
        self.world.pending.submit.iter().any(|id| id == task_id)
    }

    fn is_starting(&self, task_id: &str) -> bool {
        self.world.pending.spawn.iter().any(|id| id == task_id)
    }

    fn supersede_turn_end_work(&self, task_id: &str) {
        self.log.push(json!(["supersede", task_id]));
    }
}

impl Notices for FakeApp {
    /// The recordings are of 0.74.0, which does not count a start. So it is no event.
    fn workflow_started(&self) {
        self.counted_starts.set(self.counted_starts.get() + 1);
    }

    fn board_changed(&self, project_id: &str) -> Result<()> {
        let event = json!({ "change": "task-updated", "ids": [], "projectId": project_id });
        self.log.push(json!(["board", event]));
        if self.world.board_listener_fails {
            return Err(WorkflowError::App("A listener failed.".into()));
        }
        Ok(())
    }

    fn task_moved_by_automation(&self, project_id: &str) {
        self.log
            .push(json!(["window", "task:movedByAutomation", project_id]));
    }

    fn workflow_completed(&self, event: &WorkflowCompletedEvent) {
        self.log
            .push(json!(["window", "workflow:completed", event]));
        self.log.push(json!(["phone", event]));
    }

    fn stopped_mark_changed(&self, project_id: &str, task_id: &str) {
        self.log.push(json!(["mark", project_id, task_id]));
    }

    fn workflow_stalled(&self, event: &WorkflowStalledEvent) {
        self.log.push(json!(["window", "workflow:stalled", event]));
    }

    fn task_on_desktop(&self, notice: &TaskNotice) -> Result<()> {
        self.log.push(json!(["desktop", notice]));
        self.fail_if_told("desktop")
    }

    fn task_on_phones(&self, notice: &PhoneTaskNotice) -> Result<()> {
        self.log.push(json!(["phone", notice]));
        self.fail_if_told("phone")
    }

    fn tasks_deleted(&self, project_id: &str, task_ids: &[String]) {
        let event = json!({ "change": "task-deleted", "ids": task_ids, "projectId": project_id });
        self.log.push(json!(["board", event]));
    }

    fn workflow_reopened(&self, event: &WorkflowReopenNoticeEvent) {
        self.log
            .push(json!(["window", "workflow:reopenNotice", event]));
    }
}

/// `columnNameKey`
fn name_key(name: &str) -> String {
    js::trim(name).to_lowercase()
}

/// What the automations of another crate answer, read from the original's `move-target.ts` and `row-guards.ts`.
impl AutomationRules for FakeApp {
    fn has_final_line(&self, row: &ColumnAutomation) -> bool {
        let line = row.final_line.as_deref().map(js::trim);
        row.trigger == AutomationTrigger::TurnEnd && line.is_some_and(|line| !line.is_empty())
    }

    fn has_condition(&self, row: &ColumnAutomation) -> bool {
        let condition = row.condition.as_deref().map(js::trim);
        condition.is_some_and(|condition| !condition.is_empty())
    }

    fn is_frequency_spent(
        &self,
        row: &ColumnAutomation,
        runs: &AutomationRunRepository<'_>,
        task_id: &str,
    ) -> Result<bool> {
        let Some(limit) = row.max_runs else {
            return Ok(false);
        };
        Ok(runs.count_runs(&row.id, task_id)?.get() >= limit.get())
    }

    fn resolve_move_target(
        &self,
        columns: &[Swimlane],
        from_column_id: &str,
        requested: Option<&str>,
        route: Option<Route<'_>>,
    ) -> std::result::Result<Swimlane, String> {
        let is_done = |column: &Swimlane| {
            column
                .role
                .as_ref()
                .is_some_and(|role| *role == SwimlaneRole::Done)
        };
        let mut board: Vec<&Swimlane> = columns
            .iter()
            .filter(|column| (!column.is_archived || is_done(column)) && !column.is_ghost)
            .collect();
        board.sort_by(|left, right| left.position.get().total_cmp(&right.position.get()));
        let from = columns.iter().find(|column| column.id == from_column_id);
        let Some(requested) = requested.filter(|name| name_key(name) != "next") else {
            let from = from.ok_or("The task is in a column that no longer exists.")?;
            if let Some(route) = route {
                return next_on_route(columns, route, &from.id)
                    .cloned()
                    .ok_or_else(|| {
                        format!(
                            "There is no column after {} on this task's route.",
                            from.name
                        )
                    });
            }
            let next = board
                .iter()
                .find(|column| column.position.get() > from.position.get());
            return next
                .map(|column| (*column).clone())
                .ok_or_else(|| format!("There is no column after {}.", from.name));
        };
        let wanted = name_key(requested);
        let Some(named) = board.iter().find(|column| name_key(&column.name) == wanted) else {
            let names: Vec<&str> = board.iter().map(|column| column.name.as_str()).collect();
            return Err(format!(
                "No column named \"{}\" on this board. Columns: {}.",
                js::trim(requested),
                names.join(", ")
            ));
        };
        if from.is_some_and(|from| from.id == named.id) {
            return Err(format!("The task is already in {}.", named.name));
        }
        if let (Some(route), Some(from)) = (route, from)
            && is_forward_of(named, from.position)
            && !is_on_route(columns, route, &named.id)
        {
            return Ok(next_on_route(columns, route, &from.id)
                .unwrap_or(named)
                .clone());
        }
        Ok((*named).clone())
    }
}

impl BoardProfiles for FakeApp {
    fn list(&self, _: &str) -> Result<Vec<BoardProfile>> {
        Ok(self.world.profiles.clone())
    }

    fn task_profile(
        &self,
        _: &str,
        profile_id: Option<&str>,
        _: Option<&str>,
    ) -> Option<BoardProfile> {
        let mut profiles = self.world.profiles.iter();
        profiles
            .find(|profile| Some(profile.id.as_str()) == profile_id)
            .cloned()
    }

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
        if let Some(agent) = &entry.agent_override {
            column.agent_override.clone_from(agent);
        }
        if let Some(mode) = &entry.permission_mode {
            column.permission_mode.clone_from(mode);
        }
        if let Some(auto_spawn) = entry.auto_spawn {
            column.auto_spawn = auto_spawn;
        }
        if let Some(target) = &entry.session_target {
            column.session_target = target.clone();
        }
        if let Some(name) = &entry.plan_exit_target {
            let target = columns.iter().find(|column| column.name == *name);
            column.plan_exit_target_id = target.map(|target| target.id.clone());
        }
        column
    }

    fn is_isolated(&self, column: &Swimlane) -> bool {
        column.session_target == SessionTarget::Isolated
    }
}

impl Agents for FakeApp {
    fn target(&self, choice: AgentChoice<'_>) -> String {
        let set = choice
            .task_override
            .or(choice.column)
            .or(choice.project_default);
        set.unwrap_or("claude").to_owned()
    }

    fn plans(&self, agent: &str) -> Option<WorkflowStepPlan> {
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

/// The app of one list of calls.
pub(super) struct TestApp {
    pub(super) workflows: Rc<Workflows>,
    pub(super) refresh: SessionRefresh,
    fake: Rc<FakeApp>,
    folders: Rc<MemoryFolders>,
    clock: Rc<TestClock>,
    timers: Rc<Timers>,
}

impl TestApp {
    fn new(mut world: World) -> Self {
        let clock = Rc::new(TestClock::default());
        let start: jiff::Timestamp = NOW.parse().unwrap();
        #[expect(clippy::cast_precision_loss, reason = "a date fits")]
        clock.0.set(start.as_millisecond() as f64);
        let timers = Rc::new(Timers::new(clock.clone()));
        let stamps = Rc::new(TestStamps {
            clock: clock.clone(),
            ids: Cell::new(0),
        });
        world.projects.get_or_insert_with(|| {
            vec![WorldProject {
                id: "a".to_owned(),
                at: None,
                hidden: false,
                remote: None,
                path: None,
                no_folder: false,
            }]
        });
        let mut databases = BTreeMap::new();
        for entry in world.projects.iter().flatten() {
            if entry.at.as_deref() == Some("gone") {
                continue;
            }
            let connection = project_in_memory_of_0_74_0(&*stamps).unwrap();
            for statement in world.rows.get(&entry.id).into_iter().flatten() {
                connection.execute_batch(statement).unwrap();
            }
            let database = match entry.at.as_deref() {
                Some("closed") => Database::Closed,
                Some("shut") => Database::Shut,
                Some("unopened") => Database::Unopened(Rc::new(connection), Cell::new(false)),
                _ => Database::Open(Rc::new(connection)),
            };
            databases.insert(entry.id.clone(), database);
        }
        let is_ready = !world.not_ready;
        let log = Rc::new(Log::default());
        let turns = Rc::new(Turns::new(std::mem::take(&mut world.turns)));
        let folders = Rc::new(MemoryFolders::new(turns.clone()));
        let projects = world.projects.iter().flatten();
        for entry in projects.filter(|entry| !entry.no_folder) {
            folders.0.borrow_mut().insert(project(entry).path);
        }
        folders.0.borrow_mut().extend(world.folders.iter().cloned());
        let fake = Rc::new(FakeApp {
            log: log.clone(),
            counted_starts: Cell::default(),
            timers: timers.clone(),
            stamps: stamps.clone(),
            sessions: RefCell::new(world.sessions.clone()),
            activity: RefCell::new(world.activity.clone()),
            session_agents: RefCell::new(world.session_agents.clone()),
            during: RefCell::new(std::mem::take(&mut world.during)),
            jobs: Jobs::default(),
            turns,
            controller: Controller::default(),
            is_judged: Cell::new(false),
            engine: EngineWorld::default(),
            workflows: OnceCell::new(),
            world,
            databases,
        });
        let workflows = Workflows::new(App {
            timers: timers.clone(),
            stamps,
            failure_log: log.clone(),
            reports: log.clone(),
            projects: fake.clone(),
            databases: fake.clone(),
            sessions: fake.clone(),
            deliveries: fake.clone(),
            notices: fake.clone(),
            automation_rules: fake.clone(),
            board_profiles: fake.clone(),
            agents: fake.clone(),
            // The recordings of the agent's start have the paths of Windows.
            platform: Platform::Windows,
            background: fake.clone(),
            settings: fake.clone(),
            folders: folders.clone(),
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
        assert!(fake.workflows.set(Rc::downgrade(&workflows)).is_ok());
        workflows.set_ready(is_ready);
        let wakes = log.clone();
        workflows.set_wake(Some(Rc::new(move |workflow_id| {
            wakes.push(json!(["wake", workflow_id]))
        })));
        workflows.set_catch_up(Some(Rc::new(move |resumed| {
            log.push(json!(["catch-up", {
                "sessionId": resumed.session_id,
                "taskId": resumed.task_id,
                "projectId": resumed.project_id,
                "agentSessionId": resumed.agent_session_id,
                "isolatedSwimlaneId": resumed.isolated_swimlane_id,
                "workSerial": kangentic_shared_types::Number::from(resumed.work_serial),
                "resumedBy": resumed.resumed_by,
            }]));
        })));
        let app = Self {
            refresh: SessionRefresh::new(workflows.clone()),
            workflows,
            fake,
            folders,
            clock,
            timers,
        };
        app.show_window(true);
        app.run_attempts();
        app
    }

    pub(super) fn show_window(&self, is_shown: bool) {
        self.workflows
            .set_changed_window(is_shown.then(|| self.window()));
    }

    /// The app's windows, which note what they are sent.
    pub(super) fn window(&self) -> crate::ChangedWindow {
        let log = self.fake.log.clone();
        Rc::new(move |event: &WorkflowChangedEvent| {
            log.push(json!(["window", "workflow:changed", event]))
        })
    }

    /// What was asked since the last look, by its first word.
    pub(super) fn asked(&self) -> Vec<String> {
        self.settle();
        let events = self.fake.log.0.take();
        let names = events
            .iter()
            .map(|event| event[0].as_str().unwrap().to_owned());
        names.collect()
    }

    /// Where the error of the last failed start lay when it was reported.
    pub(super) fn reported_at(&self) -> usize {
        self.fake.log.1.get()
    }

    /// A function that adds to the list of what was asked.
    pub(super) fn noter(&self) -> impl Fn(Value) + 'static {
        let log = self.fake.log.clone();
        move |event| log.push(event)
    }

    pub(super) fn task(&self, project_id: &str, task_id: &str) -> Task {
        let database = self.fake.open(project_id);
        let task = self
            .workflows
            .tasks_in(&database)
            .get_by_id(task_id)
            .unwrap();
        task.unwrap_or_else(|| panic!("no task {task_id}"))
    }

    pub(super) fn with_tasks<T>(
        &self,
        project_id: &str,
        work: impl FnOnce(&kangentic_db_repositories::TaskRepository<'_>) -> T,
    ) -> T {
        let database = self.fake.open(project_id);
        work(&self.workflows.tasks_in(&database))
    }

    pub(super) fn columns(&self, project_id: &str) -> Vec<Swimlane> {
        let database = self.fake.open(project_id);
        self.workflows.columns_in(&database).list_home().unwrap()
    }

    pub(super) fn session(&self, session_id: &str) -> Session {
        Sessions::get(&*self.fake, session_id).unwrap_or_else(|| panic!("no session {session_id}"))
    }

    pub(super) fn set_activity(&self, session_id: &str, activity: ActivityState) {
        let mut all = self.fake.activity.borrow_mut();
        all.insert(session_id.to_owned(), activity);
    }

    pub(super) fn set_exited(&self, session_id: &str) {
        self.fake.set_status(session_id, SessionStatus::Exited);
    }

    pub(super) fn has_folder(&self, path: &str) -> bool {
        crate::agent::agent_app::Folders::exists(&*self.folders, path)
    }

    /// Waits for an answer while everything else goes on.
    pub(super) fn run<T>(&self, work: impl Future<Output = T>) -> T {
        let mut work = pin!(work);
        let mut answer = None;
        self.fake.jobs.run_with(|context| {
            if answer.is_none()
                && let Poll::Ready(ready) = work.as_mut().poll(context)
            {
                answer = Some(ready);
            }
        });
        answer.expect("it waits for something that never comes")
    }

    /// Lets everything that can go on do so.
    fn settle(&self) {
        self.fake.jobs.run_with(|_| ());
    }

    /// Lets time pass, and runs each timer at its own time, as Node's stand-in for timers does.
    fn tick(&self, milliseconds: f64) {
        tick(&self.clock, &self.timers, milliseconds);
    }

    fn tables(&self) -> BTreeMap<String, Tables> {
        let open = self
            .fake
            .databases
            .iter()
            .filter_map(|(id, database)| match database {
                Database::Open(connection) | Database::Unopened(connection, _) => {
                    Some((id.clone(), tables(connection)))
                }
                Database::Closed | Database::Shut => None,
            });
        open.collect()
    }
}

fn tick(clock: &TestClock, timers: &Timers, milliseconds: f64) {
    let end = clock.0.get() + milliseconds;
    let last = whole_milliseconds(end);
    // Node's mocked clock is at the end of the tick before the first timer runs.
    clock.0.set(end);
    while timers
        .next_deadline()
        .is_some_and(|deadline| deadline <= last)
    {
        timers.run_due();
    }
}

/// The arguments of a call.
pub(super) struct Values<'a>(&'a [Value]);

impl Values<'_> {
    /// An argument as the port's own type. A missing one is `null`.
    pub(super) fn get<T: DeserializeOwned>(&self, index: usize) -> T {
        let value = self.0.get(index).cloned().unwrap_or_default();
        serde_json::from_value(value.clone())
            .unwrap_or_else(|error| panic!("argument {index}, {value}: {error}"))
    }

    pub(super) fn text(&self, index: usize) -> String {
        self.get(index)
    }
}

/// The name the original's error has.
fn name_of(error: &WorkflowError) -> &'static str {
    match error {
        WorkflowError::Shared(error) => name_of(error),
        WorkflowError::Request(_) => "WorkflowRequestError",
        WorkflowError::Refused(_) => "RefusalError",
        WorkflowError::Repository(RepositoryError::StaleWorkflowRevision { .. }) => {
            "StaleWorkflowRevisionError"
        }
        error if error.is_sqlite() => "SqliteError",
        _ => "Error",
    }
}

/// Runs a test in a world that no recording has.
pub(super) fn with_world(world: Value, test: impl FnOnce(&TestApp)) {
    test(&TestApp::new(serde_json::from_value(world).unwrap()));
}

/// Repeats every list of calls of a recording. `call` makes one call.
pub(super) fn replay(
    fixture: &str,
    mut call: impl FnMut(&TestApp, &str, &Values<'_>) -> std::result::Result<Value, WorkflowError>,
) {
    let plans = recorded_plans(fixture);
    for (number, case) in cases(fixture).into_iter().enumerate() {
        let app = TestApp::new(case.argument(0));
        let mut before = app.tables();
        let mut left = Vec::new();
        for step in case.argument::<Vec<Vec<Value>>>(1) {
            let method = step[0].as_str().unwrap();
            let values = Values(&step[1..]);
            if method == "sql" {
                app.fake.run_sql(&values);
                before = app.tables();
                continue;
            }
            if method == "set" {
                app.fake.set(&step[1]);
                continue;
            }
            app.fake
                .expect_plans(plans.get(number).and_then(|calls| calls.get(left.len())));
            let mut entry = Map::new();
            let answer = if method == "tick" {
                app.tick(values.get(0));
                Ok(Value::Null)
            } else {
                call(&app, method, &values)
            };
            match answer {
                Ok(Value::Null) => {}
                Ok(value) => {
                    entry.insert("answer".to_owned(), value);
                }
                Err(error) => {
                    entry.insert(
                        "threw".to_owned(),
                        json!([name_of(&error), error.to_string()]),
                    );
                }
            }
            app.settle();
            let events = app.fake.log.0.take();
            if !events.is_empty() {
                entry.insert("events".to_owned(), Value::Array(events));
            }
            let after = app.tables();
            let mut changed = Map::new();
            for (project_id, is) in &after {
                let of_project = changes(&before[project_id], is);
                if !of_project.is_empty() {
                    changed.insert(project_id.clone(), Value::Object(of_project));
                }
            }
            if !changed.is_empty() {
                entry.insert("changed".to_owned(), Value::Object(changed));
            }
            before = after;
            left.push(sorted(Value::Object(entry)));
        }
        case.assert_returns(&left);
    }
}

type Rows = BTreeMap<i64, Map<String, Value>>;
type Tables = BTreeMap<String, Rows>;

fn tables(connection: &Connection) -> Tables {
    let sql = "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'memory_chunks_fts%'";
    let mut statement = connection.prepare(sql).unwrap();
    let names = statement
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap();
    names
        .map(|name| {
            let name = name.unwrap();
            let rows = rows(connection, &name);
            (name, rows)
        })
        .collect()
}

fn rows(connection: &Connection, table: &str) -> Rows {
    let sql = format!("SELECT rowid AS row_number, * FROM \"{table}\"");
    let mut statement = connection.prepare(&sql).unwrap();
    let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let rows = statement.query_map([], |row| {
        let mut values = Map::new();
        for (index, column) in columns.iter().enumerate().skip(1) {
            let value = match row.get_ref(index)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(number) => json!(number),
                ValueRef::Real(number) => json!(number),
                // A plan is compared as data: its keys are stored in another order.
                ValueRef::Text(text) if columns[index] == "draft_json" => {
                    serde_json::from_slice(text)
                        .unwrap_or_else(|_| json!(std::str::from_utf8(text).unwrap()))
                }
                ValueRef::Text(text) => json!(std::str::from_utf8(text).unwrap()),
                ValueRef::Blob(bytes) => json!(bytes),
            };
            values.insert(column.clone(), value);
        }
        Ok((row.get(0)?, values))
    });
    rows.unwrap()
        .collect::<std::result::Result<_, _>>()
        .unwrap()
}

/// Per table, the number of each row that changed with its new values.
fn changes(before: &Tables, after: &Tables) -> Map<String, Value> {
    let mut changed = Map::new();
    let none = Rows::new();
    for (table, rows) in after {
        let old = before.get(table).unwrap_or(&none);
        let mut numbers: Vec<i64> = old.keys().chain(rows.keys()).copied().collect();
        numbers.sort_unstable();
        numbers.dedup();
        let mut list = Vec::new();
        for number in numbers {
            let Some(row) = rows.get(&number) else {
                list.push(json!([number, null]));
                continue;
            };
            let was = |column: &String| old.get(&number).and_then(|row| row.get(column));
            let columns: Map<String, Value> = row
                .iter()
                .filter(|(column, value)| was(column).unwrap_or(&Value::Null) != *value)
                .map(|(column, value)| (column.clone(), value.clone()))
                .collect();
            if !columns.is_empty() {
                list.push(json!([number, columns]));
            }
        }
        if !list.is_empty() {
            changed.insert(table.clone(), Value::Array(list));
        }
    }
    changed
}

/// The keys in order, as the recording has them.
fn sorted(value: Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.into_iter().map(sorted).collect()),
        Value::Object(members) => {
            let members: BTreeMap<String, Value> = members.into_iter().collect();
            let members = members
                .into_iter()
                .map(|(key, member)| (key, sorted(member)));
            Value::Object(members.collect())
        }
        other => other,
    }
}
