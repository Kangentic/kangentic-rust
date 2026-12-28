//! The real parts behind the messages about sessions that have more to do than to hand a call on.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_ipc_task_handlers::app::{SessionManager, TaskSessions};
use kangentic_ipc_task_handlers::session_pause::SessionPauses;
use kangentic_ipc_task_handlers::session_resume_controllers::ResumesInFlight;
use kangentic_shared_types::{Session, SuspendedBy, Task};
use kangentic_workflows::service_app::Held;
use serde_json::json;

use super::bench::Bench;
use super::world::{FakeApp, World};
use crate::app::{Background, Failure};
use crate::sessions::parts::{PauseRequest, TaskPauses};

impl TaskSessions for FakeApp {
    fn lock(&self, task_id: &str) -> LocalBoxFuture<'static, Held> {
        let locked = self.later("lock", json!([task_id]));
        Box::pin(async move {
            locked.await.unwrap();
            Box::new(()) as Held
        })
    }

    fn reconcile(&self, _: &str, task_id: &str) -> Result<(Task, Option<Session>), Failure> {
        self.ask("reconcile", json!([task_id]))?;
        Err("the test ends here".into())
    }

    fn write_suspend(&self, _: &str, _: &str, _: SuspendedBy) -> Result<(), Failure> {
        unreachable!()
    }
}

impl SessionManager for FakeApp {
    fn project_id_of(&self, _: &str) -> Option<String> {
        unreachable!()
    }

    fn suspend(
        &self,
        _: &str,
        _: Option<SuspendedBy>,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }

    fn kill(&self, _: &str) -> Result<(), Failure> {
        unreachable!()
    }

    fn await_exit(&self, _: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }

    fn end_ready_shells(&self, _: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }
}

/// `pauseTaskSession` asks for the lock before its first `await`, so what comes after the call comes after it in the
/// task's line too.
#[test]
fn a_pause_stands_in_line_from_the_call_on() {
    let bench = Bench::new();
    let fake = FakeApp::new(&bench, World::default());
    let pauses = SessionPauses {
        open: fake.clone(),
        sessions: fake.clone(),
        tasks: fake.clone(),
        resumes: ResumesInFlight::default(),
        reports: fake.clone(),
    };
    let request = PauseRequest {
        project_id: Some("p".to_owned()),
        ..PauseRequest::default()
    };
    let pausing = TaskPauses::pause(&pauses, "t", request);
    assert_eq!(bench.events(), [json!(["lock", "t"])]);

    let log = Rc::clone(&bench);
    bench.spawn(Box::pin(async move {
        log.log(json!(["ended", pausing.await.unwrap_err().to_string()]));
    }));
    bench.settle();
    let ended = json!(["ended", "the test ends here"]);
    assert_eq!(bench.events(), [json!(["reconcile", "t"]), ended]);
}
