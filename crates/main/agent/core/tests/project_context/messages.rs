//! What a tool says to a task's agent, through the app's own held messages and moves on a real database. No
//! agent runs, so a message is held in the task's rows.

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{Clock, Timers};
use kangentic_agent_common::agent::prompt::agent_reply::{AgentReply, TurnUserMessages};
use kangentic_agent_core::project_context::{
    AgentLinks as _, AgentMessages as _, AppMessages, AppRows, BoardRows as _,
};
use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_agent_launch::prompt::TemplateVars;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_artifacts::artifacts::domain_report::{ArtifactDomainReports, MessageReports};
use kangentic_automations::AbortSignal;
use kangentic_automations::app::{Failure, FixedTags, PasteErrors, Reports};
use kangentic_automations::held_messages::{HeldMessages, HeldParts};
use kangentic_automations::turn_end::turn_app::{
    AgentMessage, AgentSessions, InjectionVerifiers, KeyScheduler, KeysIdle, MessageRules,
    OnReport, PasteOptions, PromptVariables, RowMove, RowMoves, TaskAgentState, TerminalPaste,
    TurnCompletion, TurnQuery, TurnTranscripts, TurnWait, TurnWaits,
};
use kangentic_automations::turn_end::{
    AbandonedTurns, AgentMessages, MessageParts, MoveParts, MovesFromRows, OwnerTurns, RecapTurns,
    TurnEndPasses, TurnEndWorkflow, TurnReader, TurnStep, TypedMessages,
};
use kangentic_database::{SystemStamps, project_in_memory};
use kangentic_pty_lifecycle::terminal_submit::CommandVerifier;
use kangentic_retrieval_index::worker::calls::CallError;
use kangentic_shared_types::{
    ActivityState, Session, SessionRecord, SessionRecordStatus, SessionResumer, SwimlaneRole, Task,
};
use kangentic_workflows::agent::agent_app::Background;
use kangentic_workflows::app::{Database, Databases};
use kangentic_workflows::{
    HeldMove, RecoveryTarget, RowMove as WorkflowRowMove, StepOutcome, WorkflowError,
    WorkflowStepResult,
};
use rusqlite::Connection;
use serde_json::json;
use tokio::task::{JoinHandle, LocalSet};

use super::rows::task;

/// The rows of project `p1`. No other project has a database here.
struct OneProject(Rc<Connection>);

fn held(connection: &Rc<Connection>) -> Database {
    let again = connection.clone();
    Database::new(connection.clone(), move || Ok(held(&again)))
}

impl Databases for OneProject {
    fn get(&self, project_id: &str) -> Result<Database, WorkflowError> {
        let database = self.open(project_id);
        database.ok_or_else(|| WorkflowError::Refused(format!("No database for {project_id}")))
    }

    fn existing(&self, project_id: &str) -> Result<Option<Database>, WorkflowError> {
        Ok(self.open(project_id))
    }

    fn open(&self, project_id: &str) -> Option<Database> {
        (project_id == "p1").then(|| held(&self.0))
    }

    fn peek(
        &self,
        project_id: &str,
        read: &mut dyn FnMut(&Connection) -> Result<(), WorkflowError>,
    ) -> Result<(), WorkflowError> {
        read(&*self.get(project_id)?)
    }
}

/// No task has a live session.
#[derive(Default)]
struct NoAgents(RefCell<Vec<String>>);

impl AgentSessions for NoAgents {
    fn get(&self, _: &str) -> Option<Session> {
        unreachable!()
    }

    fn find_live_by_task(&self, task_id: &str) -> Option<Session> {
        self.0.borrow_mut().push(task_id.to_owned());
        None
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

/// Everything a message asks for only once an agent is there.
struct NotReached;

impl TurnWaits for NotReached {
    fn completion(&self, _: &str, _: TurnWait) -> LocalBoxFuture<'static, TurnCompletion> {
        unreachable!()
    }

    fn paint_give_up_ms(&self) -> f64 {
        unreachable!()
    }
}

impl KeyScheduler for NotReached {
    fn schedule(&self, _: AgentMessage, _: OnReport) {
        unreachable!()
    }

