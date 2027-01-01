//! What the notifications ask of the app, and what they are told.

use std::any::Any;
use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures_util::FutureExt;
use kangentic_analytics::outside::BoxError;
use kangentic_automations::app::Failure;
use kangentic_ipc_handlers::app::WatchedSessions;
use kangentic_ipc_handlers::notifications::design_agent_hold::DesignAgentHold;
use kangentic_ipc_session_handlers::app_thread::{AppThread, app_thread};
use kangentic_mobile_bridge_relay::push::notifier::{
    AutomationNotice, EndedTurn, PushActivitySnapshot, PushNotifier, PushNotifierParts,
    PushTaskContext, PushTaskPlacement, PushWorld, SendNotice, WorkflowCompleteNotice,
    WorkflowTaskNotice, collect_connected_device_ids,
};
use kangentic_mobile_bridge_relay::push::registration_store::Registrations;
use kangentic_mobile_bridge_relay::push::spawn_stall::SpawnStallWatcher;
use kangentic_mobile_bridge_relay::report::{BridgeReport, BridgeReports};
use kangentic_protocol::crypto::push::PushSessionKind;
use kangentic_pty_sessions::events::{EventKind, ManagerEvent, Subscription};
use kangentic_shared_domain::command_terminal::command_terminal_display_name;
use kangentic_shared_domain::sessions::{
    is_command_terminal_session, is_design_agent_session, is_shell_pane_session,
    is_workflow_agent_session,
};
use kangentic_shared_types::Session;
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;

use super::MobileBridge;
use crate::app::{PhoneApp, PhoneBoards};
use crate::board_event_bus::BoardSubscription;

const PLACEMENT_STAGE: &str = "push_resolve";
const STALLED_START_STAGE: &str = "stalled_start";

/// In the order the original adds its listeners.
const NOTIFIER_EVENTS: [EventKind; 5] = [
    EventKind::Activity,
    EventKind::Exit,
    EventKind::PlanExit,
    EventKind::TurnEnded,
    EventKind::SessionChanged,
];

/// `findTaskOwner`: the project a task is in. A project that cannot be read is passed over.
///
/// # Errors
/// When the list of projects cannot be read.
pub(super) fn find_task(
    boards: &dyn PhoneBoards,
    task_id: &str,
) -> Result<Option<PushTaskContext>, Failure> {
    let projects = boards.projects().list()?;
    let found = projects.into_iter().find_map(|project| {
        let task = boards.task(&project.id, task_id).ok().flatten()?;
        Some(PushTaskContext {
            project_id: project.id,
            task_id: task_id.to_owned(),
            task_title: task.title,
            session_kind: None,
            swimlane_id: Some(task.swimlane_id),
        })
    });
    Ok(found)
}

/// A workflow's task that needs the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingWorkflowTask {
    pub project_id: String,
    pub task_id: String,
    pub detail: String,
    /// The session that waits. Its notice is held while the task's Design agent works.
    pub waiting_session_id: Option<String>,
}

/// A Notify me automation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationRequest {
    pub project_id: String,
    pub task_id: String,
    pub title: String,
    pub body: String,
}

pub(super) struct Notifications {
    notifier: PushNotifier,
    stalls: Rc<SpawnStallWatcher>,
    hold: Rc<DesignAgentHold>,
    listening: Cell<Option<Listening>>,
}

/// Each ends when it is dropped.
struct Listening {
    _sessions: Vec<Subscription>,
    _boards: BoardSubscription,
    _starts: Box<dyn Any>,
}

impl Notifications {
    pub(super) fn dispose(&self) {
        drop(self.listening.take());
        self.notifier.dispose();
        self.hold.dispose();
        self.stalls.dispose();
    }
}

