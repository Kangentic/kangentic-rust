//! What is read of a turn, who asked for it, whether the task stopped, and the message that follows a move.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::agent::prompt::agent_reply::TurnUserMessages;
use kangentic_database::Stamps;
use kangentic_db_repositories::{
    CarriedOwnerTurn, SessionRepository, StoredTurnPosition, SwimlaneRepository, TaskRepository,
};
use kangentic_pty_lifecycle::terminal_submit::CommandVerifier;
use kangentic_shared_content::automations::final_line_match::UserMessageRead;
use kangentic_shared_types::{AutoCommandMode, ColumnAutomation, Swimlane, Task};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::{Database, Databases};
use rusqlite::Connection;
use serde_json::{Value, json};

use super::bench::{Answer, Bench, Values, hold, replay};
use super::cases;
use super::messages::{self, TestDatabases, World};
use super::runs::{Parts, query};
use super::terminal::{Terminal, anchor_of};
use super::workflow::TestWorkflow;
use crate::MoveRequest;
use crate::app::Failure;
use crate::conditions::condition_check::{
    ConditionAnswers, ConditionCheckGap, ConditionCheckGapCause, ConditionCheckOutcome,
};
use crate::held_messages::move_message_outcome::MoveMessageOutcome;
use crate::turn_end::turn_app::{
    AgentMessage, AgentSessions, InjectionVerifiers, RowMove, RowMoves,
};
use crate::turn_end::{
    CarriedTurns, ColumnStopJudgment, MessageToSession, MoveFromRow, MoveParts, MovesFromRows,
    OwnerTurns, StoppedTurn, TextObserver, TurnAnchored, TurnOfSession, TurnReader, TypedMessages,
    reads_carried_turn,
};

const FIRST_COLUMN: &str = "00000000-0000-4000-8000-000000000001";

/// The project `project`, one with no tables, and any other that is not open.
struct TestState {
    project: Rc<Connection>,
    empty: Rc<Connection>,
}

impl Databases for TestState {
    fn get(&self, project_id: &str) -> Result<Database, WorkflowError> {
        self.open(project_id).ok_or(WorkflowError::DatabaseClosed)
    }

    fn existing(&self, project_id: &str) -> Result<Option<Database>, WorkflowError> {
        self.get(project_id).map(Some)
    }

    fn open(&self, project_id: &str) -> Option<Database> {
        match project_id {
            "project" => Some(hold(&self.project)),
            "nowhere" => Some(hold(&self.empty)),
            _ => None,
        }
    }

    fn peek(
        &self,
        project_id: &str,
        read: &mut dyn FnMut(&Connection) -> Result<(), WorkflowError>,
    ) -> Result<(), WorkflowError> {
        read(&*self.get(project_id)?)
    }
}

impl TextObserver for Bench {
    fn given(&self, project_id: &str, session_id: &str, text: &str) {
        self.log(json!(["given", project_id, session_id, text]));
    }

    fn not_delivered(&self, project_id: &str, session_id: &str, text: &str) {
        self.log(json!(["not-delivered", project_id, session_id, text]));
    }
}

/// `handleTaskMove`: puts the task in its column, or where `lands_in` says.
#[derive(Default)]
pub(super) struct TestMoves {
    database: RefCell<Option<Rc<Connection>>>,
    pub(super) asked: RefCell<Vec<RowMove>>,
    lands_in: RefCell<Option<String>>,
    fails: RefCell<Option<String>>,
}

impl RowMoves for TestMoves {
    fn move_task(&self, row_move: RowMove) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let lands_in = self.lands_in.borrow().clone();
        let column = lands_in.unwrap_or_else(|| row_move.to_swimlane_id.clone());
        self.asked.borrow_mut().push(row_move);
        if let Some(error) = self.fails.borrow().clone() {
            return Box::pin(async { Err(error.into()) });
        }
        let database = self.database.borrow().clone().unwrap();
        let sql = "UPDATE tasks SET swimlane_id = ? WHERE id = 'task'";
        database.execute(sql, [column]).unwrap();
        Box::pin(async { Ok(()) })
    }
}

