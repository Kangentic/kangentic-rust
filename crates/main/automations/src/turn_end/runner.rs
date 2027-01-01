//! `turn-end/turn-end-runner.ts`: hears that a turn ended, and gives each task one pass at a time. `pass.rs` has what
//! a pass does.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use kangentic_agent_launch::conversation::TranscriptAnchor;
use kangentic_db_repositories::FailureLog;
use kangentic_shared_domain::activity_engine::{ActivityDisposition, disposition_of};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    ActivityState, EventType, PromptReason, SessionEvent, SessionResumer,
};
use kangentic_workflows::ResumedSession;
use kangentic_workflows::turn::turn_app::EndedTaskTurn;

use super::runner_app::{ColumnEngine, TurnEndHost, TurnSessions};
use super::{
    AGENT_REPLY_TIMEOUT_MS, AbandonedTurn, AbandonedTurns, CarriedTurns, MovesFromRows, RecapTurns,
    TurnAnchored, TurnEndPasses, TurnEndWorkflow, TurnOfSession, TypedMessages, short,
};
use crate::adapters::registry::AutomationRegistry;
use crate::app::{AutomationNotices, Failure, Reports};
use crate::runner::started::Started;
use crate::runner::stopped_mark::StoppedMarks;

const SOURCE: &str = "turn_end";

/// The parts of the app that the end of a turn needs. The rest is in [`MovesFromRows`].
#[derive(Clone)]
pub struct TurnEndParts {
    pub sessions: Rc<dyn TurnSessions>,
    pub moves: Rc<MovesFromRows>,
    pub carried: Rc<CarriedTurns>,
    pub typed: Rc<TypedMessages>,
    pub abandoned: Rc<AbandonedTurns>,
    pub stopped: Rc<StoppedMarks>,
    pub registry: Rc<AutomationRegistry>,
    pub engine: Rc<dyn ColumnEngine>,
    pub notices: Rc<dyn AutomationNotices>,
    pub host: Rc<dyn TurnEndHost>,
    pub reports: Rc<dyn Reports>,
    pub failure_log: Rc<dyn FailureLog>,
}

/// Why a pass runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PassKind {
    /// A turn ended. `was_held` when its background work held it before, and that was told.
    Ended { was_held: bool },
    /// A turn is over but for its background work.
    Held,
    /// The turn may have ended while nobody looked.
    CatchUp(SessionResumer),
    /// Workflow recovery makes an attempt.
    Recovery,
}

impl PassKind {
    /// It gives way to the end of a turn.
    const fn is_background(self) -> bool {
        matches!(self, Self::CatchUp(_) | Self::Recovery)
    }

    const fn stage(self) -> &'static str {
        match self {
            Self::Recovery => "recovery",
            Self::CatchUp(_) => "catch_up",
            Self::Ended { .. } | Self::Held => "pass",
        }
    }
}

/// The two counts of a session at one time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Marks {
    user_work: u64,
    turn_end: u64,
}

#[derive(Debug, Clone)]
pub(super) struct PassRequest {
    pub(super) turn: EndedTaskTurn,
    pub(super) kind: PassKind,
    pub(super) marks: Marks,
    /// The turn was left for newer work, in this column.
    pub(super) reclaimed_for_column: Option<String>,
}

/// The work that began after a turn that nobody judged.
#[derive(Debug, Clone, PartialEq)]
struct NewerWork {
    anchor: Option<TranscriptAnchor>,
    work_serial: Option<f64>,
}

/// Runs what a column does when its agent ends a turn. Whoever has the session manager tells it what happens there.
pub struct TurnEndRunner {
    pub(super) parts: TurnEndParts,
    /// The tasks with a pass under way, and the one that waits.
    passes: RefCell<HashMap<String, Option<PassRequest>>>,
    /// The turn, by its session, whose pass ran while background work held it.
    pub(super) held_passes_served: RefCell<HashMap<String, f64>>,
}

impl TurnEndRunner {
    #[must_use]
    pub fn new(parts: TurnEndParts) -> Rc<Self> {
        Rc::new(Self {
            parts,
            passes: RefCell::default(),
            held_passes_served: RefCell::default(),
        })
    }

    pub(super) fn workflow(&self) -> &dyn TurnEndWorkflow {
        &*self.parts.moves.parts.workflow
    }

    pub(crate) fn passes(&self) -> &Rc<TurnEndPasses> {
        &self.parts.moves.parts.held.parts.messages.parts.passes
    }

    pub(super) fn recaps(&self) -> &Rc<RecapTurns> {
        &self.parts.moves.parts.held.parts.recaps
    }

