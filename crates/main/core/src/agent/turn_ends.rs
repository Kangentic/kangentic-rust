//! What the core does when a task's agent ends its turn: the column's rows, the task's next column, and the messages that
//! waited for the agent. Only where `may_start.rs` lets agents start.
//!
//! The rules are in `kangentic-automations`. Here its parts are made, and hear the session manager.

use std::cell::RefCell;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_automations::held_messages::HeldMessages;
use kangentic_automations::turn_end::{
    AgentMessages, CarriedTurns, MoveParts, MovesFromRows, OwnerTurns, TurnAnchored, TurnEndHost,
    TurnEndParts, TurnEndRunner,
};
use kangentic_automations::workflows::{AppWorkflow, connect_workflows};
use kangentic_automations::{
    AutomationFailureNotices, AutomationRunSummary, OnProgress, StoppedMarks,
};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::SwimlaneRepository;
use kangentic_ipc_handlers::board::AutomationReruns;
use kangentic_ipc_task_handlers::task_move::TaskMover;
use kangentic_ipc_task_lifecycle::agents::plan_exit_target::plan_exit_target_for;
use kangentic_ipc_task_lifecycle::app::Failure;
use kangentic_ipc_task_lifecycle::automations::automation_failures::report_automation_failures;
use kangentic_ipc_task_lifecycle::automations::automation_run_again::AutomationsAgain;
use kangentic_ipc_task_lifecycle::messages::auto_command_outcome::AutoCommandOutcomes;
use kangentic_ipc_task_lifecycle::tasks::task_profile::BoardProfileList;
use kangentic_pty_sessions::events::{self, EventKind, Events, ManagerEvent, Subscription};
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_shared_types::{AutomationRunAgainResult, AutomationTrigger, Task};
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;
use kangentic_workflows::ResumedSession;
use kangentic_workflows::app::{Databases, Projects};
use kangentic_workflows::turn::turn_app::EndedTaskTurn;

use super::spawns::LiveStarts;
use crate::desk::Desk;
use crate::outside::Log;
use crate::pty::live::LiveAgents;
use crate::shared::{AppProjects, MainPage, OnTheDesk, Shared};
use crate::workflows::WorkflowSide;
use kangentic_agent_no_agents::no_agents::NO_SESSION;
use kangentic_pty_session_access::typing::Later;

/// Runs a row again, for the board's messages, which are made before what it needs.
#[derive(Clone, Default)]
pub struct RerunsLater(Later<AutomationsAgain>);

impl AutomationReruns for RerunsLater {
    fn run(
        &self,
        project_id: &str,
        task_id: &str,
        automation_id: &str,
    ) -> LocalBoxFuture<'static, Result<AutomationRunAgainResult, Failure>> {
        match self.0.get() {
            Some(again) => AutomationReruns::run(again, project_id, task_id, automation_id),
            None => Box::pin(async { Err(NO_SESSION.into()) }),
        }
    }
}

/// See the module.
pub struct TurnEndSide {
    pub runner: Rc<TurnEndRunner>,
    /// Moves a task for its rows, and gives a message to the agent of its new column.
    pub moves: Rc<MovesFromRows>,
    /// Tells the owner's turns from those the app started.
    pub owner: Rc<OwnerTurns>,
    /// Runs one row again.
    pub again: AutomationsAgain,
    held: Rc<HeldMessages>,
    messages: Rc<AgentMessages>,
    manager: Rc<SessionManager>,
    heard: Rc<RefCell<Vec<Subscription>>>,
}

