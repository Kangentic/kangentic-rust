//! The panels of a task window: those beside its terminal, and the Artifacts view over it. One is open at a time.
//!
//! In the original this is part of `TaskDetailWindow`: the `handleToggle...` functions, `finishArtifactsMotion`, and
//! the states they change. The session store holds the panels that outlive the window, and [`TaskPanels`] the rest.
//!
//! `TaskDetailWindow` calls [`TaskPanels::watch_artifacts_motion`] and [`TaskPanels::take_terminal_focus`] after each
//! draw, and asks for a resize of its terminals when the workflow panel opens or closes.

use std::cell::Cell;
use std::rc::{Rc, Weak};

use kangentic_shared_types::ShellPaneOwner;
use kangentic_ui_artifacts::artifacts::view::artifacts_view::ArtifactsViewMotion;
use kangentic_ui_stores_board::sessions::select_shell_pane_open;
use kangentic_ui_stores_board::{SessionState, Sessions, Store, Subscription, state};
use kangentic_ui_utils_text::page::{TimerId, Timers};
use serde::Serializer;

use crate::dnd::gesture_page::{GesturePage, change_layout};

/// A slide ends by itself after this long, for when the browser never says that it ended.
const ARTIFACTS_MOTION_FALLBACK_MS: f64 = 400.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskPanel {
    Browser,
    Changes,
    Description,
    Shell,
    Artifacts,
    Workflow,
}

/// In the order in which the original closes them for another one.
const PANELS: [TaskPanel; 6] = [
    TaskPanel::Browser,
    TaskPanel::Changes,
    TaskPanel::Description,
    TaskPanel::Shell,
    TaskPanel::Artifacts,
    TaskPanel::Workflow,
];

state! {
    /// What the window alone knows of its panels.
    OwnPanels, OwnPanelsField {
        description_open: bool = DescriptionOpen "descriptionPeekOpen",
        workflow_open: bool = WorkflowOpen "workflowPanelOpen",
        /// The edit form, or the body of a To Do task, stays in front of an open Artifacts view.
        form_over_artifacts: bool = FormOverArtifacts "formOverArtifacts",
        /// The slide that the user asked for.
        #[serde(serialize_with = "motion_name")]
        artifacts_motion: Option<ArtifactsViewMotion> = ArtifactsMotion "artifactsMotion",
    }
}

/// The name that the original has for a slide.
fn motion_name<S: Serializer>(
    motion: &Option<ArtifactsViewMotion>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match motion {
        Some(ArtifactsViewMotion::Enter) => serializer.serialize_some("enter"),
        Some(ArtifactsViewMotion::Exit) => serializer.serialize_some("exit"),
        None => serializer.serialize_none(),
    }
}

/// What the window is like when one of its panels is asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowNow {
    /// The project of the task, which can be another one than the open project. With none there is no shell and no
    /// Artifacts view.
    pub project_id: Option<String>,
    pub is_editing: bool,
    pub is_in_todo: bool,
    pub is_focused: bool,
    /// `useDrawerMayHoldTaskSession`: the terminal of the task's agent can be in the Artifacts view.
    pub drawer_may_hold_session: bool,
}

impl WindowNow {
    fn form_covers_artifacts(&self, own: &OwnPanels) -> bool {
        own.form_over_artifacts && (self.is_editing || self.is_in_todo)
    }
}

/// What the wait for the end of a slide depends on. Another value starts it again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Slide {
    motion: ArtifactsViewMotion,
    is_open: bool,
    is_shown: bool,
    is_focused: bool,
    drawer_may_hold_session: bool,
}

struct Inner {
    task_id: String,
    window_id: String,
    sessions: Sessions,
    page: Rc<dyn GesturePage>,
    timers: Rc<dyn Timers>,
    own: Store<OwnPanels>,
    focuses_terminal: Cell<bool>,
    slide: Cell<Option<(Slide, TimerId)>>,
    hears: Cell<Option<Subscription>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some((_, timer)) = self.slide.take() {
            self.timers.clear_timeout(timer);
        }
    }
}

/// The panels of one task window. A clone is the same ones.
#[derive(Clone)]
pub struct TaskPanels(Rc<Inner>);

