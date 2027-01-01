//! `desktop-notifier.ts`: the system's notices that an agent waits, crashed or needs the user for a workflow.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::{Rc, Weak};

use kangentic_i18n::t;
use kangentic_pty_sessions::events::{EventKind, ManagerEvent, Subscription};
use kangentic_shared_domain::activity_engine::requires_user_interaction;
use kangentic_shared_domain::js;
use kangentic_shared_domain::notifications::COMMAND_TERMINAL_NOTIFICATION_TASK_ID;
use kangentic_shared_domain::pty::{PTY_HOST_LOST_EXIT_CODE, PTY_HOST_LOST_NOTICE_WINDOW_MS};
use kangentic_shared_domain::sessions::is_design_agent_session;
use kangentic_shared_types::{
    ActivityReason, ActivityState, NotificationConfig, NotificationEventKey, NotificationInput,
    OrUnknown, PermissionWaitKind,
};
use kangentic_workflows::turn::turn_app::{TaskNotice, TaskNoticeKind};

use super::app_badge::{OfSession, OfTask};
use super::design_agent_hold::DesignAgentHold;
use crate::app::{Failure, Timers, WatchedSessions};

/// The key under which the loss of every terminal at once is noticed.
const HOST_LOST: &str = "pty-host-lost";

/// What the notices say of the app, and where they go.
pub trait NoticeApp {
    fn notification_config(&self) -> NotificationConfig;

    /// The project the main window shows.
    fn active_project_id(&self) -> Option<String>;

    /// Whether the main window has the user's focus.
    fn is_window_focused(&self) -> bool;

    /// Has the window's button ask for attention.
    fn flash_frame(&self);

    fn task_title(&self, project_id: &str, task_id: &str) -> Option<String>;

    /// # Errors
    /// When the list of projects cannot be read.
    fn project_name(&self, project_id: &str) -> Result<Option<String>, Failure>;

    /// The title of the workflow the task belongs to.
    fn workflow_title(&self, project_id: &str, task_id: &str) -> Option<String>;

    /// `showDesktopNotification`
    ///
    /// # Errors
    /// When the system shows none.
    fn show_notification(&self, input: NotificationInput) -> Result<(), Failure>;
}

/// `DesktopNotifierOptions`
#[derive(Clone)]
pub struct DesktopNotifierParts {
    pub sessions: Rc<dyn WatchedSessions>,
    pub app: Rc<dyn NoticeApp>,
    pub timers: Rc<Timers>,
    pub is_workflow_step_task: OfTask,
    pub is_in_own_call: OfSession,
    pub design_agent_hold: Rc<DesignAgentHold>,
}

/// `waitTitle`
#[must_use]
pub fn wait_title(state: ActivityState, reason: Option<&ActivityReason>) -> String {
    if state != ActivityState::Permission {
        return t!("Agent went idle");
    }
    let wait_kind = match reason {
        Some(ActivityReason::Permission { wait_kind, .. }) => {
            wait_kind.as_ref().and_then(OrUnknown::known)
        }
        _ => None,
    };
    match wait_kind {
        Some(PermissionWaitKind::Question) => t!("Agent has a question"),
        Some(PermissionWaitKind::Approval) => t!("Agent needs your approval"),
        None => t!("Agent needs your input"),
    }
}

/// `workflowLabel`: a title that ends on the word "workflow" gets no second one.
#[must_use]
pub fn workflow_label(title: &str) -> String {
    const WORD: &[u8] = b"workflow";
    let title = js::trim(title);
    let bytes = title.as_bytes();
    let start = bytes.len().checked_sub(WORD.len());
    let says_so = start.is_some_and(|start| {
        let is_word_character = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'_';
        bytes[start..].eq_ignore_ascii_case(WORD)
            && !bytes[..start].last().is_some_and(is_word_character)
    });
    if says_so {
        return title.to_owned();
    }
    t!("{workflowTitle} workflow", workflowTitle = title)
}

/// `DesktopNotifier`
pub struct DesktopNotifier {
    this: Weak<Self>,
    parts: DesktopNotifierParts,
    /// When each kind of notice last went out for a session, by its key.
    cooldowns: RefCell<HashMap<String, f64>>,
    last_host_lost_notice_at: Cell<f64>,
    listening: RefCell<Vec<Subscription>>,
    is_started: Cell<bool>,
    is_disposed: Cell<bool>,
}

/// A notice on its way out.
struct Notice<'a> {
    cooldown_key: String,
    event: NotificationEventKey,
    title: String,
    body: String,
    project_id: &'a str,
    task_id: &'a str,
}

