//! The notices on the desktop that this window decides on: a slow start of a task, a move at the end of a plan, and
//! a workflow at its end. The main process decides on the others.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use kangentic_artifact_viewer::bridge::messages::{notifications, window};
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{NotificationEventKey, NotificationInput, OrUnknown};
use kangentic_ui_stores_board::window::Window as _;

use crate::main_window::MainWindow;

/// A notice on the desktop. A click on it opens the task, or the project when `task_id` is empty.
pub(super) struct Notice {
    /// One notice of this name shows within the time the settings have.
    pub key: String,
    pub event: NotificationEventKey,
    pub title: String,
    pub project_id: String,
    pub task_id: String,
}

/// Which notices went out, and when.
pub(super) struct Notifier {
    app: MainWindow,
    sent: RefCell<HashMap<String, i64>>,
}

impl Notifier {
    pub(super) fn new(app: &MainWindow) -> Self {
        Self {
            app: app.clone(),
            sent: RefCell::default(),
        }
    }

    /// Whether the same notice is not too young, and nobody looks at the project.
    async fn may_notify(&self, key: &str, project_id: &str) -> Result<bool, CaughtError> {
        let stores = &self.app.stores;
        let cooldown_ms = stores
            .configs
            .get()
            .config
            .notifications
            .cooldown_seconds
            .get()
            * 1000.0;
        let last = self.sent.borrow().get(key).copied().unwrap_or_default();
        if ((stores.window.now() - last) as f64) < cooldown_ms {
            return Ok(false);
        }
        let is_focused = stores.window.ask(window::IsFocused {}).await?;
        Ok(!(is_focused && self.app.project_id().as_deref() == Some(project_id)))
    }

    fn send(&self, notice: Notice) {
        let stores = &self.app.stores;
        self.sent
            .borrow_mut()
            .insert(notice.key, stores.window.now());
        let projects = stores.projects.get();
        let project = projects.project(&notice.project_id);
        let input = NotificationInput {
            title: notice.title,
            body: project.map_or_else(|| t!("A project"), |project| project.name.clone()),
            project_id: notice.project_id,
            task_id: notice.task_id,
            event: Some(OrUnknown::Known(notice.event)),
        };
        stores.window.tell(notifications::Show { input });
        stores.window.tell(window::FlashFrame { flash: true });
    }

    /// Shows the notice, unless the same one was just shown or somebody looks at its project.
    pub(super) fn notify(self: &Rc<Self>, notice: Notice) {
        let this = Rc::clone(self);
        self.app.run(async move {
            match this.may_notify(&notice.key, &notice.project_id).await {
                Ok(true) => this.send(notice),
                Ok(false) => {}
                Err(error) => this.app.stores.window.parts.page.leave_unhandled(&error),
            }
        });
    }
}
