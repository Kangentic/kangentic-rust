//! `condition-check.ts`: asks the Automation agent about the conditions of some rows, two questions at once at
//! most in the whole app.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt;
use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_shared_domain::js;
use kangentic_shared_types::{AppConfig, BackgroundCallJob};
use serde::Serialize;
use tokio::sync::oneshot;

use crate::automation_agent::{
    AutomationAgent, AutomationAgentGapCause, AutomationAgentJob, ResolvedAutomationAgent,
};
use crate::background_calls::BackgroundCallMeta;
use crate::conditions::condition_prompt::{
    ConditionAnswer, ConditionPromptInput, ConditionPromptRow, build_condition_prompt,
    parse_condition_reply,
};
use crate::js::first_units;
use crate::runner::abort::{AbortController, AbortSignal};
use crate::runner::started::{Started, timer_delay};

const MAX_CONCURRENT_CHECKS: usize = 2;
const UNANSWERED_REPLY_LOG_CHARS: usize = 1_000;
const UNANSWERED_REASON: &str = "The Automation agent did not answer this condition.";

/// The answer to every row that was asked about.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConditionAnswers {
    /// By the id of the row.
    pub answers: IndexMap<String, ConditionAnswer>,
    pub agent_name: String,
    /// The first call. `None` when there was nothing to ask.
    pub call_id: Option<String>,
}

/// Why conditions were not checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ConditionCheckGapCause {
    /// See [`AutomationAgentGapCause::Unavailable`].
    Unavailable,
    Failed,
    /// The caller called it off.
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConditionCheckGap {
    pub reason: String,
    pub cause: ConditionCheckGapCause,
    /// The call that was made for it, if one was.
    pub call_id: Option<String>,
}

pub type ConditionCheckOutcome = Result<ConditionAnswers, ConditionCheckGap>;

/// When to stop waiting.
#[derive(Debug, Clone, Default)]
pub struct ConditionCheckLimits {
    pub signal: Option<AbortSignal>,
    pub timeout_ms: Option<f64>,
}

/// What a check is written down under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConditionCheckCall {
    pub project_id: Option<String>,
    pub task_id: Option<String>,
    pub swimlane_id: Option<String>,
    pub job: ConditionCheckJob,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConditionCheckJob {
    ConditionCheck,
    WorkflowStep,
}

impl From<ConditionCheckJob> for BackgroundCallJob {
    fn from(job: ConditionCheckJob) -> Self {
        match job {
            ConditionCheckJob::ConditionCheck => Self::ConditionCheck,
            ConditionCheckJob::WorkflowStep => Self::WorkflowStep,
        }
    }
}

/// Lets two checks run and keeps the others in line.
#[derive(Default)]
struct CheckSlots {
    running: Cell<usize>,
    next_id: Cell<u64>,
    waiting: RefCell<VecDeque<(u64, oneshot::Sender<CheckSlot>)>>,
}

/// One of the places for a check that runs. Dropping it gives it to the next in line.
struct CheckSlot(Rc<CheckSlots>);

impl Drop for CheckSlot {
    fn drop(&mut self) {
        self.0.release();
    }
}

impl CheckSlots {
    fn take(self: &Rc<Self>) -> CheckSlot {
        self.running.set(self.running.get() + 1);
        CheckSlot(self.clone())
    }

    /// `None` when the signal stopped the wait.
    async fn acquire(self: Rc<Self>, signal: &AbortSignal) -> Option<CheckSlot> {
        if signal.is_aborted() {
            return None;
        }
        if self.running.get() < MAX_CONCURRENT_CHECKS {
            return Some(self.take());
        }
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        let (sender, slot) = oneshot::channel();
        self.waiting.borrow_mut().push_back((id, sender));
        let slots = Rc::downgrade(&self);
        // It leaves the line in that moment, so that no slot goes to one that is not there any more.
        let _listener = signal.on_abort(move || {
            if let Some(slots) = slots.upgrade() {
                slots
                    .waiting
                    .borrow_mut()
                    .retain(|(waiter, _)| *waiter != id);
            }
        });
        slot.await.ok()
    }

