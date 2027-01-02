//! The part of the made-up app that a finished turn and its recovery ask: `fixtures/record/turns.ts` for the port.

use std::cell::RefCell;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::OpenWork;
use kangentic_agent_common::agent::prompt::agent_reply::AgentReply;
use kangentic_git_core::worktree::worktree_head::WorktreeWork;
use kangentic_shared_types::{ActivityState, SessionStatus};
use rusqlite::params;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use super::launch::soon;
use super::service::with_send_back;
use super::{FakeApp, Log, TestApp};
use crate::WorkflowError;
use crate::error::Result;
use crate::turn::turn_app::{
    Branches, ConditionAnswers, ConditionGap, ConditionGapCause, EndedTaskTurn, Judge,
    MovedMessage, Nudge, Nudges, Replies, StepQuestions, TaskMove, TaskMoves, UndeliveredNudge,
    UnreadReply,
};

/// `Turns` of the recorder: what a call of `set` changes, a member at a time.
#[derive(Default)]
pub(super) struct Turns(RefCell<Map<String, Value>>);

impl Turns {
    pub(super) fn new(turns: Map<String, Value>) -> Self {
        Self(RefCell::new(turns))
    }

    pub(super) fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        read(self.0.borrow().get(key)?)
    }

    /// What a member holds for a session, a file or the like.
    pub(super) fn of<T: DeserializeOwned>(&self, key: &str, id: &str) -> Option<T> {
        read(self.0.borrow().get(key)?.get(id)?)
    }

    pub(super) fn lists(&self, key: &str, id: &str) -> bool {
        let listed: Vec<String> = self.get(key).unwrap_or_default();
        listed.iter().any(|other| other == id)
    }

    fn take(&self, key: &str, id: &str) -> Option<Value> {
        self.0
            .borrow_mut()
            .get_mut(key)?
            .as_object_mut()?
            .remove(id)
    }

    /// The first of a list, which is gone from it then.
    pub(super) fn next(&self, key: &str) -> Option<Value> {
        let mut turns = self.0.borrow_mut();
        let list = turns.get_mut(key)?.as_array_mut()?;
        (!list.is_empty()).then(|| list.remove(0))
    }
}

fn read<T: DeserializeOwned>(value: &Value) -> Option<T> {
    serde_json::from_value(value.clone()).unwrap_or_else(|error| panic!("{value}: {error}"))
}

/// What stops the check or the attempt that runs.
#[derive(Default)]
pub(super) struct Controller(RefCell<CancellationToken>);

impl FakeApp {
    pub(super) fn abort(&self) {
        self.controller.0.borrow().cancel();
    }

    pub(super) fn new_signal(&self) -> CancellationToken {
        let signal = CancellationToken::new();
        self.controller.0.replace(signal.clone());
        signal
    }

    pub(super) fn set(&self, changes: &Value) {
        for (key, value) in changes.as_object().unwrap() {
            match key.as_str() {
                "activity" => {
                    let changed: std::collections::HashMap<String, ActivityState> =
                        read(value).unwrap();
                    self.activity.borrow_mut().extend(changed);
                }
                "status" => {
                    for (session_id, status) in value.as_object().unwrap() {
                        let status: SessionStatus = read(status).unwrap();
                        self.set_status(session_id, status);
                    }
                }
                _ => {
                    self.turns.0.borrow_mut().insert(key.clone(), value.clone());
                }
            }
        }
    }

    pub(super) fn open_work_of(&self, session_id: &str) -> OpenWork {
        self.turns.of("openWork", session_id).unwrap_or_default()
    }
}

