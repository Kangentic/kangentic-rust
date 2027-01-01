//! What an update of the program on a host asks of this app's sessions. The update runs on threads of its own, and the
//! sessions belong to the desk, so each question goes there and back.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_artifacts::artifacts::design_agent::DesignAgents;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_error_reporting::user_configuration_error::UserConfigurationError;
use kangentic_ipc_handlers::command_terminals::CommandTerminals;
use kangentic_ipc_session_handlers::app_thread::AppThread;
use kangentic_ipc_task_handlers::projects::ProjectMessages;
use kangentic_ipc_task_handlers::sessions::session_pause::{PauseOptions, SessionPauses};
use kangentic_ipc_task_lifecycle::agents::program_update_sessions::{
    self as desk, ProgramUpdateSessions, RestartEnd, SessionRestarts, SystemPause,
};
use kangentic_ipc_task_lifecycle::app::Failure;
use kangentic_pty_sessions::events::{EventKind, Events};
use kangentic_remote_hosts::error::{HostError, Result};
use kangentic_remote_hosts::hosting::program_update::{
    EndedTerminal, HeldRemoteSession, Release, Restartability, SessionsByProject, StillEligible,
    SuspendOutcome, TerminalEnd, UpdateSessions,
};
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::RemoteSessionRoute;
use kangentic_shared_types::SuspendedBy;
use kangentic_workflows::service::service_app::PauseOutcome;
use tokio::sync::oneshot;

use kangentic_pty_session_access::sessions::SessionsAfar;

/// The desk's end.
pub struct UpdatesOnDesk {
    pub sessions: ProgramUpdateSessions,
    /// The terminals that ended for an update, until each came back or never will.
    ended: RefCell<HashMap<u64, desk::EndedTerminal>>,
    next: Cell<u64>,
}

impl UpdatesOnDesk {
    pub fn new(sessions: ProgramUpdateSessions) -> Self {
        Self {
            sessions,
            ended: RefCell::default(),
            next: Cell::default(),
        }
    }
}

/// The other end, for the threads of the hosts.
pub struct UpdatesAfar {
    pub desk: AppThread<UpdatesOnDesk>,
    pub sessions: SessionsAfar,
}

/// Work that begins with this call, on the desk's thread.
fn begin<App: 'static, Answer: Send + 'static>(
    app: &AppThread<App>,
    work: impl FnOnce(&Rc<App>) -> LocalBoxFuture<'static, std::result::Result<Answer, Failure>>
    + Send
    + 'static,
) -> Later<Result<Answer>> {
    let (tell, told) = oneshot::channel();
    app.tell(move |app| {
        let work = work(app);
        tokio::task::spawn_local(async move {
            // Whoever asked may be gone.
            let _ = tell.send(work.await.map_err(host_error));
        });
    });
    Box::pin(async move { told.await.unwrap_or_else(|_| Err(app_is_gone())) })
}

fn on_desk(still_eligible: StillEligible) -> desk::StillEligible {
    Rc::new(move || still_eligible().map_err(Failure::from))
}

struct TerminalAfar {
    desk: AppThread<UpdatesOnDesk>,
    number: u64,
}

impl EndedTerminal for TerminalAfar {
    fn start_again(&self) -> Later<Result<()>> {
        let number = self.number;
        begin(&self.desk, move |updates| {
            let ended = updates.ended.borrow_mut().remove(&number);
            match ended {
                Some(ended) => ended.start_again(),
                None => Box::pin(std::future::ready(Ok(()))),
            }
        })
    }

    fn give_up(&self) {
        let number = self.number;
        self.desk.tell(move |updates| {
            let ended = updates.ended.borrow_mut().remove(&number);
            if let Some(ended) = ended {
                ended.give_up();
            }
        });
    }
}

impl UpdateSessions for UpdatesAfar {
    fn live_remote_ptys(&self, host_id: &str) -> Vec<RemoteSessionRoute> {
        live_remote_ptys(&self.sessions, host_id)
    }

