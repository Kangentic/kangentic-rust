//! The app's two resumes, over the real parts of `kangentic-ipc-task-handlers`. Each is stopped at the first
//! thing it reads, so no agent starts.

use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;

use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use kangentic_automations::app::{FixedTags, Reports};
use kangentic_automations::turn_end::RecapTurns;
use kangentic_automations::turn_end::turn_app::InjectionVerifiers;
use kangentic_automations::{AbortSignal, CheckConditions};
use kangentic_db_repositories::OwedMessage;
use kangentic_ipc_task_handlers::app::TaskSessions;
use kangentic_ipc_task_handlers::sessions::launches::{
    AgentLaunches, ConversationStart, EntryStart, OwedToAgents, StartFailures, TaskProject,
};
use kangentic_ipc_task_handlers::sessions::session_resume::SessionResumes;
use kangentic_ipc_task_handlers::sessions::session_resume_controllers::ResumesInFlight;
use kangentic_ipc_task_handlers::sessions::session_resume_on_open::ResumesOnOpen;
use kangentic_ipc_task_lifecycle::agents::idle_pause_lift::WorkflowHolds;
use kangentic_ipc_task_lifecycle::agents::spawn_failure::SpawnFailureStep;
use kangentic_ipc_task_lifecycle::messages::owed_message_delivery::OwedDelivery;
use kangentic_pty_lifecycle::terminal_submit::CommandVerifier;
use kangentic_shared_types::{
    BoardProfile, LaunchStartPath, Project, Session, SuspendedBy, Swimlane, Task,
};
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;
use kangentic_transition_engine::transition_engine::{SpawnOutcome, SpawnOverrides};
use kangentic_workflows::service::service_app::Held;
use serde_json::json;

use super::bench::Bench;
use super::handed_on::{NoAgents, held_messages};
use super::typed;
use super::world::FakeApp;
use crate::app::Failure;
use crate::sessions::parts::{ResumeRequest, TaskResumes};
use crate::sessions::tasks_in_app::AppTaskResumes;

/// The source of a report and its tags.
type Reported = (&'static str, Vec<(String, String)>);

/// What the resume read, and what was reported.
#[derive(Default)]
struct Seen {
    asked: RefCell<Vec<(String, String)>>,
    reported: RefCell<Vec<Reported>>,
}

impl TaskSessions for Seen {
    fn lock(&self, _: &str) -> LocalBoxFuture<'static, Held> {
        Box::pin(async { Box::new(()) as Held })
    }

    fn reconcile(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<(Task, Option<Session>), Failure> {
        self.asked
            .borrow_mut()
            .push((project_id.to_owned(), task_id.to_owned()));
        Err("the resume was read this far".into())
    }

    fn write_suspend(&self, _: &str, _: &str, _: SuspendedBy) -> Result<(), Failure> {
        unreachable!()
    }
}

impl Reports for Seen {
    fn report(
        &self,
        source: &'static str,
        _: &(dyn Error + 'static),
        tags: FixedTags<'_>,
        _: FixedTags<'_>,
    ) {
        let tags = tags
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        self.reported.borrow_mut().push((source, tags));
    }
}

/// What a resume asks for only once it starts an agent.
struct NothingStarts;

impl InjectionVerifiers for NothingStarts {
    fn for_agent(&self, _: &str, _: Option<&str>, _: &str) -> Option<CommandVerifier> {
        unreachable!()
    }
}

impl AgentLaunches for NothingStarts {
    fn ensure_worktree(
        &self,
        _: &TaskProject,
        _: &Task,
        _: Rc<dyn Fn(&str)>,
        _: &AbortSignal,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }

    fn profile(&self, _: &TaskProject, _: &Task) -> Option<BoardProfile> {
        unreachable!()
    }

    fn overrides(&self, _: &Task, _: Option<&Swimlane>, _: Option<&Project>) -> SpawnOverrides {
        unreachable!()
    }

    fn condition_check(&self, _: &TaskProject, _: &Task, _: &Swimlane) -> CheckConditions {
        unreachable!()
    }

    fn resume_suspended(
        &self,
        _: ConversationStart,
    ) -> LocalBoxFuture<'static, Result<SpawnOutcome, Failure>> {
        unreachable!()
    }

    fn enter(&self, _: EntryStart) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }

    fn start_explicitly(
        &self,
        _: &str,
        _: &Task,
        _: &str,
        _: LaunchStartPath,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }
}

