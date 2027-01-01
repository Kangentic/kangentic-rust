//! Messages to an agent: into its terminal, held until it can take them, and the comments on changed lines.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_launch::prompt::TemplateVars;
use kangentic_database::Stamps;
use kangentic_db_repositories::{HeldMessageCaller, TaskRepository};
use kangentic_pty_lifecycle::terminal_submit::CommandVerifier;
use kangentic_pty_sessions::typing::slash_command::is_slash_command;
use kangentic_shared_types::{
    AutoCommandMode, ChangesCommentInput, SessionRecord, SessionRecordStatus, SessionStatus,
    SwimlaneRole, Task,
};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::agent::agent_app::Background;
use kangentic_workflows::app::{Database, Databases};
use kangentic_workflows::turn::turn_app::EndedTaskTurn;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};

use super::bench::{Answer, Bench, Values, hold, replay};
use super::cases;
use super::runs::{Replies, database, query, report_of};
use super::terminal::{SessionMembers, Terminal};
use crate::app::{Failure, InjectionReport};
use crate::held_messages::changes_comments::{
    ChangesComments, CommentPayloadOptions, CommentProject, build_changes_comment_payload, cut_diff,
};
use crate::held_messages::{
    HeldClaim, HeldMessages, HeldParts, HoldOutcome, HoldTaskMessage, OpeningRemainder,
    TaskSendTarget, task_send_target,
};
use crate::runner::abort::{AbortController, AbortSignal};
use crate::turn_end::turn_app::{
    AgentMessage, AgentSessions, CommentHost, MessageRules, OnReport, PromptVariables,
    TaskAgentState,
};
use crate::turn_end::{
    AbandonedTurn, AbandonedTurns, AgentMessages, BackgroundMessage, BackgroundPaste, MessageParts,
    MoveFollowUp, OpeningPrompt, PasteSource, RecapKind, RecapTurns, Tracked, TurnEndPasses,
    WaitedMessage, is_handed_to_recovery,
};

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct World {
    pub(super) replies: Replies,
    pub(super) sessions: BTreeMap<String, SessionMembers>,
    pub(super) sql: Vec<String>,
}

/// Small rules of other crates. Whether a message is a command is asked where the app asks it.
struct TestRules;

impl MessageRules for TestRules {
    fn is_slash_command(&self, message: &str) -> bool {
        is_slash_command(message)
    }

    fn longest_message(&self) -> usize {
        20_000
    }

    fn agent_can_run(&self, task: &Task, role: Option<SwimlaneRole>) -> bool {
        task.archived_at.is_none() && !matches!(role, Some(SwimlaneRole::Todo | SwimlaneRole::Done))
    }

    fn can_resume(&self, record: Option<&SessionRecord>) -> bool {
        record.is_some_and(|record| {
            record
                .agent_session_id
                .as_ref()
                .is_some_and(|id| !id.is_empty())
                && record.session_type != "run_script"
                && record.status != SessionRecordStatus::Queued
        })
    }
}

/// The variables of a task. They cannot be read once the settings broke.
#[derive(Default)]
struct OneTitle(Cell<bool>);

impl PromptVariables for OneTitle {
    fn for_task(&self, _: &str, _: &Task) -> Result<TemplateVars, Failure> {
        if self.0.get() {
            return Err("No settings".into());
        }
        Ok(TemplateVars::from_iter([(
            "title".to_owned(),
            "Retry the sync".to_owned(),
        )]))
    }
}

/// Every id but `nowhere` is the one project.
pub(super) struct TestDatabases(pub(super) Rc<Connection>);

impl Databases for TestDatabases {
    fn get(&self, project_id: &str) -> Result<Database, WorkflowError> {
        if project_id == "nowhere" {
            return Err(WorkflowError::Refused("No database".to_owned()));
        }
        Ok(hold(&self.0))
    }

    fn existing(&self, project_id: &str) -> Result<Option<Database>, WorkflowError> {
        self.get(project_id).map(Some)
    }

    fn open(&self, project_id: &str) -> Option<Database> {
        (project_id == "project").then(|| hold(&self.0))
    }

    fn peek(
        &self,
        project_id: &str,
        read: &mut dyn FnMut(&Connection) -> Result<(), WorkflowError>,
    ) -> Result<(), WorkflowError> {
        read(&*self.get(project_id)?)
    }
}