impl TurnEndSide {
    pub fn new(
        desk: &Desk,
        shared: &Shared,
        live: &LiveAgents,
        started: &LiveStarts,
        (mover, workflows): (&Rc<TaskMover>, &WorkflowSide),
    ) -> Self {
        let (spawns, messaging) = (&started.spawns, &shared.messaging);
        let moves = MovesFromRows::new(MoveParts {
            databases: Rc::new(shared.projects.clone()),
            stamps: Rc::new(SystemStamps),
            held: Rc::clone(&messaging.held),
            moves: mover.clone(),
            verifiers: Rc::new(spawns.verifiers.clone()),
            workflow: Rc::new(AppWorkflow(Rc::clone(&workflows.workflows))),
        });
        let runner = TurnEndRunner::new(TurnEndParts {
            sessions: live.typing.sessions.clone(),
            moves: Rc::clone(&moves),
            carried: Rc::new(CarriedTurns {
                reader: Rc::clone(&started.reader),
                reports: shared.reports.clone(),
            }),
            typed: Rc::clone(&live.typing.typed),
            abandoned: Rc::clone(&messaging.abandoned),
            stopped: Rc::new(StoppedMarks {
                databases: Rc::new(shared.projects.clone()),
                stamps: Rc::new(SystemStamps),
                tasks: Rc::clone(&shared.agents.stopped),
            }),
            registry: Rc::clone(&spawns.engines.runner.registry),
            engine: Rc::new(spawns.engines.clone()),
            notices: Rc::new(shared.notices.clone()),
            host: Rc::new(AroundTurn {
                projects: shared.projects.clone(),
                profiles: Rc::clone(&spawns.profiles),
                progress: Rc::clone(&spawns.progress),
                failures: Rc::clone(&spawns.failures),
                window: shared.window.clone(),
            }),
            reports: shared.reports.clone(),
            failure_log: Rc::new(Log),
        });
        connect_workflows(&workflows.workflows, &runner);
        workflows.after.turn_ends_are_made(&moves);
        let for_rows = Rc::clone(&moves);
        let again = AutomationsAgain {
            engines: spawns.engines.clone(),
            verifiers: spawns.verifiers.clone(),
            locks: Rc::new(shared.locks.clone()),
            replies: Rc::clone(&spawns.replies),
            messages: Rc::clone(&spawns.messages),
            outcomes: AutoCommandOutcomes {
                repos: shared.repos(),
                window: Rc::new(shared.window.clone()),
                reports: shared.reports.clone(),
            },
            notices: Rc::new(shared.notices.clone()),
            progress: Rc::clone(&spawns.progress),
            reports: shared.reports.clone(),
            move_task: Rc::new(move |asked| {
                let moves = Rc::clone(&for_rows);
                Box::pin(async move { moves.move_task(asked).await })
            }),
        };
        // The core has one of these, so nobody has set it.
        let _ = started.reruns.0.set(again.clone());
        Self {
            again,
            owner: Rc::new(OwnerTurns {
                sessions: Rc::clone(&shared.agents.typing),
                reader: Rc::clone(&started.reader),
                timers: Rc::clone(&desk.timers),
                background: Rc::new(OnTheDesk),
            }),
            runner,
            moves,
            held: Rc::clone(&messaging.held),
            messages: Rc::clone(&messaging.messages),
            manager: Rc::clone(&live.side.manager),
            heard: Rc::default(),
        }
    }

    /// `registerTurnEndAutomations`
    pub fn hear_turns(&self) {
        let heard = turns_heard(self.manager.events(), &self.runner);
        self.heard.borrow_mut().extend(heard);
    }

    /// `registerHeldMessageFlush`, and what a wait for a queued start hears.
    pub fn hear_for_held_messages(&self) {
        let events = self.manager.events();
        let mut heard = self.heard.borrow_mut();
        heard.extend(held_messages_heard(events, &self.held));
        heard.extend(queued_starts_heard(events, &self.messages));
    }

    /// Stops hearing, and keeps the messages that had not reached an agent for the next start.
    pub fn ending(&self) -> impl FnOnce() + use<> {
        let (heard, held) = (Rc::clone(&self.heard), Rc::clone(&self.held));
        move || {
            drop(heard.take());
            held.close();
        }
    }
}

fn ended(turn: &events::TurnEnded) -> EndedTaskTurn {
    EndedTaskTurn {
        session_id: turn.session_id.clone(),
        task_id: turn.task_id.clone(),
        project_id: turn.project_id.clone(),
        agent_session_id: turn.agent_session_id.clone(),
        isolated_swimlane_id: turn.isolated_swimlane_id.clone(),
        turn_started_at: turn.turn_started_at.map(|at| at.get()),
        work_serial: f64::from(turn.work_serial),
        transcript_anchor: turn.transcript_anchor.clone(),
    }
}

