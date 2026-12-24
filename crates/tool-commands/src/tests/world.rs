//! A made-up app around the commands, the same as `fixtures/record/world.ts`: real tables in memory, and a list of
//! what the commands asked of everything else.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::error::Error;
use std::ops::Deref;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_launch::running_work::{ApprovalTask, OwnerApproval};
use kangentic_automations::turn_app::TaskAgentState;
use kangentic_database::{Stamps, project_in_memory};
use kangentic_db_repositories::{FailureLog, SoftAccess};
use kangentic_search_index::task_knowledge::{KnownCommit, TaskKnowledge, TaskSummary};
use kangentic_shared_domain::sessions::RunGroup;
use kangentic_shared_types::{SwimlaneRole, Task};
use kangentic_workflow_core::WorkflowError;
use kangentic_workflow_core::app::{Database, Databases};
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::app::{
    App, BacklogDisplay, Failure, Knowledge, ProjectSettings, RunGroupOf, RunningWork, TaskAgents,
    TaskKnowledgeRead, TaskRunningWork, TaskWorktreeRead,
};
use crate::{Caller, CommandContext, run};

const NOW: &str = "2026-12-24T09:08:07.654Z";

#[derive(Default)]
struct TestStamps(Cell<u32>);

impl Stamps for TestStamps {
    fn now(&self) -> String {
        NOW.to_owned()
    }

    fn new_id(&self) -> String {
        self.0.set(self.0.get() + 1);
        format!("00000000-0000-4000-8000-{:012}", self.0.get())
    }
}

/// The world of one list of commands. A step can change `state`.
pub(super) struct World {
    state: RefCell<Map<String, Value>>,
    log: RefCell<Vec<Value>>,
    databases: BTreeMap<String, Rc<Connection>>,
    /// How many databases the commands hold now.
    holds: Rc<Cell<usize>>,
}

/// A database that a command holds.
struct Hold(Rc<Connection>, Rc<Cell<usize>>);

impl Deref for Hold {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.0
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.1.set(self.1.get() - 1);
    }
}

fn hold(connection: &Rc<Connection>, holds: &Rc<Cell<usize>>) -> Database {
    holds.set(holds.get() + 1);
    let (connection, holds) = (connection.clone(), holds.clone());
    let held = Hold(connection.clone(), holds.clone());
    Database::new(held, move || Ok(hold(&connection, &holds)))
}

impl World {
    /// A part of the world, or the default when it says nothing about it.
    pub(super) fn part<T: DeserializeOwned + Default>(&self, name: &str) -> T {
        let state = self.state.borrow();
        state.get(name).map_or_else(T::default, |value| {
            serde_json::from_value(value.clone()).unwrap_or_else(|error| panic!("{name}, {value}: {error}"))
        })
    }

    /// What the world says about one id.
    pub(super) fn entry(&self, name: &str, id: &str) -> Option<Value> {
        self.state.borrow().get(name)?.get(id).cloned()
    }

    pub(super) fn note(&self, event: Value) {
        self.log.borrow_mut().push(event);
    }

    /// Notes a call that the command waits for. It may hold no database then.
    pub(super) async fn note_wait(&self, event: Value) {
        assert_eq!(self.holds.get(), 0, "a database is held over {event}");
        self.note(event);
        tokio::task::yield_now().await;
    }

    fn tables(&self) -> BTreeMap<String, Tables> {
        let all = self.databases.iter();
        all.map(|(id, database)| (id.clone(), tables(database))).collect()
    }
}

impl Databases for World {
    fn get(&self, project_id: &str) -> Result<Database, WorkflowError> {
        let database = self.existing(project_id)?;
        database.ok_or_else(|| WorkflowError::App("No database.".into()))
    }

    fn existing(&self, project_id: &str) -> Result<Option<Database>, WorkflowError> {
        Ok(self.open(project_id))
    }

    fn open(&self, project_id: &str) -> Option<Database> {
        let connection = self.databases.get(project_id)?;
        Some(hold(connection, &self.holds))
    }

    fn peek(
        &self,
        project_id: &str,
        read: &mut dyn FnMut(&Connection) -> Result<(), WorkflowError>,
    ) -> Result<(), WorkflowError> {
        read(&*self.get(project_id)?)
    }
}