/// The computer that comments are sent from. Its files are in memory.
struct TestHost {
    bench: Rc<Bench>,
    is_remote: Cell<bool>,
    is_disk_full: Cell<bool>,
    /// The agent that has a verifier for a paste. No agent of the original has one.
    verifies: RefCell<Option<String>>,
    files: Rc<RefCell<BTreeMap<String, String>>>,
}

impl CommentHost for TestHost {
    fn is_remote_project(&self, _: &str) -> bool {
        self.is_remote.get()
    }

    fn paste_verifier(&self, agent: &str) -> Option<CommandVerifier> {
        let verifies = self.verifies.borrow();
        (verifies.as_deref() == Some(agent)).then(super::turn_ends::any_verifier)
    }

    fn capture_folder(&self, project_path: &str, session_id: &str) -> Result<String, Failure> {
        if session_id.len() != 36 {
            return Err("A session capture folder needs a well-formed session id".into());
        }
        Ok(format!(
            "{project_path}/.kangentic/sessions/{session_id}/captures"
        ))
    }

    fn path_for_agent(&self, agent_folder: &str, file: &str) -> String {
        Platform::Linux.relative(agent_folder, file)
    }

    fn write_capture(
        &self,
        file: &str,
        text: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        if self.is_disk_full.get() {
            return Box::pin(async { Err("No room".into()) });
        }
        self.files
            .borrow_mut()
            .insert(file.to_owned(), text.to_owned());
        Box::pin(async { Ok(()) })
    }

    fn remove_capture(&self, file: &str) -> LocalBoxFuture<'static, ()> {
        self.files.borrow_mut().remove(file);
        Box::pin(async {})
    }

    fn random_suffix(&self) -> String {
        let id = self.bench.new_id();
        let count: u32 = id[24..].parse().unwrap();
        format!("{count:08x}")
    }
}

pub(super) struct App {
    pub(super) terminal: Rc<Terminal>,
    pub(super) database: Rc<Connection>,
    pub(super) held: Rc<HeldMessages>,
    pub(super) messages: Rc<AgentMessages>,
    pub(super) recaps: Rc<RecapTurns>,
    pub(super) passes: Rc<TurnEndPasses>,
    pub(super) abandoned: Rc<AbandonedTurns>,
    comments: ChangesComments,
    host: Rc<TestHost>,
    variables: Rc<OneTitle>,
    files: Rc<RefCell<BTreeMap<String, String>>>,
    has_project: RefCell<bool>,
    unhear: RefCell<Option<Box<dyn FnOnce()>>>,
    claims: RefCell<Vec<Option<Rc<HeldClaim>>>>,
    controllers: RefCell<Vec<AbortController>>,
    tracked: RefCell<Vec<Option<Tracked>>>,
}

fn state_name(state: TaskAgentState) -> &'static str {
    match state {
        TaskAgentState::Running => "running",
        TaskAgentState::Starting => "starting",
        TaskAgentState::Queued => "queued",
        TaskAgentState::Suspended => "suspended",
        TaskAgentState::None => "none",
    }
}

pub(super) fn recap_kind(name: &str) -> RecapKind {
    match name {
        "expired" => RecapKind::Expired,
        "return" => RecapKind::Return,
        other => panic!("no recap {other}"),
    }
}

fn now(value: Value) -> Answer {
    Answer::Now(Ok(value))
}

/// A report as the scenarios write it: an outcome, and what else there is to say.
fn report(outcome: &str, changes: Value) -> InjectionReport {
    let mut report = json!({ "sessionId": "session", "outcome": outcome });
    if let Value::Object(changes) = changes {
        report.as_object_mut().unwrap().extend(changes);
    }
    report_of(&report)
}