fn anchored(turn: &events::TurnAnchor) -> TurnAnchored {
    TurnAnchored {
        session_id: turn.session_id.clone(),
        task_id: turn.task_id.clone(),
        project_id: turn.project_id.clone(),
        anchor: turn.anchor.clone(),
        turn_started_at: turn.turn_started_at.map(|at| at.get()),
    }
}

fn resumed(session: &events::SessionResumed) -> ResumedSession {
    ResumedSession {
        session_id: session.session_id.clone(),
        task_id: session.task_id.clone(),
        project_id: session.project_id.clone(),
        agent_session_id: session.agent_session_id.clone(),
        isolated_swimlane_id: session.isolated_swimlane_id.clone(),
        work_serial: f64::from(session.work_serial),
        resumed_by: session.resumed_by,
    }
}

fn turns_heard(events: &Events, runner: &Rc<TurnEndRunner>) -> Vec<Subscription> {
    let kinds = [
        EventKind::TurnEnded,
        EventKind::TurnEndedHeld,
        EventKind::TurnAnchor,
        EventKind::SessionResumed,
        EventKind::Activity,
        EventKind::Event,
        EventKind::SessionRemoved,
    ];
    let hear = |kind| {
        let runner = Rc::clone(runner);
        events.on(kind, move |event| match event {
            ManagerEvent::TurnEnded(turn) => runner.turn_ended(ended(turn), turn.held_reported),
            ManagerEvent::TurnEndedHeld(turn) => runner.turn_held(ended(turn)),
            ManagerEvent::TurnAnchor(turn) => runner.turn_anchored(anchored(turn)),
            ManagerEvent::SessionResumed(session) => runner.session_resumed(resumed(session)),
            ManagerEvent::Activity {
                session_id,
                activity,
                ..
            } => runner.activity_changed(session_id, *activity),
            ManagerEvent::Event { session_id, event } => runner.event(session_id, event),
            ManagerEvent::SessionRemoved { session_id, .. } => runner.session_removed(session_id),
            _ => {}
        })
    };
    kinds.into_iter().map(hear).collect()
}

fn held_messages_heard(events: &Events, held: &Rc<HeldMessages>) -> Vec<Subscription> {
    let kinds = [
        EventKind::AgentRan,
        EventKind::TurnEnded,
        EventKind::TurnEndedHeld,
        EventKind::SessionChanged,
        EventKind::SessionRemoved,
        EventKind::Exit,
    ];
    let hear = |kind| {
        let held = Rc::clone(held);
        events.on(kind, move |event| match event {
            ManagerEvent::AgentRan { session_id } => held.agent_ran(session_id),
            ManagerEvent::TurnEnded(turn) => held.turn_ended(&ended(turn), false),
            ManagerEvent::TurnEndedHeld(turn) => held.turn_ended(&ended(turn), true),
            ManagerEvent::SessionChanged {
                session_id,
                session,
            } => held.session_changed(session_id, session),
            ManagerEvent::SessionRemoved { session_id, .. }
            | ManagerEvent::Exit { session_id, .. } => {
                held.session_gone(session_id);
            }
            _ => {}
        })
    };
    kinds.into_iter().map(hear).collect()
}

/// `awaitQueuedSessionStart` listens by itself in the original.
fn queued_starts_heard(events: &Events, messages: &Rc<AgentMessages>) -> Vec<Subscription> {
    let kinds = [
        EventKind::SessionChanged,
        EventKind::SessionRemoved,
        EventKind::Exit,
    ];
    let hear = |kind| {
        let messages = Rc::clone(messages);
        events.on(kind, move |event| match event {
            ManagerEvent::SessionChanged {
                session_id,
                session,
            } => {
                messages.session_changed(session_id, session.status);
            }
            ManagerEvent::SessionRemoved { session_id, .. }
            | ManagerEvent::Exit { session_id, .. } => {
                messages.session_gone(session_id);
            }
            _ => {}
        })
    };
    kinds.into_iter().map(hear).collect()
}

/// The small parts of the app around a turn that ended.
struct AroundTurn {
    projects: AppProjects,
    profiles: Rc<dyn BoardProfileList>,
    progress: Rc<SpawnProgress>,
    failures: Rc<AutomationFailureNotices>,
    window: MainPage,
}

