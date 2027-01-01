//! Thin parts of the app that hand a call on to another crate: each gets what it was given, in its place.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_ipc_task_lifecycle::agents::resume_miss::{
    FailedResume, LaunchOutputs, ResumeMissOutcome, ResumeMisses,
};
use kangentic_ipc_task_lifecycle::agents::spawn_failure::SpawnFailureStep;
use kangentic_ipc_task_lifecycle::app::{Agents, Failure};
use kangentic_ipc_task_lifecycle::projects::pending_conversation_expired::PendingConversationExpired;
use kangentic_ipc_task_lifecycle::worktrees::task_git::notices::SpawnNotices;
use kangentic_shared_types::{LaunchStartPath, Task};
use kangentic_transition_engine::sessions::session_disk::SessionDisk;
use serde_json::json;

use super::bench::Bench;
use super::fake_disk::FakeDisk;
use super::typed;
use super::world::FakeApp;
use crate::sessions::parts::{ResumeMissMarks, StartNotices};

/// The launch of every session said that there is no such conversation.
struct Missing(RefCell<Vec<String>>);

impl LaunchOutputs for Missing {
    fn is_conversation_missing(
        &self,
        session_id: &str,
    ) -> LocalBoxFuture<'static, Result<bool, Failure>> {
        self.0.borrow_mut().push(session_id.to_owned());
        Box::pin(async { Ok(true) })
    }
}

struct NoAgents;

impl Agents for NoAgents {
    fn get(&self, _: &str) -> Option<Rc<dyn kangentic_ipc_task_lifecycle::app::ServiceAgent>> {
        None
    }

    fn names(&self) -> Vec<String> {
        Vec::new()
    }
}

/// The three ids of a failed resume are each asked for their own: the output by the session, the lock and the rows
/// by the task, the board by the project.
#[tokio::test]
async fn a_resume_that_found_no_conversation_is_judged_for_its_own_session_task_and_project() {
    let row = "PRAGMA foreign_keys = OFF; INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at) \
               VALUES ('session-1', 'task-1', 'claude_agent', 'claude', '/p', '2026-01-01T00:00:00.000Z')";
    let bench = Bench::new();
    let world = typed(json!({
        "projects": [{ "id": "project-1", "path": "/p" }],
        "sql": { "project-1": [row] },
    }));
    let fake = FakeApp::new(&bench, world);
    let outputs = Rc::new(Missing(RefCell::default()));
    let misses = ResumeMisses {
        sessions: fake.clone(),
        outputs: outputs.clone(),
        agents: Rc::new(NoAgents),
        repos: fake.repos(),
        locks: fake.clone(),
        disk: SessionDisk {
            files: Arc::new(FakeDisk::default()),
            platform: Platform::Linux,
        },
        reports: fake.clone(),
    };

    let marking = ResumeMissMarks::mark(
        &misses,
        FailedResume {
            session_id: "session-1",
            task_id: "task-1",
            project_id: "project-1",
        },
    );
    // No agent can be asked about it, so it stays as it is. Any other id in any place would make it `NotAMiss`.
    assert_eq!(marking.await.unwrap(), ResumeMissOutcome::LeftUnmarked);
    assert_eq!(*outputs.0.borrow(), ["session-1"]);
    assert!(bench.events().contains(&json!(["lock-task", "task-1"])));
}

#[test]
fn a_start_from_the_board_that_failed_is_told_on_the_card_of_its_project() {
    let bench = Bench::new();
    let fake = FakeApp::new(&bench, typed(json!({})));
    let notices = SpawnNotices {
        state: fake.clone(),
        window: fake.clone(),
        open: fake.clone(),
        launches: fake.clone(),
        timers: bench.timers.clone(),
        expired: Rc::new(PendingConversationExpired::default()),
        warned: RefCell::default(),
    };
    let recorded = concat!(env!("CARGO_MANIFEST_DIR"), "/../task-lifecycle");
    let task: Task = kangentic_port_fixtures::load(recorded, "running-work")[0].argument(0);

    StartNotices::blocked(
        &notices,
        &task,
        SpawnFailureStep::Worktree,
        &AbortError,
        "project-2",
    )
    .unwrap();

    let events = bench.events();
    let [report, notice] = events.as_slice() else {
        panic!("{events:?}");
    };
    assert_eq!(report[0], "preflight");
    assert_eq!(report[4], json!(LaunchStartPath::Board));
    assert_eq!(notice[1], "task:spawnBlocked");
    assert_eq!(notice[2], json!(task.id));
    assert_eq!(notice[5], "project-2");
}