fn tell_notifier(notifier: &PushNotifier, event: &ManagerEvent) {
    match event {
        ManagerEvent::Activity {
            session_id,
            activity,
            ..
        } => notifier.session_activity(session_id, *activity),
        ManagerEvent::Exit {
            session_id,
            exit_code,
            intentional,
        } => notifier.session_exit(session_id, *exit_code, *intentional),
        ManagerEvent::PlanExit { session_id } => notifier.plan_exit(session_id),
        ManagerEvent::TurnEnded(turn) => notifier.turn_ended(&EndedTurn {
            project_id: turn.project_id.clone(),
            task_id: turn.task_id.clone(),
            #[expect(clippy::cast_possible_truncation, reason = "a date in milliseconds")]
            turn_started_at: turn.turn_started_at.map(|at| at.get() as i64),
        }),
        ManagerEvent::SessionChanged {
            session_id,
            session,
        } => notifier.session_changed(session_id, session),
        _ => {}
    }
}

impl MobileBridge {
    pub(super) fn start_notifications(
        self: &Rc<Self>,
        app: &PhoneApp,
        watched_sessions: Rc<dyn WatchedSessions>,
        spawn_progress: &SpawnProgress,
    ) -> Notifications {
        let hold = DesignAgentHold::new(watched_sessions, Rc::clone(&app.background));
        let placement_reported = Arc::new(AtomicBool::new(false));
        let registrations: Arc<dyn Registrations> = Arc::clone(&self.parts.registrations) as _;
        let (bridge, asked) = app_thread();
        app.background.spawn(asked.serve(self).boxed_local());
        let notifier = PushNotifier::new(PushNotifierParts {
            world: Arc::new(AskedBridge {
                bridge,
                placement_reported: Arc::clone(&placement_reported),
            }),
            registrations,
            wake_channel: Arc::clone(&self.parts.wake_channel),
            reports: Arc::new(PushReports {
                reports: Arc::clone(&self.parts.reports),
                placement_reported,
            }),
            random: Arc::clone(&self.parts.random),
            clock: Arc::clone(&self.parts.clock),
            runtime: self.parts.runtime.clone(),
        });

        let events = app.sessions.events();
        let sessions = NOTIFIER_EVENTS.map(|kind| {
            let notifier = notifier.clone();
            events.on(kind, move |event| tell_notifier(&notifier, event))
        });
        let of_boards = notifier.clone();
        let boards = app
            .board_events
            .subscribe(move |event| of_boards.board_changed(event));

        let stalled = notifier.clone();
        let on_stall = Box::new(move |task_id: &str| stalled.notify_task_stalled(task_id));
        let stalls = Rc::new(SpawnStallWatcher::new(self.parts.runtime.clone(), on_stall));
        let watcher = Rc::clone(&stalls);
        let starts = spawn_progress.on_transition(Rc::new(move |task_id, is_preparing| {
            watcher.transition(task_id, is_preparing);
        }));
        Notifications {
            notifier,
            stalls,
            hold,
            listening: Cell::new(Some(Listening {
                _sessions: sessions.into(),
                _boards: boards,
                _starts: starts,
            })),
        }
    }

    /// `notifyWorkflowComplete`
    pub fn notify_workflow_complete(&self, notice: WorkflowCompleteNotice) {
        if let Some(attached) = self.live() {
            attached
                .notifications
                .notifier
                .notify_workflow_complete(notice);
        }
    }

    /// `notifyWorkflowTask`
    pub fn notify_workflow_task(&self, waiting: WaitingWorkflowTask) {
        let Some(attached) = self.live() else { return };
        let WaitingWorkflowTask {
            project_id,
            task_id,
            detail,
            waiting_session_id,
        } = waiting;
        if let Some(session_id) = waiting_session_id.filter(|id| !id.is_empty()) {
            let this = self.this.clone();
            let later = WaitingWorkflowTask {
                project_id: project_id.clone(),
                task_id: task_id.clone(),
                detail: detail.clone(),
                waiting_session_id: None,
            };
            let send = Rc::new(move || {
                if let Some(bridge) = this.upgrade() {
                    bridge.notify_workflow_task(later.clone());
                }
            });
            if attached.notifications.hold.hold(&session_id, send, false) {
                return;
            }
        }
        let task = task_for_push(&attached.app, project_id, task_id);
        let notice = WorkflowTaskNotice { task, detail };
        attached.notifications.notifier.notify_workflow_task(notice);
    }