impl FailureLog for World {
    fn report(&self, error: &(dyn Error + 'static), stage: &'static str) {
        self.note(json!(["report", stage, error.to_string()]));
    }

    fn degraded(&self, error: &(dyn Error + 'static), _: SoftAccess) {
        self.report(error, "soft_read");
    }
}

impl ProjectSettings for World {
    fn backlog_display(&self) -> BacklogDisplay {
        BacklogDisplay {
            priorities: self.part("priorities"),
            label_colors: self.part("labelColors"),
        }
    }
}

pub(super) fn agent_state(name: &str) -> TaskAgentState {
    match name {
        "running" => TaskAgentState::Running,
        "starting" => TaskAgentState::Starting,
        "queued" => TaskAgentState::Queued,
        "suspended" => TaskAgentState::Suspended,
        "none" => TaskAgentState::None,
        other => panic!("no state {other}"),
    }
}

impl TaskAgents for World {
    fn run_groups(&self) -> RunGroupOf {
        let groups: IndexMap<String, RunGroup> = self.part("groups");
        Box::new(move |id| groups.get(id).copied().unwrap_or(RunGroup::Parked))
    }

    fn state(&self, task: &Task, _: Option<SwimlaneRole>) -> TaskAgentState {
        self.entry("states", &task.id)
            .map_or(TaskAgentState::None, |state| agent_state(state.as_str().unwrap()))
    }
}

pub(super) fn running_work(value: &Value) -> TaskRunningWork {
    let worktree = value["worktree"].as_object().map(|worktree| {
        if worktree["readable"] == json!(false) {
            return TaskWorktreeRead::Unreadable;
        }
        TaskWorktreeRead::Read {
            branch: worktree["branch"].as_str().map(str::to_owned),
            base_branch: worktree["baseBranch"].as_str().unwrap().to_owned(),
            commits_not_on_base: worktree["commitsNotOnBase"].as_u64(),
            uncommitted_files: worktree["uncommittedFiles"].as_u64().unwrap(),
        }
    });
    TaskRunningWork {
        live_agent: value["liveAgent"].as_bool().unwrap(),
        worktree,
    }
}

impl RunningWork for World {
    fn read<'a>(
        &'a self,
        task: &'a Task,
        project_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<TaskRunningWork, Failure>> {
        Box::pin(async move {
            self.note_wait(json!(["running-work", task.id, project_id])).await;
            let work = self.entry("work", &task.id).ok_or("No running work.")?;
            Ok(running_work(&work))
        })
    }

    fn approval<'a>(
        &'a self,
        caller_session_id: &'a str,
        tasks: &'a [ApprovalTask],
    ) -> LocalBoxFuture<'a, Result<OwnerApproval, Failure>> {
        Box::pin(async move {
            let asked = tasks.iter().map(|task| {
                json!({ "taskId": task.task_id, "displayId": task.display_id, "projectId": task.project_id })
            });
            let asked: Vec<Value> = asked.collect();
            self.note_wait(json!(["approval", caller_session_id, asked]))
                .await;
            let approval: Value = self.part("approval");
            Ok(match approval["kind"].as_str().ok_or("No approval.")? {
                "approved" => OwnerApproval::Approved,
                "refused" => OwnerApproval::Refused,
                _ => OwnerApproval::Unapproved {
                    reply: approval["reply"].as_str().unwrap().to_owned(),
                },
            })
        })
    }
}

pub(super) fn task_knowledge(value: &Value) -> TaskKnowledge {
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    let count = |value: &Value| usize::try_from(value.as_u64().unwrap()).unwrap();
    TaskKnowledge {
        summary: value["summary"].as_object().map(|summary| TaskSummary {
            text: text(&summary["text"]),
            written_at: text(&summary["writtenAt"]),
        }),
        commits: value["commits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|commit| KnownCommit {
                sha: text(&commit["sha"]),
                subject: text(&commit["subject"]),
                committed_at: text(&commit["committedAt"]),
            })
            .collect(),
        commit_count: count(&value["commitCount"]),
        changed_files: value["changedFiles"]
            .as_array()
            .unwrap()
            .iter()
            .map(text)
            .collect(),
        changed_file_count: count(&value["changedFileCount"]),
    }
}

/// What the index answers. It knows nothing unless the world says so.
pub(super) fn knowledge_read(known: &Value) -> TaskKnowledgeRead {
    if known["indexOn"] == json!(false) {
        return TaskKnowledgeRead::IndexOff;
    }
    let by_task = known["byTask"].as_object().into_iter().flatten();
    TaskKnowledgeRead::IndexOn {
        summaries_on: known["summariesOn"].as_bool().unwrap_or(true),
        by_task: by_task
            .map(|(id, value)| (id.clone(), task_knowledge(value)))
            .collect(),
    }
}

impl Knowledge for World {
    fn of_tasks<'a>(&'a self, task_ids: &'a [String]) -> LocalBoxFuture<'a, TaskKnowledgeRead> {
        Box::pin(async move {
            self.note_wait(json!(["knowledge", task_ids])).await;
            knowledge_read(&self.part::<Value>("knowledge"))
        })
    }
}