    /// `setImmediate`
    fn soon(self: &Rc<Self>, work: impl FnOnce(&Rc<Self>) + 'static) {
        let runner = self.clone();
        let background = &self.parts.moves.parts.held.parts.messages.parts.background;
        background.spawn(Box::pin(async move { work(&runner) }));
    }

    fn start(&self, work: impl Future<Output = ()> + 'static) {
        let background = &self.parts.moves.parts.held.parts.messages.parts.background;
        drop(Started::new(&**background, work));
    }

    fn marks(&self, session_id: &str) -> Marks {
        Marks {
            user_work: self.parts.abandoned.user_work_mark(session_id),
            turn_end: self.parts.abandoned.turn_end_mark(session_id),
        }
    }

    /// `turn-ended`. `held_reported` says that [`turn_held`](Self::turn_held) told of this turn.
    pub fn turn_ended(self: &Rc<Self>, turn: EndedTaskTurn, held_reported: bool) {
        let session_id = &turn.session_id;
        self.parts.abandoned.note_turn_ended(session_id);
        if !held_reported {
            self.held_passes_served.borrow_mut().remove(session_id);
            self.workflow().note_recovery_turn_ended(session_id);
        }
        let was_held = held_reported;
        self.request_soon(turn, PassKind::Ended { was_held });
    }

    /// `turn-ended-held`: only background work holds the turn.
    pub fn turn_held(self: &Rc<Self>, turn: EndedTaskTurn) {
        self.workflow().note_recovery_turn_ended(&turn.session_id);
        self.request_soon(turn, PassKind::Held);
    }

    fn request_soon(self: &Rc<Self>, turn: EndedTaskTurn, kind: PassKind) {
        let marks = self.marks(&turn.session_id);
        let request = PassRequest {
            turn,
            kind,
            marks,
            reclaimed_for_column: None,
        };
        self.soon(move |runner| runner.schedule(request));
    }

    /// `turn-anchor`
    pub fn turn_anchored(self: &Rc<Self>, turn: TurnAnchored) {
        self.soon(move |runner| runner.parts.carried.record_open_turn(&turn));
    }

    /// `session-resumed`
    pub fn session_resumed(self: &Rc<Self>, resumed: ResumedSession) {
        self.soon(move |runner| {
            let (project_id, task_id) = (&resumed.project_id, &resumed.task_id);
            runner.parts.stopped.refresh(project_id, task_id);
            runner.catch_up(resumed);
        });
    }

    /// What `setWorkflowCatchUp` is given.
    pub fn catch_up_soon(self: &Rc<Self>, resumed: ResumedSession) {
        self.soon(move |runner| runner.catch_up(resumed));
    }

    /// `catchUpAfterResume`: judges the last turn of a session that is back, if nobody did.
    fn catch_up(self: &Rc<Self>, resumed: ResumedSession) {
        let marks = self.marks(&resumed.session_id);
        self.schedule(PassRequest {
            kind: PassKind::CatchUp(resumed.resumed_by),
            turn: EndedTaskTurn {
                session_id: resumed.session_id,
                task_id: resumed.task_id,
                project_id: resumed.project_id,
                agent_session_id: resumed.agent_session_id,
                isolated_swimlane_id: resumed.isolated_swimlane_id,
                turn_started_at: None,
                work_serial: resumed.work_serial,
                transcript_anchor: None,
            },
            marks,
            reclaimed_for_column: None,
        });
    }

    /// What `setRecoveryAttemptRunner` is given.
    pub fn attempt_recovery(self: &Rc<Self>, project_id: &str, task_id: &str, session_id: &str) {
        self.schedule(PassRequest {
            turn: EndedTaskTurn {
                session_id: session_id.to_owned(),
                task_id: task_id.to_owned(),
                project_id: project_id.to_owned(),
                agent_session_id: None,
                isolated_swimlane_id: None,
                turn_started_at: None,
                work_serial: 0.0,
                transcript_anchor: None,
            },
            kind: PassKind::Recovery,
            marks: self.marks(session_id),
            reclaimed_for_column: None,
        });
    }

    /// `activity`
    pub fn activity_changed(self: &Rc<Self>, session_id: &str, activity: ActivityState) {
        if disposition_of(activity) == ActivityDisposition::Idle {
            let now = self
                .parts
                .moves
                .parts
                .held
                .parts
                .messages
                .parts
                .timers
                .now_ms();
            self.recaps().note_idle(session_id, now);
        }
        if activity == ActivityState::Idle {
            if self.parts.abandoned.has(session_id) {
                self.reclaim_soon(session_id);
            }
            let idle = session_id.to_owned();
            self.soon(move |runner| runner.workflow().arm_recovery_on_idle(&idle));
        }
        self.workflow().note_session_activity(session_id, activity);
    }