impl App {
    pub(super) fn new(bench: &Rc<Bench>, world: World) -> Self {
        let database = database(&**bench, &world.sql);
        let terminal = Terminal::new(bench, world.replies, world.sessions);
        let parts = Rc::new(terminal.parts.clone());
        let abandoned = Rc::new(AbandonedTurns::default());
        let passes = TurnEndPasses::new(abandoned.clone());
        let recaps = RecapTurns::new(bench.timers.clone());
        let messages = AgentMessages::new(MessageParts {
            sessions: terminal.clone(),
            turns: terminal.clone(),
            keys: terminal.clone(),
            terminal: terminal.clone(),
            paste_errors: parts.clone(),
            rules: Rc::new(TestRules),
            passes: passes.clone(),
            timers: bench.timers.clone(),
            background: bench.clone(),
        });
        let variables = Rc::<OneTitle>::default();
        let held = HeldMessages::new(HeldParts {
            databases: Rc::new(TestDatabases(database.clone())),
            stamps: bench.clone(),
            variables: variables.clone(),
            reports: parts,
            messages: messages.clone(),
            recaps: recaps.clone(),
        });
        let log = bench.clone();
        let unhear = held.on_paste_entered(Rc::new(move |session_id, row_ids| {
            log.log(json!(["entered", session_id, row_ids]));
        }));
        let files = Rc::default();
        let host = Rc::new(TestHost {
            bench: bench.clone(),
            is_remote: Cell::default(),
            is_disk_full: Cell::default(),
            verifies: RefCell::default(),
            files: Rc::clone(&files),
        });
        Self {
            comments: ChangesComments {
                held: held.clone(),
                host: host.clone(),
                paths: Platform::Linux,
            },
            host,
            variables,
            terminal,
            database,
            held,
            messages,
            recaps,
            passes,
            abandoned,
            files,
            has_project: RefCell::new(true),
            unhear: RefCell::new(Some(Box::new(unhear))),
            claims: RefCell::default(),
            controllers: RefCell::default(),
            tracked: RefCell::default(),
        }
    }

    pub(super) fn signal(&self) -> AbortSignal {
        let controller = AbortController::new();
        let signal = controller.signal().clone();
        self.controllers.borrow_mut().push(controller);
        signal
    }

    fn controller(&self) -> AbortController {
        self.signal();
        self.controllers.borrow().last().unwrap().clone()
    }

    fn heard(&self) -> OnReport {
        let bench = self.terminal.bench.clone();
        Box::new(move |report| {
            let InjectionReport {
                outcome, reason, ..
            } = report;
            bench.log(json!([
                "heard",
                outcome,
                reason,
                report.may_have_reached_agent
            ]));
        })
    }

    fn claim_at(&self, index: usize) -> Rc<HeldClaim> {
        self.claims.borrow()[index].clone().unwrap()
    }

    fn task(&self) -> Task {
        let tasks = TaskRepository::new(&self.database, &*self.terminal.bench);
        tasks.get_by_id("task").unwrap().unwrap()
    }

    fn message(text: String, mode: AutoCommandMode, freshly_spawned: bool) -> AgentMessage {
        AgentMessage {
            task_id: "task".to_owned(),
            session_id: "session".to_owned(),
            message: text,
            mode,
            verifier: None,
            freshly_spawned,
        }
    }

    fn turn(&self, session_id: String) -> EndedTaskTurn {
        EndedTaskTurn {
            task_id: self.terminal.task_of(&session_id),
            session_id,
            project_id: "project".to_owned(),
            agent_session_id: None,
            isolated_swimlane_id: None,
            turn_started_at: None,
            work_serial: 1.0,
            transcript_anchor: None,
        }
    }

    fn hold(&self, input: &Value, refusal: Option<String>) -> Answer {
        let text = |name: &str| input[name].as_str().map(str::to_owned);
        let message = HoldTaskMessage {
            project_id: text("projectId").unwrap_or_else(|| "project".to_owned()),
            task_id: text("taskId").unwrap_or_else(|| "task".to_owned()),
            message: text("message").unwrap(),
            caller: HeldMessageCaller {
                caller_session_id: text("callerSessionId"),
                caller_task_id: text("callerTaskId"),
                caller_project_id: text("callerProjectId"),
            },
            template: input["template"] == json!(true),
            sent_to_session: text("sentToSession"),
        };
        let admit = || {
            self.terminal.bench.log(json!(["admit"]));
            refusal.clone()
        };
        Answer::Now(
            self.held
                .hold(&message, Some(&admit))
                .map(|outcome| match outcome {
                    HoldOutcome::Held { display_id, row_id } => {
                        json!({ "status": "held", "displayId": display_id, "rowId": row_id })
                    }
                    HoldOutcome::Refused { error } => {
                        json!({ "status": "refused", "error": error })
                    }
                }),
        )
    }