impl Judge for FakeApp {
    fn gap<'a>(
        &'a self,
        project_path: Option<&'a str>,
    ) -> LocalBoxFuture<'a, Option<ConditionGapCause>> {
        self.log.push(json!(["judge-gap", project_path]));
        soon(
            self.turns
                .of("judgeGaps", project_path.unwrap_or("no folder")),
        )
    }

    fn check<'a>(
        &'a self,
        questions: StepQuestions<'a>,
        _: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, std::result::Result<ConditionAnswers, ConditionGap>> {
        self.log.push(json!(["judge", {
            "projectId": questions.project_id, "projectPath": questions.project_path, "taskId": questions.task.id,
            "columnId": questions.column.id, "reply": questions.agent_reply, "rows": questions.rows,
            "title": questions.task.title, "labels": questions.task.labels, "column": questions.column.name,
        }]));
        let is_asked_again = self.is_judged.replace(true);
        self.meanwhile(if is_asked_again {
            "judge-again"
        } else {
            "judge"
        });
        let answer = self.turns.next("judge").expect("an answer of the judge");
        soon(if answer.get("cause").is_some() {
            Err(serde_json::from_value(answer).unwrap())
        } else {
            Ok(serde_json::from_value(answer).unwrap())
        })
    }
}

impl TaskMoves for FakeApp {
    fn move_task<'a>(&'a self, task_move: TaskMove<'a>) -> LocalBoxFuture<'a, Result<()>> {
        let event = json!({
            "projectId": task_move.project_id, "projectPath": task_move.project_path, "taskId": task_move.task_id,
            "to": task_move.to_swimlane_id, "origin": task_move.origin, "reason": task_move.reason,
            "fromTurnEndGroup": task_move.from_turn_end_group,
        });
        self.log.push(json!([
            "move",
            with_send_back(event, task_move.sent_back_in)
        ]));
        self.meanwhile("move");
        if let Some(milliseconds) = self.turns.get::<u64>("moveTakes").filter(|time| *time > 0) {
            return Box::pin(async move {
                self.wait(milliseconds).await;
                self.finish_move(task_move).await
            });
        }
        self.finish_move(task_move)
    }
}

impl FakeApp {
    fn finish_move(&self, task_move: TaskMove<'_>) -> LocalBoxFuture<'static, Result<()>> {
        if let Some(reason) = self.turns.get::<String>("moveFails") {
            return soon(Err(WorkflowError::App(reason.into())));
        }
        if self.turns.get("moveStays") != Some(true) {
            let sql = "UPDATE tasks SET swimlane_id = ? WHERE id = ?";
            let values = params![task_move.to_swimlane_id, task_move.task_id];
            self.open(task_move.project_id)
                .execute(sql, values)
                .unwrap();
        }
        soon(Ok(()))
    }
}

impl Branches for FakeApp {
    fn work<'a>(
        &'a self,
        worktree_path: &'a str,
        base_branch: &'a str,
    ) -> LocalBoxFuture<'a, Option<WorktreeWork>> {
        self.log.push(json!(["branch", worktree_path, base_branch]));
        self.meanwhile("branch");
        let work: Option<Value> = self.turns.of("branches", worktree_path);
        soon(work.map(|work| {
            WorktreeWork {
                branch: None,
                commits_not_on_base: work["commitsNotOnBase"].as_u64(),
                uncommitted_files: work["uncommittedFiles"]
                    .as_u64()
                    .unwrap()
                    .try_into()
                    .unwrap(),
            }
        }))
    }
}

impl Replies for FakeApp {
    fn final_reply<'a>(
        &'a self,
        turn: &'a EndedTaskTurn,
    ) -> LocalBoxFuture<'a, std::result::Result<Option<AgentReply>, UnreadReply>> {
        self.log.push(json!(["reply", {
            "sessionId": turn.session_id, "taskId": turn.task_id, "projectId": turn.project_id,
            "agentSessionId": turn.agent_session_id, "isolatedSwimlaneId": turn.isolated_swimlane_id,
            "turnStartedAt": turn.turn_started_at, "workSerial": kangentic_shared_types::Number::from(turn.work_serial),
        }]));
        self.meanwhile("reply");
        let reply: Option<Value> = self.turns.of("replies", &turn.session_id);
        soon(match reply {
            Some(Value::String(_)) => Err(UnreadReply),
            reply => Ok(reply.map(|reply| AgentReply {
                text: reply["text"].as_str().unwrap().to_owned(),
                uuid: reply["uuid"].as_str().unwrap().to_owned(),
                ts: reply["ts"].as_f64().unwrap().into(),
            })),
        })
    }
}

