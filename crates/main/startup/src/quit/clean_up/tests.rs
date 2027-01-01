//! Quits that were recorded from the original, on real tables in memory.

use super::*;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::run_uptime::QuitBy;
use kangentic_database::project_in_memory_of_0_74_0;
use kangentic_port_fixtures::load;
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::Database;
use serde::Deserialize;
use serde_json::Value;
use std::cell::{Cell, RefCell};

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Quit {
    sql: IndexMap<String, Vec<String>>,
    sessions: Vec<Session>,
    throws: Vec<String>,
    never_ran: Vec<String>,
    ephemeral: bool,
    restarts: bool,
    open: Option<String>,
    allow_grace: bool,
    quit_by: Option<String>,
}

/// The time of the recordings, and ids that count up from 1.
#[derive(Default)]
struct CountedStamps(Cell<u32>);

impl Stamps for CountedStamps {
    fn now(&self) -> String {
        "2026-12-23T09:08:07.654Z".to_owned()
    }

    fn new_id(&self) -> String {
        self.0.set(self.0.get() + 1);
        format!("00000000-0000-4000-8000-{:012}", self.0.get())
    }
}

struct App {
    quit: Quit,
    databases: IndexMap<String, Rc<Connection>>,
    done: RefCell<Vec<Value>>,
}

impl App {
    fn step(&self, name: &str, noted: Value) -> Result<(), StepError> {
        self.done.borrow_mut().push(noted);
        if self.quit.throws.iter().any(|step| step == name) {
            return Err(format!("{name} failed").into());
        }
        Ok(())
    }

    /// A step that cannot fail here. It panics where the original threw.
    fn sure_step(&self, name: &str, noted: Value) {
        self.step(name, noted).unwrap();
    }
}

impl CleanUpApp for App {
    fn run(&self, step: CleanUpStep) -> Result<(), StepError> {
        self.step(step.name(), json!(step.name()))
    }

    fn record_abandoned_launches(&self, launches: &[Tags]) -> Result<(), StepError> {
        let name = "recordAbandonedLaunches";
        self.step(name, json!([name, launches]))
    }

    fn open_project_id(&self) -> Option<String> {
        self.quit.open.clone()
    }

    fn delete_project_from_index(&self, project_id: &str) -> Result<(), StepError> {
        let name = "deleteEphemeralProject";
        self.step(name, json!([name, project_id]))
    }
}

impl EndingSessions for App {
    fn list(&self) -> Vec<Session> {
        self.quit.sessions.clone()
    }

    fn agent_never_ran(&self, session_id: &str) -> bool {
        self.quit.never_ran.iter().any(|id| id == session_id)
    }

    fn abandoned_launch_tags(&self, quit_by: &str) -> Vec<Tags> {
        vec![
            [("quit_by".to_owned(), quit_by.to_owned())]
                .into_iter()
                .collect(),
        ]
    }

    fn kill_all(&self, allow_grace: bool) -> PtyKillReport {
        self.sure_step("killAll", json!(["killAll", allow_grace]));
        PtyKillReport {
            pids: vec![4242],
            killed_count: 2,
            deferred_count: 1,
        }
    }

    fn dispose(&self) {
        let name = "sessionManager.dispose";
        self.sure_step(name, json!(name));
    }
}

impl LastUsage for App {
    fn capture_session(&self, session: &Session, record: &SessionRecord) {
        let noted = json!([
            "captureSession",
            session.id,
            record.id,
            record.started_at,
            record.session_type
        ]);
        self.sure_step("captureSession", noted);
    }

    fn capture_workflow_agent(&self, session: &Session) {
        self.sure_step(
            "captureWorkflowAgent",
            json!(["captureWorkflowAgent", session.id]),
        );
    }

    fn capture_design_agent(&self, _: &Connection, session: &Session) {
        self.sure_step(
            "captureDesignAgent",
            json!(["captureDesignAgent", session.id]),
        );
    }
}

fn hold(connection: Rc<Connection>) -> Database {
    let again = connection.clone();
    Database::new(connection, move || Ok(hold(again.clone())))
}

impl Databases for App {
    fn get(&self, project_id: &str) -> Result<Database, WorkflowError> {
        self.open(project_id).ok_or(WorkflowError::DatabaseClosed)
    }

    fn existing(&self, project_id: &str) -> Result<Option<Database>, WorkflowError> {
        Ok(self.open(project_id))
    }

    fn open(&self, project_id: &str) -> Option<Database> {
        self.databases.get(project_id).cloned().map(hold)
    }

