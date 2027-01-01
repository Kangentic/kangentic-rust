//! A phone's start and its open of a task go through the real starts of the desktop. No agent is started.

use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;

use futures_util::FutureExt as _;
use futures_util::future::{LocalBoxFuture, ready};
use kangentic_automations::turn_end::RecapTurns;
use kangentic_automations::turn_end::turn_app::InjectionVerifiers;
use kangentic_automations::{AbortSignal, CheckConditions};
use kangentic_db_repositories::OwedMessage;
use kangentic_ipc_task_handlers::app::{
    Failure, FixedTags, Held, Reports, SessionPathContext, Sessions, TaskSessions,
};
use kangentic_ipc_task_handlers::sessions::launches::{
    AgentLaunches, ConversationStart, EntryStart, OwedToAgents, StartFailures, TaskProject,
};
use kangentic_ipc_task_handlers::sessions::session_resume::SessionResumes;
use kangentic_ipc_task_handlers::sessions::session_resume_controllers::ResumesInFlight;
use kangentic_ipc_task_handlers::sessions::session_resume_on_open::ResumesOnOpen;
use kangentic_ipc_task_handlers::sessions::session_start::SessionStarts;
use kangentic_ipc_task_lifecycle::agents::idle_pause_lift::WorkflowHolds;
use kangentic_ipc_task_lifecycle::agents::spawn_failure::SpawnFailureStep;
use kangentic_ipc_task_lifecycle::messages::owed_message_delivery::OwedDelivery;
use kangentic_protocol::wire::payloads::StartSessionOutcome;
use kangentic_pty_lifecycle::terminal_submit::CommandVerifier;
use kangentic_quiet_sessions::{play, settle};
use kangentic_shared_types::{
    BoardProfile, LaunchStartPath, Project, Session, StoredCliTarget, SuspendedBy, Swimlane, Task,
};
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;
use kangentic_transition_engine::transition_engine::{SpawnOutcome, SpawnOverrides};

use super::boards::desk;
use super::typing::{NoAgents, OnThisThread, held_messages};
use crate::app::PhoneBoards as _;
use crate::desktop_actions::{open_for_phone, start_for_phone};
use crate::testing::ManualClock;

/// One task that has no agent, and which starts were asked for.
struct Desktop {
    task: Task,
    started: RefCell<Vec<String>>,
}

impl TaskSessions for Desktop {
    fn lock(&self, _: &str) -> LocalBoxFuture<'static, Held> {
        ready(Box::new(()) as Held).boxed_local()
    }

    fn reconcile(&self, _: &str, _: &str) -> Result<(Task, Option<Session>), Failure> {
        Ok((self.task.clone(), None))
    }

    fn write_suspend(&self, _: &str, _: &str, _: SuspendedBy) -> Result<(), Failure> {
        unreachable!()
    }
}

impl Sessions for Desktop {
    fn list(&self) -> Vec<Session> {
        Vec::new()
    }

    fn get(&self, _: &str) -> Option<Session> {
        unreachable!()
    }

    fn agent_name(&self, _: &str) -> Option<String> {
        unreachable!()
    }

    fn cli_target(&self, _: &str) -> Option<StoredCliTarget> {
        unreachable!()
    }

    fn home_account_id(&self, _: &str) -> Option<String> {
        unreachable!()
    }

    fn path_context(&self, _: &str) -> Option<SessionPathContext> {
        unreachable!()
    }

    fn reported_plan_mode(&self, _: &str) -> Option<bool> {
        unreachable!()
    }

    fn end_command_terminal(&self, _: &str) {
        unreachable!()
    }

    fn end_shell_pane(&self, _: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        unreachable!()
    }
}

impl AgentLaunches for Desktop {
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
        project_id: &str,
        task: &Task,
        swimlane_id: &str,
        start_path: LaunchStartPath,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        self.started.borrow_mut().push(format!(
            "{project_id} {} {swimlane_id} {start_path:?}",
            task.id
        ));
        ready(Ok(())).boxed_local()
    }
}

impl InjectionVerifiers for Desktop {
    fn for_agent(&self, _: &str, _: Option<&str>, _: &str) -> Option<CommandVerifier> {
        unreachable!()
    }
}

impl OwedToAgents for Desktop {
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

impl StartFailures for Desktop {
    fn preflight(
        &self,
        cause: &'static str,
        error: &(dyn Error + 'static),
        _: Option<&str>,
        _: LaunchStartPath,
    ) {
        panic!("{cause}: {error}")
    }

    fn spawn_blocked(
        &self,
        _: &Task,
        _: SpawnFailureStep,
        error: &(dyn Error + 'static),
        _: &str,
        _: LaunchStartPath,
    ) -> Result<(), Failure> {
        panic!("{error}")
    }
}

impl Reports for Desktop {
    fn report(
        &self,
        source: &'static str,
        error: &(dyn Error + 'static),
        _: FixedTags<'_>,
        _: FixedTags<'_>,
    ) {
        panic!("{source}: {error}")
    }
}

impl WorkflowHolds for Desktop {
    fn is_workflow_paused(&self, _: &Task, _: &str) -> Result<bool, Failure> {
        unreachable!()
    }

    fn is_under_recovery(&self, _: &str) -> bool {
        unreachable!()
    }
}

/// Opening ends only an idle pause, and this task was never paused.
#[test]
fn a_task_that_never_ran_is_started_by_a_phones_start_and_not_by_its_open() {
    play(async {
        let desk = desk();
        let column = desk.boards.columns("one").unwrap()[1].id.clone();
        let task_id = desk.task("one", &column, "New");
        let repos = desk.boards.repos.of(Some("one")).unwrap();
        let task = repos.tasks().get_by_id(&task_id).unwrap().unwrap();
        drop(repos);
        let desktop = Rc::new(Desktop {
            task,
            started: RefCell::default(),
        });
        let (_clock, timers) = ManualClock::with_timers();
        let recaps = RecapTurns::new(Rc::clone(&timers));
        let resumes = SessionResumes {
            repos: desk.boards.repos.clone(),
            sessions: Rc::new(NoAgents),
            tasks: desktop.clone(),
            resumes: ResumesInFlight::default(),
            progress: SpawnProgress::new(Rc::clone(&timers), Rc::new(|_, _| {})),
            held: held_messages(&desk, &timers, Rc::clone(&recaps)),
            recaps,
            verifiers: desktop.clone(),
            launches: desktop.clone(),
            owed: desktop.clone(),
            failures: desktop.clone(),
            reports: desktop.clone(),
        };
        let starts = SessionStarts {
            opens: ResumesOnOpen::new(resumes.clone(), desktop.clone()),
            resumes,
            sessions: desktop.clone(),
            background: Rc::new(OnThisThread),
        };

        let opened = open_for_phone(starts.clone(), "one", &task_id);
        let opened = opened.await.unwrap();
        settle().await;
        assert!(opened.outcome == StartSessionOutcome::NotEligible);
        assert!(desktop.started.borrow().is_empty());

        let started = start_for_phone(starts, "one", &task_id).await.unwrap();
        assert!(started.outcome == StartSessionOutcome::Starting);
        started.settled.unwrap().await.unwrap();
        assert_eq!(
            *desktop.started.borrow(),
            [format!("one {task_id} {column} Phone")]
        );
    })
    .unwrap();
}