    /// `event`
    pub fn event(&self, session_id: &str, event: &SessionEvent) {
        let kind = event.r#type.known();
        let is_app_made = event.detail.as_deref() == Some(PromptReason::PtyActivity.as_str());
        if kind == Some(EventType::Prompt) && !is_app_made {
            self.recaps().note_prompt(session_id);
            self.parts.abandoned.note_user_work(session_id);
        }
        let is_cut_off = match kind {
            Some(EventType::Interrupted) => {
                !self.parts.sessions.is_internal_event(session_id, event)
            }
            Some(EventType::TurnFailed) => true,
            _ => false,
        };
        if is_cut_off {
            self.parts.abandoned.note_user_work(session_id);
            self.workflow().note_recovery_turn_failed(session_id);
        }
    }

    /// `session-removed`
    pub fn session_removed(&self, session_id: &str) {
        self.recaps().forget(session_id, false);
        self.parts.abandoned.forget_session(session_id);
        self.held_passes_served.borrow_mut().remove(session_id);
        self.parts.typed.forget_session(session_id);
    }

    /// `takeHeldPassServed`: whether this turn had its pass while it was held.
    pub(super) fn take_held_pass_served(&self, turn: &EndedTaskTurn) -> bool {
        self.held_passes_served
            .borrow_mut()
            .remove(&turn.session_id)
            == Some(turn.work_serial)
    }

    /// `abandonForNewerWork`: keeps the turn, should the work after it say nothing of its own.
    pub(super) fn abandon_for_newer_work(self: &Rc<Self>, request: &PassRequest, column_id: &str) {
        let turn = &request.turn;
        let session_id = &turn.session_id;
        if self
            .parts
            .sessions
            .current_work_serial(session_id)
            .is_none()
            || self.parts.abandoned.turn_end_mark(session_id) != request.marks.turn_end
        {
            return;
        }
        let is_replaced = {
            let passes = self.passes.borrow();
            let waiting = passes.get(&turn.task_id).and_then(Option::as_ref);
            waiting.is_some_and(|waiting| !matches!(waiting.kind, PassKind::CatchUp(_)))
        };
        if is_replaced {
            return;
        }
        self.parts.abandoned.note(AbandonedTurn {
            turn: turn.clone(),
            column_id: column_id.to_owned(),
            was_held: request.kind == PassKind::Ended { was_held: true },
            user_work_mark: request.marks.user_work,
            turn_end_mark: request.marks.turn_end,
        });
        if self.parts.sessions.activity(session_id) == Some(ActivityState::Idle) {
            self.reclaim_soon(session_id);
        }
    }

    /// `scheduleReclaim`
    fn reclaim_soon(self: &Rc<Self>, session_id: &str) {
        let newer = NewerWork {
            anchor: self.parts.sessions.current_turn_anchor(session_id),
            work_serial: self.parts.sessions.current_work_serial(session_id),
        };
        let session_id = session_id.to_owned();
        self.soon(move |runner| {
            let reclaiming = runner.clone();
            runner.start(async move {
                if let Err(error) = reclaiming.reclaim(&session_id, &newer).await {
                    let label = short(&session_id);
                    tracing::error!(
                        "[turn-end] Could not judge session {label}'s earlier turn end: {error}"
                    );
                    reclaiming.report(&error, "reclaim");
                }
            });
        });
    }

    fn report(&self, error: &Failure, stage: &'static str) {
        self.parts
            .reports
            .report(SOURCE, &**error, &[("stage", stage)], &[]);
    }

