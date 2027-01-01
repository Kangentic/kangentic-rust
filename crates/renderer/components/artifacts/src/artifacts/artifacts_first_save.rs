//! The Artifacts view opens, moves and closes by itself when an agent saves, shows or moves on.
//!
//! No window opens or comes forward for it, and an open waits until the person stops typing.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use kangentic_shared_content::artifacts::design_agent_choice::design_agent_choice;
use kangentic_shared_types::{LocalArtifactsChangedEvent, LocalArtifactsChangedEventShows};
use kangentic_ui_board::browser_page::BrowserPage;
use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_kit::page_timers;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::sessions::ArtifactsVersion;
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::focus_is_in_typing_surface;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use super::artifact_agent_state::select_artifact_agent_session;
use crate::app::ArtifactsApp;

/// The view covers what the person types in, so it waits this long without a key.
const TYPING_PAUSE_MS: f64 = 3000.0;
const TYPING_CHECK_MS: i32 = 250;

/// What has the keyboard in a task's window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypingField {
    Terminal,
    Other,
}

/// What the wait for a pause asks of the page.
pub trait TypingPage {
    /// Milliseconds since the page opened: `performance.now()`.
    fn now(&self) -> f64;
    /// The field or terminal that has the keyboard, when that is in the window of this task.
    fn focused_in(&self, task_id: &str) -> Option<TypingField>;
    /// `setInterval`
    fn every(&self, milliseconds: i32, call: Box<dyn Fn()>) -> Subscription;
    /// Hears each key before any element does.
    fn on_key_down(&self, call: Box<dyn Fn()>) -> Subscription;
}

/// The window's own page.
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserTypingPage;

impl TypingPage for BrowserTypingPage {
    fn now(&self) -> f64 {
        page::now()
    }

    fn focused_in(&self, task_id: &str) -> Option<TypingField> {
        let active = page::focused().filter(|_| focus_is_in_typing_surface(&BrowserPage))?;
        let window = active.closest("[data-detail-task-id]").ok().flatten()?;
        if window.get_attribute("data-detail-task-id").as_deref() != Some(task_id) {
            return None;
        }
        let is_terminal = active.matches(".xterm-helper-textarea").unwrap_or(false);
        Some(if is_terminal {
            TypingField::Terminal
        } else {
            TypingField::Other
        })
    }

    fn every(&self, milliseconds: i32, call: Box<dyn Fn()>) -> Subscription {
        if page::window().is_none() {
            return Subscription::new(|| ());
        }
        let call = Closure::<dyn Fn()>::new(call);
        let timer = page_timers::set_interval(call.as_ref().unchecked_ref(), milliseconds);
        Subscription::new(move || {
            page_timers::clear_interval(timer);
            drop(call);
        })
    }

    fn on_key_down(&self, call: Box<dyn Fn()>) -> Subscription {
        let Some(window) = page::window() else {
            return Subscription::new(|| ());
        };
        let listener = Listener::capture(&window, "keydown", move |_| call());
        Subscription::new(move || drop(listener))
    }
}

/// Each task's wait for a pause in typing. A newer ask takes the place of an older one.
#[derive(Default)]
pub(crate) struct PendingOpens(RefCell<HashMap<String, Wait>>);

/// It ends when it is dropped.
type Wait = [Subscription; 2];

impl PendingOpens {
    fn end(&self, task_id: &str) {
        let ended = self.0.borrow_mut().remove(task_id);
        // Nothing is borrowed while it ends.
        drop(ended);
    }

    fn keep(&self, task_id: &str, wait: Wait) {
        self.0.borrow_mut().insert(task_id.to_owned(), wait);
    }
}

/// Whether the task's view is open with nothing picked and no link on its way.
fn is_on_overview(app: &ArtifactsApp, task_id: &str) -> bool {
    let state = app.sessions.get();
    state.artifacts_open_tasks.contains(task_id)
        && !state.artifacts_selected.contains_key(task_id)
        && !state.artifacts_link.contains_key(task_id)
}

/// The view lets go of a pick its list does not have, so the list comes first. What the person opens meanwhile
/// stays.
fn select_once_listed(app: &ArtifactsApp, task_id: &str, artifact_id: &str, project_id: &str) {
    if !is_on_overview(app, task_id) {
        return;
    }
    let listed = app.local_artifacts.fetch_task(project_id, task_id);
    let (this, task_id, artifact_id) = (app.clone(), task_id.to_owned(), artifact_id.to_owned());
    app.start(async move {
        listed.await;
        if is_on_overview(&this, &task_id) {
            this.sessions
                .set_artifacts_selected(&task_id, Some(&artifact_id));
        }
    });
}