    fn release(self: &Rc<Self>) {
        self.running.set(self.running.get().saturating_sub(1));
        let next = self.waiting.borrow_mut().pop_front();
        if let Some((_, waiter)) = next {
            // A waiter that is gone hands the slot back, and it goes to the one after it.
            drop(waiter.send(self.take()));
        }
    }
}

/// What came of one question.
enum AskResult {
    Reply { reply: String, call_id: String },
    Stopped { call_id: Option<String> },
    Failed { detail: String, call_id: String },
}

/// Asks about conditions.
#[derive(Clone)]
pub struct ConditionChecks {
    agent: Rc<AutomationAgent>,
    slots: Rc<CheckSlots>,
}

/// One check's wait for an end, whoever sets it.
struct Limit {
    stop: AbortController,
    is_timed_out: Rc<Cell<bool>>,
}

impl Limit {
    fn stopped(&self, call_id: Option<String>) -> ConditionCheckGap {
        let (reason, cause) = if self.is_timed_out.get() {
            (
                "The Automation agent did not answer in time, so the condition was not checked.",
                ConditionCheckGapCause::Failed,
            )
        } else {
            (
                "The condition check was stopped because the task moved on.",
                ConditionCheckGapCause::Stopped,
            )
        };
        ConditionCheckGap {
            reason: reason.to_owned(),
            cause,
            call_id,
        }
    }
}

impl ConditionChecks {
    #[must_use]
    pub fn new(agent: Rc<AutomationAgent>) -> Self {
        Self {
            agent,
            slots: Rc::default(),
        }
    }

    /// `automationAgentUnavailableReason`: why no condition can be checked with these settings.
    pub async fn unavailable_reason(&self, config: &AppConfig) -> Option<String> {
        let agent = self.agent.resolve(config, AutomationAgentJob::Check).await;
        agent.err().map(|gap| gap.reason)
    }

    /// `checkAutomationConditions`. A reply that leaves some out is asked for those once more. The agent's run
    /// goes on, and keeps its place in the line, when a limit ends the wait for it.
    ///
    /// # Errors
    /// Why nothing was checked.
    pub async fn check(
        &self,
        config: Rc<AppConfig>,
        input: ConditionPromptInput,
        limits: ConditionCheckLimits,
        call: ConditionCheckCall,
    ) -> ConditionCheckOutcome {
        if input.rows.is_empty() {
            return Ok(ConditionAnswers::default());
        }
        let limit = Limit {
            stop: AbortController::new(),
            is_timed_out: Rc::default(),
        };
        if limits.signal.as_ref().is_some_and(AbortSignal::is_aborted) {
            limit.stop.abort();
        }
        let stop = limit.stop.clone();
        let _listener = limits
            .signal
            .as_ref()
            .map(|signal| signal.on_abort(move || stop.abort()));
        let timers = &self.agent.calls.timers;
        let timer = limits.timeout_ms.map(|timeout_ms| {
            let (stop, is_timed_out) = (limit.stop.clone(), limit.is_timed_out.clone());
            timers.after(timer_delay(timeout_ms), move || {
                is_timed_out.set(true);
                stop.abort();
            })
        });
        let outcome = self.check_within(config, input, &limit, &call).await;
        if let Some(timer) = timer {
            timers.clear(timer);
        }
        outcome
    }