    /// `notifyAutomation`
    pub fn notify_automation(&self, request: AutomationRequest) {
        let Some(attached) = self.live().filter(|_| self.config.borrow().enabled) else {
            return;
        };
        let AutomationRequest {
            project_id,
            task_id,
            title,
            body,
        } = request;
        let task = task_for_push(&attached.app, project_id, task_id);
        let notice = AutomationNotice {
            project_id: task.project_id,
            task_id: task.task_id,
            task_title: task.task_title,
            title,
            body,
        };
        attached.notifications.notifier.notify_automation(notice);
    }

    /// The app, until the link ends.
    fn live(&self) -> Option<Rc<super::Attached>> {
        self.attached().filter(|_| !self.is_disposed.get())
    }

    fn task_context(&self, session_id: &str) -> Option<PushTaskContext> {
        let attached = self.attached()?;
        let app = &attached.app;
        let session = app.sessions.session(session_id)?;
        if session.project_id.is_empty() || session.task_id.is_empty() {
            return None;
        }
        let is_hidden = is_workflow_agent_session(&session)
            || is_shell_pane_session(&session)
            || is_design_agent_session(&session);
        if is_hidden {
            return None;
        }
        if is_command_terminal_session(&session) {
            return Some(PushTaskContext {
                task_title: terminal_name(&session),
                session_kind: Some(PushSessionKind::CommandTerminal),
                swimlane_id: None,
                project_id: session.project_id,
                task_id: session.task_id,
            });
        }
        Some(task_for_push(app, session.project_id, session.task_id))
    }
}

fn terminal_name(session: &Session) -> String {
    let label = session
        .command_terminal_label
        .as_ref()
        .and_then(Option::as_deref);
    let slot = session
        .command_terminal_slot
        .as_ref()
        .and_then(Option::as_deref);
    command_terminal_display_name(label, slot, kangentic_i18n::language())
}

/// `readTaskForPush`: with an empty title when the task cannot be read. The notification still goes out.
fn task_for_push(app: &PhoneApp, project_id: String, task_id: String) -> PushTaskContext {
    let task = app.boards.task(&project_id, &task_id).ok().flatten();
    let (task_title, swimlane_id) = task.map_or_else(Default::default, |task| {
        let column = task.swimlane_id;
        (task.title, Some(column))
    });
    PushTaskContext {
        project_id,
        task_id,
        task_title,
        session_kind: None,
        swimlane_id,
    }
}

/// Asks the link from the thread the notifications happen to be on.
struct AskedBridge {
    bridge: AppThread<MobileBridge>,
    placement_reported: Arc<AtomicBool>,
}

/// A task that could not be read is reported on the thread of the app, where its error still has its class. Only
/// its text gets to the notifier, whose own report of it is left out.
struct PushReports {
    reports: Arc<dyn BridgeReports>,
    placement_reported: Arc<AtomicBool>,
}

impl BridgeReports for PushReports {
    fn report(&self, report: BridgeReport) {
        let is_placement = report
            .tags
            .iter()
            .any(|(_, stage)| stage == PLACEMENT_STAGE);
        if is_placement && self.placement_reported.swap(false, Ordering::SeqCst) {
            return;
        }
        self.reports.report(report);
    }
}

impl PushWorld for AskedBridge {
    fn is_bridge_enabled(&self) -> bool {
        self.bridge
            .ask(|bridge| bridge.config.borrow().enabled)
            .unwrap_or(false)
    }

    fn connected_device_ids(&self) -> HashSet<String> {
        let connected = self.bridge.ask(|bridge| {
            let sessions = bridge.sessions.borrow();
            let states = sessions
                .iter()
                .map(|(device_id, session)| (device_id.as_str(), session.connection_state()));
            collect_connected_device_ids(states)
        });
        connected.unwrap_or_default()
    }

    fn task_context(&self, session_id: &str) -> Option<PushTaskContext> {
        let session_id = session_id.to_owned();
        self.bridge
            .ask(move |bridge| bridge.task_context(&session_id))?
    }