impl TaskPanels {
    /// For a window that opens.
    #[must_use]
    pub fn new(
        task_id: &str,
        window_id: &str,
        is_in_todo: bool,
        sessions: Sessions,
        page: Rc<dyn GesturePage>,
        timers: Rc<dyn Timers>,
    ) -> Self {
        let state = sessions.get();
        let request = state.artifacts_view_request.as_ref();
        let is_view_asked_for = request.is_some_and(|request| request.task_id == task_id);
        let was_open = Cell::new(state.artifacts_open_tasks.contains(task_id));
        let panels = Self(Rc::new(Inner {
            task_id: task_id.to_owned(),
            window_id: window_id.to_owned(),
            page,
            timers,
            own: Store::new(OwnPanels {
                form_over_artifacts: is_in_todo && !is_view_asked_for,
                ..OwnPanels::default()
            }),
            focuses_terminal: Cell::new(false),
            slide: Cell::new(None),
            hears: Cell::new(None),
            sessions,
        }));
        // The view also opens by itself, on the first artifact an agent saves.
        let known: Weak<Inner> = Rc::downgrade(&panels.0);
        let hears = panels.0.sessions.store().subscribe(move |state, _| {
            let Some(panels) = known.upgrade() else {
                return;
            };
            let is_open = state.artifacts_open_tasks.contains(&panels.task_id);
            if is_open && !was_open.replace(is_open) {
                panels.own.set(|own| {
                    own.description_open = false;
                    own.workflow_open = false;
                });
            }
            was_open.set(is_open);
        });
        panels.0.hears.set(Some(hears));
        panels
    }

    #[must_use]
    pub fn own(&self) -> &Store<OwnPanels> {
        &self.0.own
    }

    fn state(&self) -> Rc<SessionState> {
        self.0.sessions.get()
    }

    #[must_use]
    pub fn is_open(&self, panel: TaskPanel, now: &WindowNow) -> bool {
        let (state, task_id) = (self.state(), &self.0.task_id);
        match panel {
            TaskPanel::Browser => state.browser_open_tasks.contains(task_id),
            TaskPanel::Changes => state.changes_open_tasks.contains(task_id),
            TaskPanel::Description => self.0.own.get().description_open,
            TaskPanel::Shell => {
                select_shell_pane_open(&state, now.project_id.as_deref(), &self.shell_owner())
            }
            TaskPanel::Artifacts => state.artifacts_open_tasks.contains(task_id),
            TaskPanel::Workflow => self.0.own.get().workflow_open,
        }
    }

    /// Whether the Artifacts view shows: it is open, the task has a project, and nothing is in front of it.
    #[must_use]
    pub fn shows_artifacts(&self, now: &WindowNow) -> bool {
        self.is_open(TaskPanel::Artifacts, now)
            && !now.form_covers_artifacts(&self.0.own.get())
            && now.project_id.is_some()
    }

    fn shell_owner(&self) -> ShellPaneOwner {
        ShellPaneOwner::Task {
            task_id: self.0.task_id.clone(),
        }
    }

    fn change_layout(&self, change: impl FnOnce(&Self) + 'static) {
        let frame = format!("window-frame-{}", self.0.window_id);
        let panels = self.clone();
        change_layout(self.0.page.by_test_id(&frame).as_ref(), move || {
            change(&panels)
        });
    }

    /// Opens a panel in place of the others, or closes it.
    pub fn toggle(&self, panel: TaskPanel, now: &WindowNow) {
        if panel == TaskPanel::Artifacts {
            self.toggle_artifacts(now);
            return;
        }
        let now = now.clone();
        self.change_layout(move |panels| {
            let opens = !panels.is_open(panel, &now);
            if panel == TaskPanel::Shell && opens && now.project_id.is_none() {
                return;
            }
            if opens {
                panels.close_all_but(panel, &now);
            }
            panels.set_open(panel, opens, &now);
        });
    }

    fn close_all_but(&self, stays: TaskPanel, now: &WindowNow) {
        for panel in PANELS {
            if panel != stays && self.is_open(panel, now) {
                self.set_open(panel, false, now);
            }
        }
    }