impl DesktopNotifier {
    #[must_use]
    pub fn new(parts: DesktopNotifierParts) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            parts,
            cooldowns: RefCell::default(),
            last_host_lost_notice_at: Cell::new(0.0),
            listening: RefCell::default(),
            is_started: Cell::new(false),
            is_disposed: Cell::new(false),
        })
    }

    pub fn start(&self) {
        if self.is_disposed.get() || self.is_started.replace(true) {
            return;
        }
        let events = self.parts.sessions.events();
        let listening = [EventKind::Activity, EventKind::Exit].map(|kind| {
            let notifier = self.this.clone();
            events.on(kind, move |event| {
                if let Some(notifier) = notifier.upgrade() {
                    notifier.hear(event);
                }
            })
        });
        self.listening.replace(listening.into());
    }

    fn hear(&self, event: &ManagerEvent) {
        match event {
            ManagerEvent::Activity {
                session_id,
                activity,
                reason,
            } => {
                if let Err(error) = self.activity(session_id, *activity, reason.as_ref()) {
                    tracing::error!(
                        "[NOTIFICATION] desktop notifier activity handler failed {error}"
                    );
                }
            }
            ManagerEvent::Exit {
                session_id,
                exit_code,
                intentional,
            } => {
                if let Err(error) = self.exit(session_id, *exit_code, *intentional) {
                    tracing::error!("[NOTIFICATION] desktop notifier exit handler failed {error}");
                }
            }
            _ => {}
        }
    }

    /// Holds a notice back while the task's Design agent works. It is sent by `again`.
    fn is_held(
        &self,
        session_id: &str,
        replaces: bool,
        again: impl Fn(&Self) -> Result<(), Failure> + 'static,
    ) -> bool {
        let notifier = self.this.clone();
        let send = move || {
            let sent = notifier.upgrade().map(|notifier| again(&notifier));
            if let Some(Err(error)) = sent {
                tracing::error!("[NOTIFICATION] held idle notice failed {error}");
            }
        };
        self.parts
            .design_agent_hold
            .hold(session_id, Rc::new(send), replaces)
    }

    fn activity(
        &self,
        session_id: &str,
        state: ActivityState,
        reason: Option<&ActivityReason>,
    ) -> Result<(), Failure> {
        let app = &self.parts.app;
        if !requires_user_interaction(Some(state))
            || !app.notification_config().desktop.on_agent_idle
        {
            return Ok(());
        }
        let Some(session) = self.parts.sessions.get(session_id) else {
            return Ok(());
        };
        let of_workflow = session
            .workflow_id
            .iter()
            .flatten()
            .any(|id| !id.is_empty());
        if of_workflow || is_design_agent_session(&session) {
            return Ok(());
        }
        let is_idle = state == ActivityState::Idle;
        if is_idle && (self.parts.is_in_own_call)(session_id) {
            return Ok(());
        }
        if is_idle {
            let (session_id, reason) = (session_id.to_owned(), reason.cloned());
            let held = self.is_held(&session_id.clone(), false, move |notifier| {
                notifier.activity(&session_id, state, reason.as_ref())
            });
            if held {
                return Ok(());
            }
        }
        let (project_id, task_id) = (session.project_id.as_str(), session.task_id.as_str());
        let cooldown_key = format!("idle:{session_id}");
        if !self.should_notify(&cooldown_key, project_id) {
            return Ok(());
        }
        let is_command_terminal = session.transient == Some(true);
        if is_idle
            && !is_command_terminal
            && (self.parts.is_workflow_step_task)(project_id, task_id)
        {
            return Ok(());
        }
        let title = wait_title(state, reason);
        let (body, task_id) = if is_command_terminal {
            let project_name = self.project_name(project_id)?;
            let body = t!(
                "Command Terminal - {projectName}",
                projectName = project_name
            );
            (body, COMMAND_TERMINAL_NOTIFICATION_TASK_ID)
        } else {
            let task_title = app.task_title(project_id, task_id);
            let task_title = task_title.unwrap_or_else(|| t!("A task"));
            let place = self.task_place(project_id, task_id)?;
            let body = t!(
                "{taskTitle} - {place}",
                taskTitle = task_title,
                place = place
            );
            (body, task_id)
        };
        self.notify(Notice {
            cooldown_key,
            event: NotificationEventKey::OnAgentIdle,
            title,
            body,
            project_id,
            task_id,
        })
    }

    fn exit(&self, session_id: &str, exit_code: i64, is_intentional: bool) -> Result<(), Failure> {
        let app = &self.parts.app;
        if is_intentional || exit_code == 0 || !app.notification_config().desktop.on_agent_crash {
            return Ok(());
        }
        let session = self.parts.sessions.get(session_id);
        let Some(session) = session.filter(|session| session.transient != Some(true)) else {
            return Ok(());
        };
        let (project_id, task_id) = (session.project_id.as_str(), session.task_id.as_str());
        if exit_code == i64::from(PTY_HOST_LOST_EXIT_CODE) {
            let now = self.parts.timers.now_ms();
            #[expect(clippy::cast_precision_loss, reason = "five seconds")]
            let is_same_loss =
                now - self.last_host_lost_notice_at.get() < PTY_HOST_LOST_NOTICE_WINDOW_MS as f64;
            if is_same_loss || !self.should_notify(HOST_LOST, project_id) {
                return Ok(());
            }
            self.last_host_lost_notice_at.set(now);
            return self.notify(Notice {
                cooldown_key: HOST_LOST.to_owned(),
                event: NotificationEventKey::OnAgentCrash,
                title: t!("Terminals restarted"),
                body: t!("Running agents are resuming."),
                project_id,
                task_id,
            });
        }
        let cooldown_key = format!("crash:{session_id}");
        if !self.should_notify(&cooldown_key, project_id) {
            return Ok(());
        }
        let label = app.task_title(project_id, task_id);
        let label = label.unwrap_or_else(|| js::first_units(session_id, 8).into());
        self.notify(Notice {
            cooldown_key,
            event: NotificationEventKey::OnAgentCrash,
            title: t!("Session crashed: {label}", label = label),
            body: self.task_place(project_id, task_id)?,
            project_id,
            task_id,
        })
    }

    /// `notifyWorkflowTask`
    ///
    /// # Errors
    /// When the list of projects cannot be read, or the system shows no notice.
    pub fn notify_workflow_task(&self, notice: &TaskNotice) -> Result<(), Failure> {
        if self.is_disposed.get() {
            return Ok(());
        }
        let app = &self.parts.app;
        let desktop = app.notification_config().desktop;
        let (project_id, task_id) = (notice.project_id.as_str(), notice.task_id.as_str());
        let title = app.task_title(project_id, task_id);
        let title = title.unwrap_or_else(|| t!("A task"));
        let place = self.task_place(project_id, task_id)?;
        let reason = notice.reason.as_str();
        if notice.kind == TaskNoticeKind::Stalled {
            if !desktop.on_workflow_stalled {
                return Ok(());
            }
            return self.notify(Notice {
                cooldown_key: format!("stalled:{task_id}"),
                event: NotificationEventKey::OnWorkflowStalled,
                title,
                body: t!("{place}. Stalled: {reason}", place = place, reason = reason),
                project_id,
                task_id,
            });
        }
        if !desktop.on_agent_idle {
            return Ok(());
        }
        let session_id = notice.session_id.as_deref().filter(|id| !id.is_empty());
        if let Some(session_id) = session_id {
            let again = notice.clone();
            if self.is_held(session_id, true, move |notifier| {
                notifier.notify_workflow_task(&again)
            }) {
                return Ok(());
            }
        }
        let cooldown_key = format!("idle:{}", notice.session_id.as_deref().unwrap_or(task_id));
        if !self.should_notify(&cooldown_key, project_id) {
            return Ok(());
        }
        self.notify(Notice {
            cooldown_key,
            event: NotificationEventKey::OnAgentIdle,
            title,
            body: t!(
                "{place}. Waiting on you: {reason}",
                place = place,
                reason = reason
            ),
            project_id,
            task_id,
        })
    }

    fn project_name(&self, project_id: &str) -> Result<String, Failure> {
        let name = self.parts.app.project_name(project_id)?;
        Ok(name.unwrap_or_else(|| t!("A project")))
    }

    fn task_place(&self, project_id: &str, task_id: &str) -> Result<String, Failure> {
        let project_name = self.project_name(project_id)?;
        let workflow_title = self.parts.app.workflow_title(project_id, task_id);
        let Some(workflow_title) = workflow_title.filter(|title| !title.is_empty()) else {
            return Ok(project_name);
        };
        Ok(t!(
            "{projectName}: {workflowName}",
            projectName = project_name,
            workflowName = workflow_label(&workflow_title)
        ))
    }

    fn should_notify(&self, cooldown_key: &str, project_id: &str) -> bool {
        let app = &self.parts.app;
        let cooldown = app.notification_config().cooldown_seconds.get() * 1000.0;
        let last = self.cooldowns.borrow().get(cooldown_key).copied();
        if self.parts.timers.now_ms() - last.unwrap_or(0.0) < cooldown {
            return false;
        }
        let is_focused = app.is_window_focused();
        !(is_focused && app.active_project_id().as_deref() == Some(project_id))
    }

    fn notify(&self, notice: Notice<'_>) -> Result<(), Failure> {
        if self.is_disposed.get() {
            return Ok(());
        }
        let now = self.parts.timers.now_ms();
        self.cooldowns.borrow_mut().insert(notice.cooldown_key, now);
        self.parts.app.show_notification(NotificationInput {
            title: notice.title,
            body: notice.body,
            project_id: notice.project_id.to_owned(),
            task_id: notice.task_id.to_owned(),
            event: Some(notice.event.into()),
        })?;
        self.parts.app.flash_frame();
        Ok(())
    }

    pub fn dispose(&self) {
        if self.is_disposed.replace(true) {
            return;
        }
        drop(self.listening.take());
        self.parts.design_agent_hold.dispose();
        self.cooldowns.borrow_mut().clear();
    }
}

impl fmt::Debug for DesktopNotifier {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DesktopNotifier")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for DesktopNotifierParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DesktopNotifierParts")
            .finish_non_exhaustive()
    }
}