    /// The terminal and its sessions, or `None` for a method of another part.
    pub(super) fn call_terminal(&self, method: &str, values: &Values<'_>) -> Option<Answer> {
        let terminal = &self.terminal;
        match method {
            "session" => terminal.change(&values.text(0), values.get(1)),
            "changed" => {
                let session_id = values.text(0);
                terminal.set(&session_id, "status", &values.text(1));
                let session = terminal.get(&session_id).unwrap();
                self.held.session_changed(&session_id, &session);
                self.messages.session_changed(&session_id, session.status);
            }
            "emit" => {
                let session_id = values.text(1);
                match values.text(0).as_str() {
                    event @ ("exit" | "session-removed") => {
                        terminal.set(&session_id, "status", "gone");
                        self.held.session_gone(&session_id);
                        self.messages.session_gone(&session_id);
                        if event == "exit" {
                            terminal.exited(&session_id);
                        }
                    }
                    "agent-ran" => self.held.agent_ran(&session_id),
                    "turn-ended" => self.held.turn_ended(&self.turn(session_id), false),
                    "turn-ended-held" => self.held.turn_ended(&self.turn(session_id), true),
                    other => panic!("no event {other}"),
                }
            }
            "activity" => terminal.activity(&values.text(0), &values.text(1)),
            "output" => terminal.output(&values.text(0)),
            "keys-pending" => terminal.set_keys_pending(&values.text(0), values.get(1)),
            "keys-done" => {
                terminal.keys_done(values.get(0), &report(&values.text(1), values.get(2)))
            }
            "sql" => self.database.execute_batch(&values.text(0)).unwrap(),
            "abort" => {
                let controller = self.controllers.borrow()[values.get::<usize>(0)].clone();
                controller.abort();
            }
            _ => return None,
        }
        Some(Answer::Nothing)
    }

    fn call_claim(&self, method: &str, values: &Values<'_>) -> Option<Answer> {
        let claim = || self.claim_at(values.get(0));
        match method {
            "claim" => {
                let project = values.get::<Option<String>>(0);
                let claim = self
                    .held
                    .claim(project.as_deref().unwrap_or("project"), "task");
                self.claims.borrow_mut().push(claim.clone());
                return Some(now(
                    claim.map_or(Value::Null, |claim| json!([claim.ids(), claim.text()]))
                ));
            }
            "commit" => claim().commit(&values.text(1)),
            "fail" => claim().fail(&values.text(1)),
            "release" => claim().release(values.get(1)),
            "settled" => return Some(now(json!(claim().is_settled()))),
            "settle" => {
                claim().settle_from_report(&report(&values.text(1), values.get(2)), values.get(3))
            }
            "commit-when-runs" => self
                .held
                .commit_when_session_runs(&claim(), &values.text(1)),
            "after-turn" => self.held.paste_after_turn(&claim(), &values.text(1)),
            _ => return None,
        }
        Some(Answer::Nothing)
    }

