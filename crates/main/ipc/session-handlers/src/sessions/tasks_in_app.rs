//! What `kangentic-ipc-task-handlers` gives the messages about sessions, and what [`AppTerminals`] gives that crate.

use std::fmt;
use std::rc::Rc;

use futures_util::FutureExt as _;
use futures_util::future::{LocalBoxFuture, poll_fn, ready};
use kangentic_db_repositories::TerminalGrid;
use kangentic_ipc_task_handlers::app::{SessionManager, TaskSessions};
use kangentic_ipc_task_handlers::projects::ProjectSessions;
use kangentic_ipc_task_handlers::sessions::own_call_turn_wait;
use kangentic_ipc_task_handlers::sessions::session_grid_persistence::TerminalGrids;
use kangentic_ipc_task_handlers::sessions::session_pause::{PauseOptions, SessionPauses};
use kangentic_ipc_task_handlers::sessions::session_resume::{
    ResumeOptions, ResumeWithoutStart, SessionResumes,
};
use kangentic_ipc_task_handlers::sessions::session_resume_controllers::ResumesInFlight;
use kangentic_ipc_task_handlers::sessions::session_resume_on_open::{
    ResumeOnOpenOptions, ResumesOnOpen,
};
use kangentic_ipc_task_handlers::sessions::session_transcript_path::TranscriptPaths;
use kangentic_ipc_task_handlers::task_move::outside::MoveSessions;
use kangentic_ipc_task_handlers::task_move::{MoveOptions, MoveRequest, TaskMover};
use kangentic_pty_lifecycle::session_row::Grid;
use kangentic_shared_types::{
    Number, PtyResizeOrigin, Session, SessionUsage, SuspendedBy, TaskMoveInput,
};
use kangentic_workflows::service::service_app::PauseOutcome;

use super::in_app::AppTerminals;
use super::parts::{
    KeptOfSessions, NothingStarted, OwnCalls, PauseRequest, ResumeRequest, RunningResumes,
    SessionMove, TaskMoves, TaskPauses, TaskResumes, TaskSessionRefs,
};
use crate::app::Failure;
use crate::task_parts::Work;

/// Does the first part of the work now, up to its [`pause_here`], and gives the rest.
fn begun<Answer: 'static>(
    work: impl Future<Output = Answer> + 'static,
) -> LocalBoxFuture<'static, Answer> {
    let mut work = work.boxed_local();
    match (&mut work).now_or_never() {
        Some(answer) => Box::pin(ready(answer)),
        None => work,
    }
}

/// Waits for the next poll, whoever makes it.
async fn pause_here() {
    let mut is_polled = false;
    poll_fn(|_| {
        if std::mem::replace(&mut is_polled, true) {
            std::task::Poll::Ready(())
        } else {
            std::task::Poll::Pending
        }
    })
    .await;
}

impl TaskPauses for SessionPauses {
    fn pause(&self, task_id: &str, request: PauseRequest) -> Work<'static, PauseOutcome> {
        let (pauses, task_id) = (self.clone(), task_id.to_owned());
        begun(async move {
            let pausing = pauses.pause(
                &task_id,
                PauseOptions {
                    project_id: request.project_id.as_deref(),
                    on_accepted: request.on_accepted,
                    suspended_by: request.suspended_by,
                    still_eligible: request.still_eligible,
                },
            );
            // The task's place in line is taken here.
            pause_here().await;
            pausing.await
        })
    }
}

/// The resumes of the app.
#[derive(Clone)]
pub struct AppTaskResumes {
    pub resumes: SessionResumes,
    pub on_open: ResumesOnOpen,
}

/// What `resumeTaskSession` is given for a request.
fn options_of(request: ResumeRequest) -> ResumeOptions {
    ResumeOptions {
        project_id: request.project_id,
        resume_prompt: request.prompt,
        on_failed: request.on_failed.map(|tell| {
            Rc::new(move |_, _: &_, _: &_| {
                tell();
                Ok(())
            }) as _
        }),
        on_nothing_started: request.on_nothing_started.map(|tell| {
            Rc::new(move |reason| {
                tell(match reason {
                    ResumeWithoutStart::Live => NothingStarted::Live,
                    ResumeWithoutStart::StartFailed => NothingStarted::StartFailed,
                });
                Ok(())
            }) as _
        }),
        start_path: request.start_path,
        ..ResumeOptions::default()
    }
}