    fn held_sessions(&self, host_id: &str) -> Vec<HeldRemoteSession> {
        let host_id = host_id.to_owned();
        let held = self
            .desk
            .ask(move |updates| updates.sessions.held_sessions(&host_id));
        held.unwrap_or_default()
    }

    fn is_at_safe_point(&self, session: &HeldRemoteSession) -> Result<bool> {
        let session = session.clone();
        let asked = self
            .desk
            .ask(move |updates| updates.sessions.is_at_safe_point(&session));
        asked.ok_or_else(app_is_gone)
    }

    /// Without the desk nothing may be stopped, so it answers as if one were on its way.
    fn has_start_in_flight(&self) -> bool {
        let asked = self
            .desk
            .ask(|updates| updates.sessions.has_start_in_flight());
        asked.unwrap_or(true)
    }

    fn has_fresh_draft(&self, session_id: &str) -> Later<Result<bool>> {
        let session_id = session_id.to_owned();
        begin(&self.desk, move |updates| {
            updates.sessions.has_fresh_draft(&session_id)
        })
    }

    fn suspend_task(
        &self,
        session: &HeldRemoteSession,
        still_eligible: StillEligible,
    ) -> Later<Result<SuspendOutcome>> {
        let session = session.clone();
        begin(&self.desk, move |updates| {
            updates
                .sessions
                .suspend_task(&session, on_desk(still_eligible))
        })
    }

    fn terminal_restartability(&self, session: &HeldRemoteSession) -> Restartability {
        let session = session.clone();
        let asked = self
            .desk
            .ask(move |updates| updates.sessions.terminal_restartability(&session));
        asked.unwrap_or(Restartability::Unresumable)
    }

    fn end_terminal(
        &self,
        session: &HeldRemoteSession,
        still_eligible: StillEligible,
    ) -> Result<TerminalEnd> {
        let session = session.clone();
        let asked = self.desk.ask(move |updates| {
            let end = updates
                .sessions
                .end_terminal(&session, on_desk(still_eligible))
                .map_err(host_error)?;
            Ok(match end {
                desk::TerminalEnd::Ended(ended) => {
                    let number = updates.next.replace(updates.next.get() + 1);
                    updates.ended.borrow_mut().insert(number, ended);
                    Some(Some(number))
                }
                desk::TerminalEnd::Deferred => Some(None),
                desk::TerminalEnd::Failed => None,
            })
        });
        Ok(match asked.unwrap_or_else(|| Err(app_is_gone()))? {
            Some(Some(number)) => TerminalEnd::Ended(Arc::new(TerminalAfar {
                desk: self.desk.clone(),
                number,
            })),
            Some(None) => TerminalEnd::Deferred,
            None => TerminalEnd::Failed,
        })
    }

    fn end_unused_terminal(&self, session: &HeldRemoteSession) {
        let session = session.clone();
        self.desk
            .ask(move |updates| updates.sessions.end_unused_terminal(&session));
    }

    fn end_shell(&self, session: &HeldRemoteSession) -> Later<Result<()>> {
        let session = session.clone();
        begin(&self.desk, move |updates| {
            updates.sessions.end_shell(&session)
        })
    }

    fn resume_tasks(&self, sessions: SessionsByProject) -> Later<Result<()>> {
        begin(&self.desk, move |updates| {
            updates.sessions.resume_tasks(sessions)
        })
    }

    /// `SAFE_POINT_EVENTS`. The listener looks at the sessions again, so it is called once per burst of events, from
    /// a turn of its own.
    fn on_session_change(&self, listener: Arc<dyn Fn() + Send + Sync>) -> Release {
        let (stop, stopped) = oneshot::channel::<()>();
        self.sessions
            .0
            .tell(move |manager| tell_of_changes(manager.events(), listener, stopped));
        Box::new(move || {
            // The sessions are gone when nobody hears it.
            let _ = stop.send(());
        })
    }
}