    fn peek(
        &self,
        _: &str,
        _: &mut dyn FnMut(&Connection) -> Result<(), WorkflowError>,
    ) -> Result<(), WorkflowError> {
        unreachable!()
    }
}

/// The browser of an agent that never ran holds nothing.
struct NoBrowser;

impl BrowserHolds for NoBrowser {
    fn destroy_lanes(&self, _: &str) -> Result<(), Caught> {
        Ok(())
    }

    fn clear_pane_reasons(&self, _: &str) {}

    fn release_overrides(&self, _: &str) {}
}

fn rows(database: &Connection, columns: &[&str], table: &str) -> Vec<Value> {
    let query = format!("SELECT {} FROM {table} ORDER BY id", columns.join(", "));
    let mut statement = database.prepare(&query).unwrap();
    let rows = statement.query_map([], |row| {
        let cells = columns.iter().enumerate().map(|(index, column)| {
            let text: Option<String> = row.get(index)?;
            Ok(((*column).to_owned(), json!(text)))
        });
        cells.collect::<rusqlite::Result<serde_json::Map<_, _>>>()
    });
    rows.unwrap()
        .map(|row| Value::Object(row.unwrap()))
        .collect()
}

const SESSION_COLUMNS: [&str; 7] = [
    "id",
    "status",
    "suspended_at",
    "suspended_by",
    "exited_at",
    "agent_session_id",
    "agent_never_ran_at",
];

fn run(quit: Quit) -> Value {
    let stamps = Rc::new(CountedStamps::default());
    let mut databases = IndexMap::new();
    for (project, statements) in &quit.sql {
        let database = project_in_memory_of_0_74_0(&*stamps).unwrap();
        for statement in statements {
            database.execute_batch(statement).unwrap();
        }
        databases.insert(project.clone(), Rc::new(database));
    }
    // It has no tables.
    let empty = Rc::new(Connection::open_in_memory().unwrap());
    databases.insert("nowhere".to_owned(), empty);
    let options = CleanUpOptions {
        allow_grace: quit.allow_grace,
        is_restart: quit.restarts,
    };
    let is_ephemeral = quit.ephemeral;
    let quit_cause = Arc::new(QuitCause::default());
    if let Some(by) = quit.quit_by.as_deref().and_then(QuitBy::from_text) {
        quit_cause.note(by);
    }
    let app = Rc::new(App {
        quit,
        databases,
        done: RefCell::default(),
    });
    let parts = CleanUpParts {
        app: app.clone(),
        sessions: app.clone(),
        databases: app.clone(),
        stamps,
        browser: Rc::new(NoBrowser),
        usage: app.clone(),
        quit_cause,
        is_ephemeral,
    };
    let report = clean_up(&parts, options);
    let projects = app.quit.sql.keys().map(|project| {
        let database = &app.databases[project];
        let tasks = rows(database, &["id", "session_id"], "tasks");
        json!([project, rows(database, &SESSION_COLUMNS, "sessions"), tasks])
    });
    json!({
        "done": app.done.take(),
        "report": {
            "pids": report.pids,
            "killedCount": report.killed_count,
            "deferredCount": report.deferred_count,
        },
        "rows": projects.collect::<Vec<_>>(),
    })
}

/// The terminals, for which all that counts is what the disk says when their end begins.
struct ReadsAtTheEnd {
    sessions: Vec<Session>,
    reader: Connection,
    noted: RefCell<Vec<Value>>,
}

impl EndingSessions for ReadsAtTheEnd {
    fn list(&self) -> Vec<Session> {
        self.sessions.clone()
    }

    fn agent_never_ran(&self, _: &str) -> bool {
        false
    }

    fn abandoned_launch_tags(&self, _: &str) -> Vec<Tags> {
        Vec::new()
    }

    fn kill_all(&self, _: bool) -> PtyKillReport {
        let noted = rows(&self.reader, &["status", "suspended_by"], "sessions");
        self.noted.replace(noted);
        PtyKillReport::default()
    }

    fn dispose(&self) {}
}