impl TaskResumes for AppTaskResumes {
    fn resume(&self, task_id: &str, request: ResumeRequest) -> Work<'static, Option<Session>> {
        self.resumes.resume(task_id, options_of(request))
    }

    fn resume_on_open(&self, task_id: &str, project_id: Option<&str>) -> Work<'static, ()> {
        let resuming = self
            .on_open
            .resume(task_id, project_id, ResumeOnOpenOptions::default());
        Box::pin(resuming.map(|_| Ok(())))
    }
}

impl RunningResumes for ResumesInFlight {
    fn abort(&self, task_id: &str) {
        Self::abort(self, task_id);
    }

    fn is_in_flight(&self, task_id: &str) -> bool {
        Self::is_in_flight(self, task_id)
    }
}

/// The sessions of the app's tasks.
#[derive(Clone)]
pub struct AppTaskSessionRefs(pub Rc<dyn TaskSessions>);

impl TaskSessionRefs for AppTaskSessionRefs {
    fn reconcile(&self, project_id: &str, task_id: &str) -> Result<Option<Session>, Failure> {
        let (_, live) = self.0.reconcile(project_id, task_id)?;
        Ok(live)
    }
}

/// What the app writes down as a session tells it.
#[derive(Clone)]
pub struct AppKeptOfSessions {
    pub grids: TerminalGrids,
    pub paths: Rc<TranscriptPaths>,
}

impl KeptOfSessions for AppKeptOfSessions {
    fn grid(&self, session_id: &str, grid: Grid, origin: PtyResizeOrigin) {
        let grid = TerminalGrid {
            cols: Number::new(f64::from(grid.cols)),
            rows: Number::new(f64::from(grid.rows)),
        };
        self.grids.persist(session_id, grid, origin);
    }

    fn path_of_usage(&self, session_id: &str, usage: &SessionUsage) {
        self.paths
            .persist(session_id, usage.transcript_path.as_deref());
    }

    fn path_of_hook(&self, session_id: &str, path: &str) {
        self.paths.persist_from_hook(session_id, path);
    }

    fn forget_path(&self, session_id: &str) {
        self.paths.forget(session_id);
    }
}

impl OwnCalls for own_call_turn_wait::OwnCalls {
    fn is_in_own_call(&self, session_id: &str) -> bool {
        Self::is_in_own_call(self, session_id)
    }
}

impl TaskMoves for TaskMover {
    fn move_task(&self, asked: SessionMove) -> Work<'static, ()> {
        Self::move_task(
            self,
            MoveRequest {
                input: TaskMoveInput {
                    task_id: asked.task_id,
                    target_swimlane_id: asked.target_swimlane_id,
                    target_position: None,
                },
                origin: asked.origin,
                project_id: Some(asked.project_id),
                project_path: Some(asked.project_path),
                options: MoveOptions {
                    continuation_prompt: Some(asked.continuation_prompt),
                    expected_from_swimlane_id: asked.expected_from_swimlane_id,
                    ..MoveOptions::default()
                },
            },
        )
    }
}

fn done(work: impl Future<Output = ()> + 'static) -> Work<'static, ()> {
    Box::pin(work.map(Ok))
}

impl SessionManager for AppTerminals {
    fn project_id_of(&self, session_id: &str) -> Option<String> {
        self.0.sessions().session_project_id(session_id)
    }

    fn suspend(&self, session_id: &str, suspended_by: Option<SuspendedBy>) -> Work<'static, ()> {
        done(self.0.suspend(session_id, suspended_by))
    }

    fn kill(&self, session_id: &str) -> Result<(), Failure> {
        self.0.kill(session_id);
        Ok(())
    }

    fn await_exit(&self, session_id: &str) -> Work<'static, ()> {
        done(self.0.await_exit(session_id))
    }

    fn end_ready_shells(&self, project_id: &str) -> Work<'static, ()> {
        done(self.0.end_ready_shells_of(project_id))
    }
}

impl ProjectSessions for AppTerminals {
    fn remove(&self, session_id: &str) -> Result<(), Failure> {
        self.0.remove(session_id);
        Ok(())
    }