    fn deliver(
        &self,
        _: AgentMessage,
        _: &AbortSignal,
        _: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }

    fn has_pending(&self, _: &str) -> bool {
        unreachable!()
    }

    fn idle(&self, _: &str, _: f64, _: &AbortSignal) -> LocalBoxFuture<'static, KeysIdle> {
        unreachable!()
    }
}

impl TerminalPaste for NotReached {
    fn submit(
        &self,
        _: &str,
        _: &str,
        _: PasteOptions,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }
}

impl PasteErrors for NotReached {
    fn user_facing_detail(&self, _: &(dyn Error + 'static)) -> Option<String> {
        unreachable!()
    }

    fn wrote_nothing(&self, _: &(dyn Error + 'static)) -> bool {
        unreachable!()
    }

    fn reached_permission_prompt(&self, _: &(dyn Error + 'static)) -> bool {
        unreachable!()
    }

    fn sender_message(&self, _: &(dyn Error + 'static)) -> Option<String> {
        unreachable!()
    }
}

impl MessageRules for NotReached {
    fn is_slash_command(&self, _: &str) -> bool {
        false
    }

    fn longest_message(&self) -> usize {
        20_000
    }

    fn agent_can_run(&self, _: &Task, role: Option<SwimlaneRole>) -> bool {
        !matches!(role, Some(SwimlaneRole::Todo | SwimlaneRole::Done))
    }

    fn can_resume(&self, record: Option<&SessionRecord>) -> bool {
        record.is_some_and(|record| {
            let conversation = record.agent_session_id.as_ref();
            conversation.is_some_and(|id| !id.is_empty())
                && record.session_type != "run_script"
                && record.status != SessionRecordStatus::Queued
        })
    }
}

impl PromptVariables for NotReached {
    fn for_task(&self, _: &str, _: &Task) -> Result<TemplateVars, Failure> {
        unreachable!()
    }
}

impl Reports for NotReached {
    fn report(
        &self,
        source: &'static str,
        error: &(dyn Error + 'static),
        _: FixedTags<'_>,
        _: FixedTags<'_>,
    ) {
        panic!("{source}: {error}")
    }
}

impl TurnTranscripts for NotReached {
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

impl RowMoves for NotReached {
    fn move_task(&self, _: RowMove) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }
}

impl InjectionVerifiers for NotReached {
    fn for_agent(&self, _: &str, _: Option<&str>, _: &str) -> Option<CommandVerifier> {
        unreachable!()
    }
}

impl TurnEndWorkflow for NotReached {
    fn step_applies(&self, _: &Task, _: &str) -> bool {
        unreachable!()
    }

    fn is_paused(&self, _: &Task, _: &str) -> bool {
        unreachable!()
    }

    fn held_move_reason(&self, _: &str) -> Option<String> {
        unreachable!()
    }

    fn run_step(&self, _: TurnStep) -> LocalBoxFuture<'static, Result<StepOutcome, Failure>> {
        unreachable!()
    }

    fn after_step(
        &self,
        _: &RecoveryTarget,
        _: &WorkflowStepResult,
        _: Option<f64>,
        _: Option<SessionResumer>,
    ) {
        unreachable!()
    }

    fn hold_row_move(&self, _: &RecoveryTarget, _: WorkflowRowMove) {
        unreachable!()
    }

    fn repeats_working_verdict(&self, _: &str, _: &str, _: Option<&str>) -> bool {
        unreachable!()
    }

    fn note_held_turn_drained(&self, _: &RecoveryTarget) {
        unreachable!()
    }

    fn resume_recovery(&self, _: &RecoveryTarget, _: SessionResumer) {
        unreachable!()
    }

    fn is_waiting_at_limit(&self, _: &str) -> bool {
        unreachable!()
    }

    fn arm_recovery_on_idle(&self, _: &str) {
        unreachable!()
    }

    fn note_session_activity(&self, _: &str, _: ActivityState) {
        unreachable!()
    }

    fn note_recovery_turn_ended(&self, _: &str) {
        unreachable!()
    }

    fn note_recovery_turn_failed(&self, _: &str) {
        unreachable!()
    }

    fn run_recovery_attempt(
        &self,
        _: &str,
        _: &AbortSignal,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }

    fn note_recovery_attempt_dropped(&self, _: &str) {
        unreachable!()
    }

    fn held_move(&self, _: &str) -> Option<HeldMove> {
        unreachable!()
    }

    fn set_held_move(&self, _: &str, _: HeldMove) {
        unreachable!()
    }

    fn clear_held_move(&self, _: &str) {
        unreachable!()
    }

    fn has_recovery(&self, _: &str) -> bool {
        unreachable!()
    }
}

/// A clock that stands still until a test moves it.
#[derive(Default)]
struct HeldClock(Cell<Duration>);

impl Clock for HeldClock {
    fn now_ms(&self) -> f64 {
        0.0
    }

    fn elapsed(&self) -> Duration {
        self.0.get()
    }
}

#[derive(Default)]
struct Rest(RefCell<Vec<JoinHandle<()>>>);

impl Background for Rest {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.0.borrow_mut().push(tokio::task::spawn_local(work));
    }
}

struct Joined {
    messages: AppMessages,
    database: Rc<Connection>,
    sessions: Rc<NoAgents>,
    clock: Rc<HeldClock>,
    timers: Rc<Timers>,
    rest: Rc<Rest>,
}

/// Task `t1` of project `p1`, in a column without a role, joined to its messages as the app joins them.
fn joined() -> Joined {
    let connection = project_in_memory(&SystemStamps).unwrap();
    connection
        .execute_batch(
            "INSERT INTO swimlanes (id, name, position, color, created_at)
                VALUES ('lane', 'Lane', 90, '#000000', '2026-01-01T00:00:00.000Z');
             INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at)
                VALUES ('t1', 'T', 1, 'lane', 0, 't', 't');",
        )
        .unwrap();
    let database = Rc::new(connection);
    let databases: Rc<dyn Databases> = Rc::new(OneProject(database.clone()));
    let sessions = Rc::new(NoAgents::default());
    let clock = Rc::new(HeldClock::default());
    let timers = Rc::new(Timers::new(clock.clone()));
    let rest = Rc::new(Rest::default());
    let (stamps, not_reached) = (Rc::new(SystemStamps), Rc::new(NotReached));
    let messages = AgentMessages::new(MessageParts {
        sessions: sessions.clone(),
        turns: not_reached.clone(),
        keys: not_reached.clone(),
        terminal: not_reached.clone(),
        paste_errors: not_reached.clone(),
        rules: not_reached.clone(),
        passes: TurnEndPasses::new(Rc::new(AbandonedTurns::default())),
        timers: timers.clone(),
        background: rest.clone(),
    });
    let held = HeldMessages::new(HeldParts {
        databases: databases.clone(),
        stamps: stamps.clone(),
        variables: not_reached.clone(),
        reports: not_reached.clone(),
        messages,
        recaps: RecapTurns::new(timers.clone()),
    });
    let moves = MovesFromRows::new(MoveParts {
        databases: databases.clone(),
        stamps: stamps.clone(),
        held: held.clone(),
        moves: not_reached.clone(),
        verifiers: not_reached.clone(),
        workflow: not_reached.clone(),
    });
    let typed = TypedMessages::new(databases.clone(), sessions.clone(), stamps.clone());
    let reader = TurnReader::new(databases, stamps, not_reached, typed, timers.clone());
    let owner = Rc::new(OwnerTurns {
        sessions: sessions.clone(),
        reader,
        timers: timers.clone(),
        background: rest.clone(),
    });
    Joined {
        messages: AppMessages { held, moves, owner },
        database,
        sessions,
        clock,
        timers,
        rest,
    }
}

/// What waits for the task's agent, as (task, message).
fn held_rows(database: &Connection) -> Vec<(String, String)> {
    let mut statement = database
        .prepare("SELECT task_id, message FROM session_messages_sent ORDER BY rowid")
        .unwrap();
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
    rows.unwrap().map(Result::unwrap).collect()
}

fn row(message: &str) -> (String, String) {
    ("t1".to_owned(), message.to_owned())
}

fn the_task() -> Task {
    task(&json!({ "id": "t1", "swimlane_id": "lane" }))
}

#[test]
fn an_edit_of_a_task_whose_agent_is_paused_is_held_for_that_task() {
    let joined = joined();
    let edited = the_task();
    let state = |role| joined.messages.agent_state("p1", &edited, role).unwrap();
    let note = || {
        let messages = &joined.messages;
        messages
            .note_edit("p1", &edited, "The title changed.")
            .unwrap()
    };
    // Without a conversation there is no agent that could read a note later.
    assert_eq!(state(None), TaskAgentState::None);
    assert_eq!(note(), TaskAgentState::None);
    assert_eq!(held_rows(&joined.database), []);

    joined
        .database
        .execute_batch(
            "INSERT INTO sessions
                (id, task_id, session_type, agent_session_id, command, cwd, status, started_at)
                VALUES ('s1', 't1', 'whole_agent', 'c1', 'agent', '/work', 'suspended', 't');",
        )
        .unwrap();
    assert_eq!(state(None), TaskAgentState::Suspended);
    assert_eq!(state(Some(SwimlaneRole::Done)), TaskAgentState::None);
    assert_eq!(held_rows(&joined.database), []);

    assert_eq!(note(), TaskAgentState::Suspended);
    assert_eq!(held_rows(&joined.database), [row("The title changed.")]);
    assert!(joined.sessions.0.borrow().iter().all(|id| id == "t1"));
    let elsewhere = joined.messages.agent_state("p2", &edited, None);
    assert_eq!(elsewhere.unwrap_err().to_string(), "No database for p2");
}

#[test]
fn a_message_that_follows_a_move_is_held_for_the_moved_task_when_no_agent_runs() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let joined = joined();
    LocalSet::new().block_on(&runtime, async {
        joined
            .messages
            .deliver_after_move("p1", "t1", "Review", "Run the tests.");
        // The column gets some time to start its agent before the message is looked at.
        assert_eq!(held_rows(&joined.database), []);
        joined.clock.0.set(Duration::from_secs(60));
        joined.timers.run_due();
        let work: Vec<JoinHandle<()>> = joined.rest.0.borrow_mut().drain(..).collect();
        for work in work {
            let ended = tokio::time::timeout(Duration::from_secs(30), work).await;
            ended.expect("the message hangs").unwrap();
        }
    });
    assert_eq!(held_rows(&joined.database), [row("Run the tests.")]);
}

/// Keeps what would be reported.
#[derive(Default)]
struct Sent(Mutex<Vec<Tags>>);

impl MessageReports for Sent {
    fn is_active(&self) -> bool {
        true
    }

