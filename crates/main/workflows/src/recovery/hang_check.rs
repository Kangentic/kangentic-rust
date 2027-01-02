//! Interrupts an agent that is busy and has written nothing for too long: `workflow-hang-check.ts`.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::time::Duration;

use kangentic_activity_tracking::TimerId;
use kangentic_agent_common::agent::cli::cli_target::place_from_stored;
use kangentic_shared_domain::js;
use kangentic_shared_types::{ActivityReason, ActivityState, Session, SessionStatus};

use crate::agent::agent_app::HistoryOf;
use crate::error::Result;
use crate::recovery::StepPlace;
use crate::service::first_eight;
use crate::service::home::given;
use crate::workflows::Workflows;

const MINUTE_MS: f64 = 60_000.0;
const HANG_CHECK_INTERVAL: Duration = Duration::from_secs(60);
/// How long an interrupt has to show before the agent counts as gone for good.
pub const INTERRUPT_LANDING_MS: f64 = 2.0 * MINUTE_MS;

#[derive(Clone, Copy)]
struct InterruptedTurn {
    last_write_at: f64,
    interrupted_at: f64,
    notice_sent: bool,
}

/// What the check keeps between two looks.
#[derive(Default)]
pub(crate) struct HangCheck {
    interrupted: RefCell<HashMap<String, InterruptedTurn>>,
    timer: Cell<Option<TimerId>>,
    is_checking: Cell<bool>,
}

impl fmt::Debug for HangCheck {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HangCheck")
            .field("interrupted", &self.interrupted.borrow().len())
            .finish_non_exhaustive()
    }
}

impl HangCheck {
    fn forget(&self, session_id: &str) {
        self.interrupted.borrow_mut().remove(session_id);
    }

    fn interrupted(&self, session_id: &str) -> Option<InterruptedTurn> {
        self.interrupted.borrow().get(session_id).copied()
    }
}

fn whole_minutes(milliseconds: f64) -> f64 {
    (milliseconds / MINUTE_MS).floor()
}

impl Workflows {
    /// `startWorkflowHangCheck`: looks once a minute.
    pub fn start_hang_check(&self) {
        if self.hang_check.timer.get().is_some() {
            return;
        }
        let this = self.this.clone();
        let timer = self.app.timers.every(HANG_CHECK_INTERVAL, move || {
            if let Some(workflows) = this.upgrade() {
                let checked = workflows.clone();
                workflows.detach(async move { checked.check_for_hung_turns().await });
            }
        });
        self.hang_check.timer.set(Some(timer));
    }

    /// `stopWorkflowHangCheck`
    pub fn stop_hang_check(&self) {
        if let Some(timer) = self.hang_check.timer.take() {
            self.app.timers.clear(timer);
        }
        self.hang_check.interrupted.borrow_mut().clear();
        self.hang_check.is_checking.set(false);
    }

    /// `checkForHungTurns`
    pub async fn check_for_hung_turns(&self) {
        if self.hang_check.is_checking.replace(true) {
            return;
        }
        let mut live = HashSet::new();
        for session in self.app.sessions.list() {
            if let Err(error) = self.check_session(&session).await {
                self.report(&error, "hang_check");
                tracing::warn!(
                    "[WORKFLOW] Could not check session {} for a hung turn: {error}",
                    first_eight(&session.id)
                );
            }
            live.insert(session.id);
        }
        self.hang_check
            .interrupted
            .borrow_mut()
            .retain(|session_id, _| live.contains(session_id));
        self.hang_check.is_checking.set(false);
    }

    async fn check_session(&self, session: &Session) -> Result<()> {
        // At its limit a session can show working and write nothing for hours.
        if self.is_waiting_at_limit(&session.id) {
            self.hang_check.forget(&session.id);
            return Ok(());
        }
        let sessions = &self.app.sessions;
        let interrupted = self.hang_check.interrupted(&session.id);
        if interrupted.is_none() && !self.is_busy_turn(session) {
            return Ok(());
        }
        let agent = sessions.agent_name(&session.id).unwrap_or_default();
        let conversation = given(session.agent_session_id.as_ref());
        let spec = self.app.adapters.hung_turn(&agent);
        let (Some(spec), Some(conversation)) = (spec, conversation) else {
            self.hang_check.forget(&session.id);
            return Ok(());
        };
        if !self.is_running_step_task(&session.project_id, &session.task_id) {
            self.hang_check.forget(&session.id);
            return Ok(());
        }
        let now = self.app.timers.now_ms();
        if let Some(interrupted) = interrupted {
            return self
                .check_interrupt_landed(session, &agent, conversation, interrupted, now)
                .await;
        }
        let enough_at = now - spec.quiet_limit_ms;
        let last_write_at = self
            .last_history_write_at(session, &agent, conversation, enough_at)
            .await?;
        let Some(last_write_at) = last_write_at.filter(|at| now - at >= spec.quiet_limit_ms) else {
            return Ok(());
        };
        if self.is_prompt_in_use(session) {
            return Ok(());
        }
        let Some(live) = sessions
            .get(&session.id)
            .filter(|live| self.is_busy_turn(live))
        else {
            return Ok(());
        };
        let Some(place) = self.step_place_of(&live)? else {
            return Ok(());
        };
        let quiet_minutes = whole_minutes(now - last_write_at);
        sessions.write(&session.id, &spec.interrupt_keys);
        sessions.signal_user_interrupt(&session.id);
        self.hang_check.interrupted.borrow_mut().insert(
            session.id.clone(),
            InterruptedTurn {
                last_write_at,
                interrupted_at: now,
                notice_sent: false,
            },
        );
        tracing::warn!(
            "[WORKFLOW] Task {}'s agent wrote nothing for {quiet_minutes} minutes while working; interrupted it.",
            first_eight(&session.task_id)
        );
        self.record_interrupt(
            &place,
            &format!(
                "The agent wrote nothing for {quiet_minutes} minutes while working, so its turn was interrupted."
            ),
        );
        self.start_recovery_over(
            &place,
            None,
            Some("Recovery starts over: a hung turn was interrupted."),
        );
        Ok(())
    }