    fn call_held(&self, method: &str, values: &Values<'_>) -> Option<Answer> {
        let held = &self.held;
        match method {
            "hold" => return Some(self.hold(&values.get(0), values.get(1))),
            "hand-over" => held.hand_over(
                "project",
                "task",
                values.get::<Option<String>>(0).as_deref(),
            ),
            "flush" => held.flush("project", "task", values.get(0)),
            "replay" => held.ride_replay("project", "task", &values.text(0), &values.text(1)),
            "undelivered" => {
                let report = report(&values.text(2), values.get(3));
                // The caller names the open project when it has none of its own.
                let project = values.get::<Option<String>>(0);
                let project = project.as_deref().or(Some("project"));
                let message = values.text(1);
                held.hold_undelivered_opening(project, "task", &message, &report, values.get(4))
                    .unwrap();
            }
            "remainder" => held.deliver_opening_remainder(OpeningRemainder {
                task_id: "task".to_owned(),
                session_id: "session".to_owned(),
                unsent_prompt: values.get(0),
                held: values
                    .get::<Option<usize>>(1)
                    .map(|index| self.claim_at(index)),
                is_held_in_prompt: values.get(2),
                is_held_after_turn: values.get(3),
                verifier: None,
                on_report: values.get::<bool>(4).then(|| self.heard()),
            }),
            "clear" => {
                let project = values.get::<Option<String>>(0);
                held.clear(project.as_deref().unwrap_or("project"), "task");
            }
            "defer" => held.defer_until_turn_end(&values.text(0)),
            "pending" => {
                let task = values.get::<Option<String>>(1);
                let is_pending = held.has_delivery_pending(&values.text(0), task.as_deref());
                return Some(now(json!(is_pending)));
            }
            "claimed" => return Some(now(json!(held.is_row_claimed("task", &values.text(0))))),
            "hold-move" => {
                let outcome = held.hold_move_message(&values.text(0), "task", &values.text(1));
                self.terminal.bench.log(json!(["move-message", outcome]));
            }
            "unhear" => self.unhear.take().unwrap()(),
            "close" => held.close(),
            "rows" => {
                let columns =
                    "id, session_id, caller_session_id, caller_task_id, caller_project_id, message,
                    status, error, template";
                let rows = format!("SELECT {columns} FROM session_messages_sent ORDER BY rowid");
                return Some(now(query(&self.database, &rows)));
            }
            "target" => {
                return Some(now(match task_send_target(&*self.terminal, "task") {
                    TaskSendTarget::Paste { session_id } => {
                        json!({ "kind": "paste", "sessionId": session_id })
                    }
                    TaskSendTarget::Hold {
                        session_id: None,
                        outcome,
                    } => {
                        json!({ "kind": "hold", "outcome": outcome })
                    }
                    TaskSendTarget::Hold {
                        session_id,
                        outcome,
                    } => {
                        json!({ "kind": "hold", "outcome": outcome, "sessionId": session_id })
                    }
                }));
            }
            "state" => {
                let role = values
                    .get::<Option<String>>(0)
                    .map(|role| match role.as_str() {
                        "todo" => Some(SwimlaneRole::Todo),
                        "done" => Some(SwimlaneRole::Done),
                        _ => None,
                    });
                let state = held.agent_state("project", &self.task(), role);
                return Some(Answer::Now(state.map(|state| json!(state_name(state)))));
            }
            "edit-note" => {
                let state = held.deliver_edit_note("project", &self.task(), &values.text(0));
                return Some(Answer::Now(state.map(|state| json!(state_name(state)))));
            }
            _ => return None,
        }
        Some(Answer::Nothing)
    }

    fn call_messages(&self, method: &str, values: &Values<'_>) -> Option<Answer> {
        let messages = self.messages.clone();
        Some(match method {
            "wait" => {
                let options = values.get::<Value>(2);
                let waited = WaitedMessage {
                    message: Self::message(values.text(0), values.get(1), false),
                    signal: self.signal(),
                    always_waits_for_turn: options["turnWait"] == json!("always"),
                    abort_reason: "It was called off.",
                    accept_held: options["acceptHeld"] == json!(true),
                    idle_without_quiet_ms: options["idleWithoutQuietMs"].as_f64(),
                };
                Answer::later(async move {
                    messages
                        .deliver_and_wait(waited)
                        .await
                        .map(|()| Value::Null)
                })
            }
            "send" => {
                messages.deliver_in_background(BackgroundMessage {
                    message: Self::message(values.text(0), values.get(1), values.get(2)),
                    on_outcome: self.heard(),
                });
                Answer::Nothing
            }
            "paste-later" => {
                messages.paste_in_background(BackgroundPaste {
                    task_id: "task".to_owned(),
                    session_id: "session".to_owned(),
                    message: values.text(0),
                    on_outcome: self.heard(),
                    accept_held: values.get(1),
                    into_running_turn: false,
                    source: PasteSource::Automation,
                    on_entered: None,
                });
                Answer::Nothing
            }
            "queued-start" => {
                let started = messages.queued_session_started(&values.text(0), Some(self.signal()));
                Answer::later(async move { Ok(json!(started.await)) })
            }
            "opening" => {
                let opening = OpeningPrompt {
                    message: Self::message(values.text(0), AutoCommandMode::Immediate, false),
                    signal: self.signal(),
                    is_single_submit: values.get(1),
                };
                Answer::later(async move {
                    let failure = messages.deliver_opening_prompt(opening).await;
                    Ok(failure.map_or(Value::Null, |failure| {
                        let outcome = if failure.is_cancelled {
                            "cancelled"
                        } else {
                            "failed"
                        };
                        json!({ "outcome": outcome, "reason": failure.reason })
                    }))
                })
            }
            _ => return None,
        })
    }