    fn remove_of_task(&self, task_id: &str) -> Work<'static, ()> {
        done(self.0.remove_by_task_id(task_id, false))
    }

    fn close_in_host(&self, project_id: &str) -> Work<'static, ()> {
        done(self.0.close_project_in_host(project_id))
    }

    fn has_live_or_starting_in_project(&self, project_id: &str) -> bool {
        self.0.has_live_or_starting_session_in_project(project_id)
    }
}

impl MoveSessions for AppTerminals {
    fn drain_queue(&self) {
        self.0.drain_queue();
    }

    fn kill_by_task(&self, task_id: &str) -> Result<(), Failure> {
        self.0.kill_by_task_id(task_id);
        Ok(())
    }

    fn remove_by_task(&self, task_id: &str) -> Result<(), Failure> {
        // The manager goes on with it by itself.
        drop(self.0.remove_by_task_id(task_id, true));
        Ok(())
    }
}

macro_rules! opaque {
    ($($name:ident),*) => {$(
        impl fmt::Debug for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }
    )*};
}

opaque!(AppTaskResumes, AppTaskSessionRefs, AppKeptOfSessions);

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use futures_util::FutureExt as _;
    use kangentic_agent_common::shared::abort_utils::AbortError;
    use kangentic_ipc_task_handlers::sessions::session_resume::ResumeWithoutStart;
    use kangentic_ipc_task_handlers::sessions::session_resume_controllers::ResumesInFlight;
    use kangentic_ipc_task_lifecycle::agents::spawn_failure::SpawnFailureStep;
    use kangentic_shared_types::{LaunchStartPath, Task};

    use super::super::parts::{NothingStarted, ResumeRequest, RunningResumes};
    use super::{begun, options_of};

    #[test]
    fn a_resume_is_asked_for_as_it_was_said_and_tells_what_became_of_it() {
        let told = Rc::new(RefCell::new(Vec::new()));
        let (failed, nothing) = (told.clone(), told.clone());
        let options = options_of(ResumeRequest {
            project_id: Some("project".to_owned()),
            prompt: Some("go on".to_owned()),
            start_path: Some(LaunchStartPath::Board),
            on_failed: Some(Rc::new(move || failed.borrow_mut().push(None))),
            on_nothing_started: Some(Rc::new(move |why| nothing.borrow_mut().push(Some(why)))),
        });
        assert_eq!(options.project_id.as_deref(), Some("project"));
        assert_eq!(options.resume_prompt.as_deref(), Some("go on"));
        assert!(matches!(options.start_path, Some(LaunchStartPath::Board)));
        assert!(options.on_accepted.is_none() && options.plain.is_none());

        let recorded = concat!(env!("CARGO_MANIFEST_DIR"), "/../task-lifecycle");
        let task: Task = kangentic_port_fixtures::load(recorded, "running-work")[0].argument(0);
        let on_nothing_started = options.on_nothing_started.unwrap();
        on_nothing_started(ResumeWithoutStart::StartFailed).unwrap();
        on_nothing_started(ResumeWithoutStart::Live).unwrap();
        let on_failed = options.on_failed.unwrap();
        on_failed(SpawnFailureStep::Agent, &AbortError, &task).unwrap();
        assert_eq!(
            *told.borrow(),
            [
                Some(NothingStarted::StartFailed),
                Some(NothingStarted::Live),
                None
            ]
        );
    }

    #[test]
    fn a_task_counts_as_resuming_while_its_own_resume_runs() {
        let resumes = ResumesInFlight::default();
        let running = resumes.register("one", Default::default());
        assert!(RunningResumes::is_in_flight(&resumes, "one"));
        assert!(!RunningResumes::is_in_flight(&resumes, "other"));
        drop(running);
        assert!(!RunningResumes::is_in_flight(&resumes, "one"));
    }

    /// What asks for work sees it done as far as it could be, before it waits for the answer.
    #[test]
    fn work_that_needs_no_wait_is_done_at_the_call() {
        let ran = Rc::new(Cell::new(false));
        let flag = Rc::clone(&ran);
        let answer = begun(async move {
            flag.set(true);
            7
        });
        assert!(ran.get());
        assert_eq!(answer.now_or_never(), Some(7));
    }
}