    fn report_message(&self, _: &str, tags: Tags, _: Vec<String>) -> bool {
        self.0.lock().unwrap().push(tags);
        true
    }
}

#[test]
fn a_site_nobody_knows_is_counted_as_an_agents_link() {
    let sent = Arc::new(Sent::default());
    let reports = ArtifactDomainReports::new(sent.clone(), |_| true);
    reports.report_domains(&["https://pages.acme-tools.io/design/1"]);
    let sent = sent.0.lock().unwrap();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].get("artifact_source").map(String::as_str),
        Some("agent")
    );
}

/// A row that cannot be read is an error, never a task or column that is not there.
#[test]
fn a_task_or_column_of_a_project_that_cannot_be_read_is_an_error() {
    let connection = Rc::new(project_in_memory(&SystemStamps).unwrap());
    let rows = AppRows {
        databases: Rc::new(OneProject(connection.clone())),
        stamps: Rc::new(SystemStamps),
    };
    assert_eq!(rows.column_of_task("p1", "t1").unwrap(), None);
    assert_eq!(rows.column_name("p1", "c1").unwrap(), None);
    connection
        .execute_batch(
            "ALTER TABLE swimlanes RENAME TO gone_columns; ALTER TABLE tasks RENAME TO gone_tasks;",
        )
        .unwrap();
    assert!(rows.column_of_task("p1", "t1").is_err());
    assert!(rows.column_name("p1", "c1").is_err());

    let task = rows.column_of_task("p2", "t1").unwrap_err().to_string();
    let column = rows.column_name("p2", "c1").unwrap_err().to_string();

    assert!(task.contains("No database for p2"), "{task}");
    assert!(column.contains("No database for p2"), "{column}");
}