impl TurnEndHost for AroundTurn {
    fn project_path(&self, project_id: &str) -> Result<Option<String>, Failure> {
        Ok(Projects::get(&self.projects, project_id)?.map(|project| project.path))
    }

    fn plan_exit_target(
        &self,
        project_id: &str,
        project_path: Option<&str>,
        task: &Task,
        from_swimlane_id: &str,
    ) -> Result<Option<String>, Failure> {
        let connection = Databases::get(&self.projects, project_id)?;
        let columns = SwimlaneRepository::new(&connection, &SystemStamps);
        let target = plan_exit_target_for(
            &*self.profiles,
            task,
            from_swimlane_id,
            &columns,
            project_path,
        )?;
        Ok(target.map(|column| column.id))
    }

    fn on_progress(&self, task_id: &str) -> OnProgress {
        self.progress.callback(task_id)
    }

    fn clear_progress(&self, task_id: &str) {
        self.progress.clear(task_id);
    }

    fn report_failures(
        &self,
        summary: &AutomationRunSummary,
        task: &Task,
        project_id: &str,
        trigger: AutomationTrigger,
    ) {
        report_automation_failures(
            &self.failures,
            Some(&self.window),
            &self.projects.open,
            summary,
            task,
            Some(project_id),
            trigger,
        );
    }
}

#[cfg(test)]
mod tests {
    use kangentic_activity_tracking::{SystemClock, Timers};
    use kangentic_db_repositories::TaskRepository;
    use kangentic_ipc_handlers::board::ProfilesOfBoardFiles;
    use kangentic_run_guard::RunGuard;
    use serde_json::json;
    use tokio::runtime::Handle;
    use tokio::task::LocalSet;

    use super::*;
    use crate::agent::agent_parts::AgentParts;
    use kangentic_agent_no_agents::no_agents::NoAgents;
    use kangentic_window::desktop::PageNumbers;

    /// A task whose plan is approved goes there. Without a column it stays.
    #[tokio::test]
    async fn an_approved_plan_goes_to_the_column_that_the_board_names() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let works = async {
            let timers = Rc::new(Timers::new(Rc::new(SystemClock::default())));
            let desk = Desk::new(&guard, Handle::current(), timers).unwrap();
            let project = desk.first_project().unwrap().unwrap();
            let (task, [planning, testing, to_do]) = {
                let board = desk.databases.project(&project.id).unwrap();
                let names = "UPDATE swimlanes SET plan_exit_target_id =
                    (SELECT id FROM swimlanes WHERE name = 'Testing') WHERE name = 'Planning'";
                assert_eq!(board.execute(names, []).unwrap(), 1);
                let columns = SwimlaneRepository::new(&board, &SystemStamps);
                let columns = columns.list_home().unwrap();
                let ids = ["Planning", "Testing", "To Do"].map(|name| {
                    let column = columns.iter().find(|column| column.name == name);
                    column.unwrap().id.clone()
                });
                let input = json!({ "title": "A plan", "description": "", "swimlane_id": ids[0] });
                let input = serde_json::from_value(input).unwrap();
                let task = TaskRepository::new(&board, &SystemStamps).create(input);
                (task.unwrap(), ids)
            };

            let shared = Shared::new(&desk, PageNumbers::default(), AgentParts::none(NoAgents));
            let around = AroundTurn {
                projects: shared.projects.clone(),
                profiles: Rc::new(ProfilesOfBoardFiles(Rc::new(desk.board_files.clone()))),
                progress: SpawnProgress::new(Rc::clone(&desk.timers), Rc::new(|_, _| {})),
                failures: Rc::new(AutomationFailureNotices::new(Rc::clone(&desk.timers))),
                window: shared.window.clone(),
            };
            let target = |from: &str| {
                let path = Some(project.path.as_str());
                let target = around.plan_exit_target(&project.id, path, &task, from);
                target.unwrap()
            };
            assert_eq!(target(&planning), Some(testing));
            assert_eq!(target(&to_do), None);
        };
        LocalSet::new().run_until(works).await;
    }
}