/// Gives a verifier when a test wants one, and writes down whom it was asked for.
#[derive(Default)]
pub(super) struct TestVerifiers {
    pub(super) has_one: Cell<bool>,
    pub(super) asked: RefCell<Vec<Value>>,
}

impl InjectionVerifiers for TestVerifiers {
    fn for_agent(
        &self,
        project_id: &str,
        agent: Option<&str>,
        task_id: &str,
    ) -> Option<CommandVerifier> {
        self.asked
            .borrow_mut()
            .push(json!([project_id, agent, task_id]));
        self.has_one.get().then(any_verifier)
    }
}

pub(super) fn any_verifier() -> CommandVerifier {
    Rc::new(|_, _, _| Box::pin(async { Ok(true) }))
}

pub(super) struct App {
    pub(super) inner: messages::App,
    pub(super) typed: Rc<TypedMessages>,
    pub(super) reader: Rc<TurnReader>,
    owners: Rc<OwnerTurns>,
    pub(super) carried: Rc<CarriedTurns>,
    pub(super) moves: Rc<MovesFromRows>,
    pub(super) row_moves: Rc<TestMoves>,
    pub(super) workflow: Rc<TestWorkflow>,
    pub(super) verifiers: Rc<TestVerifiers>,
    state: Rc<TestState>,
}

pub(super) fn read_json(read: &UserMessageRead) -> Value {
    let UserMessageRead::Readable {
        messages,
        carried_across_restart,
        interrupted_after,
    } = read
    else {
        return json!({ "readable": false });
    };
    let mut value = json!({ "readable": true, "messages": messages });
    if *carried_across_restart {
        value["carriedAcrossRestart"] = json!(true);
    }
    if let Some(interrupted_after) = interrupted_after {
        value["interruptedAfter"] = json!(interrupted_after);
    }
    value
}

pub(super) fn read_of(value: &Value) -> UserMessageRead {
    if value["readable"] != json!(true) {
        return UserMessageRead::Unreadable;
    }
    UserMessageRead::Readable {
        messages: serde_json::from_value(value["messages"].clone()).unwrap(),
        carried_across_restart: false,
        interrupted_after: None,
    }
}

fn carried_of(value: &Value) -> Option<CarriedOwnerTurn> {
    if value.is_null() {
        return None;
    }
    let position: StoredTurnPosition = serde_json::from_value(value.clone()).unwrap();
    Some(CarriedOwnerTurn {
        position,
        record_ids: serde_json::from_value(value["recordIds"].clone()).unwrap(),
    })
}

fn turn_of(value: &Value) -> TurnOfSession {
    TurnOfSession {
        project_id: "project".to_owned(),
        session_id: value["sessionId"].as_str().unwrap().to_owned(),
        agent_session_id: value["agentSessionId"].as_str().map(str::to_owned),
        transcript_anchor: anchor_of(&value["transcriptAnchor"]),
    }
}

/// A turn that asks the world, and is current for so many questions.
struct TestTurn {
    parts: Parts,
    current_for: Cell<usize>,
}

impl StoppedTurn for TestTurn {
    fn reply(&self) -> LocalBoxFuture<'_, Result<Option<String>, Failure>> {
        let answer = self.parts.ask("stop-reply", [], None);
        Box::pin(async move { Ok(answer.await?.as_str().map(str::to_owned)) })
    }

    fn user_messages(&self) -> LocalBoxFuture<'_, Result<UserMessageRead, Failure>> {
        let answer = self.parts.ask("stop-user", [], None);
        Box::pin(async move { Ok(read_of(&answer.await?)) })
    }

    fn check(
        &self,
        condition_rows: Vec<ColumnAutomation>,
        ask_needs_a_person: bool,
    ) -> LocalBoxFuture<'_, Result<ConditionCheckOutcome, Failure>> {
        let ids: Vec<&String> = condition_rows.iter().map(|row| &row.id).collect();
        let asked = [json!(ids), json!(ask_needs_a_person)];
        let answer = self.parts.ask("stop-check", asked, None);
        Box::pin(async move { Ok(outcome_of(&answer.await?)) })
    }

    fn is_still_current(&self) -> Result<bool, Failure> {
        let left = self.current_for.get();
        self.current_for.set(left.saturating_sub(1));
        Ok(left > 0)
    }
}

