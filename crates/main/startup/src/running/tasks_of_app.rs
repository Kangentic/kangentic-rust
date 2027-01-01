//! What the tools of an agent do to another task: they hold a message for its next agent, and resume a paused one.
//!
//! `index.ts` hands `holdTaskMessage` and `resumeTaskForAgent` to the server. Both live on the main thread, and a tool
//! asks from any. A resume holds its message in the middle, on the main thread, so a hold is a plain call there.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::mpsc;

use futures_util::FutureExt as _;
use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_agent_mcp_http::error::ToolError;
use kangentic_agent_mcp_http::tools::steering_tools as tools;
use kangentic_agent_mcp_http::tools::steering_tools::{
    ResumeEnd, ResumeOutcome, ResumeRefusal, ResumeRequest,
};
use kangentic_automations::held_messages::{Admit, HeldMessages, HoldOutcome, HoldTaskMessage};
use kangentic_config::databases::debug_assert_none_held;
use kangentic_ipc_task_handlers::sessions::session_resume_for_agent::{
    ResumeForAgent, ResumeForAgentOutcome, ResumeForAgentRefusal, ResumesForAgents,
};
use kangentic_pty_lifecycle::main_thread::Tasks;
use tokio::sync::oneshot;

use super::hops::{Hops, Landing, hops};
use super::outside::caught;
use crate::quit::clean_up::StepError;

/// `holdTaskMessage`
pub trait HoldsMessages {
    /// # Errors
    /// When the board cannot be read or written.
    fn hold(&self, message: &HoldTaskMessage, admit: Admit<'_>) -> Result<HoldOutcome, StepError>;
}

impl HoldsMessages for Rc<HeldMessages> {
    fn hold(&self, message: &HoldTaskMessage, admit: Admit<'_>) -> Result<HoldOutcome, StepError> {
        HeldMessages::hold(self, message, Some(admit))
    }
}

/// `resumeTaskForAgent`
pub trait ResumesTasks {
    fn resume<'a>(
        &'a self,
        input: ResumeForAgent<'a>,
    ) -> LocalBoxFuture<'a, Result<ResumeForAgentOutcome, StepError>>;
}

impl ResumesTasks for Rc<ResumesForAgents> {
    fn resume<'a>(
        &'a self,
        input: ResumeForAgent<'a>,
    ) -> LocalBoxFuture<'a, Result<ResumeForAgentOutcome, StepError>> {
        Box::pin(ResumesForAgents::resume(self, input))
    }
}

/// The parts on the main thread. Whoever makes them keeps them for as long as the app runs.
#[derive(Clone)]
pub struct TaskParts {
    pub held: Rc<dyn HoldsMessages>,
    pub resumes: Rc<dyn ResumesTasks>,
}

thread_local! {
    /// The parts that this thread serves. `None` on every thread but the main one.
    static HERE: RefCell<Option<Weak<TaskParts>>> = const { RefCell::new(None) };
}

/// The `held` and the `resumes` of a `LiveApp`.
#[derive(Clone)]
pub struct TasksOfApp(Hops<TaskParts>);

/// The main thread's end of [`TasksOfApp`].
pub struct TasksOfAppLanding(Landing<TaskParts>);

#[must_use]
pub fn tasks_of_app() -> (TasksOfApp, TasksOfAppLanding) {
    let (hops, landing) = hops();
    (TasksOfApp(hops), TasksOfAppLanding(landing))
}

impl TasksOfAppLanding {
    /// For the main thread. What was asked before waits until now.
    pub fn serve(self, tasks: Rc<dyn Tasks>, parts: &Rc<TaskParts>) {
        HERE.set(Some(Rc::downgrade(parts)));
        self.0.serve(tasks, Rc::downgrade(parts));
    }
}

fn closing() -> ToolError {
    ToolError::refused("Kangentic is closing.".to_owned())
}

fn tool_error(error: StepError) -> ToolError {
    match error.downcast::<ToolError>() {
        Ok(error) => *error,
        Err(error) => ToolError(caught(&*error)),
    }
}

/// What the main thread has for the thread that waits for a hold.
enum FromMain {
    /// The message could be held. May it?
    Admit,
    Done(Result<HoldOutcome, ToolError>),
}

