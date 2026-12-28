//! When a closed task window stays alive out of sight, and when that ends.
//!
//! The page in a Browser pane dies with its element. So a window whose agent works in such a page is hidden when
//! the person closes it, and comes back as it was. An agent that opens a pane for a task with no window gets one
//! that starts out hidden.

use std::cell::RefCell;
use std::rc::Rc;

use kangentic_shared_domain::browser::is_command_terminal_browser_owner;
use kangentic_shared_types::{SessionStatus, SwimlaneRole, Task};
use kangentic_ui_hooks::reactive::use_effect_with;
use kangentic_ui_stores_board::sessions::SessionField;
use kangentic_ui_stores_board::{BoardState, SessionState, Subscription};

use crate::app::WindowsApp;
use crate::store::monitor_anchor::monitor_detail_anchor;
use crate::store::types::{ManagedWindow, WindowContentKind};
use crate::store::window_store::{OpenWindow, WindowManagers, WindowStoreField};

/// Whether the task is in a column that finishes tasks.
pub(crate) fn is_in_done_lane(board: &BoardState, task: &Task) -> bool {
    let lane = board
        .swimlanes
        .iter()
        .find(|lane| lane.id == task.swimlane_id);
    lane.is_some_and(|lane| {
        lane.role
            .as_ref()
            .is_some_and(|role| *role == SwimlaneRole::Done)
    })
}

/// What a task's window opens with, whoever asks.
#[must_use]
pub fn task_detail_window_input(app: &WindowsApp, task: &Task) -> OpenWindow {
    let session = app.sessions.get().session_by_task_id.get(&task.id).cloned();
    OpenWindow {
        kind: Some(WindowContentKind::TaskDetail),
        anchor: task.id.clone(),
        session_id: session.map(|session| session.id.clone()),
        title: task.title.clone(),
        // One that was finished already stays open. Only a task that is finished later closes its window.
        opened_done: task.archived_at.is_some() || is_in_done_lane(&app.board.get(), task),
        // The entrance scales the window, and a terminal that measures itself meanwhile stays too narrow.
        skip_enter_animation: true,
        ..OpenWindow::default()
    }
}

/// Whether the Agent Monitor or the Workflows page of this window shows the task, so that its pane is there.
#[must_use]
pub fn monitor_mounts_detail(layers: &WindowManagers, project_id: &str, task_id: &str) -> bool {
    let anchor = monitor_detail_anchor(project_id, task_id);
    [&layers.monitor, &layers.workflows]
        .into_iter()
        .any(|layer| {
            // The windows outlive the page they are on, and one with no page has no pane.
            layers.mounts.is_mounted(layer)
                && layer
                    .get()
                    .live_windows()
                    .any(|window| window.anchor == anchor)
        })
}

fn has_live_session(sessions: &SessionState, task_id: &str) -> bool {
    let session = sessions.session_by_task_id.get(task_id);
    session.is_some_and(|session| session.status == SessionStatus::Running)
}

/// Whether the task has a page that dies with its window. An open pane with no address has none.
fn has_preservable_guest(sessions: &SessionState, task_id: &str) -> bool {
    sessions.browser_guest_tasks.contains_key(task_id)
        && (sessions.browser_open_tasks.contains(task_id)
            || sessions.browser_held_tasks.contains(task_id))
}

/// Whether the window is hidden, and not removed, when the person closes it.
#[must_use]
pub fn should_park_task_detail_window_on_close(
    sessions: &SessionState,
    window: &ManagedWindow,
) -> bool {
    window.kind == WindowContentKind::TaskDetail
        && has_preservable_guest(sessions, &window.anchor)
        && has_live_session(sessions, &window.anchor)
}

