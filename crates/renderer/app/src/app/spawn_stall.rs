//! A task whose agent takes long to start says so.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::NotificationEventKey;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::sessions::SessionField;
use kangentic_ui_stores_board::{SessionState, Shared, Subscription};
use kangentic_ui_utils_text::page::TimerId;

use super::notifier::{Notice, Notifier};
use super::toasts::opening;
use crate::main_window::MainWindow;

const STALL_THRESHOLD_MS: f64 = 8000.0;

/// Whether the label has `(waiting 45s)` in it.
fn tells_a_wait(label: &str) -> bool {
    label.split("(waiting ").skip(1).any(|rest| {
        let after = rest.trim_start_matches(|letter: char| letter.is_ascii_digit());
        after.len() < rest.len() && after.starts_with("s)")
    })
}

/// The label of the main process as the end of `"The task" is ...`.
fn phase_of(label: &str) -> String {
    let label = label.replace("...", "");
    let label = js::trim(&label);
    let mut letters = label.chars();
    letters
        .next()
        .map(|first| first.to_lowercase().chain(letters).collect())
        .unwrap_or_default()
}

/// The tasks on their way to an agent.
struct Watch {
    app: MainWindow,
    notifier: Rc<Notifier>,
    progress: RefCell<Shared<IndexMap<String, String>>>,
    timers: RefCell<HashMap<String, TimerId>>,
    toasts: RefCell<HashMap<String, String>>,
}

impl Watch {
    fn tell(&self, task_id: &str) {
        let app = &self.app;
        let sessions = app.stores.replica.get();
        let label = sessions.spawn_progress.get(task_id);
        let Some(label) = label.filter(|label| !label.is_empty()) else {
            return;
        };
        // A task of another project is not on the board, and the notice would name the wrong project.
        let Some(task) = app.task(task_id) else {
            return;
        };
        let project_id = app.project_id().unwrap_or_default();
        let settings = app.sounds().notification_config_now();
        let title = task.title.as_str();

        if settings.toasts.on_spawn_stalled {
            app.sounds()
                .play_event_sound(NotificationEventKey::OnSpawnStalled);
            let message = if label.starts_with("Waiting") || tells_a_wait(label) {
                t!(
                    "\"{taskTitle}\" is waiting on the git queue.",
                    taskTitle = title
                )
            } else {
                let phase = phase_of(label);
                t!(
                    "\"{taskTitle}\" is {phase}.",
                    taskTitle = title,
                    phase = phase
                )
            };
            // It stays until the agent has started, or a slow start would look like a good one.
            let toast =
                NewToast::persistent(ToastVariant::Warning, t!("Still preparing"), message, None);
            let toast_id = app.toast(opening(toast, app.opens_task(Some(&project_id), task_id)));
            self.toasts
                .borrow_mut()
                .insert(task_id.to_owned(), toast_id);
        }
        if settings.desktop.on_spawn_stalled && !project_id.is_empty() {
            self.notifier.notify(Notice {
                key: format!("spawnstall:{task_id}"),
                event: NotificationEventKey::OnSpawnStalled,
                title: t!("Still preparing: {taskTitle}", taskTitle = title),
                project_id,
                task_id: task_id.to_owned(),
            });
        }
    }

    /// Waits for a task that is new here. Another label of the same task starts no new wait: all of it counts.
    fn arm(self: &Rc<Self>, task_id: &str) {
        if self.timers.borrow().contains_key(task_id) {
            return;
        }
        let (this, id) = (Rc::clone(self), task_id.to_owned());
        let run = Box::new(move || {
            this.timers.borrow_mut().remove(&id);
            this.tell(&id);
        });
        let timers = &self.app.stores.window.parts.timers;
        let timer = timers.set_timeout(STALL_THRESHOLD_MS, run);
        self.timers.borrow_mut().insert(task_id.to_owned(), timer);
    }

    fn disarm(&self, task_id: &str) {
        let timer = self.timers.borrow_mut().remove(task_id);
        if let Some(timer) = timer {
            self.app.stores.window.parts.timers.clear_timeout(timer);
        }
        let toast_id = self.toasts.borrow_mut().remove(task_id);
        if let Some(toast_id) = toast_id {
            let toasts = &self.app.stores.toasts;
            toasts.set(|state| state.dismiss_toast(&toast_id));
        }
    }

    fn follow(self: &Rc<Self>, state: &SessionState) {
        let now = state.spawn_progress.clone();
        let before = self.progress.replace(now.clone());
        if now == before {
            return;
        }
        let new = now.keys().filter(|id| !before.contains_key(*id));
        new.for_each(|id| self.arm(id));
        let gone = before.keys().filter(|id| !now.contains_key(*id));
        gone.for_each(|id| self.disarm(id));
    }

    fn end(&self) {
        let timers = &self.app.stores.window.parts.timers;
        for timer in self.timers.take().into_values() {
            timers.clear_timeout(timer);
        }
        self.toasts.take();
    }
}

/// Watches the tasks whose agent starts, until what comes back is dropped.
pub(super) fn watch(app: &MainWindow, notifier: &Rc<Notifier>) -> Subscription {
    let sessions = app.stores.replica.store();
    let watch = Rc::new(Watch {
        app: app.clone(),
        notifier: Rc::clone(notifier),
        progress: RefCell::new(sessions.get().spawn_progress.clone()),
        timers: RefCell::default(),
        toasts: RefCell::default(),
    });
    let watching = Rc::clone(&watch);
    let following = sessions.subscribe(move |state, _: &[SessionField]| watching.follow(state));
    Subscription::new(move || {
        drop(following);
        watch.end();
    })
}