/// Tells the listener of a change until `stopped`. Has to be called inside the desk's `LocalSet`.
fn tell_of_changes(
    events: &Events,
    listener: Arc<dyn Fn() + Send + Sync>,
    stopped: oneshot::Receiver<()>,
) {
    let changed = Rc::new(tokio::sync::Notify::new());
    let is_queued = Rc::new(Cell::new(false));
    let kinds = [
        EventKind::Activity,
        EventKind::TurnEnded,
        EventKind::Event,
        EventKind::SessionChanged,
        EventKind::SessionRemoved,
    ];
    let listening = kinds.map(|kind| {
        let (changed, is_queued) = (Rc::clone(&changed), Rc::clone(&is_queued));
        events.on(kind, move |_| {
            if !is_queued.replace(true) {
                changed.notify_one();
            }
        })
    });
    tokio::task::spawn_local(async move {
        let telling = async {
            loop {
                changed.notified().await;
                is_queued.set(false);
                listener();
            }
        };
        tokio::select! {
            () = telling => {}
            _ = stopped => {}
        }
        drop(listening);
    });
}

/// What an update hears of a pause. A question that failed paused nothing, and its failure is the answer.
fn outcome_for_update(
    outcome: PauseOutcome,
    failed: Option<Failure>,
) -> std::result::Result<SuspendOutcome, Failure> {
    if let Some(error) = failed {
        return Err(error);
    }
    Ok(match outcome {
        PauseOutcome::Paused => SuspendOutcome::Paused,
        PauseOutcome::NotLive => SuspendOutcome::NotLive,
        PauseOutcome::Declined => SuspendOutcome::Declined,
    })
}

/// `sessionManager.liveRemotePtys(hostId)`
pub fn live_remote_ptys(sessions: &SessionsAfar, host_id: &str) -> Vec<RemoteSessionRoute> {
    let host_id = host_id.to_owned();
    let routes = sessions.ask(move |manager| manager.host().live_remote_ptys(&host_id));
    routes.unwrap_or_default()
}

/// How the app stops its sessions and brings them back.
pub struct Restarts {
    pub pauses: Rc<SessionPauses>,
    pub terminals: Rc<CommandTerminals>,
    pub design_agents: Arc<DesignAgents>,
    pub projects: Rc<ProjectMessages>,
}

impl SessionRestarts for Restarts {
    fn pause_task(
        &self,
        pause: SystemPause,
    ) -> LocalBoxFuture<'static, std::result::Result<SuspendOutcome, Failure>> {
        let pauses = Rc::clone(&self.pauses);
        Box::pin(async move {
            let failed = RefCell::new(None);
            let options = PauseOptions {
                project_id: Some(&pause.project_id),
                on_accepted: None,
                suspended_by: Some(SuspendedBy::System),
                still_eligible: Some(Box::new(|session| {
                    (pause.still_eligible)(session).unwrap_or_else(|error| {
                        failed.replace(Some(error));
                        false
                    })
                })),
            };
            let outcome = pauses.pause(&pause.task_id, options).await?;
            outcome_for_update(outcome, failed.take())
        })
    }

    fn restartability(&self, session_id: &str) -> Restartability {
        self.terminals.restartability(session_id)
    }

    fn end_for_restart(
        &self,
        session_id: &str,
        still_eligible: desk::StillEligible,
    ) -> std::result::Result<RestartEnd, Failure> {
        let ended = self
            .terminals
            .end_for_restart(session_id, &*still_eligible)?;
        Ok(ended.into())
    }

    fn end_design_agent(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, std::result::Result<(), Failure>> {
        let ending = self.design_agents.end_session(session_id);
        Box::pin(async move { Ok(ending.await?) })
    }

    fn resume_sessions(
        &self,
        sessions: SessionsByProject,
    ) -> LocalBoxFuture<'static, std::result::Result<(), Failure>> {
        let projects = Rc::clone(&self.projects);
        let sessions = sessions.into_iter();
        let sessions = sessions
            .map(|(project_id, ids)| (project_id, ids.into_iter().collect()))
            .collect();
        Box::pin(async move { projects.resume_after_program_update(&sessions).await })
    }
}

