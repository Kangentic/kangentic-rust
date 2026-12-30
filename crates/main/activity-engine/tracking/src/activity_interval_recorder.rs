//! Keeps the record of when each session worked and when it waited, as the session manager reports it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use kangentic_shared_domain::activity_engine::{ActivityDisposition, disposition_of};
use kangentic_shared_types::{
    ActivityReason, ActivityState, ActivityStatsSnapshotRecentTransition,
    ActivityStatsSnapshotRecentTransitionReasonKind as ReasonKind, Session,
};

use crate::activity_interval_store::{
    ActivityIntervalStore, IntervalAgent, IntervalError, OpenIntervalInput,
};
use crate::local_time::iso_text;
use crate::timers::Clock;

/// What started an interval of a session that already worked when the record began.
pub const SEED_TRIGGER: &str = "seed";

/// Runs with the store of one project.
pub type StoreWork<'work> =
    &'work mut dyn FnMut(&ActivityIntervalStore<'_>) -> Result<(), IntervalError>;

/// What the recorder needs of the session manager and the databases.
pub trait IntervalHost {
    fn session(&self, session_id: &str) -> Option<Session>;
    fn session_project_id(&self, session_id: &str) -> Option<String>;
    fn session_task_id(&self, session_id: &str) -> Option<String>;
    /// The last of the `recentTransitions` in the session's activity snapshot.
    fn last_transition(&self, session_id: &str) -> Option<ActivityStatsSnapshotRecentTransition>;
    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason>;

    /// Opens the project's database and gives its store to `work`.
    ///
    /// # Errors
    /// When the database does not open, or `work` fails.
    fn with_store(&self, project_id: &str, work: StoreWork<'_>) -> Result<(), IntervalError>;
}

/// The Design agent's session belongs to this task.
fn design_task(session: &Session) -> Option<&str> {
    session.design_agent_for.as_ref()?.as_deref()
}

/// A Command Terminal has no record. A Design agent has one, and is as transient.
fn is_recorded(session: &Session) -> bool {
    session.transient != Some(true)
        || design_task(session).is_some_and(|task_id| !task_id.is_empty())
}

const fn kind_of(reason: &ActivityReason) -> ReasonKind {
    match reason {
        ActivityReason::Idle { .. } => ReasonKind::Idle,
        ActivityReason::Permission { .. } => ReasonKind::Permission,
        ActivityReason::Tool { .. } => ReasonKind::Tool,
        ActivityReason::Subagent { .. } => ReasonKind::Subagent,
        ActivityReason::BackgroundShell { .. } => ReasonKind::BackgroundShell,
        ActivityReason::TurnActive => ReasonKind::TurnActive,
    }
}

/// How an interval begins.
struct Opening<'opening> {
    state: ActivityState,
    previous_state: ActivityState,
    trigger: &'opening str,
    started_ms: f64,
    reason_kind: Option<ReasonKind>,
}

/// Who an interval is of.
struct Subject {
    session: Session,
    project_id: String,
}

/// The session manager calls each `on_*` method for its event of that name, and drops the recorder to stop.
/// A failure is logged and goes no further.
pub struct ActivityIntervalRecorder {
    host: Rc<dyn IntervalHost>,
    clock: Rc<dyn Clock>,
    /// For each session that thinks, whether only a background shell holds it.
    held_by_shell: RefCell<HashMap<String, bool>>,
}

impl ActivityIntervalRecorder {
    #[must_use]
    pub fn new(host: Rc<dyn IntervalHost>, clock: Rc<dyn Clock>) -> Self {
        Self {
            host,
            clock,
            held_by_shell: RefCell::default(),
        }
    }

    /// The event `activity`.
    pub fn on_activity(&self, session_id: &str, activity: ActivityState) {
        log_failure("activity", self.record_activity(session_id, activity));
    }

    /// The event `activity-reason`.
    pub fn on_reason(&self, session_id: &str, activity: ActivityState, reason: &ActivityReason) {
        log_failure("reason", self.record_reason(session_id, activity, reason));
    }

    /// The event `exit`.
    pub fn on_exit(&self, session_id: &str) {
        self.held_by_shell.borrow_mut().remove(session_id);
        if let Some(subject) = self.subject(session_id) {
            log_failure(
                "exit",
                self.close(&subject.project_id, session_id, "session-exit"),
            );
        }
    }

    /// The event `session-removed`, whose session the manager no longer has.
    pub fn on_removed(&self, session_id: &str, session: &Session) {
        self.held_by_shell.borrow_mut().remove(session_id);
        if is_recorded(session) && !session.project_id.is_empty() {
            log_failure(
                "removal",
                self.close(&session.project_id, session_id, "session-removed"),
            );
        }
    }

    fn close(
        &self,
        project_id: &str,
        session_id: &str,
        trigger: &str,
    ) -> Result<(), IntervalError> {
        let now = self.clock.now_ms();
        self.host.with_store(project_id, &mut |store| {
            store.close_open_interval(session_id, now, trigger)
        })
    }

    fn subject(&self, session_id: &str) -> Option<Subject> {
        let session = self.host.session(session_id).filter(is_recorded)?;
        let project_id = self
            .host
            .session_project_id(session_id)
            .filter(|project_id| !project_id.is_empty())?;
        Some(Subject {
            session,
            project_id,
        })
    }