pub(super) fn outcome_of(answer: &Value) -> ConditionCheckOutcome {
    let call_id = answer["callId"].as_str().map(str::to_owned);
    if answer["ok"] == json!(true) {
        return Ok(ConditionAnswers {
            answers: serde_json::from_value(answer["answers"].clone()).unwrap(),
            agent_name: "claude".to_owned(),
            call_id,
        });
    }
    Err(ConditionCheckGap {
        reason: answer["reason"].as_str().unwrap().to_owned(),
        cause: match answer["cause"].as_str().unwrap() {
            "unavailable" => ConditionCheckGapCause::Unavailable,
            "failed" => ConditionCheckGapCause::Failed,
            _ => ConditionCheckGapCause::Stopped,
        },
        call_id,
    })
}

const RUNS: &str =
    "SELECT id, automation_id, automation_name, type, swimlane_id, trigger, status, detail, attempts,
    background_call_id, started_at, finished_at FROM automation_runs ORDER BY rowid";

fn now(value: Value) -> Answer {
    Answer::Now(Ok(value))
}

impl App {
    pub(super) fn new(bench: &Rc<Bench>, world: World) -> Self {
        let inner = messages::App::new(bench, world);
        let (terminal, database) = (inner.terminal.clone(), inner.database.clone());
        let state = Rc::new(TestState {
            project: database.clone(),
            empty: Rc::new(Connection::open_in_memory().unwrap()),
        });
        let typed = TypedMessages::new(state.clone(), terminal.clone(), bench.clone());
        let timers = bench.timers.clone();
        let reader = TurnReader::new(
            state.clone(),
            bench.clone(),
            terminal.clone(),
            typed.clone(),
            timers.clone(),
        );
        let row_moves = Rc::new(TestMoves::default());
        *row_moves.database.borrow_mut() = Some(database.clone());
        let workflow = Rc::new(TestWorkflow::default());
        let verifiers = Rc::new(TestVerifiers::default());
        Self {
            typed,
            owners: Rc::new(OwnerTurns {
                sessions: terminal.clone(),
                reader: reader.clone(),
                timers,
                background: bench.clone(),
            }),
            carried: Rc::new(CarriedTurns {
                reader: reader.clone(),
                reports: Rc::new(terminal.parts.clone()),
            }),
            moves: MovesFromRows::new(MoveParts {
                databases: Rc::new(TestDatabases(database)),
                stamps: bench.clone(),
                held: inner.held.clone(),
                moves: row_moves.clone(),
                verifiers: verifiers.clone(),
                workflow: workflow.clone(),
            }),
            reader,
            row_moves,
            workflow,
            verifiers,
            state,
            inner,
        }
    }

    fn terminal(&self) -> &Rc<Terminal> {
        &self.inner.terminal
    }

    fn stamps(&self) -> Rc<dyn Stamps> {
        self.terminal().bench.clone()
    }

    pub(super) fn task(&self) -> Task {
        let tasks = TaskRepository::new(&self.inner.database, &*self.terminal().bench);
        tasks.get_by_id("task").unwrap().unwrap()
    }

    fn call_typed(&self, method: &str, values: &Values<'_>) -> Option<Answer> {
        let typed = &self.typed;
        match method {
            "observe" => {
                let observer = self.terminal().bench.clone() as Rc<dyn TextObserver>;
                typed.set_observer(values.get::<bool>(0).then_some(observer));
            }
            "typed" => typed.record(&values.text(0), &values.text(1)),
            "typed-failed" => typed.record_failed(&values.text(0), &values.text(1)),
            "typed-in-project" => {
                typed.record_in_project(&values.text(0), &values.text(1), &values.text(2));
            }
            "forget-typed" => typed.forget_session(&values.text(0)),
            "owners" => {
                let session = self.terminal().get(&values.text(0)).unwrap();
                let database = self.state.open(&values.text(1));
                let owners = typed
                    .owners_messages(&session, database.as_deref())
                    .unwrap();
                let messages: Vec<String> = values.get(2);
                return Some(now(json!(owners.map(|owners| {
                    let is_owners = messages.iter().map(|message| owners.is_owners(message));
                    is_owners.collect::<Vec<_>>()
                }))));
            }
            "person" => {
                let database = self.state.open(&values.text(0));
                let messages = values.get::<Option<Vec<String>>>(2);
                let messages = messages.map(|messages| TurnUserMessages {
                    messages,
                    interrupted_after: values.get(3),
                });
                let read = typed.person_messages_in_turn(
                    database.as_deref(),
                    &values.text(1),
                    messages.as_ref(),
                    &values.get::<Vec<String>>(4),
                );
                return Some(now(read_json(&read)));
            }
            _ => return None,
        }
        Some(Answer::Nothing)
    }