impl OwedToAgents for NothingStarts {
    fn owe_while_queued(
        &self,
        _: &str,
        _: &str,
        _: &str,
        _: &[OwedMessage],
    ) -> Result<(), Failure> {
        unreachable!()
    }

    fn deliver(&self, _: OwedDelivery) -> Result<(), Failure> {
        unreachable!()
    }
}

impl StartFailures for NothingStarts {
    fn preflight(
        &self,
        _: &'static str,
        _: &(dyn Error + 'static),
        _: Option<&str>,
        _: LaunchStartPath,
    ) {
        unreachable!()
    }

    fn spawn_blocked(
        &self,
        _: &Task,
        _: SpawnFailureStep,
        _: &(dyn Error + 'static),
        _: &str,
        _: LaunchStartPath,
    ) -> Result<(), Failure> {
        unreachable!()
    }
}

impl WorkflowHolds for NothingStarts {
    fn is_workflow_paused(&self, _: &Task, _: &str) -> Result<bool, Failure> {
        unreachable!()
    }

    fn is_under_recovery(&self, _: &str) -> bool {
        unreachable!()
    }
}

fn resumes(bench: &Rc<Bench>, seen: &Rc<Seen>) -> AppTaskResumes {
    let world = typed(json!({
        "projects": [{ "id": "project-1", "path": "/p" }],
        "sql": { "project-1": [] },
    }));
    let fake = FakeApp::new(bench, world);
    let nothing = Rc::new(NothingStarts);
    let resumes = SessionResumes {
        repos: fake.repos(),
        sessions: Rc::new(NoAgents),
        tasks: seen.clone(),
        resumes: ResumesInFlight::default(),
        progress: SpawnProgress::new(bench.timers.clone(), Rc::new(|_, _| {})),
        held: held_messages(bench, &fake),
        recaps: RecapTurns::new(bench.timers.clone()),
        verifiers: nothing.clone(),
        launches: nothing.clone(),
        owed: nothing.clone(),
        failures: nothing.clone(),
        reports: seen.clone(),
    };
    AppTaskResumes {
        on_open: ResumesOnOpen::new(resumes.clone(), nothing),
        resumes,
    }
}

/// A resume that was handed another task, or the open project, would start the wrong agent.
#[test]
fn a_resume_reads_the_task_that_was_named_in_its_own_project() {
    let bench = Bench::new();
    let seen = Rc::new(Seen::default());
    let request = ResumeRequest {
        project_id: Some("project-1".to_owned()),
        ..ResumeRequest::default()
    };

    let ended = TaskResumes::resume(&resumes(&bench, &seen), "task-1", request).now_or_never();

    let error = ended.expect("nothing is waited for").map(drop).unwrap_err();
    assert_eq!(error.to_string(), "the resume was read this far");
    assert_eq!(
        *seen.asked.borrow(),
        [("project-1".to_owned(), "task-1".to_owned())]
    );
}

/// `resumeTaskOnOpen` of the original catches what fails and reports it, so the window still opens.
#[test]
fn a_resume_on_open_that_cannot_read_its_project_is_reported_and_fails_no_open() {
    let bench = Bench::new();
    let seen = Rc::new(Seen::default());
    let app = resumes(&bench, &seen);

    let ended = TaskResumes::resume_on_open(&app, "task-1", Some("nowhere")).now_or_never();

    ended.expect("nothing is waited for").unwrap();
    let tags = [("area", "session_resume"), ("step", "resume_on_open")]
        .map(|(name, value)| (name.to_owned(), value.to_owned()));
    let reported = seen.reported.borrow();
    let [(_, reported_tags)] = reported.as_slice() else {
        panic!("{reported:?}");
    };
    assert_eq!(reported_tags.as_slice(), tags.as_slice());
}
