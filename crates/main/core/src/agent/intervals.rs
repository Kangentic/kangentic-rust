//! Writes down when each agent worked and when it waited, which the usage numbers and the task's report read. Only
//! where `may_start.rs` lets agents start.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::{
    ActivityIntervalRecorder, ActivityIntervalStore, IntervalError, IntervalHost, StoreWork,
    SystemClock,
};
use kangentic_pty_sessions::events::{EventKind, ManagerEvent, Subscription};
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_shared_types::{ActivityReason, ActivityStatsSnapshotRecentTransition, Session};
use kangentic_workflows::app::Databases;

use crate::pty::live::LiveAgents;
use crate::shared::{AppProjects, Shared};

/// See the module.
pub struct IntervalSide {
    manager: Rc<SessionManager>,
    recorder: Rc<ActivityIntervalRecorder>,
    heard: Rc<RefCell<Vec<Subscription>>>,
}

impl IntervalSide {
    pub fn new(shared: &Shared, live: &LiveAgents) -> Self {
        let manager = &live.side.manager;
        let host = SessionsOfProjects {
            manager: Rc::clone(manager),
            projects: shared.projects.clone(),
        };
        Self {
            manager: Rc::clone(manager),
            recorder: Rc::new(ActivityIntervalRecorder::new(
                Rc::new(host),
                Rc::new(SystemClock::default()),
            )),
            heard: Rc::default(),
        }
    }

    /// `activityIntervalRecorder.start()`
    pub fn hear(&self) {
        let kinds = [
            EventKind::Activity,
            EventKind::ActivityReason,
            EventKind::Exit,
            EventKind::SessionRemoved,
        ];
        let events = self.manager.events();
        let hear = |kind| {
            let recorder = Rc::clone(&self.recorder);
            events.on(kind, move |event| match event {
                ManagerEvent::Activity {
                    session_id,
                    activity,
                    ..
                } => recorder.on_activity(session_id, *activity),
                ManagerEvent::ActivityReason {
                    session_id,
                    activity,
                    reason,
                } => recorder.on_reason(session_id, *activity, reason),
                ManagerEvent::Exit { session_id, .. } => recorder.on_exit(session_id),
                ManagerEvent::SessionRemoved {
                    session_id,
                    session,
                } => {
                    recorder.on_removed(session_id, session);
                }
                _ => {}
            })
        };
        self.heard.borrow_mut().extend(kinds.map(hear));
    }

    /// Stops hearing the sessions. The time that runs at a quit stays open, and the next start ends it, as in the original.
    pub fn ending(&self) -> impl FnOnce() + use<> {
        let heard = Rc::clone(&self.heard);
        move || drop(heard.take())
    }
}

struct SessionsOfProjects {
    manager: Rc<SessionManager>,
    projects: AppProjects,
}

impl IntervalHost for SessionsOfProjects {
    fn session(&self, session_id: &str) -> Option<Session> {
        self.manager.sessions().session(session_id)
    }

    fn session_project_id(&self, session_id: &str) -> Option<String> {
        self.manager.sessions().session_project_id(session_id)
    }

    fn session_task_id(&self, session_id: &str) -> Option<String> {
        self.manager.sessions().session_task_id(session_id)
    }

    fn last_transition(&self, session_id: &str) -> Option<ActivityStatsSnapshotRecentTransition> {
        let telemetry = self.manager.telemetry();
        telemetry
            .activity_stats_snapshot(session_id)?
            .recent_transitions
            .pop()
            .map(Arc::unwrap_or_clone)
    }

    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason> {
        self.manager.activity_reason(session_id)
    }

    fn with_store(&self, project_id: &str, work: StoreWork<'_>) -> Result<(), IntervalError> {
        let database = Databases::get(&self.projects, project_id)
            .map_err(|error| IntervalError::Unopened(Box::new(error)))?;
        work(&ActivityIntervalStore::new(&database))
    }
}