    fn call_comment(&self, method: &str, values: &Values<'_>) -> Option<Answer> {
        match method {
            "comment" => {
                let mut input = json!({
                    "file": "src/a.ts", "lines": "1-2", "view": "working", "commit": null, "diff": "+a < b",
                    "comment": " Why? ",
                });
                input
                    .as_object_mut()
                    .unwrap()
                    .extend(values.get::<SessionMembers>(0));
                let input: ChangesCommentInput = serde_json::from_value(input).unwrap();
                let task = values.get::<Option<String>>(1);
                let (comments, has_project) = (self.comments.clone(), *self.has_project.borrow());
                Some(Answer::later(async move {
                    let project = has_project.then_some(CommentProject {
                        id: "project",
                        path: "/repo",
                    });
                    let sent = comments.send(task.as_deref().unwrap_or("task"), input, project);
                    Ok(json!(sent.await?))
                }))
            }
            "no-project" => {
                *self.has_project.borrow_mut() = false;
                Some(Answer::Nothing)
            }
            "settings-break" => {
                self.variables.0.set(true);
                Some(Answer::Nothing)
            }
            "remote" => {
                self.host.is_remote.set(true);
                Some(Answer::Nothing)
            }
            "disk-full" => {
                self.host.is_disk_full.set(true);
                Some(Answer::Nothing)
            }
            "files" => Some(now(json!(*self.files.borrow()))),
            _ => None,
        }
    }

    fn call_recap(&self, method: &str, values: &Values<'_>) -> Option<Answer> {
        let (recaps, session_id) = (self.recaps.clone(), || values.text(0));
        match method {
            "recap" => recaps.mark(&session_id(), recap_kind(&values.text(1))),
            "recap-idle" => recaps.note_idle(&session_id(), values.get(1)),
            "recap-prompt" => recaps.note_prompt(&session_id()),
            "recap-turn" => {
                return Some(now(json!(
                    recaps.is_recap_turn(&session_id(), values.get(1))
                )));
            }
            "recap-kind" => {
                let kind = recaps.kind(&session_id()).map(|kind| match kind {
                    RecapKind::Expired => "expired",
                    RecapKind::Return => "return",
                });
                return Some(now(json!([kind, recaps.is_expired(&session_id())])));
            }
            "recap-ended" => {
                let ended = recaps.ended(&session_id(), values.get(1));
                return Some(Answer::later(async move { Ok(json!(ended.await)) }));
            }
            "recap-pause" => recaps.pause_wait(&session_id()),
            "recap-forget" => recaps.forget(&session_id(), values.get(1)),
            "recap-carry" => {
                let (from, replacement) = (session_id(), values.get::<Option<String>>(1));
                let (fails, parts) = (values.get::<bool>(2), self.terminal.parts.clone());
                return Some(Answer::later(async move {
                    let replace = async || {
                        let replaced = parts.ask("replace", [], None).await?;
                        Ok(if replaced.is_null() {
                            json!("replaced")
                        } else {
                            replaced
                        })
                    };
                    let replacement_of = || {
                        if fails {
                            Err(Failure::from("No session"))
                        } else {
                            Ok(replacement)
                        }
                    };
                    recaps.carry_across(&from, replace, replacement_of).await
                }));
            }
            _ => return None,
        }
        Some(Answer::Nothing)
    }