/// Ends what nothing keeps alive any more. Gives back when the next window that started out hidden stops waiting
/// for its page, if one waits.
pub fn sweep_hidden_panes(app: &WindowsApp, now: i64) -> Option<i64> {
    let sessions = app.sessions.get();
    for owner_key in sessions.browser_held_tasks.iter() {
        // The main process ends the pane of a Command Terminal, together with its terminal.
        if is_command_terminal_browser_owner(owner_key) {
            continue;
        }
        if !has_live_session(&app.sessions.get(), owner_key) {
            app.sessions
                .set(|state| state.release_browser_hold(owner_key));
        }
    }
    let current_project_id = app.current_project_id();
    let mut next_grace_end: Option<i64> = None;
    let layer = &app.layers.board;
    for window in layer.get().windows.values().filter(|window| window.parked) {
        let project_id = window
            .retained_project_id
            .as_ref()
            .or(current_project_id.as_ref());
        let is_held_by_monitor = project_id.is_some_and(|project_id| {
            monitor_mounts_detail(&app.layers, project_id, &window.anchor)
        });
        if !is_held_by_monitor {
            if let Some(grace_end) = window
                .guest_pending_until
                .filter(|grace_end| *grace_end > now)
            {
                next_grace_end = Some(next_grace_end.map_or(grace_end, |next| next.min(grace_end)));
                continue;
            }
            let sessions = app.sessions.get();
            if has_preservable_guest(&sessions, &window.anchor)
                && has_live_session(&sessions, &window.anchor)
            {
                continue;
            }
        }
        layer.close_window(&window.id);
    }
    next_grace_end
}

struct Reaper {
    app: WindowsApp,
    /// The next look when a window stops waiting. No store changes then.
    grace: RefCell<Option<Subscription>>,
}

impl Reaper {
    fn reap(self: &Rc<Self>) {
        let now = self.app.host.now();
        let next_grace_end = sweep_hidden_panes(&self.app, now);
        // Closing a window comes back here, so this replaces the timer that look set.
        let last = self.grace.take();
        drop(last);
        let next = next_grace_end.map(|grace_end| {
            let reaper = Rc::downgrade(self);
            #[expect(clippy::cast_precision_loss, reason = "a wait of some seconds")]
            let wait = (grace_end - now) as f64;
            self.app.later(wait, move || {
                if let Some(reaper) = reaper.upgrade() {
                    reaper.reap();
                }
            })
        });
        self.grace.replace(next);
    }
}

/// Looks after the hidden panes each time something they hang on changes, until what comes back is dropped.
pub fn start_parked_window_reaper(app: &WindowsApp) -> Subscription {
    const WAKES: [SessionField; 4] = [
        SessionField::Sessions,
        SessionField::BrowserOpenTasks,
        SessionField::BrowserHeldTasks,
        SessionField::BrowserGuestTasks,
    ];
    let reaper = Rc::new(Reaper {
        app: app.clone(),
        grace: RefCell::default(),
    });
    reaper.reap();
    let layers = &app.layers;
    let mut follows: Vec<Subscription> = [&layers.board, &layers.monitor, &layers.workflows]
        .into_iter()
        .map(|layer| {
            let reaper = Rc::clone(&reaper);
            layer.store().subscribe(move |_, fields| {
                if fields.contains(&WindowStoreField::Windows) {
                    reaper.reap();
                }
            })
        })
        .collect();
    follows.push(layers.mounts.subscribe({
        let reaper = Rc::clone(&reaper);
        move || reaper.reap()
    }));
    follows.push(app.sessions.subscribe({
        let reaper = Rc::clone(&reaper);
        move |_, fields| {
            if WAKES.iter().any(|field| fields.contains(field)) {
                reaper.reap();
            }
        }
    }));
    Subscription::new(move || {
        drop(reaper.grace.take());
        drop(follows);
    })
}

/// It belongs where it stays as long as the page: nobody sees the windows it looks after.
pub fn use_parked_window_reaper(app: &WindowsApp) {
    let app = app.clone();
    use_effect_with((), move |()| Some(start_parked_window_reaper(&app)));
}