    async fn check_interrupt_landed(
        &self,
        session: &Session,
        agent: &str,
        conversation: &str,
        interrupted: InterruptedTurn,
        now: f64,
    ) -> Result<()> {
        let enough_at = interrupted.last_write_at + 1.0;
        let Some(last_write_at) = self
            .last_history_write_at(session, agent, conversation, enough_at)
            .await?
        else {
            return Ok(());
        };
        if last_write_at.total_cmp(&interrupted.last_write_at).is_ne() {
            self.hang_check.forget(&session.id);
            return Ok(());
        }
        if interrupted.notice_sent || now - interrupted.interrupted_at < INTERRUPT_LANDING_MS {
            return Ok(());
        }
        let Some(place) = self.step_place_of(session)? else {
            self.hang_check.forget(&session.id);
            return Ok(());
        };
        if let Some(turn) = self
            .hang_check
            .interrupted
            .borrow_mut()
            .get_mut(&session.id)
        {
            turn.notice_sent = true;
        }
        let quiet_minutes = whole_minutes(now - last_write_at);
        let reason = format!(
            "its agent stopped responding: it has written nothing for {quiet_minutes} minutes, and did not answer an interrupt."
        );
        self.announce_stall(&place, &reason, 0);
        // A moment later than the stall, so that the stall counts as before it.
        self.start_recovery_over(
            &place,
            Some(self.app.timers.now_ms() + 1.0),
            Some(
                "Recovery starts over: the agent stopped responding, so the turn that comes back starts a new one.",
            ),
        );
        Ok(())
    }

    fn record_interrupt(&self, place: &StepPlace, detail: &str) {
        let record = || -> Result<()> {
            let database = self.database(&place.project_id)?;
            let runs = self.runs_in(&database);
            Ok(runs.record_workflow_interrupt(place.as_row(), detail)?)
        };
        if let Err(error) = record() {
            self.report(&error, "hang_record");
            tracing::warn!("[WORKFLOW] Could not record an interrupted turn: {error}");
        }
    }

    /// `workflowTarget`
    fn step_place_of(&self, session: &Session) -> Result<Option<StepPlace>> {
        let database = self.database(&session.project_id)?;
        let task = self.tasks_in(&database).get_by_id(&session.task_id)?;
        let Some(task) = task.filter(|task| task.session_id.as_deref() == Some(&session.id)) else {
            return Ok(None);
        };
        Ok(
            given(task.workflow_id.as_ref()).map(|workflow_id| StepPlace {
                project_id: session.project_id.clone(),
                workflow_id: workflow_id.to_owned(),
                task_id: task.id.clone(),
                column_id: task.swimlane_id.clone(),
            }),
        )
    }

    /// A task's agent works on something that should make it write.
    fn is_busy_turn(&self, session: &Session) -> bool {
        let is_of_task = session.transient != Some(true)
            && given(session.workflow_id.as_ref().and_then(Option::as_ref)).is_none();
        session.status == SessionStatus::Running
            && is_of_task
            && self.app.sessions.activity(&session.id) == Some(ActivityState::Thinking)
            && matches!(
                self.app.sessions.activity_reason(&session.id),
                Some(
                    ActivityReason::Tool { .. }
                        | ActivityReason::Subagent { .. }
                        | ActivityReason::TurnActive
                )
            )
    }

    fn is_prompt_in_use(&self, session: &Session) -> bool {
        let draft = self
            .app
            .sessions
            .pending_draft(&session.id)
            .unwrap_or_default();
        let deliveries = &self.app.deliveries;
        !js::trim(&draft).is_empty()
            || deliveries.has_pending_submit(&session.task_id)
            || deliveries.has_pending_message(&session.task_id)
    }

    /// When the agent or one of its subagents wrote last. The subagents are asked only when the agent's own file
    /// is older than `enough_at`.
    async fn last_history_write_at(
        &self,
        session: &Session,
        agent: &str,
        conversation: &str,
        enough_at: f64,
    ) -> Result<Option<f64>> {
        let (sessions, adapters) = (&self.app.sessions, &self.app.adapters);
        let place = sessions
            .cli_target(&session.id)
            .and_then(|stored| place_from_stored(&stored));
        let reported_path = sessions.reported_transcript_path(&session.id);
        let history = HistoryOf {
            agent_session_id: conversation,
            cwd: &session.cwd,
            place: place.as_ref(),
            reported_path: reported_path.as_deref(),
        };
        let file = adapters.locate_history_file(agent, history).await?;
        let Some(newest) = given(file.as_ref()).and_then(|file| self.app.folders.modified_at(file))
        else {
            return Ok(None);
        };
        if newest >= enough_at {
            return Ok(Some(newest));
        }
        let subagents = adapters.newest_subagent_write(agent, history);
        Ok(Some(
            subagents.map_or(newest, |written| newest.max(written)),
        ))
    }
}