    fn call_passes(&self, method: &str, values: &Values<'_>) -> Option<Answer> {
        let (passes, abandoned) = (&self.passes, &self.abandoned);
        let track = |tracked| self.tracked.borrow_mut().push(Some(tracked));
        match method {
            "track-group" => track(passes.track_group("task", &self.controller())),
            "track-follow-up" => {
                let bench = self.terminal.bench.clone();
                let follow_up = MoveFollowUp {
                    message: values.text(0),
                    report: Rc::new(move |outcome| bench.log(json!(["follow-up", outcome]))),
                };
                track(passes.track_follow_up("task", &self.controller(), follow_up));
            }
            "track-delivery" => track(passes.track_delivery("task", &self.controller())),
            "release-tracked" => drop(self.tracked.borrow_mut()[values.get::<usize>(0)].take()),
            "sending" => {
                let controller = self.controllers.borrow()[values.get::<usize>(0)].clone();
                passes.mark_follow_up_sending("task", &controller);
            }
            "take" => {
                if let Some(taken) = passes.take_follow_up("task") {
                    (taken.report)(&crate::MoveMessageOutcome::Delivered);
                    return Some(now(json!(taken.message)));
                }
            }
            "supersede" => passes.supersede("task", values.get(0)),
            "supersede-deliveries" => passes.supersede_deliveries("task"),
            "has-delivery" => return Some(now(json!(passes.has_delivery("task")))),
            "passes" => {
                let mut said = vec![
                    json!(passes.has_group("task")),
                    json!(passes.has_follow_up("task")),
                    json!(passes.has_delivery("task")),
                ];
                said.extend(self.controllers.borrow().iter().map(|controller| {
                    let signal = controller.signal();
                    json!(if is_handed_to_recovery(signal) {
                        "recovery"
                    } else if signal.is_aborted() {
                        "stopped"
                    } else {
                        "goes on"
                    })
                }));
                return Some(now(Value::Array(said)));
            }
            "user-work" => abandoned.note_user_work(&values.text(0)),
            "turn-end" => abandoned.note_turn_ended(&values.text(0)),
            "abandon" => abandoned.note(AbandonedTurn {
                turn: EndedTaskTurn {
                    task_id: values
                        .get::<Option<String>>(2)
                        .unwrap_or_else(|| "task".to_owned()),
                    ..self.turn(values.text(0))
                },
                column_id: "column".to_owned(),
                was_held: false,
                user_work_mark: 0,
                turn_end_mark: values.get(1),
            }),
            "abandoned" => {
                let session_id = values.text(0);
                return Some(now(json!([
                    abandoned.has(&session_id),
                    abandoned.user_work_mark(&session_id),
                    abandoned.turn_end_mark(&session_id)
                ])));
            }
            "take-abandoned" => {
                if let Some(taken) = abandoned.take(&values.text(0)) {
                    return Some(now(json!(taken.column_id)));
                }
            }
            "forget-abandoned" => match values.get::<Option<String>>(0) {
                Some(session_id) => abandoned.forget_session(&session_id),
                None => abandoned.forget_task("task"),
            },
            _ => return None,
        }
        Some(Answer::Nothing)
    }

    fn call(&self, method: &str, values: &Values<'_>) -> Answer {
        self.call_terminal(method, values)
            .or_else(|| self.call_claim(method, values))
            .or_else(|| self.call_held(method, values))
            .or_else(|| self.call_messages(method, values))
            .or_else(|| self.call_comment(method, values))
            .or_else(|| self.call_recap(method, values))
            .or_else(|| self.call_passes(method, values))
            .unwrap_or_else(|| panic!("no method {method}"))
    }
}

#[test]
fn a_message_waits_for_an_agent_that_can_take_it() {
    replay("held-messages", App::new, App::call);
}

#[test]
fn a_task_says_where_a_message_to_it_goes() {
    replay("send-targets", App::new, App::call);
}

#[test]
fn a_message_goes_into_the_terminal_of_a_running_agent() {
    replay("agent-messages", App::new, App::call);
}

#[test]
fn a_comment_on_changed_lines_reaches_the_agent() {
    replay("changes-comments", App::new, App::call);
}

#[test]
fn work_waits_for_the_turn_that_answers_a_recap() {
    replay("recap-turns", App::new, App::call);
}

#[test]
fn a_newer_move_stops_what_goes_on_after_a_turn() {
    replay("turn-end-passes", App::new, App::call);
}

#[test]
fn an_opening_message_has_the_held_ones_after_its_own() {
    let app = App::new(&Bench::new(), World::default());
    for case in cases("opening-message") {
        let (lead, text) = (
            case.argument::<Option<String>>(0),
            case.argument::<Option<String>>(1),
        );
        let opening = app.held.compose_opening(lead.as_deref(), text.as_deref());
        case.assert_returns(&json!([opening.prompt, opening.is_held_after_turn]));
    }
}