/// What a question gets while the app closes.
pub fn app_is_gone() -> HostError {
    HostError::refusal("The app is closing.")
}

/// The error of a host, which a report tells from a refusal by its kind.
pub fn host_error(error: Failure) -> HostError {
    match error.downcast::<HostError>() {
        Ok(error) => *error,
        Err(error) if error.is::<RefusalError>() => HostError::refusal(error.to_string()),
        Err(error) if error.is::<UserConfigurationError>() => {
            HostError::user_configuration(error.to_string())
        }
        Err(error) => HostError::new(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use kangentic_ipc_session_handlers::app_thread::app_thread;
    use kangentic_ipc_task_lifecycle::agents::program_update_sessions::{
        EndedRestart, HostedSessions, PendingWork,
    };
    use kangentic_ipc_task_lifecycle::app::{SessionPathContext, Sessions};
    use kangentic_pty_sessions::events::{ManagerEvent, TurnEnded};
    use kangentic_remote_hosts::hosting::program_update::HeldSessionKind;
    use kangentic_shared_types::{ActivityState, Session, StoredCliTarget};
    use serde_json::json;
    use tokio::task::LocalSet;

    use super::*;

    type Asked<T> = std::result::Result<T, Failure>;

    /// The sessions of the app, which write down what is done to them. A Command Terminal with the id `idle` waits for
    /// its user.
    #[derive(Clone, Default)]
    struct World(Rc<RefCell<Vec<String>>>);

    impl World {
        fn note(&self, what: String) {
            self.0.borrow_mut().push(what);
        }

        fn soon(&self, what: String) -> LocalBoxFuture<'static, Asked<()>> {
            self.note(what);
            Box::pin(std::future::ready(Ok(())))
        }
    }

    impl Sessions for World {
        fn list(&self) -> Vec<Session> {
            Vec::new()
        }
        fn get(&self, session_id: &str) -> Option<Session> {
            let session = json!({
                "id": session_id, "taskId": "task", "projectId": "project", "pid": null,
                "status": "running", "shell": "", "cwd": "", "startedAt": "", "exitCode": null,
                "resuming": false, "transient": true, "agentSessionId": null,
            });
            Some(serde_json::from_value(session).unwrap())
        }
        fn agent_name(&self, _: &str) -> Option<String> {
            None
        }
        fn cli_target(&self, _: &str) -> Option<StoredCliTarget> {
            None
        }
        fn home_account_id(&self, _: &str) -> Option<String> {
            None
        }
        fn path_context(&self, _: &str) -> Option<SessionPathContext> {
            None
        }
        fn reported_plan_mode(&self, _: &str) -> Option<bool> {
            None
        }
        fn end_command_terminal(&self, session_id: &str) {
            self.note(format!("ends the unused {session_id}"));
        }
        fn end_shell_pane(&self, session_id: &str) -> LocalBoxFuture<'static, Asked<()>> {
            self.soon(format!("ends the shell {session_id}"))
        }
    }

    impl HostedSessions for World {
        fn live_on_host(&self, host_id: &str) -> Vec<String> {
            vec![format!("one on {host_id}")]
        }
        fn is_idle_at_safe_point(&self, session_id: &str) -> bool {
            session_id == "idle"
        }
        fn read_pending_draft(
            &self,
            session_id: &str,
        ) -> LocalBoxFuture<'static, Asked<Option<String>>> {
            let draft = (session_id == "idle").then(|| "half a line".to_owned());
            Box::pin(std::future::ready(Ok(draft)))
        }
    }

    impl PendingWork for World {
        fn has_held_message(&self, _: &str, _: Option<&str>) -> bool {
            false
        }
        fn has_message(&self, _: &str) -> bool {
            false
        }
        fn has_keystrokes(&self, _: &str) -> bool {
            false
        }
        fn has_move_follow_up(&self, _: &str) -> bool {
            false
        }
        fn has_turn_end_group(&self, _: &str) -> bool {
            false
        }
        fn starting(&self) -> Vec<String> {
            Vec::new()
        }
        fn is_under_recovery(&self, _: &str) -> bool {
            false
        }
    }

    impl EndedRestart for World {
        fn account_id(&self) -> Option<String> {
            None
        }
        fn start_again(&self, _: Option<&str>) -> LocalBoxFuture<'static, Asked<()>> {
            self.soon("starts again".to_owned())
        }
        fn give_up(&self) {
            self.note("gives up".to_owned());
        }
    }

    impl SessionRestarts for World {
        fn pause_task(&self, pause: SystemPause) -> LocalBoxFuture<'static, Asked<SuspendOutcome>> {
            let live = self.get("idle").unwrap();
            let may = (pause.still_eligible)(&live);
            Box::pin(std::future::ready(may.map(|may| {
                if may {
                    SuspendOutcome::Paused
                } else {
                    SuspendOutcome::Declined
                }
            })))
        }
        fn restartability(&self, _: &str) -> Restartability {
            Restartability::Unused
        }
        fn end_for_restart(
            &self,
            session_id: &str,
            still_eligible: desk::StillEligible,
        ) -> Asked<RestartEnd> {
            Ok(match session_id {
                "stuck" => RestartEnd::Failed,
                _ if still_eligible()? => RestartEnd::Ended(Rc::new(self.clone())),
                _ => RestartEnd::Deferred,
            })
        }
        fn end_design_agent(&self, session_id: &str) -> LocalBoxFuture<'static, Asked<()>> {
            self.soon(format!("ends the Design agent {session_id}"))
        }
        fn resume_sessions(
            &self,
            sessions: SessionsByProject,
        ) -> LocalBoxFuture<'static, Asked<()>> {
            self.soon(format!("resumes {sessions:?}"))
        }
    }

    /// Without the desk there is nobody who does what the update asks.
    fn updates(world: Option<&World>) -> (UpdatesAfar, Option<Rc<UpdatesOnDesk>>) {
        let (desk, jobs) = app_thread();
        let on_desk = world.map(|world| {
            let on_desk = Rc::new(UpdatesOnDesk::new(ProgramUpdateSessions {
                sessions: Rc::new(world.clone()),
                work: Rc::new(world.clone()),
                restarts: Rc::new(world.clone()),
            }));
            tokio::task::spawn_local(jobs.serve(&on_desk));
            on_desk
        });
        let sessions = SessionsAfar(app_thread().0);
        (UpdatesAfar { desk, sessions }, on_desk)
    }

    fn held(session_id: &str, kind: HeldSessionKind) -> HeldRemoteSession {
        HeldRemoteSession {
            session_id: session_id.to_owned(),
            task_id: Some("task".to_owned()),
            project_id: "project".to_owned(),
            kind,
        }
    }

    fn may(is_eligible: bool) -> StillEligible {
        Arc::new(move || Ok(is_eligible))
    }

    fn ended(end: Result<TerminalEnd>) -> Arc<dyn EndedTerminal> {
        match end.unwrap() {
            TerminalEnd::Ended(ended) => ended,
            _ => panic!("the terminal ended"),
        }
    }

    #[tokio::test]
    async fn a_terminal_that_ended_for_an_update_comes_back_once_or_never() {
        let test = async {
            let world = World::default();
            let (updates, _on_desk) = updates(Some(&world));
            let idle = held("idle", HeldSessionKind::CommandTerminal);
            let first = ended(updates.end_terminal(&idle, may(true)));
            let second = ended(updates.end_terminal(&idle, may(true)));
            first.start_again().await.unwrap();
            first.start_again().await.unwrap();
            assert_eq!(*world.0.borrow(), ["starts again"]);
            second.give_up();
            second.start_again().await.unwrap();
            assert_eq!(*world.0.borrow(), ["starts again", "gives up"]);

            let busy = updates.end_terminal(&idle, may(false)).unwrap();
            assert!(matches!(busy, TerminalEnd::Deferred));
            let stuck = held("stuck", HeldSessionKind::CommandTerminal);
            let stuck = updates.end_terminal(&stuck, may(true)).unwrap();
            assert!(matches!(stuck, TerminalEnd::Failed));
        };
        LocalSet::new().run_until(test).await;
    }

    #[tokio::test]
    async fn an_update_asks_the_app_about_its_sessions_before_it_stops_one() {
        let test = async {
            let world = World::default();
            let (updates, _on_desk) = updates(Some(&world));
            let kind = HeldSessionKind::CommandTerminal;
            let on_host = held("one on host", kind);
            assert_eq!(updates.held_sessions("host"), [on_host]);
            assert!(!updates.has_start_in_flight());
            for (session_id, waits) in [("idle", true), ("busy", false)] {
                let session = held(session_id, kind);
                assert_eq!(updates.is_at_safe_point(&session), Ok(waits));
                assert_eq!(updates.has_fresh_draft(session_id).await, Ok(waits));
            }
            let idle = held("idle", kind);
            let restarts = updates.terminal_restartability(&idle);
            assert_eq!(restarts, Restartability::Unused);

            let task = held("idle", HeldSessionKind::Task);
            for (is_eligible, outcome) in [
                (true, SuspendOutcome::Paused),
                (false, SuspendOutcome::Declined),
            ] {
                let paused = updates.suspend_task(&task, may(is_eligible)).await;
                assert_eq!(paused, Ok(outcome));
            }
            // The host's own error comes back as it was.
            let lost = HostError::named("LinkLostError", "no answer");
            let error = lost.clone();
            let fails: StillEligible = Arc::new(move || Err(error.clone()));
            assert_eq!(updates.suspend_task(&task, fails).await, Err(lost));

            updates.end_unused_terminal(&idle);
            updates.end_shell(&idle).await.unwrap();
            let paused = SessionsByProject::from_iter([(
                "project".to_owned(),
                ["idle".to_owned()].into_iter().collect(),
            )]);
            let resumes = format!("resumes {paused:?}");
            assert!(resumes.contains("project") && resumes.contains("idle"));
            updates.resume_tasks(paused).await.unwrap();
            let expected = ["ends the unused idle", "ends the shell idle", &resumes];
            assert_eq!(*world.0.borrow(), expected);
        };
        LocalSet::new().run_until(test).await;
    }

    /// An agent that is stopped while the app ends would not come back.
    #[tokio::test]
    async fn an_update_stops_nothing_once_the_desk_is_gone() {
        let (updates, _) = updates(None);
        let session = held("idle", HeldSessionKind::Task);
        assert!(updates.has_start_in_flight());
        assert_eq!(updates.is_at_safe_point(&session), Err(app_is_gone()));
        assert_eq!(updates.held_sessions("host"), []);
        assert!(updates.live_remote_ptys("host").is_empty());
        let restarts = updates.terminal_restartability(&session);
        assert_eq!(restarts, Restartability::Unresumable);
        let end = updates.end_terminal(&session, may(true));
        assert_eq!(end.err(), Some(app_is_gone()));
        let paused = updates.suspend_task(&session, may(true)).await;
        assert_eq!(paused, Err(app_is_gone()));
    }

    /// Lets the tasks of the `LocalSet` do what they can do now.
    async fn settle() {
        for _ in 0..5 {
            tokio::task::yield_now().await;
        }
    }

    /// Whatever moves a session to its safe point or away from it.
    fn changes() -> [ManagerEvent; 5] {
        let session_id = || "one".to_owned();
        let session = || Box::new(World::default().get("one").unwrap());
        let hook = json!({ "ts": 1, "type": "tool_start" });
        [
            ManagerEvent::Activity {
                session_id: session_id(),
                activity: ActivityState::Idle,
                reason: None,
            },
            ManagerEvent::TurnEnded(Box::new(TurnEnded {
                session_id: session_id(),
                task_id: "task".to_owned(),
                project_id: "project".to_owned(),
                agent_session_id: None,
                isolated_swimlane_id: None,
                turn_started_at: None,
                work_serial: 1,
                transcript_anchor: None,
                held_reported: false,
            })),
            ManagerEvent::Event {
                session_id: session_id(),
                event: Box::new(serde_json::from_value(hook).unwrap()),
            },
            ManagerEvent::SessionChanged {
                session_id: session_id(),
                session: session(),
            },
            ManagerEvent::SessionRemoved {
                session_id: session_id(),
                session: session(),
            },
        ]
    }

    /// An update that misses one waits for ever, and one that still listens stops agents it has no business with.
    #[tokio::test]
    async fn an_update_looks_again_after_each_change_of_a_session_until_it_lets_go() {
        let test = async {
            let events = Events::default();
            let (stop, stopped) = oneshot::channel();
            let told = Arc::new(AtomicUsize::new(0));
            let counted = Arc::clone(&told);
            let listener = move || {
                counted.fetch_add(1, Ordering::Relaxed);
            };
            tell_of_changes(&events, Arc::new(listener), stopped);
            for (index, change) in changes().iter().enumerate() {
                events.emit(change);
                // The listener asks about the sessions, so it never runs inside the event.
                assert_eq!(told.load(Ordering::Relaxed), index, "{change:?}");
                settle().await;
                assert_eq!(told.load(Ordering::Relaxed), index + 1, "{change:?}");
            }
            events.emit(&ManagerEvent::OutputSeen {
                session_id: "one".to_owned(),
            });
            settle().await;
            assert_eq!(told.load(Ordering::Relaxed), 5);
            for change in changes() {
                events.emit(&change);
            }
            settle().await;
            assert_eq!(told.load(Ordering::Relaxed), 6, "once for a burst");

            stop.send(()).unwrap();
            settle().await;
            assert_eq!(events.listener_count(), 0);
        };
        LocalSet::new().run_until(test).await;
    }

    /// After a refusal the update waits for another moment. A failure has to end it.
    #[test]
    fn a_pause_whose_question_failed_is_no_refusal() {
        for (outcome, expected) in [
            (PauseOutcome::Paused, SuspendOutcome::Paused),
            (PauseOutcome::NotLive, SuspendOutcome::NotLive),
            (PauseOutcome::Declined, SuspendOutcome::Declined),
        ] {
            assert_eq!(outcome_for_update(outcome, None).unwrap(), expected);
        }
        let failed = outcome_for_update(PauseOutcome::Declined, Some("no answer".into()));
        assert_eq!(failed.unwrap_err().to_string(), "no answer");
    }

    #[test]
    fn an_error_of_the_app_keeps_its_kind_on_the_way_to_a_host() {
        let own = HostError::named("HelperGoneError", "it is gone");
        assert_eq!(host_error(own.clone().into()), own);
        let refusal = host_error(RefusalError::new("not now").into());
        assert_eq!(refusal, HostError::refusal("not now"));
        let setup = host_error(UserConfigurationError::new("no key").into());
        assert_eq!(setup, HostError::user_configuration("no key"));
        let other = host_error("it broke".into());
        assert_eq!(other, HostError::new("it broke"));
    }
}