/// What an ask opens.
#[derive(Clone)]
struct Opens {
    task_id: String,
    artifact_id: String,
    project_id: String,
    shows: Option<LocalArtifactsChangedEventShows>,
}

fn open_now(app: &ArtifactsApp, opens: &Opens, field: Option<TypingField>) {
    let Opens {
        task_id,
        artifact_id,
        project_id,
        shows,
    } = opens;
    if let Some(shows) = shows {
        // Before the view is there, so it finds the version when it comes.
        let request = ArtifactsVersion {
            artifact_id: artifact_id.clone(),
            version: shows.version.clone(),
        };
        app.sessions
            .set(|state| state.set_artifacts_show_version(task_id, Some(request)));
    }
    let state = app.sessions.get();
    if state.artifacts_open_tasks.contains(task_id) {
        // A first save moves only a view left on its overview.
        if shows.is_some() {
            app.sessions
                .set_artifacts_selected(task_id, Some(artifact_id));
        } else {
            select_once_listed(app, task_id, artifact_id, project_id);
        }
        return;
    }
    if field == Some(TypingField::Terminal) {
        // The terminal goes from the window to the view's agent bar, and keeps the keyboard there.
        let config = app.configs.get().config.clone();
        let design_agent = design_agent_choice(config.artifacts.as_ref()).agent;
        let session = select_artifact_agent_session(
            &state.sessions,
            project_id,
            task_id,
            design_agent.as_deref(),
        );
        if let Some(session) = session
            && app.last_terminal.session_id().as_ref() == Some(&session.id)
        {
            app.session_window.claim_arrival_focus(&session.id);
        }
    }
    app.sessions
        .open_artifacts(task_id, artifact_id, project_id);
}

/// An agent made a task's first artifact, or asked to show one.
pub fn open_artifacts_for_agent(app: &ArtifactsApp, event: &LocalArtifactsChangedEvent) {
    let Some(artifact_id) = &event.artifact_id else {
        return;
    };
    if event.opens != Some(true) && event.shows.is_none() {
        return;
    }
    let task_id = event.task_id.clone();
    // Its own window hears the same event, and shows it there.
    if app
        .session_window
        .is_task_popped_out(&event.project_id, &task_id)
    {
        return;
    }
    app.pending_opens().end(&task_id);
    let opens = Opens {
        task_id: task_id.clone(),
        artifact_id: artifact_id.clone(),
        project_id: event.project_id.clone(),
        shows: event.shows.clone(),
    };
    // A terminal's keys are noted already. Those of another field count from now on.
    let last_field_key_at = Rc::new(std::cell::Cell::new(app.typing_page.now()));
    let open_once_paused = {
        let (app, last_field_key_at) = (app.clone(), last_field_key_at.clone());
        move || {
            let field = app.typing_page.focused_in(&opens.task_id);
            if let Some(field) = field {
                let now = app.typing_page.now();
                let quiet_for = match field {
                    TypingField::Terminal => app.terminal_typing.ms_since_keydown(now),
                    TypingField::Other => now - last_field_key_at.get(),
                };
                if quiet_for < TYPING_PAUSE_MS {
                    return false;
                }
            }
            open_now(&app, &opens, field);
            true
        }
    };
    if open_once_paused() {
        return;
    }
    let page = app.typing_page.clone();
    let keys = {
        let page = page.clone();
        app.typing_page
            .on_key_down(Box::new(move || last_field_key_at.set(page.now())))
    };
    let checks = {
        let (app, task_id) = (app.clone(), task_id.clone());
        page.every(
            TYPING_CHECK_MS,
            Box::new(move || {
                if open_once_paused() {
                    app.pending_opens().end(&task_id);
                }
            }),
        )
    };
    app.pending_opens().keep(&task_id, [checks, keys]);
}

/// Closes the view at once. An open that still waits goes too, or it would undo this.
fn close_artifacts_for_move(app: &ArtifactsApp, task_id: &str, project_id: &str) {
    app.pending_opens().end(task_id);
    app.sessions.close_artifacts(task_id, project_id);
}

/// `artifacts:changed`, for every window that hears it.
pub fn handle_artifacts_changed(app: &ArtifactsApp, changed: &LocalArtifactsChangedEvent) {
    if changed.closes == Some(true) {
        close_artifacts_for_move(app, &changed.task_id, &changed.project_id);
        return;
    }
    app.local_artifacts.apply_changed(changed);
    open_artifacts_for_agent(app, changed);
}