impl tools::HeldMessages for TasksOfApp {
    fn hold(
        &self,
        message: HoldTaskMessage,
        admit: &dyn Fn() -> Option<String>,
    ) -> Result<HoldOutcome, ToolError> {
        if let Some(parts) = HERE.with_borrow(Clone::clone) {
            // The main thread never waits for itself, also when a resume outlives the parts at a quit.
            let parts = parts.upgrade().ok_or_else(closing)?;
            return parts.held.hold(&message, admit).map_err(tool_error);
        }
        debug_assert_none_held();
        // `admit` stays on this thread, and this thread does nothing but wait, so the main one may ask it back.
        let (tell, told) = mpsc::channel();
        let (answer, answered) = mpsc::channel();
        self.0.tell(move |parts| {
            let admit = || {
                // Without an answer, the thread that asked is gone.
                let refused = || Some(closing().to_string());
                tell.send(FromMain::Admit)
                    .ok()
                    .and_then(|()| answered.recv().ok())
                    .unwrap_or_else(refused)
            };
            let outcome = parts.held.hold(&message, &admit).map_err(tool_error);
            // The same: nobody is left to hear it.
            let _ = tell.send(FromMain::Done(outcome));
        });
        loop {
            match told.recv() {
                Ok(FromMain::Admit) => {
                    // The next `recv` fails when nobody took this.
                    let _ = answer.send(admit());
                }
                Ok(FromMain::Done(outcome)) => return outcome,
                Err(mpsc::RecvError) => return Err(closing()),
            }
        }
    }
}

impl tools::TaskResumes for TasksOfApp {
    fn resume(
        &self,
        request: ResumeRequest,
    ) -> BoxFuture<'static, Result<ResumeOutcome, ToolError>> {
        let (tell, told) = oneshot::channel();
        let resumed = self.0.wait_for(move |parts| {
            let resumes = parts.resumes.clone();
            Box::pin(async move {
                // The call was given up when this fails. The resume goes on, as in the original.
                let _ = tell.send(resume_for(&*resumes, request).await);
            })
        });
        async move {
            resumed.await;
            told.await.unwrap_or_else(|_| Err(closing()))
        }
        .boxed()
    }
}

async fn resume_for(
    resumes: &dyn ResumesTasks,
    request: ResumeRequest,
) -> Result<ResumeOutcome, ToolError> {
    // In the original a hold that throws ends the resume with its error. Here the resume knows only a refusal.
    let failed = Cell::new(None);
    let hold_message = request.hold_message.map(|hold| {
        let failed = &failed;
        Box::new(move || {
            hold().unwrap_or_else(|error| {
                let text = error.to_string();
                failed.set(Some(error));
                HoldOutcome::Refused { error: text }
            })
        }) as Box<dyn FnOnce() -> HoldOutcome + '_>
    });
    let input = ResumeForAgent {
        project_id: &request.project_id,
        task_id: &request.task_id,
        caller_session_id: request.caller_session_id.as_deref(),
        hold_message,
    };
    let outcome = resumes.resume(input).await;
    match failed.take() {
        Some(error) => Err(error),
        None => outcome.map(outcome_for_tools).map_err(tool_error),
    }
}

fn refusal_for_tools(refusal: ResumeForAgentRefusal) -> ResumeRefusal {
    match refusal {
        ResumeForAgentRefusal::NotOwner => ResumeRefusal::NotOwner,
        ResumeForAgentRefusal::Column { column } => ResumeRefusal::Column(column),
        ResumeForAgentRefusal::NotPaused => ResumeRefusal::NotPaused,
        ResumeForAgentRefusal::WorkflowPaused => ResumeRefusal::WorkflowPaused,
        ResumeForAgentRefusal::WorkflowRecovery => ResumeRefusal::WorkflowRecovery,
        ResumeForAgentRefusal::HoldRefused { error } => ResumeRefusal::Hold(error),
    }
}