    fn record_activity(
        &self,
        session_id: &str,
        activity: ActivityState,
    ) -> Result<(), IntervalError> {
        let Some(subject) = self.subject(session_id) else {
            return Ok(());
        };
        let last_transition = self
            .host
            .last_transition(session_id)
            .filter(|transition| transition.to == activity);
        match last_transition {
            Some(transition) => self.record_transition(session_id, &subject, &transition),
            None => self.record_seed(session_id, &subject, activity),
        }
    }

    fn record_transition(
        &self,
        session_id: &str,
        subject: &Subject,
        transition: &ActivityStatsSnapshotRecentTransition,
    ) -> Result<(), IntervalError> {
        if disposition_of(transition.from) == disposition_of(transition.to) {
            return Ok(());
        }
        self.host.with_store(&subject.project_id, &mut |store| {
            let at = transition.ts.get();
            let opening = Opening {
                state: transition.to,
                previous_state: transition.from,
                trigger: &transition.trigger,
                started_ms: at,
                reason_kind: Some(transition.reason_kind),
            };
            store.in_one_go(|| {
                store.close_open_interval(session_id, at, &transition.trigger)?;
                self.open(store, session_id, subject, &opening)
            })?;
            self.note_what_holds(session_id, &opening);
            Ok(())
        })
    }

    /// The session works, and nobody saw it start to.
    fn record_seed(
        &self,
        session_id: &str,
        subject: &Subject,
        activity: ActivityState,
    ) -> Result<(), IntervalError> {
        if disposition_of(activity) != ActivityDisposition::Active {
            return Ok(());
        }
        self.host.with_store(&subject.project_id, &mut |store| {
            if store.has_open_interval(session_id)? {
                return Ok(());
            }
            let opening = Opening {
                state: activity,
                previous_state: ActivityState::Idle,
                trigger: SEED_TRIGGER,
                started_ms: self.clock.now_ms(),
                reason_kind: self.host.activity_reason(session_id).as_ref().map(kind_of),
            };
            self.open(store, session_id, subject, &opening)?;
            self.note_what_holds(session_id, &opening);
            Ok(())
        })
    }

    /// Splits a span of thinking where a background shell starts or stops being all that holds it.
    fn record_reason(
        &self,
        session_id: &str,
        activity: ActivityState,
        reason: &ActivityReason,
    ) -> Result<(), IntervalError> {
        if activity != ActivityState::Thinking {
            return Ok(());
        }
        let reason_kind = kind_of(reason);
        let by_shell = reason_kind == ReasonKind::BackgroundShell;
        let was_by_shell = self.held_by_shell.borrow().get(session_id).copied();
        if was_by_shell.is_none_or(|was| was == by_shell) {
            return Ok(());
        }
        let Some(subject) = self.subject(session_id) else {
            return Ok(());
        };
        let trigger = if by_shell {
            "reason:background-shell"
        } else {
            "reason:turn-work"
        };
        self.host.with_store(&subject.project_id, &mut |store| {
            let now = self.clock.now_ms();
            let opening = Opening {
                state: activity,
                previous_state: activity,
                trigger,
                started_ms: now,
                reason_kind: Some(reason_kind),
            };
            store.in_one_go(|| {
                store.close_open_interval(session_id, now, trigger)?;
                self.open(store, session_id, &subject, &opening)
            })?;
            self.note_what_holds(session_id, &opening);
            Ok(())
        })
    }

    fn open(
        &self,
        store: &ActivityIntervalStore<'_>,
        session_id: &str,
        subject: &Subject,
        opening: &Opening<'_>,
    ) -> Result<(), IntervalError> {
        let design_task = design_task(&subject.session);
        let input = OpenIntervalInput {
            session_id: session_id.to_owned(),
            task_id: design_task
                .map(str::to_owned)
                .or_else(|| self.host.session_task_id(session_id)),
            disposition: disposition_of(opening.state),
            state: opening.state,
            previous_state: opening.previous_state,
            enter_trigger: opening.trigger.to_owned(),
            started_ms: opening.started_ms.into(),
            reason_kind: opening.reason_kind,
            agent: if design_task.is_some_and(|task_id| !task_id.is_empty()) {
                IntervalAgent::Design
            } else {
                IntervalAgent::Task
            },
        };
        store.open_interval(&input, &iso_text(self.clock.now_ms())?)
    }

    /// Call it once the row is written for good. One that was not written leaves the note as it was.
    fn note_what_holds(&self, session_id: &str, opening: &Opening<'_>) {
        let mut held_by_shell = self.held_by_shell.borrow_mut();
        if opening.state == ActivityState::Thinking {
            let by_shell = opening.reason_kind == Some(ReasonKind::BackgroundShell);
            held_by_shell.insert(session_id.to_owned(), by_shell);
        } else {
            held_by_shell.remove(session_id);
        }
    }
}

fn log_failure(handler: &str, outcome: Result<(), IntervalError>) {
    if let Err(error) = outcome {
        tracing::error!("[ACTIVITY-INTERVAL] recorder {handler} handler failed: {error}");
    }
}