struct FakeMovedMessage {
    log: Rc<Log>,
    text: String,
    hold_fails: Option<String>,
}

impl MovedMessage for FakeMovedMessage {
    fn text(&self) -> &str {
        &self.text
    }

    fn superseded(&self) {
        self.log.push(json!(["moved", "superseded"]));
    }

    fn sent_by_recovery(&self) {
        self.log.push(json!(["moved", "sent-by-recovery"]));
    }

    fn hold(&self, project_id: &str, task_id: &str) -> std::result::Result<(), String> {
        self.log
            .push(json!(["hold", project_id, task_id, self.text]));
        self.hold_fails.clone().map_or(Ok(()), Err)
    }
}

impl Nudges for FakeApp {
    fn deliver<'a>(
        &'a self,
        nudge: Nudge<'a>,
        signal: &'a CancellationToken,
    ) -> LocalBoxFuture<'a, std::result::Result<(), UndeliveredNudge>> {
        self.log.push(json!(["deliver", {
            "taskId": nudge.task_id, "sessionId": nudge.session_id, "message": nudge.message, "agent": nudge.agent,
            "quietMs": kangentic_shared_types::Number::from(nudge.quiet_give_up_ms),
        }]));
        self.meanwhile("deliver");
        match self.turns.get::<String>("deliver").as_deref() {
            None => soon(Ok(())),
            Some("hangs") => async {
                signal.cancelled().await;
                Err(UndeliveredNudge::Failed(
                    "The message was stopped.".to_owned(),
                ))
            }
            .boxed_local(),
            Some("permission") => soon(Err(UndeliveredNudge::ReachedPermissionPrompt)),
            Some(reason) => soon(Err(UndeliveredNudge::Failed(reason.to_owned()))),
        }
    }

    fn take_moved_message(&self, task_id: &str) -> Option<Box<dyn MovedMessage>> {
        let text = self.turns.take("moved", task_id)?.as_str()?.to_owned();
        Some(Box::new(FakeMovedMessage {
            log: self.log.clone(),
            text,
            hold_fails: self.turns.get("holdFails"),
        }))
    }
}

impl TestApp {
    pub(crate) fn new_signal(&self) -> CancellationToken {
        self.fake.new_signal()
    }

    pub(crate) fn meanwhile(&self, point: &str) {
        self.fake.meanwhile(point);
    }

    pub(crate) fn fail_if_told(&self, what: &str) -> Result<()> {
        self.fake.fail_if_told(what)
    }

    /// From here on the sessions of `waitsAtLimit` wait at their usage limit.
    pub(crate) fn know_limit_waits(&self) {
        let turns = self.fake.turns.clone();
        let limit_wait = move |session_id: &str| turns.lists("waitsAtLimit", session_id);
        self.workflows.set_limit_wait(Some(Rc::new(limit_wait)));
    }

    /// An attempt that is asked for runs at once, as in the recording.
    pub(super) fn run_attempts(&self) {
        let (workflows, fake) = (Rc::downgrade(&self.workflows), self.fake.clone());
        self.workflows
            .set_attempt_runner(Some(Rc::new(move |project_id, task_id, session_id| {
                fake.log
                    .push(json!(["attempt", project_id, task_id, session_id]));
                let workflows = workflows.upgrade().unwrap();
                if fake.turns.get("attemptsDropped") == Some(true) {
                    workflows.note_recovery_attempt_dropped(task_id);
                    return;
                }
                let (signal, task_id, helped) =
                    (fake.new_signal(), task_id.to_owned(), workflows.clone());
                workflows
                    .detach(async move { helped.run_recovery_attempt(&task_id, &signal).await });
            })));
    }
}