    /// `reclaimAbandonedTurn`: judges a turn that was left for newer work, when that work ended with nothing said.
    async fn reclaim(self: &Rc<Self>, session_id: &str, newer: &NewerWork) -> Result<(), Failure> {
        let Some(abandoned) = self.parts.abandoned.take(session_id) else {
            return Ok(());
        };
        if self.reclaim_serial(&abandoned, newer).is_none() {
            return Ok(());
        }
        let turn = &abandoned.turn;
        let label = short(&turn.task_id);
        let left = format!(
            "[turn-end] Left task {label}'s earlier turn end unjudged: the work after it ended with no turn end, and"
        );
        let Some(anchor) = &newer.anchor else {
            tracing::info!("{left} where that work began in the transcript is unknown.");
            return Ok(());
        };
        // The original opens the project's database for the read, and fails when it does not open.
        drop(self.parts.moves.parts.databases.get(&turn.project_id)?);
        let newer_turn = TurnOfSession {
            transcript_anchor: Some(anchor.clone()),
            ..TurnOfSession::from(turn)
        };
        let reader = &self.parts.carried.reader;
        let Ok(reply) = reader
            .final_reply(&newer_turn, AGENT_REPLY_TIMEOUT_MS)
            .await
        else {
            tracing::info!("{left} its reply could not be read.");
            return Ok(());
        };
        if reply.is_some_and(|reply| !js::trim(&reply.text).is_empty()) {
            tracing::info!(
                "[turn-end] Left task {label}'s earlier turn end unjudged: the work after it wrote a reply of its own and ended with no turn end."
            );
            return Ok(());
        }
        let Some(work_serial) = self.reclaim_serial(&abandoned, newer) else {
            return Ok(());
        };
        tracing::info!(
            "[turn-end] Judging task {label}'s earlier turn end: the work after it ended with no turn end and wrote no reply of its own."
        );
        self.schedule(PassRequest {
            turn: EndedTaskTurn {
                work_serial,
                ..abandoned.turn
            },
            kind: PassKind::Ended {
                was_held: abandoned.was_held,
            },
            marks: Marks {
                user_work: abandoned.user_work_mark,
                turn_end: abandoned.turn_end_mark,
            },
            reclaimed_for_column: Some(abandoned.column_id),
        });
        Ok(())
    }

    /// `reclaimSerial`: the session's turn now, when the abandoned one may be judged. Otherwise it waits on, unless
    /// something else came between.
    fn reclaim_serial(
        self: &Rc<Self>,
        abandoned: &AbandonedTurn,
        newer: &NewerWork,
    ) -> Option<f64> {
        let session_id = &abandoned.turn.session_id;
        let marks = self.marks(session_id);
        if marks.user_work != abandoned.user_work_mark || marks.turn_end != abandoned.turn_end_mark
        {
            return None;
        }
        let work_serial = self.parts.sessions.current_work_serial(session_id)?;
        let newer_serial = newer.work_serial?;
        let is_idle = self.parts.sessions.activity(session_id) == Some(ActivityState::Idle);
        #[expect(clippy::float_cmp, reason = "a count")]
        if is_idle && work_serial == newer_serial {
            return Some(work_serial);
        }
        self.parts.abandoned.note(abandoned.clone());
        if is_idle {
            self.reclaim_soon(session_id);
        }
        None
    }

    /// `schedulePass`: runs it now, or when the pass of the task that runs is over.
    pub(super) fn schedule(self: &Rc<Self>, request: PassRequest) {
        let task_id = request.turn.task_id.clone();
        let mut passes = self.passes.borrow_mut();
        if let Some(waiting) = passes.get_mut(&task_id) {
            let is_recovery = request.kind == PassKind::Recovery;
            let had_recovery = waiting
                .as_ref()
                .is_some_and(|waiting| waiting.kind == PassKind::Recovery);
            let takes_place = !request.kind.is_background() || waiting.is_none();
            if takes_place {
                *waiting = Some(request);
            }
            drop(passes);
            let is_one_dropped = if takes_place {
                had_recovery && !is_recovery
            } else {
                is_recovery && !had_recovery
            };
            if is_one_dropped {
                self.workflow().note_recovery_attempt_dropped(&task_id);
            }
            return;
        }
        passes.insert(task_id.clone(), None);
        drop(passes);
        let runner = self.clone();
        self.start(async move {
            let mut next = Some(request);
            while let Some(request) = next {
                runner.passes.borrow_mut().insert(task_id.clone(), None);
                let result = match request.kind {
                    PassKind::Recovery => runner.run_recovery(&request.turn).await,
                    PassKind::CatchUp(resumed_by) => {
                        runner.run_catch_up(&request.turn, resumed_by).await
                    }
                    PassKind::Ended { .. } | PassKind::Held => runner.run_pass(&request).await,
                };
                if let Err(error) = result {
                    tracing::error!(
                        "[turn-end] Pass failed for task {}: {error}",
                        short(&task_id)
                    );
                    runner.report(&error, request.kind.stage());
                }
                next = runner
                    .passes
                    .borrow_mut()
                    .get_mut(&task_id)
                    .and_then(Option::take);
            }
            runner.passes.borrow_mut().remove(&task_id);
        });
    }
}

impl fmt::Debug for TurnEndRunner {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TurnEndRunner")
            .field("passes", &self.passes)
            .finish_non_exhaustive()
    }
}
