//! What a start tells the automations of a session's turns, and what it asks the workflows.

use std::error::Error;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{Clock, Timers};
use kangentic_agent_common::agent::prompt::agent_reply::{AgentReply, TurnUserMessages};
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_automations::AbortSignal;
use kangentic_automations::app::{Failure, FixedTags, Reports};
use kangentic_automations::turn_end::turn_app::{AgentSessions, TurnQuery, TurnTranscripts};
use kangentic_automations::turn_end::{CarriedTurns, RecapTurns, TurnReader, TypedMessages};
use kangentic_database::project_in_memory_of_0_74_0;
use kangentic_db_repositories::{SessionRepository, typed_message_key};
use kangentic_retrieval_index::worker::calls::CallError;
use kangentic_shared_types::Session;
use kangentic_transition_engine_session_startup::{StartupTurns, StartupWorkflows, TurnRecords};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::{Database, Databases};
use rusqlite::Connection;

use super::workflow_app::{Boards, CountingStamps};

struct StillClock;

impl Clock for StillClock {
    fn now_ms(&self) -> f64 {
        0.0
    }

    fn elapsed(&self) -> Duration {
        Duration::ZERO
    }
}

/// The one project `project`.
struct OneProject(Rc<Connection>);

fn database(connection: &Rc<Connection>) -> Database {
    let again = connection.clone();
    Database::new(connection.clone(), move || Ok(database(&again)))
}

impl Databases for OneProject {
    fn get(&self, project_id: &str) -> Result<Database, WorkflowError> {
        self.open(project_id).ok_or(WorkflowError::DatabaseClosed)
    }

    fn existing(&self, project_id: &str) -> Result<Option<Database>, WorkflowError> {
        Ok(self.open(project_id))
    }

    fn open(&self, project_id: &str) -> Option<Database> {
        (project_id == "project").then(|| database(&self.0))
    }

    fn peek(
        &self,
        project_id: &str,
        read: &mut dyn FnMut(&Connection) -> Result<(), WorkflowError>,
    ) -> Result<(), WorkflowError> {
        read(&*self.get(project_id)?)
    }
}

/// A start asks the running sessions nothing when it writes a turn down.
struct NoAgents;

impl AgentSessions for NoAgents {
    fn get(&self, _: &str) -> Option<Session> {
        unreachable!()
    }

    fn find_live_by_task(&self, _: &str) -> Option<Session> {
        unreachable!()
    }

    fn is_writable(&self, _: &str) -> bool {
        unreachable!()
    }

    fn is_agent_starting(&self, _: &str) -> bool {
        unreachable!()
    }

    fn agent_name(&self, _: &str) -> Option<String> {
        unreachable!()
    }

    fn command_folder(&self, _: &str) -> Option<String> {
        unreachable!()
    }

    fn queues_paste_mid_turn(&self, _: &str) -> bool {
        unreachable!()
    }

    fn is_in_bracketed_paste_mode(&self, _: &str) -> bool {
        unreachable!()
    }

    fn agent_launched(&self, _: &str, _: f64, _: &AbortSignal) -> LocalBoxFuture<'static, bool> {
        unreachable!()
    }

    fn agent_ready(&self, _: &str) -> LocalBoxFuture<'static, bool> {
        unreachable!()
    }

    fn input_ready(&self, _: &str, _: f64, _: &AbortSignal) -> LocalBoxFuture<'static, bool> {
        unreachable!()
    }

    fn read_pending_draft(
        &self,
        _: &str,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Failure>> {
        unreachable!()
    }

    fn current_turn_anchor(&self, _: &str) -> Option<TranscriptAnchor> {
        unreachable!()
    }
}

impl TurnTranscripts for NoAgents {
    fn final_reply(
        &self,
        _: TurnQuery,
        _: f64,
    ) -> LocalBoxFuture<'static, Result<Option<AgentReply>, CallError>> {
        unreachable!()
    }

    fn user_messages(
        &self,
        _: TurnQuery,
        _: f64,
    ) -> LocalBoxFuture<'static, Result<Option<TurnUserMessages>, CallError>> {
        unreachable!()
    }

    fn reports_user_messages(&self, _: &str) -> Option<bool> {
        unreachable!()
    }
}

impl Reports for NoAgents {
    fn report(
        &self,
        source: &'static str,
        error: &(dyn Error + 'static),
        _: FixedTags<'_>,
        _: FixedTags<'_>,
    ) {
        unreachable!("{source}: {error}");
    }
}

#[test]
fn a_start_writes_down_what_it_typed_marks_a_recap_and_hands_the_cut_off_turn_on() {
    let stamps = Rc::new(CountingStamps::default());
    let connection = Rc::new(project_in_memory_of_0_74_0(&*stamps).unwrap());
    connection
        .execute_batch(
            r#"PRAGMA foreign_keys = OFF;
            INSERT INTO sessions (id, task_id, session_type, agent_session_id, command, cwd, status, started_at, open_turn)
            VALUES ('old', 'task', 'claude_agent', 'conversation', 'c', '/', 'exited', 't',
                    '{"agentSessionId":"conversation","byteOffset":12,"startedAt":"2026-12-24T09:08:07.654Z"}'),
                   ('new', 'task', 'claude_agent', 'conversation', 'c', '/', 'running', 't', NULL);"#,
        )
        .unwrap();
    let databases = Rc::new(OneProject(connection.clone()));
    let timers = Rc::new(Timers::new(Rc::new(StillClock)));
    let typed = TypedMessages::new(databases.clone(), Rc::new(NoAgents), stamps.clone());
    let reader = TurnReader::new(
        databases,
        stamps.clone(),
        Rc::new(NoAgents),
        typed.clone(),
        timers.clone(),
    );
    let turns = TurnRecords {
        typed,
        recaps: RecapTurns::new(timers),
        carried: Rc::new(CarriedTurns {
            reader,
            reports: Rc::new(NoAgents),
        }),
    };

    turns.note_typed("project", "new", "Go on with the plan.");
    let noted: (String, String) = connection
        .query_row(
            "SELECT session_id, text_hash FROM session_typed_messages",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    let key = typed_message_key("Go on with the plan.").unwrap();
    assert_eq!(noted, ("new".to_owned(), key));

    turns.mark_recap("new");
    assert!(turns.recaps.is_expired("new"));
    assert!(!turns.recaps.is_expired("old"));

    let sessions = SessionRepository::new(&connection, &*stamps);
    turns.carry_interrupted_turn(&sessions, "old", "new");
    let carried: Option<String> = connection
        .query_row(
            "SELECT carried_owner_turn FROM sessions WHERE id = 'new'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let carried = carried.unwrap();
    assert!(carried.contains(r#""recordIds":["old"]"#), "{carried}");
}

#[test]
fn a_start_reads_the_workflow_of_a_task_from_the_tasks_project() {
    let boards = Boards::new();
    boards.sql(
        "a",
        "INSERT INTO workflows (id, title, state, created_at) VALUES ('running', 'r', 'running', 'w');
         INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at, workflow_id)
             SELECT 'task-r', 'Runs', 1, id, 0, '', '', 'running' FROM swimlanes LIMIT 1;",
    );
    let task = boards.task("a", "Runs");
    let found = |project_id: &str| {
        let workflow = StartupWorkflows::workflow_of_task(&boards.workflows, &task, project_id);
        workflow.ok().flatten().map(|workflow| workflow.id)
    };
    assert_eq!(found("a").as_deref(), Some("running"));
    assert_eq!(found("b"), None);
}