    async fn check_within(
        &self,
        config: Rc<AppConfig>,
        mut input: ConditionPromptInput,
        limit: &Limit,
        call: &ConditionCheckCall,
    ) -> ConditionCheckOutcome {
        let signal = limit.stop.signal();
        let agent = self.agent.clone();
        let resolving = Started::new(&*self.agent.calls.background, async move {
            agent.resolve(&config, AutomationAgentJob::Check).await
        });
        let Some(agent) = resolving.until_aborted(signal).await else {
            return Err(limit.stopped(None));
        };
        let agent = agent.map_err(|gap| ConditionCheckGap {
            reason: gap.reason,
            cause: match gap.cause {
                AutomationAgentGapCause::Unavailable => ConditionCheckGapCause::Unavailable,
                AutomationAgentGapCause::Failed => ConditionCheckGapCause::Failed,
            },
            call_id: None,
        })?;
        if signal.is_aborted() {
            return Err(limit.stopped(None));
        }

        let prompt = build_condition_prompt(&input, false);
        let (reply, call_id) = match self.ask(&agent, prompt, signal, call).await {
            AskResult::Reply { reply, call_id } => (reply, call_id),
            AskResult::Stopped { call_id } => return Err(limit.stopped(call_id)),
            AskResult::Failed { detail, call_id } => {
                return Err(ConditionCheckGap {
                    reason: format!("The Automation agent could not check the condition: {detail}"),
                    cause: ConditionCheckGapCause::Failed,
                    call_id: Some(call_id),
                });
            }
        };
        let (mut answers, unanswered) = answers_from(&reply, &input.rows, &call_id);
        if !unanswered.is_empty() {
            warn_unanswered(&unanswered, &call_id, &reply, "so it is asked once more");
            input.rows = unanswered
                .iter()
                .map(|position| input.rows[*position].clone())
                .collect();
            let prompt = build_condition_prompt(&input, true);
            if let AskResult::Reply { reply, call_id } =
                self.ask(&agent, prompt, signal, call).await
            {
                let (retried, left_out) = answers_from(&reply, &input.rows, &call_id);
                answers.extend(retried);
                if !left_out.is_empty() {
                    let still_unanswered: Vec<usize> = left_out
                        .iter()
                        .map(|position| unanswered[*position])
                        .collect();
                    let consequence = "again, so it counts as not met";
                    warn_unanswered(&still_unanswered, &call_id, &reply, consequence);
                }
            }
        }
        Ok(ConditionAnswers {
            answers,
            agent_name: agent.agent_name,
            call_id: Some(call_id),
        })
    }

    async fn ask(
        &self,
        agent: &ResolvedAutomationAgent,
        prompt: String,
        signal: &AbortSignal,
        call: &ConditionCheckCall,
    ) -> AskResult {
        let Some(slot) = self.slots.clone().acquire(signal).await else {
            return AskResult::Stopped { call_id: None };
        };
        let meta = BackgroundCallMeta {
            project_id: call.project_id.clone(),
            job: call.job.into(),
            task_id: call.task_id.clone(),
            swimlane_id: call.swimlane_id.clone(),
            agent: agent.agent_name.clone(),
            requested_model: agent.model.clone(),
            effort: agent.effort.clone(),
        };
        let (automation_agent, agent) = (self.agent.clone(), agent.clone());
        let recorded = self.agent.calls.start(meta, |on_usage| async move {
            let account = agent.account.clone();
            let answer = async {
                let home = automation_agent.folders.home().await?;
                let work = move |run_directory| {
                    let adapter = agent.adapter.clone();
                    let run = agent.of(prompt, home, run_directory, on_usage);
                    Box::pin(async move { adapter.answer(run).await }) as _
                };
                automation_agent
                    .folders
                    .with_run_folder(Box::new(work))
                    .await
            }
            .await;
            if let Err(error) = &answer {
                automation_agent.note_run_failed(account.as_ref(), error);
            }
            drop(slot);
            answer
        });
        let call_id = recorded.call_id;
        match recorded.done.until_aborted(signal).await {
            None => AskResult::Stopped {
                call_id: Some(call_id),
            },
            Some(Ok(reply)) => AskResult::Reply { reply, call_id },
            Some(Err(error)) => AskResult::Failed {
                detail: error.to_string(),
                call_id,
            },
        }
    }
}

impl fmt::Debug for ConditionChecks {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ConditionChecks")
            .finish_non_exhaustive()
    }
}

