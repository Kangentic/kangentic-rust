//! The real parts behind the messages about sessions that have more to do than to hand a call on.

use std::error::Error;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::app::ErrorFacts;
use kangentic_ipc_task_handlers::app::{SessionManager, TaskSessions};
use kangentic_ipc_task_handlers::sessions::session_grid_persistence::{
    TerminalGridParts, TerminalGrids,
};
use kangentic_ipc_task_handlers::sessions::session_pause::SessionPauses;
use kangentic_ipc_task_handlers::sessions::session_resume_controllers::ResumesInFlight;
use kangentic_ipc_task_handlers::sessions::session_transcript_path::TranscriptPaths;
use kangentic_quiet_sessions::{QuietSessions, play};
use kangentic_shared_types::{Session, SuspendedBy, Task};
use kangentic_workflows::service::service_app::Held;
use serde_json::{Value, json};

use super::bench::Bench;
use super::typed;
use super::world::{FakeApp, World};
use crate::app::{Background, Failure};
use crate::sessions::in_app::AppTerminals;
use crate::sessions::parts::{KeptOfSessions, PauseRequest, TaskPauses, TaskSessionRefs};
use crate::sessions::tasks_in_app::{AppKeptOfSessions, AppTaskSessionRefs};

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

/// No size is written here, so none fails.
struct NoFailures;

impl ErrorFacts for NoFailures {
    fn caught(&self, error: &(dyn Error + 'static)) -> Caught {
        unreachable!("{error}")
    }
}

/// The task as it is and its live session.
struct Reconciled(Task, Session);

impl TaskSessions for Reconciled {
    fn lock(&self, _: &str) -> LocalBoxFuture<'static, Held> {
        unreachable!()
    }

    fn reconcile(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<(Task, Option<Session>), Failure> {
        assert_eq!((project_id, task_id), ("project-1", "task-1"));
        Ok((self.0.clone(), Some(self.1.clone())))
    }

    fn write_suspend(&self, _: &str, _: &str, _: SuspendedBy) -> Result<(), Failure> {
        unreachable!()
    }
}

// runs-here: the terminal host is a fake, so no process starts or ends.
#[test]
fn the_live_session_of_a_task_is_the_one_that_was_reconciled() {
    play(async {
        let quiet = QuietSessions::new().await.unwrap();
        let input = quiet.input("s-1", "task-1", "project-1").unwrap();
        let session = quiet.start(input).await.unwrap();
        let recorded = concat!(env!("CARGO_MANIFEST_DIR"), "/../task-lifecycle");
        let task: Task = kangentic_port_fixtures::load(recorded, "running-work")[0].argument(0);
        let refs = AppTaskSessionRefs(Rc::new(Reconciled(task, session)));
        let live = refs.reconcile("project-1", "task-1").unwrap();
        assert_eq!(live.unwrap().id, "s-1");
    })
    .unwrap();
}

// runs-here: the terminal host is a fake, so no process starts or ends.
/// The path a hook tells fills only a row that has none, and a failure to write it is reported.
#[test]
fn the_conversation_path_a_hook_tells_is_written_for_its_session() {
    play(async {
        let quiet = Rc::new(QuietSessions::new().await.unwrap());
        let input = quiet.input("s-1", "task-1", "project-1").unwrap();
        quiet.start(input).await.unwrap();
        let bench = Bench::new();
        let rows = "PRAGMA foreign_keys = OFF; INSERT INTO sessions (id, task_id, session_type, command, cwd, \
                    started_at) VALUES ('s-1', 'task-1', 'claude_agent', 'claude', '/p', 't'), \
                    ('s-2', 'task-2', 'claude_agent', 'claude', '/p', 't')";
        let world = typed(json!({
            "projects": [{ "id": "project-1", "path": "/p" }],
            "sql": { "project-1": [rows] },
        }));
        let fake = FakeApp::new(&bench, world);
        let sessions = Rc::new(AppTerminals(Rc::clone(&quiet.manager)));
        let kept = AppKeptOfSessions {
            grids: TerminalGrids::new(TerminalGridParts {
                app: fake.clone(),
                sessions: sessions.clone(),
                repos: fake.repos(),
                record_command_terminal: Rc::new(|_: &str, _| {}),
                reports: fake.clone(),
                facts: Rc::new(NoFailures),
                background: bench.clone(),
                timers: bench.timers.clone(),
            }),
            paths: Rc::new(TranscriptPaths::new(
                fake.clone(),
                sessions,
                fake.repos(),
                fake.clone(),
            )),
        };
        kept.path_of_hook("s-1", "/home/dev/talk.jsonl");
        let paths = "SELECT id, transcript_path FROM sessions ORDER BY id";
        assert_eq!(
            fake.rows("project-1", paths),
            json!([
                { "id": "s-1", "transcript_path": "/home/dev/talk.jsonl" },
                { "id": "s-2", "transcript_path": null },
            ])
        );
        assert_eq!(bench.events(), Vec::<Value>::new());

        fake.execute("project-1", "DROP TABLE sessions");
        kept.path_of_hook("s-1", "/home/dev/talk.jsonl");
        let events = bench.events();
        let [report] = events.as_slice() else {
            panic!("{events:?}");
        };
        assert_eq!(report[1], "session_transcript_path");
        assert_eq!(report[3], json!({ "stage": "session_start_hook" }));
    })
    .unwrap();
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