    fn task_context_by_task_id(&self, task_id: &str) -> Option<PushTaskContext> {
        let task_id = task_id.to_owned();
        self.bridge.ask(move |bridge| {
            let attached = bridge.attached()?;
            find_task(&*attached.app.boards, &task_id).unwrap_or_else(|error| {
                // The original throws here, out of a timer, and the app reports that.
                (attached.app.reports).failed(&*error, &[("stage", STALLED_START_STAGE)]);
                None
            })
        })?
    }

    fn read_task_placement(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<Option<PushTaskPlacement>, BoxError> {
        let (project_id, task_id) = (project_id.to_owned(), task_id.to_owned());
        let reported = Arc::clone(&self.placement_reported);
        let placement = self.bridge.ask(move |bridge| {
            let Some(attached) = bridge.attached() else {
                return Ok(None);
            };
            let boards = &attached.app.boards;
            let read = || {
                let Some(task) = boards.task(&project_id, &task_id)? else {
                    return Ok(None);
                };
                Ok(Some(PushTaskPlacement {
                    last_move_origin: boards.last_move_origin(
                        &project_id,
                        &task_id,
                        &task.swimlane_id,
                    )?,
                    swimlane_id: task.swimlane_id,
                    archived: task.archived_at.is_some(),
                }))
            };
            read().map_err(|error: Failure| {
                (attached.app.reports).failed(&*error, &[("stage", PLACEMENT_STAGE)]);
                reported.store(true, Ordering::SeqCst);
                error.to_string()
            })
        });
        Ok(placement.unwrap_or(Ok(None))?)
    }

    fn device_static_public_key(&self, device_id: &str) -> Option<Vec<u8>> {
        let device_id = device_id.to_owned();
        self.bridge.ask(move |bridge| {
            let roster = bridge.parts.roster.load(&bridge.identity()?);
            let paired = roster.find(&device_id)?;
            Some(paired.device().static_public_key.to_vec())
        })?
    }

    fn activity_snapshot(&self, session_id: &str) -> Option<PushActivitySnapshot> {
        let session_id = session_id.to_owned();
        self.bridge.ask(move |bridge| {
            bridge
                .attached()?
                .app
                .sessions
                .activity_snapshot(&session_id)
        })?
    }

    fn is_workflow_step_session(&self, session_id: &str) -> bool {
        let session_id = session_id.to_owned();
        let answer = self.bridge.ask(move |bridge| {
            let attached = bridge.attached()?;
            let session = attached.app.sessions.session(&session_id)?;
            let workflows = &attached.app.workflows;
            Some(workflows.is_running_step_task(&session.project_id, &session.task_id))
        });
        answer.flatten().unwrap_or(false)
    }

    fn hold_for_design_agent(&self, session_id: &str, send_notice: SendNotice) -> bool {
        let session_id = session_id.to_owned();
        let answer = self.bridge.ask(move |bridge| {
            let attached = bridge.attached()?;
            let once = Cell::new(Some(send_notice));
            let send = Rc::new(move || {
                if let Some(send_notice) = once.take() {
                    send_notice();
                }
            });
            Some(attached.notifications.hold.hold(&session_id, send, false))
        });
        answer.flatten().unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use kangentic_mobile_bridge_relay::report::{BridgeReport, BridgeReports, Failure};
    use serde_json::json;

    use super::{PLACEMENT_STAGE, PushReports};
    use crate::testing::Log;

    /// The app already reported the task it could not read, with the error's own class.
    #[test]
    fn the_notifiers_report_of_a_placement_that_the_app_reported_is_left_out_once() {
        let log = Arc::new(Log::default());
        let reported = Arc::new(AtomicBool::new(false));
        let reports = PushReports {
            reports: log.clone(),
            placement_reported: Arc::clone(&reported),
        };
        let say = |stage: &str| {
            reports.report(BridgeReport::at(stage, Failure::named("Error", "gone")));
        };
        reported.store(true, Ordering::SeqCst);
        say("push_send");
        say(PLACEMENT_STAGE);
        say(PLACEMENT_STAGE);
        let told = |stage: &str| json!({ "at": 0, "report": "Error", "tags": { "stage": stage } });
        assert_eq!(log.entries(), [told("push_send"), told(PLACEMENT_STAGE)]);
    }
}