struct TestApp {
    world: Rc<World>,
    app: Rc<App>,
}

impl TestApp {
    fn new(state: Map<String, Value>) -> Self {
        let stamps = Rc::new(TestStamps::default());
        let databases = ["a", "b"].map(|id| {
            let connection = project_in_memory(&*stamps).unwrap();
            for statement in state
                .get("rows")
                .and_then(|rows| rows.get(id)?.as_array())
                .into_iter()
                .flatten()
            {
                connection.execute_batch(statement.as_str().unwrap()).unwrap();
            }
            (id.to_owned(), Rc::new(connection))
        });
        let world = Rc::new(World {
            state: RefCell::new(state),
            log: RefCell::default(),
            databases: databases.into(),
            holds: Rc::default(),
        });
        let app = Rc::new(App {
            stamps,
            failure_log: world.clone(),
            databases: world.clone(),
            settings: world.clone(),
            agents: world.clone(),
            running_work: world.clone(),
            knowledge: world.clone(),
        });
        Self { world, app }
    }

    fn context(&self) -> CommandContext {
        let caller: Value = self.world.part("caller");
        let text = |name: &str| caller[name].as_str().map(str::to_owned);
        CommandContext {
            project_id: "a".to_owned(),
            app: self.app.clone(),
            caller: Caller {
                task_id: text("callerTaskId"),
                session_id: text("callerSessionId"),
                is_agent: caller["callerKind"] == json!("agent"),
            },
        }
    }

    /// One command, and what it left behind.
    async fn step(&self, command: &str, params: &Map<String, Value>) -> Map<String, Value> {
        let mut entry = Map::new();
        let answer = run(command, params, &self.context()).await;
        match answer.unwrap_or_else(|| panic!("no command {command}")) {
            Ok(answer) => entry.insert("answer".to_owned(), json!(answer)),
            Err(error) => entry.insert("threw".to_owned(), json!(error.to_string())),
        };
        // What the command starts and does not wait for.
        for _ in 0..100 {
            tokio::task::yield_now().await;
        }
        assert_eq!(self.world.holds.get(), 0, "{command} keeps a database");
        let asked = self.world.log.take();
        if !asked.is_empty() {
            entry.insert("asked".to_owned(), Value::Array(asked));
        }
        entry
    }
}

/// Runs a test the way the app runs commands: on one thread.
pub(super) fn on_one_thread<T>(work: impl Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    tokio::task::LocalSet::new().block_on(&runtime, work)
}

/// Repeats every list of commands of a recording.
pub(super) fn replay(fixture: &str) {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture) {
        let app = TestApp::new(case.argument(0));
        let steps: Vec<Vec<Value>> = case.argument(1);
        let left = on_one_thread(async {
            let mut before = app.world.tables();
            let mut left = Vec::new();
            for step in steps {
                let command = step[0].as_str().unwrap();
                if command == "sql" {
                    for statement in &step[1..] {
                        let database = &app.world.databases["a"];
                        database.execute_batch(statement.as_str().unwrap()).unwrap();
                    }
                    before = app.world.tables();
                    continue;
                }
                let members = |index: usize| step.get(index).and_then(Value::as_object).cloned();
                app.world
                    .state
                    .borrow_mut()
                    .extend(members(2).unwrap_or_default());
                let mut entry = app.step(command, &members(1).unwrap_or_default()).await;
                let after = app.world.tables();
                let changed: Map<String, Value> = after
                    .iter()
                    .map(|(id, is)| (id.clone(), changes(&before[id], is)))
                    .filter(|(_, changed)| !changed.is_empty())
                    .map(|(id, changed)| (id, Value::Object(changed)))
                    .collect();
                if !changed.is_empty() {
                    entry.insert("changed".to_owned(), Value::Object(changed));
                }
                before = after;
                left.push(entry);
            }
            left
        });
        case.assert_returns(&left);
    }
}

type Rows = BTreeMap<i64, Map<String, Value>>;
type Tables = BTreeMap<String, Rows>;

fn tables(connection: &Connection) -> Tables {
    let sql = "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'memory_chunks_fts%'";
    let mut statement = connection.prepare(sql).unwrap();
    let names = statement.query_map([], |row| row.get::<_, String>(0)).unwrap();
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
                ValueRef::Text(text) => json!(std::str::from_utf8(text).unwrap()),
                ValueRef::Blob(bytes) => json!(bytes),
            };
            values.insert(column.clone(), value);
        }
        Ok((row.get(0)?, values))
    });
    rows.unwrap().collect::<Result<_, _>>().unwrap()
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
