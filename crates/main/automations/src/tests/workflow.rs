//! A made-up workflow. It writes down what it is told, and answers what a test says.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_shared_types::{ActivityState, SessionResumer, Task};
use kangentic_workflows::turn::turn_app::EndedTaskTurn;
use kangentic_workflows::{
    HeldMove, RecoveryTarget, ReleasedMove, RowMove, StepOutcome, WorkflowStepResult,
};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::app::Failure;
use crate::conditions::condition_prompt::ConditionAnswer;
use crate::runner::abort::AbortSignal;
use crate::turn_end::{TurnEndWorkflow, TurnStep};

/// A step that was checked, with the reply it was given.
#[derive(Debug)]
pub(super) struct SeenStep {
    pub(super) turn: EndedTaskTurn,
    pub(super) column_id: String,
    pub(super) agent_reply: Option<String>,
    pub(super) accept_held: bool,
    pub(super) released_move: Option<ReleasedMove>,
    pub(super) row_condition_answers: Option<IndexMap<String, ConditionAnswer>>,
}

#[derive(Default)]
pub(super) struct TestWorkflow {
    /// The tasks whose workflow runs.
    pub(super) running: RefCell<HashSet<String>>,
    pub(super) is_paused: Cell<bool>,
    /// What the background command that holds the turn is called.
    pub(super) held_by: RefCell<Option<String>>,
    /// What each check of a step finds. With none left it finds no step.
    pub(super) outcomes: RefCell<VecDeque<Result<StepOutcome, String>>>,
    /// What happens while the next step is checked.
    pub(super) during_step: RefCell<Option<Box<dyn FnOnce()>>>,
    /// The steps that were checked.
    pub(super) steps: Rc<RefCell<Vec<SeenStep>>>,
    /// The results that were told of.
    pub(super) results: RefCell<Vec<ToldResult>>,
    pub(super) held_moves: RefCell<HashMap<String, HeldMove>>,
    pub(super) row_moves: RefCell<Vec<RowMove>>,
    pub(super) repeats_working: Cell<bool>,
    pub(super) has_recovery: Cell<bool>,
    /// The session that waits at its usage limit.
    pub(super) at_limit: RefCell<Option<String>>,
    /// The next attempt of recovery goes on until this is sent.
    pub(super) attempt: RefCell<Option<oneshot::Receiver<()>>>,
    pub(super) attempt_fails: Cell<bool>,
    /// Everything else that it was told.
    pub(super) told: RefCell<Vec<String>>,
    /// Whom it was told of, by the call, and who let the session go on.
    pub(super) targets: RefCell<Vec<(&'static str, RecoveryTarget, Option<SessionResumer>)>>,
    /// What it was asked, by the call.
    pub(super) asked: RefCell<Vec<Value>>,
}

/// With the start of its turn, and who let the session go on.
type ToldResult = (WorkflowStepResult, Option<f64>, Option<SessionResumer>);

impl TestWorkflow {
    pub(super) fn run_for(&self, task_id: &str) {
        self.running.borrow_mut().insert(task_id.to_owned());
    }

    fn tell(&self, what: String) {
        self.told.borrow_mut().push(what);
    }

    fn aim(&self, call: &'static str, target: &RecoveryTarget, resumed_by: Option<SessionResumer>) {
        self.targets
            .borrow_mut()
            .push((call, target.clone(), resumed_by));
    }

    fn ask(&self, question: Value) {
        self.asked.borrow_mut().push(question);
    }
}

impl TurnEndWorkflow for TestWorkflow {
    fn step_applies(&self, task: &Task, project_id: &str) -> bool {
        self.ask(json!(["step_applies", project_id]));
        self.running.borrow().contains(&task.id)
    }

    fn is_paused(&self, _: &Task, project_id: &str) -> bool {
        self.ask(json!(["is_paused", project_id]));
        self.is_paused.get()
    }