    fn call_reader(&self, method: &str, values: &Values<'_>) -> Option<Answer> {
        let (reader, owners) = (self.reader.clone(), self.owners.clone());
        Some(match method {
            "final-reply" => {
                let turn = turn_of(&values.get(0));
                Answer::later(async move {
                    let read = reader
                        .final_reply(&turn, crate::turn_end::AGENT_REPLY_TIMEOUT_MS)
                        .await;
                    Ok(match read {
                        Ok(reply) => json!({ "ok": true, "reply": reply }),
                        Err(_) => json!({ "ok": false }),
                    })
                })
            }
            "user-messages" => {
                let (turn, earlier) = (
                    turn_of(&values.get(0)),
                    values.get::<Option<Vec<String>>>(1),
                );
                Answer::later(async move {
                    let earlier = earlier.unwrap_or_default();
                    Ok(read_json(
                        &reader.user_messages(&turn, 3_000.0, &earlier).await,
                    ))
                })
            }
            "reports-user" => match reader.reports_user_messages("project", &values.text(0)) {
                Some(reports) => now(json!(reports)),
                None => Answer::Nothing,
            },
            "by-owner" => {
                let session_id = values.text(0);
                Answer::later(async move { Ok(json!(owners.started_by_owner(&session_id).await)) })
            }
            "owners-call" => {
                let session_id = values.get::<Option<String>>(0);
                Answer::later(async move {
                    Ok(json!(owners.is_owners_call(session_id.as_deref()).await))
                })
            }
            _ => return None,
        })
    }

    fn call_carried(&self, method: &str, values: &Values<'_>) -> Option<Answer> {
        let carried = self.carried.clone();
        let sessions = SessionRepository::new(&self.inner.database, &*self.terminal().bench);
        match method {
            "open-turn" => carried.record_open_turn(&TurnAnchored {
                session_id: values.text(1),
                task_id: "task".to_owned(),
                project_id: values.text(0),
                anchor: anchor_of(&values.get(2)),
                turn_started_at: values.get(3),
            }),
            "carry" => carried.carry(&sessions, &values.text(0), &values.text(1)),
            "take-carried" => return Some(now(json!(carried.take(&sessions, &values.text(0))))),
            "user-with-carried" => {
                let (turn, earlier) = (turn_of(&values.get(0)), carried_of(&values.get(1)));
                let visit = values.get::<Option<String>>(2);
                return Some(Answer::later(async move {
                    let read = carried.user_messages(&turn, earlier.as_ref(), visit.as_deref());
                    Ok(read_json(&read.await))
                }));
            }
            "turn-rows" => {
                let sql = "SELECT id, open_turn, carried_owner_turn FROM sessions ORDER BY rowid";
                return Some(now(query(&self.inner.database, sql)));
            }
            _ => return None,
        }
        Some(Answer::Nothing)
    }