fn warn_unanswered(positions: &[usize], call_id: &str, reply: &str, consequence: &str) {
    let warning = unanswered_warning(positions, call_id, reply, consequence);
    tracing::warn!("{warning}");
}

pub(crate) fn unanswered_warning(
    positions: &[usize],
    call_id: &str,
    reply: &str,
    consequence: &str,
) -> String {
    let labels: Vec<String> = positions
        .iter()
        .map(|position| format!("C{}", position + 1))
        .collect();
    let trimmed = js::trim(reply);
    let clipped = first_units(trimmed, UNANSWERED_REPLY_LOG_CHARS);
    let left_out = js::length(trimmed).saturating_sub(UNANSWERED_REPLY_LOG_CHARS);
    let more = if left_out > 0 {
        format!(" ({left_out} more characters)")
    } else {
        String::new()
    };
    format!(
        "[automations] The Automation agent left {} unanswered {consequence} (call {call_id}). Its reply: {}{more}",
        labels.join(", "),
        serde_json::Value::String(clipped),
    )
}

/// An answer for every row, and the places of the rows that the reply has none for.
fn answers_from(
    reply: &str,
    rows: &[ConditionPromptRow],
    call_id: &str,
) -> (IndexMap<String, ConditionAnswer>, Vec<usize>) {
    let mut parsed = parse_condition_reply(reply, rows.len());
    let mut answers = IndexMap::new();
    let mut unanswered = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let mut answer = parsed.shift_remove(&index).unwrap_or_else(|| {
            unanswered.push(index);
            ConditionAnswer {
                met: false,
                reason: Some(UNANSWERED_REASON.to_owned()),
                call_id: None,
            }
        });
        answer.call_id = Some(call_id.to_owned());
        answers.insert(row.automation_id.clone(), answer);
    }
    (answers, unanswered)
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt;

    use super::*;

    #[test]
    fn a_check_that_was_stopped_before_it_asks_gets_no_slot() {
        let (slots, stop) = (Rc::<CheckSlots>::default(), AbortController::new());
        stop.abort();
        let answer = slots.clone().acquire(stop.signal()).now_or_never().unwrap();
        assert!(answer.is_none());
        assert_eq!(slots.running.get(), 0);
    }

    /// A check of a task that moved on must not stay in line until a slot comes free.
    #[test]
    fn a_check_that_is_stopped_while_it_waits_leaves_the_line_at_once() {
        let (slots, stop) = (Rc::<CheckSlots>::default(), AbortController::new());
        let other = AbortController::new();
        let ask = || Box::pin(slots.clone().acquire(stop.signal()));
        let first = ask().now_or_never().flatten().unwrap();
        let second = ask().now_or_never().flatten().unwrap();
        let mut waiting = Box::pin(slots.clone().acquire(other.signal()));
        assert!((&mut waiting).now_or_never().is_none());
        other.abort();
        assert!(waiting.now_or_never().unwrap().is_none());
        drop((first, second));
        assert_eq!(slots.running.get(), 0);
    }

    /// No app call can drop a waiter, so a recording cannot have this.
    #[test]
    fn a_slot_for_a_waiter_that_is_gone_goes_to_the_next() {
        let (slots, stop) = (Rc::<CheckSlots>::default(), AbortController::new());
        let ask = || Box::pin(slots.clone().acquire(stop.signal()));
        let first = ask().now_or_never().flatten().unwrap();
        let second = ask().now_or_never().flatten().unwrap();
        let (mut third, mut fourth) = (ask(), ask());
        assert!((&mut third).now_or_never().is_none());
        assert!((&mut fourth).now_or_never().is_none());

        // The slot is on its way to the third, which is dropped before it looks.
        drop(first);
        drop(third);
        let fourth = fourth.now_or_never().flatten();
        assert!(fourth.is_some());
        assert_eq!(slots.running.get(), MAX_CONCURRENT_CHECKS);
        drop((second, fourth));
        assert_eq!(slots.running.get(), 0);
    }
}