/// The recorder has no database for a task's development ports, so the values are those of
/// `tests/unit/held-messages.test.ts`.
#[test]
fn a_held_saved_prompt_gets_its_words_when_it_is_taken() {
    let hold = |app: &App, message: &str, template: bool| {
        let input = HoldTaskMessage {
            project_id: "project".to_owned(),
            task_id: "task".to_owned(),
            message: message.to_owned(),
            template,
            ..HoldTaskMessage::default()
        };
        app.held.hold(&input, None).unwrap();
    };
    let app = App::new(&Bench::new(), World::default());
    hold(&app, "Plain text with {{title}} in it", false);
    hold(&app, "Look at {{title}} [{{nope}}]", true);
    let claim = app.held.claim("project", "task").unwrap();
    assert_eq!(
        claim.text(),
        "1. Plain text with {{title}} in it\n\n2. Look at Retry the sync []"
    );

    let app = App::new(&Bench::new(), World::default());
    hold(&app, "Review {{title}}.", true);
    let claim = app.held.claim("project", "task").unwrap();
    assert_eq!(claim.text(), "Review Retry the sync.");
}

#[test]
fn a_comment_has_its_lines_with_it() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Options {
        branch: Option<String>,
        diff_file: Option<String>,
        diff_budget: Option<usize>,
    }
    for case in cases("comment-payload") {
        let options: Options = case.argument(1);
        let options = CommentPayloadOptions {
            branch: options.branch.as_deref(),
            diff_file: options.diff_file.as_deref(),
            diff_budget: options.diff_budget,
        };
        case.assert_returns(&build_changes_comment_payload(&case.argument(0), options));
    }
    for case in cases("cut-diff") {
        case.assert_returns(&cut_diff(&case.argument::<String>(0), case.argument(1)));
    }
}

#[test]
fn a_comment_is_verified_when_its_agent_can_be() {
    let session = "00000000-0000-4000-8000-000000000077";
    for (agent, is_verified) in [("one", true), ("other", false)] {
        let bench = Bench::new();
        let world = json!({ "sessions": { session: { "agent": agent } } });
        let app = App::new(&bench, serde_json::from_value(world).unwrap());
        *app.host.verifies.borrow_mut() = Some("one".to_owned());
        let Answer::Later(sent) = app.call("comment", &Values::of(&[json!({})])) else {
            panic!("a comment is waited for");
        };
        bench.spawn(Box::pin(async move { drop(sent.await.unwrap()) }));
        bench.settle();
        let events = bench.events();
        let paste = events.iter().find(|event| event[0] == "paste").unwrap();
        assert_eq!(paste[3]["verified"], json!(is_verified));
    }
}

#[test]
fn a_session_that_starts_after_the_wait_was_called_off_is_no_answer() {
    let world = || {
        serde_json::from_value(json!({ "sessions": { "session": { "status": "queued" } } }))
            .unwrap()
    };
    for is_called_off_before in [true, false] {
        let bench = Bench::new();
        let app = App::new(&bench, world());
        let controller = AbortController::new();
        if is_called_off_before {
            controller.abort();
        }
        let signal = controller.signal().clone();
        let started = app.messages.queued_session_started("session", Some(signal));
        controller.abort();
        app.messages
            .session_changed("session", SessionStatus::Running);
        assert_eq!(started.now_or_never(), Some(false));
    }
}

/// A recap that never ends lets what waited for it go, and the log says why it went.
#[test]
fn says_in_the_log_that_a_recap_turn_did_not_end() {
    kangentic_port_fixtures::keep_every_line();
    let lines = super::held::Lines::default();
    let _listening = tracing::subscriber::set_default(lines.clone());
    replay("recap-turns", App::new, App::call);
    assert!(lines.say("[recap-turns] The recap turn of session "));
}

/// A saved prompt that goes out as it was written, because its variables could not be read, is named in the log.
#[test]
fn says_in_the_log_that_a_held_prompt_kept_its_variables() {
    kangentic_port_fixtures::keep_every_line();
    let lines = super::held::Lines::default();
    let _listening = tracing::subscriber::set_default(lines.clone());
    replay("held-messages", App::new, App::call);
    assert!(lines.say("[held-messages] Could not resolve a held prompt's variables for task "));
}