    fn held_move_reason(&self, session_id: &str) -> Option<String> {
        self.ask(json!(["held_move_reason", session_id]));
        self.held_by.borrow().clone()
    }

    fn run_step(&self, step: TurnStep) -> LocalBoxFuture<'static, Result<StepOutcome, Failure>> {
        if let Some(happens) = self.during_step.take() {
            happens();
        }
        let outcome = self.outcomes.borrow_mut().pop_front();
        let outcome = outcome.unwrap_or(Ok(StepOutcome::Dropped));
        let steps = self.steps.clone();
        Box::pin(async move {
            let seen = SeenStep {
                agent_reply: step.agent_reply.await,
                turn: step.turn,
                column_id: step.column_id,
                accept_held: step.accept_held,
                released_move: step.released_move,
                row_condition_answers: step.row_condition_answers,
            };
            steps.borrow_mut().push(seen);
            outcome.map_err(Failure::from)
        })
    }

    fn after_step(
        &self,
        target: &RecoveryTarget,
        result: &WorkflowStepResult,
        turn_started_at: Option<f64>,
        resumed_by: Option<SessionResumer>,
    ) {
        self.aim("after_step", target, resumed_by);
        let told = (result.clone(), turn_started_at, resumed_by);
        self.results.borrow_mut().push(told);
    }

    fn hold_row_move(&self, target: &RecoveryTarget, row_move: RowMove) {
        self.aim("hold_row_move", target, None);
        self.row_moves.borrow_mut().push(row_move);
    }

    fn repeats_working_verdict(
        &self,
        task_id: &str,
        column_id: &str,
        last_line: Option<&str>,
    ) -> bool {
        self.ask(json!([
            "repeats_working_verdict",
            task_id,
            column_id,
            last_line
        ]));
        self.repeats_working.get()
    }

    fn note_held_turn_drained(&self, target: &RecoveryTarget) {
        self.aim("note_held_turn_drained", target, None);
        self.tell(format!("drained {}", target.place.task_id));
    }

    fn resume_recovery(&self, target: &RecoveryTarget, resumed_by: SessionResumer) {
        self.aim("resume_recovery", target, Some(resumed_by));
        self.tell(format!("resumed {}", target.place.task_id));
    }

    fn is_waiting_at_limit(&self, session_id: &str) -> bool {
        self.at_limit.borrow().as_deref() == Some(session_id)
    }

    fn arm_recovery_on_idle(&self, session_id: &str) {
        self.tell(format!("idle {session_id}"));
    }

    fn note_session_activity(&self, session_id: &str, activity: ActivityState) {
        self.tell(format!("activity {session_id} {}", activity.as_str()));
    }

    fn note_recovery_turn_ended(&self, session_id: &str) {
        self.tell(format!("ended {session_id}"));
    }

    fn note_recovery_turn_failed(&self, session_id: &str) {
        self.tell(format!("failed {session_id}"));
    }

    fn run_recovery_attempt(
        &self,
        task_id: &str,
        _: &AbortSignal,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let fails = self.attempt_fails.get();
        self.tell(format!("attempt {task_id}"));
        let attempt = self.attempt.take();
        Box::pin(async move {
            if let Some(attempt) = attempt {
                _ = attempt.await;
            }
            if fails {
                Err("It fell over".into())
            } else {
                Ok(())
            }
        })
    }

    fn note_recovery_attempt_dropped(&self, task_id: &str) {
        self.tell(format!("dropped {task_id}"));
    }

    fn held_move(&self, task_id: &str) -> Option<HeldMove> {
        self.held_moves.borrow().get(task_id).cloned()
    }

    fn set_held_move(&self, task_id: &str, held: HeldMove) {
        self.held_moves
            .borrow_mut()
            .insert(task_id.to_owned(), held);
    }

    fn clear_held_move(&self, task_id: &str) {
        self.held_moves.borrow_mut().remove(task_id);
    }

    fn has_recovery(&self, _: &str) -> bool {
        self.has_recovery.get()
    }
}