    fn call_moves(&self, method: &str, values: &Values<'_>) -> Option<Answer> {
        let moves = self.moves.clone();
        match method {
            "move" => {
                let from = values.get::<Option<String>>(1);
                let from = from.as_deref().unwrap_or(FIRST_COLUMN);
                let asked = self.asked(&values.get(0), from);
                Some(Answer::later(async move {
                    Ok(json!(moves.move_task(asked).await?))
                }))
            }
            "follow" => {
                let project = values.get::<Option<String>>(3);
                let run_id = values.get::<Option<String>>(2);
                moves.deliver_after_move(
                    project.as_deref().unwrap_or("project"),
                    "task",
                    &values.text(0),
                    &values.text(1),
                    run_id.as_deref(),
                );
                Some(Answer::Nothing)
            }
            "to-session" => {
                let options = values.get::<Value>(1);
                let message = MessageToSession {
                    message: AgentMessage {
                        task_id: "task".to_owned(),
                        session_id: "session".to_owned(),
                        message: values.text(0),
                        mode: AutoCommandMode::Immediate,
                        verifier: None,
                        freshly_spawned: false,
                    },
                    signal: self.inner.signal(),
                    accept_held: options["acceptHeld"] == json!(true),
                    idle_without_quiet_ms: options["idleWithoutQuietMs"].as_f64(),
                };
                Some(Answer::later(async move {
                    moves
                        .deliver_to_session(message)
                        .await
                        .map(|()| Value::Null)
                }))
            }
            "supersede" => {
                self.inner.passes.supersede("task", false);
                Some(Answer::Nothing)
            }
            "take-message" => {
                let Some(taken) = self.inner.passes.take_follow_up("task") else {
                    return Some(Answer::Nothing);
                };
                (taken.report)(&MoveMessageOutcome::SentByRecovery);
                Some(now(json!(taken.message)))
            }
            "pending" => {
                let passes = &self.inner.passes;
                Some(now(json!([
                    passes.has_follow_up("task"),
                    passes.has_delivery("task")
                ])))
            }
            _ => None,
        }
    }

    /// A move that the row of a column asks for. The column may be none of the board's.
    fn asked(&self, request: &Value, from: &str) -> MoveFromRow {
        let stamps = self.stamps();
        let columns = SwimlaneRepository::new(&self.inner.database, &*stamps);
        let from_column = columns.get_by_id(from).unwrap().unwrap_or_else(|| {
            let first = columns.get_by_id(FIRST_COLUMN).unwrap().unwrap();
            Swimlane {
                id: from.to_owned(),
                name: "Gone".to_owned(),
                ..first
            }
        });
        let text = |name: &str| request[name].as_str().map(str::to_owned);
        MoveFromRow {
            project_id: "project".to_owned(),
            project_path: Some("/repo".to_owned()),
            task: Task {
                swimlane_id: from.to_owned(),
                ..self.task()
            },
            from_column,
            request: MoveRequest {
                column: text("column"),
                message: text("message"),
                reason: "Why".to_owned(),
                run_id: "run".to_owned(),
            },
            from_turn_end_group: true,
        }
    }

    fn stop(&self, values: &Values<'_>) -> Answer {
        let (database, stamps) = (self.inner.database.clone(), self.stamps());
        let rows: Vec<ColumnAutomation> = values.get(0);
        let visit = values.get::<Option<String>>(1);
        let turn = Rc::new(TestTurn {
            parts: self.terminal().parts.clone(),
            current_for: Cell::new(values.get::<Option<usize>>(2).unwrap_or(99)),
        });
        Answer::later(async move {
            let judgment = ColumnStopJudgment {
                databases: &TestDatabases(database),
                stamps: &*stamps,
                project_id: "project",
                task_id: "task",
                swimlane_id: FIRST_COLUMN,
                rows: &rows,
                visit_started_at: visit.as_deref(),
                turn,
            };
            judgment.judge().await.map(|()| Value::Null)
        })
    }

    fn call(&self, method: &str, values: &Values<'_>) -> Answer {
        let rows = |sql: &str| now(query(&self.inner.database, sql));
        match method {
            "stop" => return self.stop(values),
            "runs" => return rows(RUNS),
            "held" => {
                return rows(
                    "SELECT id, session_id, message, status FROM session_messages_sent ORDER BY rowid",
                );
            }
            _ => {}
        }
        self.inner
            .call_terminal(method, values)
            .or_else(|| self.call_typed(method, values))
            .or_else(|| self.call_reader(method, values))
            .or_else(|| self.call_carried(method, values))
            .or_else(|| self.call_moves(method, values))
            .unwrap_or_else(|| panic!("no method {method}"))
    }
}