fn outcome_for_tools(outcome: ResumeForAgentOutcome) -> ResumeOutcome {
    use ResumeForAgentOutcome as From;
    let (display_id, end) = match outcome {
        From::Live { session_id, .. } => return ResumeOutcome::Live { session_id },
        From::Refused {
            display_id,
            refusal,
        } => (display_id, ResumeEnd::Refused(refusal_for_tools(refusal))),
        From::Resumed { display_id, held } => (display_id, ResumeEnd::Resumed { held }),
        From::Queued { display_id, held } => (display_id, ResumeEnd::Queued { held }),
        From::InFlight { display_id, held } => (display_id, ResumeEnd::InFlight { held }),
        From::Superseded { display_id, held } => (display_id, ResumeEnd::Superseded { held }),
        From::Failed {
            display_id,
            held,
            error,
        } => (display_id, ResumeEnd::Failed { held, error }),
    };
    ResumeOutcome::Ended { display_id, end }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::QueuedTasks;
    use kangentic_agent_mcp_http::tools::steering_tools::{
        HeldMessages as _, HoldNow, TaskResumes as _,
    };
    use kangentic_shared_domain::sessions::ResumeBlockReason;
    use kangentic_shared_types::Number;
    use std::thread;

    /// Holds what is admitted, and resumes by holding the message first.
    #[derive(Default)]
    struct Board {
        held: RefCell<Vec<String>>,
        is_broken: Cell<bool>,
    }

    impl HoldsMessages for Rc<Board> {
        fn hold(
            &self,
            message: &HoldTaskMessage,
            admit: Admit<'_>,
        ) -> Result<HoldOutcome, StepError> {
            if self.is_broken.get() {
                return Err("the board is closed".into());
            }
            if let Some(error) = admit() {
                return Ok(HoldOutcome::Refused { error });
            }
            self.held.borrow_mut().push(message.message.clone());
            Ok(HoldOutcome::Held {
                display_id: Number::from(7),
                row_id: "row".to_owned(),
            })
        }
    }

    impl ResumesTasks for Rc<Board> {
        fn resume<'a>(
            &'a self,
            input: ResumeForAgent<'a>,
        ) -> LocalBoxFuture<'a, Result<ResumeForAgentOutcome, StepError>> {
            Box::pin(async move {
                if self.is_broken.get() && input.hold_message.is_none() {
                    return Err("the board is closed".into());
                }
                let display_id = Number::from(7);
                let held = input.hold_message.is_some();
                if let Some(HoldOutcome::Refused { error }) = input.hold_message.map(|hold| hold())
                {
                    let refusal = ResumeForAgentRefusal::HoldRefused { error };
                    return Ok(ResumeForAgentOutcome::Refused {
                        display_id,
                        refusal,
                    });
                }
                Ok(ResumeForAgentOutcome::Resumed { display_id, held })
            })
        }
    }

    struct World {
        board: Rc<Board>,
        parts: Rc<TaskParts>,
        tasks: Rc<QueuedTasks>,
        reach: TasksOfApp,
    }

    fn world() -> World {
        let board = Rc::new(Board::default());
        let parts = Rc::new(TaskParts {
            held: Rc::new(board.clone()),
            resumes: Rc::new(board.clone()),
        });
        let tasks = Rc::new(QueuedTasks::default());
        let (reach, landing) = tasks_of_app();
        landing.serve(tasks.clone(), &parts);
        World {
            board,
            parts,
            tasks,
            reach,
        }
    }

    fn message(text: &str) -> HoldTaskMessage {
        HoldTaskMessage {
            message: text.to_owned(),
            ..HoldTaskMessage::default()
        }
    }

    impl World {
        /// Asks from a thread of its own, while this one does the app's work.
        fn hold_elsewhere(&self, refusal: Option<&'static str>) -> Result<HoldOutcome, ToolError> {
            let reach = self.reach.clone();
            let asked = thread::spawn(move || {
                reach.hold(message("from a tool"), &|| refusal.map(str::to_owned))
            });
            while !asked.is_finished() {
                self.tasks.run();
                thread::yield_now();
            }
            asked.join().unwrap()
        }

        fn resume(
            &self,
            hold: impl FnOnce(TasksOfApp) -> HoldNow,
        ) -> Result<ResumeOutcome, ToolError> {
            let mut resumed = self.reach.resume(ResumeRequest {
                project_id: "p".to_owned(),
                task_id: "t".to_owned(),
                caller_session_id: None,
                hold_message: Some(hold(self.reach.clone())),
            });
            self.tasks.run();
            resumed.as_mut().now_or_never().unwrap()
        }
    }

    #[test]
    fn a_tool_on_another_thread_is_asked_back_before_its_message_is_held() {
        let world = world();
        let held = world.hold_elsewhere(None).unwrap();
        assert!(matches!(held, HoldOutcome::Held { .. }));
        assert_eq!(*world.board.held.borrow(), ["from a tool"]);
        let refused = world.hold_elsewhere(Some("too many")).unwrap();
        assert_eq!(
            refused,
            HoldOutcome::Refused {
                error: "too many".to_owned()
            }
        );
        world.board.is_broken.set(true);
        assert_eq!(
            world.hold_elsewhere(None).unwrap_err().to_string(),
            "the board is closed"
        );
        assert_eq!(world.board.held.borrow().len(), 1);
    }

    #[test]
    fn a_resume_holds_its_message_without_waiting_for_the_thread_it_is_on() {
        let world = world();
        let resumed =
            world.resume(|reach| Box::new(move || reach.hold(message("go on"), &|| None)));
        let ended = |end| ResumeOutcome::Ended {
            display_id: Number::from(7),
            end,
        };
        assert_eq!(resumed.unwrap(), ended(ResumeEnd::Resumed { held: true }));
        assert_eq!(*world.board.held.borrow(), ["go on"]);

        let refused = world.resume(|reach| {
            Box::new(move || reach.hold(message("again"), &|| Some("too many".to_owned())))
        });
        let refusal = ResumeRefusal::Hold("too many".to_owned());
        assert_eq!(refused.unwrap(), ended(ResumeEnd::Refused(refusal)));
    }

    #[test]
    fn a_hold_that_fails_ends_the_resume_with_its_error_and_not_with_a_refusal() {
        let world = world();
        world.board.is_broken.set(true);
        let failed = world.resume(|reach| Box::new(move || reach.hold(message("go on"), &|| None)));
        assert_eq!(failed.unwrap_err().to_string(), "the board is closed");
    }

    #[test]
    fn a_resume_that_fails_says_why() {
        let world = world();
        world.board.is_broken.set(true);
        let mut resumed = world.reach.resume(ResumeRequest {
            project_id: "p".to_owned(),
            task_id: "t".to_owned(),
            caller_session_id: None,
            hold_message: None,
        });
        world.tasks.run();
        let failed = resumed.as_mut().now_or_never().unwrap();
        assert_eq!(failed.unwrap_err().to_string(), "the board is closed");
    }

    #[test]
    fn nobody_waits_for_an_app_that_is_gone() {
        let World {
            parts,
            tasks,
            reach,
            ..
        } = world();
        drop(parts);
        let holding = reach.clone();
        let asked = thread::spawn(move || holding.hold(message("late"), &|| None));
        let resumed = reach.resume(ResumeRequest {
            project_id: "p".to_owned(),
            task_id: "t".to_owned(),
            caller_session_id: None,
            hold_message: None,
        });
        while !asked.is_finished() {
            tasks.run();
            thread::yield_now();
        }
        assert_eq!(
            asked.join().unwrap().unwrap_err().to_string(),
            "Kangentic is closing."
        );
        assert!(resumed.now_or_never().unwrap().is_err());
    }

    #[test]
    fn the_main_thread_does_not_wait_for_itself_once_the_app_is_gone() {
        let World { parts, reach, .. } = world();
        drop(parts);
        let held = reach.hold(message("late"), &|| None);
        assert_eq!(held.unwrap_err().to_string(), "Kangentic is closing.");
    }

    #[test]
    fn each_end_of_a_resume_keeps_what_it_says() {
        let display_id = Number::from(7);
        let ended = |end| ResumeOutcome::Ended { display_id, end };
        let refused = |refusal, expected| {
            let outcome = ResumeForAgentOutcome::Refused {
                display_id,
                refusal,
            };
            assert_eq!(
                outcome_for_tools(outcome),
                ended(ResumeEnd::Refused(expected))
            );
        };
        refused(ResumeForAgentRefusal::NotOwner, ResumeRefusal::NotOwner);
        refused(ResumeForAgentRefusal::NotPaused, ResumeRefusal::NotPaused);
        refused(
            ResumeForAgentRefusal::WorkflowPaused,
            ResumeRefusal::WorkflowPaused,
        );
        refused(
            ResumeForAgentRefusal::WorkflowRecovery,
            ResumeRefusal::WorkflowRecovery,
        );
        let column = ResumeBlockReason::Done;
        refused(
            ResumeForAgentRefusal::Column { column },
            ResumeRefusal::Column(column),
        );

        let live = ResumeForAgentOutcome::Live {
            display_id,
            session_id: "s".to_owned(),
        };
        let session_id = "s".to_owned();
        assert_eq!(outcome_for_tools(live), ResumeOutcome::Live { session_id });
        for held in [false, true] {
            use ResumeForAgentOutcome as From;
            let error = "no".to_owned();
            let failed = From::Failed {
                display_id,
                held,
                error: error.clone(),
            };
            let pairs = [
                (
                    From::Queued { display_id, held },
                    ResumeEnd::Queued { held },
                ),
                (
                    From::InFlight { display_id, held },
                    ResumeEnd::InFlight { held },
                ),
                (
                    From::Superseded { display_id, held },
                    ResumeEnd::Superseded { held },
                ),
                (failed, ResumeEnd::Failed { held, error }),
            ];
            for (outcome, end) in pairs {
                assert_eq!(outcome_for_tools(outcome), ended(end));
            }
        }
    }

    #[test]
    fn a_tool_is_told_the_words_of_the_refusal_itself() {
        let refused: StepError = Box::new(ToolError::refused("Task not found.".to_owned()));
        assert_eq!(tool_error(refused).to_string(), "Task not found.");
    }
}