/// Another program holds the database when the quit begins. The system can end the app while the
/// terminals close, and the next start still goes on with each agent.
// runs-here: the terminals are a fake that only reads the database.
#[test]
fn every_agent_is_noted_on_the_disk_before_the_first_terminal_ends() {
    const AGENTS: usize = 20;
    const HELD_FOR: std::time::Duration = std::time::Duration::from_millis(100);
    let folder = tempfile::tempdir().unwrap();
    let guard = kangentic_run_guard::RunGuard::new(folder.path()).unwrap();
    let stamps = Rc::new(CountedStamps::default());
    let open = || kangentic_database::open_project(&guard, "p", None, &*stamps).unwrap();
    let database = open();
    for number in 0..AGENTS {
        let statements = format!(
            "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at,
                                display_id, session_id)
             SELECT 't-{number}', 't', id, 0, 't', 't', {number} + 1, 's-{number}'
             FROM swimlanes LIMIT 1;
             INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at, status,
                                   agent_session_id)
             VALUES ('s-{number}', 't-{number}', 'claude_agent', 'claude', '/repo', 't', 'running',
                     'c-{number}');"
        );
        database.execute_batch(&statements).unwrap();
    }
    let session = |number| {
        serde_json::from_value(json!({
            "id": format!("s-{number}"), "taskId": format!("t-{number}"), "projectId": "p",
            "pid": 1, "status": "running", "shell": "bash", "cwd": "/p", "startedAt": "t",
            "exitCode": null, "resuming": false, "agentSessionId": null, "accountId": null,
        }))
        .unwrap()
    };
    let terminals = Rc::new(ReadsAtTheEnd {
        sessions: (0..AGENTS).map(session).collect(),
        reader: open(),
        noted: RefCell::default(),
    });
    let app = Rc::new(App {
        quit: Quit::default(),
        databases: IndexMap::from([("p".to_owned(), Rc::new(database))]),
        done: RefCell::default(),
    });
    let parts = CleanUpParts {
        app: app.clone(),
        sessions: terminals.clone(),
        databases: app.clone(),
        stamps: stamps.clone(),
        browser: Rc::new(NoBrowser),
        usage: app,
        quit_cause: Arc::default(),
        is_ephemeral: false,
    };

    let other = open();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let holding = std::thread::spawn(move || {
        std::thread::sleep(HELD_FOR);
        other.execute_batch("COMMIT").unwrap();
    });
    let options = CleanUpOptions {
        allow_grace: true,
        is_restart: false,
    };
    let _ = clean_up(&parts, options);
    holding.join().unwrap();

    let paused = json!({ "status": "suspended", "suspended_by": "system" });
    assert_eq!(terminals.noted.take(), vec![paused; AGENTS]);
}

// runs-here: the sessions and the app are fakes, and `run` shares its name with a function the scan suspects
#[test]
fn cleans_up_as_the_original() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "clean-up") {
        case.assert_returns(&run(case.argument(0)));
    }
}

/// An app whose first two steps panic, each with another kind of text.
#[derive(Default)]
struct Panics(RefCell<Vec<&'static str>>);

impl CleanUpApp for Panics {
    fn run(&self, step: CleanUpStep) -> Result<(), StepError> {
        self.0.borrow_mut().push(step.name());
        match step {
            CleanUpStep::FlushProjectSettings => panic!("the disk is full: {}", 28),
            CleanUpStep::ClearPendingTimers => panic!("no timers"),
            _ => Ok(()),
        }
    }

    fn record_abandoned_launches(&self, _: &[Tags]) -> Result<(), StepError> {
        Ok(())
    }

    fn open_project_id(&self) -> Option<String> {
        None
    }

    fn delete_project_from_index(&self, _: &str) -> Result<(), StepError> {
        Ok(())
    }
}

// runs-here: the sessions and the app are fakes that end nothing.
#[test]
fn a_step_that_panics_is_named_and_the_terminals_still_end() {
    let (_listening, lines) = crate::testing::listen();
    let app = Rc::new(Panics::default());
    let others = Rc::new(App {
        quit: Quit::default(),
        databases: IndexMap::new(),
        done: RefCell::default(),
    });
    let parts = CleanUpParts {
        app: app.clone(),
        sessions: others.clone(),
        databases: others.clone(),
        stamps: Rc::new(CountedStamps::default()),
        browser: Rc::new(NoBrowser),
        usage: others,
        quit_cause: Arc::default(),
        is_ephemeral: false,
    };
    let report = clean_up(&parts, CleanUpOptions::default());
    assert_eq!(report.killed_count, 2);
    assert_eq!(app.0.borrow().last(), Some(&"closeAll"));
    let lines = lines.lock().unwrap();
    for told in [
        "flushProjectSettings the disk is full: 28",
        "clearPendingTimers no timers",
    ] {
        let told = format!("[SHUTDOWN] cleanup:step-failed {told}");
        assert!(lines.contains(&told), "{lines:?}");
    }
}