#[test]
fn the_apps_own_messages_are_told_from_the_users() {
    replay("typed-messages", App::new, App::call);
}

#[test]
fn a_turn_is_read_and_its_owner_known() {
    replay("turn-reads", App::new, App::call);
}

#[test]
fn a_turn_goes_on_after_a_restart() {
    replay("carried-turns", App::new, App::call);
    for case in cases("reads-carried-turn") {
        let reads = reads_carried_turn(
            &read_of(&case.argument(0)),
            &carried_of(&case.argument(1)).unwrap(),
            case.argument::<Option<String>>(2).as_deref(),
            case.argument::<Option<String>>(3).as_deref(),
        );
        case.assert_returns(&reads);
    }
}

#[test]
fn a_column_knows_that_its_task_stopped() {
    replay("column-stops", App::new, App::call);
}

#[test]
fn a_message_follows_the_task_that_a_row_moved() {
    replay("move-follow-ups", App::new, App::call);
}

/// A message that did not follow its task, or whose end could not be written down, is named in the log.
#[test]
fn says_in_the_log_what_became_of_a_message_that_did_not_follow() {
    kangentic_port_fixtures::keep_every_line();
    let lines = super::held::Lines::default();
    let _listening = tracing::subscriber::set_default(lines.clone());
    replay("move-follow-ups", App::new, App::call);
    assert!(lines.say("[move-message] Could not record what became of the message for "));
    assert!(lines.say(" was not delivered (task "));
}

/// Runs what a test asks for to its end.
fn finish<T: 'static>(bench: &Rc<Bench>, work: impl Future<Output = T> + 'static) -> T {
    let answer = Rc::new(RefCell::new(None));
    let slot = answer.clone();
    kangentic_workflows::agent::agent_app::Background::spawn(
        &**bench,
        Box::pin(async move {
            *slot.borrow_mut() = Some(work.await);
        }),
    );
    bench.settle();
    answer.take().expect("it has ended")
}

const RUN: &str = "INSERT INTO automation_runs (id, automation_id, automation_name, type, task_id, swimlane_id, trigger, status, detail, started_at)
    VALUES ('run', 'row', 'Row', 'move_to_column', 'task', 'c', 'turn_end', 'succeeded', 'Moved', 't')";

fn moving(sql: &[&str]) -> (Rc<Bench>, App) {
    let bench = Bench::new();
    let mut statements = vec![RUN.to_owned()];
    statements.extend(sql.iter().map(|&statement| statement.to_owned()));
    let world = World {
        sql: statements,
        ..World::default()
    };
    let app = App::new(&bench, world);
    (bench, app)
}

fn moved(bench: &Rc<Bench>, app: &App, request: &Value) -> Result<String, String> {
    let from = app.task().swimlane_id;
    let (moves, asked) = (app.moves.clone(), app.asked(request, &from));
    let result = finish(bench, async move { moves.move_task(asked).await });
    result.map_err(|error| error.to_string())
}

fn run_detail(app: &App) -> Value {
    query(&app.inner.database, "SELECT detail FROM automation_runs")[0]["detail"].clone()
}

/// A recording has no `handleTaskMove`, so this and the next four have the cases of
/// `tests/unit/move-from-row.test.ts`.
#[test]
fn a_row_moves_its_task_to_the_column_it_names() {
    for (request, name) in [
        (json!({ "column": "Testing" }), "Testing"),
        (json!({}), "Planning"),
        (json!({ "column": "Done", "message": " \n\t " }), "Done"),
    ] {
        let (bench, app) = moving(&[]);
        assert_eq!(moved(&bench, &app, &request), Ok(name.to_owned()));
        let asked = app.row_moves.asked.take();
        let sql = format!("SELECT id FROM swimlanes WHERE name = '{name}'");
        let target = query(&app.inner.database, &sql)[0]["id"].clone();
        let expected = RowMove {
            project_id: "project".to_owned(),
            project_path: Some("/repo".to_owned()),
            task_id: "task".to_owned(),
            to_swimlane_id: target.as_str().unwrap().to_owned(),
            reason: "Why".to_owned(),
            from_turn_end_group: true,
            expected_from_swimlane_id: FIRST_COLUMN.to_owned(),
            carries_message: false,
        };
        assert_eq!(asked, [expected]);
        assert!(!app.inner.passes.has_follow_up("task"));
    }
}

