//! A phone's pause goes through the real pause of a task. The desktop shows another project.

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::rc::Rc;

use futures_util::FutureExt as _;
use futures_util::future::{LocalBoxFuture, ready};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_ipc_task_handlers::app::{
    Failure, FixedTags, Held, OpenProject, Reports, SessionManager, SessionPathContext, Sessions,
    TaskSessions,
};
use kangentic_ipc_task_handlers::sessions::session_pause::SessionPauses;
use kangentic_ipc_task_handlers::sessions::session_resume_controllers::ResumesInFlight;
use kangentic_quiet_sessions::{QuietSessions, play};
use kangentic_shared_types::{Session, StoredCliTarget, SuspendedBy, Task};

use super::desktop_boards::desk;
use crate::app::PhoneBoards as _;
use crate::desktop_actions::pause_for_phone;
use crate::phone_tasks::PauseOutcome;

/// The project on the desktop's screen, which no phone asked for.
struct OnTheDesk;

impl OpenProject for OnTheDesk {
    fn id(&self) -> Option<String> {
        Some("two".to_owned())
    }

    fn path(&self) -> Option<String> {
        None
    }

    fn close(&self) {
        unreachable!()
    }
}

/// One task and its agent, and what was asked of them in order.
struct Agent {
    task: Task,
    session: RefCell<Option<Session>>,
    is_stuck: Cell<bool>,
    asked: Rc<RefCell<Vec<String>>>,
}

impl Agent {
    fn note(&self, what: String) {
        self.asked.borrow_mut().push(what);
    }
}

impl TaskSessions for Agent {
    fn lock(&self, task_id: &str) -> LocalBoxFuture<'static, Held> {
        self.note(format!("lock {task_id}"));
        ready(Box::new(()) as Held).boxed_local()
    }

    fn reconcile(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<(Task, Option<Session>), Failure> {
        self.note(format!("read {project_id} {task_id}"));
        Ok((self.task.clone(), self.session.borrow().clone()))
    }

    fn write_suspend(
        &self,
        project_id: &str,
        task_id: &str,
        suspended_by: SuspendedBy,
    ) -> Result<(), Failure> {
        self.note(format!("write {project_id} {task_id} {suspended_by:?}"));
        Ok(())
    }
}

impl Sessions for Agent {
    fn list(&self) -> Vec<Session> {
        unreachable!()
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

impl SessionManager for Agent {
    fn project_id_of(&self, _: &str) -> Option<String> {
        unreachable!()
    }

    fn suspend(
        &self,
        session_id: &str,
        suspended_by: Option<SuspendedBy>,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        self.note(format!("end {session_id} {suspended_by:?}"));
        let ended = if self.is_stuck.get() {
            Err(Caught::named("Error", "the terminal is stuck").into())
        } else {
            Ok(())
        };
        ready(ended).boxed_local()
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

impl Reports for Agent {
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

#[test]
fn a_phones_pause_stops_the_agent_of_the_project_it_names() {
    play(async {
        let desk = desk();
        let column = desk.boards.columns("one").unwrap()[1].id.clone();
        let task_id = desk.task("one", &column, "Runs");
        let repos = desk.boards.repos.of(Some("one")).unwrap();
        let task = repos.tasks().get_by_id(&task_id).unwrap().unwrap();
        drop(repos);
        let quiet = QuietSessions::new().await.unwrap();
        let input = quiet.input("s-1", &task_id, "one").unwrap();
        let session = quiet.start(input).await.unwrap();

        let asked = Rc::new(RefCell::new(Vec::new()));
        let agent = Rc::new(Agent {
            task,
            session: RefCell::new(Some(session)),
            is_stuck: Cell::new(false),
            asked: Rc::clone(&asked),
        });
        let pauses = SessionPauses {
            open: Rc::new(OnTheDesk),
            sessions: agent.clone(),
            tasks: agent.clone(),
            resumes: ResumesInFlight::default(),
            reports: agent.clone(),
        };
        let pause = || {
            let told = Rc::clone(&asked);
            let accepted = Box::new(move || told.borrow_mut().push("accepted".to_owned()));
            pause_for_phone(pauses.clone(), "one", &task_id, accepted)
        };

        assert_eq!(pause().await.unwrap(), PauseOutcome::Paused);
        assert_eq!(
            asked.take(),
            [
                format!("lock {task_id}"),
                format!("read one {task_id}"),
                format!("write one {task_id} User"),
                "accepted".to_owned(),
                "end s-1 Some(User)".to_owned(),
            ]
        );

        // An agent that does not end is told to the phone as a failure.
        agent.is_stuck.set(true);
        let error = pause().await.unwrap_err().to_string();
        assert_eq!(error, "the terminal is stuck");
        asked.take();

        // With no agent nothing is written and nothing is accepted.
        agent.session.replace(None);
        assert_eq!(pause().await.unwrap(), PauseOutcome::NotLive);
        assert_eq!(
            asked.take(),
            [format!("lock {task_id}"), format!("read one {task_id}")]
        );
    })
    .unwrap();
}