    /// Opens a panel that is closed, or closes one that is open.
    fn set_open(&self, panel: TaskPanel, open: bool, now: &WindowNow) {
        let (sessions, task_id) = (&self.0.sessions, &self.0.task_id);
        match panel {
            // Closing it here keeps its page alive for the agent.
            TaskPanel::Browser => sessions.toggle_browser_open(task_id),
            TaskPanel::Changes => sessions.toggle_changes_open(task_id),
            TaskPanel::Artifacts => sessions.toggle_artifacts_open(task_id),
            // The store starts the shell and tells of a failure. Nobody waits for it.
            TaskPanel::Shell if open => {
                if let Some(project_id) = &now.project_id {
                    drop(sessions.show_shell(project_id, &self.shell_owner()));
                }
            }
            TaskPanel::Shell => {
                sessions.set(|state| state.set_shell_open(task_id, false));
            }
            TaskPanel::Description => {
                self.0.own.set(|own| own.description_open = open);
            }
            TaskPanel::Workflow => {
                self.0.own.set(|own| own.workflow_open = open);
            }
        }
    }

    /// Closes the workflow panel, which its own button does.
    pub fn close_workflow(&self) {
        self.0.own.set(|own| own.workflow_open = false);
    }

    fn move_artifacts(&self, motion: Option<ArtifactsViewMotion>) {
        self.0.own.set(|own| own.artifacts_motion = motion);
    }

    fn toggle_artifacts(&self, now: &WindowNow) {
        if self.0.own.get().artifacts_motion == Some(ArtifactsViewMotion::Exit) {
            // It was sliding away, and stays.
            self.move_artifacts(None);
            return;
        }
        if self.shows_artifacts(now) {
            self.move_artifacts(Some(ArtifactsViewMotion::Exit));
            return;
        }
        let now = now.clone();
        self.change_layout(move |panels| {
            let is_open = panels.is_open(TaskPanel::Artifacts, &now);
            if now.form_covers_artifacts(&panels.0.own.get()) {
                panels.show_artifacts_over_form();
                if is_open {
                    panels.move_artifacts(Some(ArtifactsViewMotion::Enter));
                    return;
                }
            }
            if !is_open {
                panels.close_all_but(TaskPanel::Artifacts, &now);
                panels.move_artifacts(Some(ArtifactsViewMotion::Enter));
            }
            panels.set_open(TaskPanel::Artifacts, !is_open, &now);
        });
    }

    /// The slide of the Artifacts view ended. One that slid away closes now.
    pub fn finish_artifacts_motion(&self, now: &WindowNow) {
        let motion = self.0.own.get().artifacts_motion;
        if motion == Some(ArtifactsViewMotion::Exit) && self.is_open(TaskPanel::Artifacts, now) {
            let focuses =
                self.shows_artifacts(now) && now.is_focused && !now.drawer_may_hold_session;
            self.0.focuses_terminal.set(focuses);
            self.change_layout(|panels| panels.0.sessions.toggle_artifacts_open(&panels.0.task_id));
        }
        self.move_artifacts(None);
    }

    /// Waits for the end of a slide, and ends it when nothing else does. Call it after each draw.
    pub fn watch_artifacts_motion(&self, now: &WindowNow) {
        let slide = self.0.own.get().artifacts_motion.map(|motion| Slide {
            motion,
            is_open: self.is_open(TaskPanel::Artifacts, now),
            is_shown: self.shows_artifacts(now),
            is_focused: now.is_focused,
            drawer_may_hold_session: now.drawer_may_hold_session,
        });
        let before = self.0.slide.get();
        if before.map(|(slide, _)| slide) == slide {
            return;
        }
        if let Some((_, timer)) = before {
            self.0.timers.clear_timeout(timer);
        }
        let waits = slide.map(|slide| {
            let (known, now) = (Rc::downgrade(&self.0), now.clone());
            let end = move || {
                if let Some(panels) = known.upgrade() {
                    Self(panels).finish_artifacts_motion(&now);
                }
            };
            let timer = self
                .0
                .timers
                .set_timeout(ARTIFACTS_MOTION_FALLBACK_MS, Box::new(end));
            (slide, timer)
        });
        self.0.slide.set(waits);
    }

    /// Whether the terminal takes the keyboard, asked each time the Artifacts view is gone. It says yes once after
    /// the user closed the view.
    #[must_use]
    pub fn take_terminal_focus(&self, now: &WindowNow) -> bool {
        !self.shows_artifacts(now) && self.0.focuses_terminal.take()
    }

    /// The edit form came up, or was asked for while it was up already.
    pub fn show_form_over_artifacts(&self) {
        self.0.own.set(|own| own.form_over_artifacts = true);
    }

    /// The user asked for the Artifacts view.
    pub fn show_artifacts_over_form(&self) {
        self.0.own.set(|own| own.form_over_artifacts = false);
    }
}