/// Both boards have a Testing, and only the home board has a Planning.
#[test]
fn a_row_moves_its_task_along_the_board_the_task_is_on() {
    let second = "INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('bugs', 'Bugfix', 1, 0, 't');
        INSERT INTO swimlanes (id, board_id, name, position, role, color, created_at) VALUES
            ('bugs-todo', 'bugs', 'To Do', 0, 'todo', '#111111', 't'), ('bugs-fixing', 'bugs', 'Fixing', 1, NULL, '#111111', 't'),
            ('bugs-testing', 'bugs', 'Testing', 2, NULL, '#111111', 't'), ('bugs-done', 'bugs', 'Done', 3, 'done', '#111111', 't');
        UPDATE tasks SET swimlane_id = 'bugs-fixing'";
    for (request, name, id) in [
        (json!({ "column": "Testing" }), "Testing", "bugs-testing"),
        (json!({}), "Testing", "bugs-testing"),
        (json!({ "column": "Done" }), "Done", "bugs-done"),
    ] {
        let (bench, app) = moving(&[second]);
        assert_eq!(moved(&bench, &app, &request), Ok(name.to_owned()));
        assert_eq!(app.task().swimlane_id, id);
    }

    let (bench, app) = moving(&[second]);
    let refused =
        "No column named \"Planning\" on this board. Columns: To Do, Fixing, Testing, Done.";
    let request = json!({ "column": "Planning" });
    assert_eq!(moved(&bench, &app, &request), Err(refused.to_owned()));
    assert_eq!(app.task().swimlane_id, "bugs-fixing");
}

#[test]
fn a_task_whose_route_ends_here_goes_to_done() {
    let review = "(SELECT id FROM swimlanes WHERE name = 'Code Review')";
    let route = format!(
        "UPDATE tasks SET workflow_id = 'flow', swimlane_id = {review}, route_start_swimlane_id = {review}, route_last_swimlane_id = {review}"
    );
    let (bench, app) = moving(&["PRAGMA foreign_keys = OFF", &route]);
    let request = json!({ "column": "Testing", "message": "Open the PR." });
    assert_eq!(moved(&bench, &app, &request), Ok("Done".to_owned()));
    bench.tick(3_000.0);
    bench.settle();
    assert_eq!(
        run_detail(&app),
        json!(
            "Moved to Done; its message was not delivered and could not be held: Task #1 is in Done, where no agent \
             runs, so nothing is held for it. Move it out of Done first."
        )
    );
}

#[test]
fn a_move_that_did_not_reach_its_column_sends_no_message() {
    let request = json!({ "column": "Testing", "message": "Run the tests." });
    let (bench, app) = moving(&[]);
    *app.row_moves.lands_in.borrow_mut() = Some(FIRST_COLUMN.to_owned());
    let refused = Err("The move to Testing did not complete.".to_owned());
    assert_eq!(moved(&bench, &app, &request), refused);
    assert!(!app.inner.passes.has_follow_up("task"));

    *app.row_moves.fails.borrow_mut() = Some("The task left To Do.".to_owned());
    assert_eq!(
        moved(&bench, &app, &request),
        Err("The task left To Do.".to_owned())
    );
    assert!(!app.inner.passes.has_follow_up("task"));
}

#[test]
fn the_message_of_a_move_goes_on_without_its_blanks() {
    let (bench, app) = moving(&[]);
    let request = json!({ "column": "Testing", "message": "  Run the tests.\n" });
    assert_eq!(moved(&bench, &app, &request), Ok("Testing".to_owned()));
    assert!(app.row_moves.asked.borrow()[0].carries_message);
    let taken = app.inner.passes.take_follow_up("task").unwrap();
    assert_eq!(taken.message, "Run the tests.");
}

/// `takes a turn held only by background work for a running workflow's task`, of
/// `tests/unit/deliver-message-after-move.test.ts`. The original needs a workflow for it.
#[test]
fn a_message_of_a_workflows_task_does_not_wait_for_background_work() {
    for (is_step, detail) in [
        (
            true,
            "Moved to Testing, with a message the agent there received.",
        ),
        (false, "Moved"),
    ] {
        let bench = Bench::new();
        let world = json!({
            "sessions": { "session": { "activity": "thinking", "background": true } }, "sql": [RUN],
        });
        let app = App::new(&bench, serde_json::from_value(world).unwrap());
        if is_step {
            app.workflow.run_for("task");
        }
        app.moves
            .deliver_after_move("project", "task", "Testing", "a\nb", Some("run"));
        for wait in [3_000.0, 1_500.0, 1_500.0] {
            bench.settle();
            bench.tick(wait);
        }
        bench.settle();
        assert_eq!(run_detail(&app), json!(detail));
    }
}

/// An agent that said nothing and a reply that cannot be read are two things. A column that waits for a verdict line
/// must not take the second for the first.
#[test]
fn a_reply_of_a_project_that_does_not_open_is_unreadable_and_not_empty() {
    use futures_util::FutureExt as _;
    let app = App::new(&Bench::new(), World::default());
    let mut turn = turn_of(&json!({ "sessionId": "session" }));
    turn.project_id = "gone".to_owned();
    let reply = app.reader.final_reply(&turn, 1000.0).now_or_never();
    assert!(matches!(reply, Some(Err(_))));
}

/// No project's database, as while the app quits.
struct ClosedDatabases;

impl Databases for ClosedDatabases {
    fn get(&self, _: &str) -> Result<Database, WorkflowError> {
        Err(WorkflowError::DatabaseClosed)
    }

    fn existing(&self, _: &str) -> Result<Option<Database>, WorkflowError> {
        Ok(None)
    }

    fn open(&self, _: &str) -> Option<Database> {
        None
    }

    fn peek(
        &self,
        _: &str,
        _: &mut dyn FnMut(&Connection) -> Result<(), WorkflowError>,
    ) -> Result<(), WorkflowError> {
        Err(WorkflowError::DatabaseClosed)
    }
}

#[test]
fn without_the_projects_database_nobody_is_taken_to_have_asked_for_a_turn() {
    use futures_util::FutureExt as _;
    let bench = Bench::new();
    let app = App::new(&bench, World::default());
    let terminal = app.terminal().clone();
    let anchor = json!({ "agentSessionId": "conversation", "byteOffset": 0 });
    terminal.change(
        "session",
        [("anchor".to_owned(), anchor)].into_iter().collect(),
    );
    let reader = TurnReader::new(
        Rc::new(ClosedDatabases),
        bench.clone(),
        terminal.clone(),
        app.typed.clone(),
        bench.timers.clone(),
    );
    let owners = OwnerTurns {
        sessions: terminal.clone(),
        reader: reader.clone(),
        timers: bench.timers.clone(),
        background: bench.clone(),
    };
    let started = owners.started_by_owner("session").now_or_never();
    assert_eq!(started, Some(false));

    // A turn that a restart cut off is left out too, and why is reported.
    let carried = CarriedTurns {
        reader,
        reports: Rc::new(terminal.parts.clone()),
    };
    let turn = TurnOfSession {
        project_id: "project".to_owned(),
        session_id: "session".to_owned(),
        agent_session_id: None,
        transcript_anchor: None,
    };
    let cut_off = CarriedOwnerTurn {
        position: StoredTurnPosition {
            agent_session_id: "conversation".to_owned(),
            byte_offset: kangentic_shared_types::Number::new(0.0),
            started_at: "2026-12-23T09:08:07.654Z".to_owned(),
            opens_conversation: false,
        },
        record_ids: Vec::new(),
    };
    bench.events();
    let read = carried.user_messages(&turn, Some(&cut_off), None);
    let read = read.now_or_never().expect("nothing to wait for");
    assert!(!matches!(read, UserMessageRead::Readable { .. }));
    let reported = json!(bench.events()).to_string();
    assert!(
        reported.contains("The project's database is not open."),
        "{reported}"
    );
}
