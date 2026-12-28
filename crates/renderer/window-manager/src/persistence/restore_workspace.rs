//! Brings the windows of a project back when it opens.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use kangentic_ui_stores_board::Subscription;

use crate::app::WindowsApp;
use crate::store::types::WindowContentKind;

type Listener = Rc<dyn Fn(&str)>;

#[derive(Default)]
struct Listeners {
    last: Cell<u64>,
    all: RefCell<Vec<(u64, Listener)>>,
}

/// Who waits for the windows of a project to be back. A clone is the same one.
#[derive(Clone, Default)]
pub struct WorkspaceRestores(Rc<Listeners>);

impl WorkspaceRestores {
    /// `onWorkspaceRestored`: calls `listener` with a project once its windows are back, which is the last step of
    /// opening it. A project with no saved layout counts too.
    pub fn subscribe(&self, listener: impl Fn(&str) + 'static) -> Subscription {
        let id = self.0.last.get() + 1;
        self.0.last.set(id);
        self.0.all.borrow_mut().push((id, Rc::new(listener)));
        let listeners = Rc::clone(&self.0);
        Subscription::new(move || {
            let left = {
                let mut all = listeners.all.borrow_mut();
                let place = all.iter().position(|(other, _)| *other == id);
                place.map(|place| all.remove(place))
            };
            drop(left);
        })
    }

    fn notify(&self, project_id: &str) {
        let all = self.0.all.borrow().clone();
        for (_, listener) in all {
            listener(project_id);
        }
    }
}

/// Opens the saved windows of a project, and tells who waits for that. The project's board, settings and sessions
/// have to be there.
pub fn restore_workspace_for_project(app: &WindowsApp, project_id: &str) {
    let layer = &app.layers.board;
    let config = app.configs.get();
    if let Some(workspace) = config.config.workspace_by_project.get(project_id) {
        let resolve_session_id = |anchor: &str, kind| match kind {
            WindowContentKind::Conversation => Some(anchor.to_owned()),
            _ => {
                let sessions = app.sessions.get();
                let session = sessions.session_by_task_id.get(anchor);
                session.map(|session| session.id.clone())
            }
        };
        // The window of a task that is gone does not come back. A conversation says itself that it is gone.
        let is_known_anchor = |anchor: &str, kind| {
            kind == WindowContentKind::Conversation
                || app.board.get().tasks.iter().any(|task| task.id == anchor)
        };
        layer.apply_workspace(workspace, &resolve_session_id, &is_known_anchor);
    }
    // After the layout, which takes the windows it names. What is left was parked, and is in no layout.
    layer.release_retained_windows(project_id);
    app.layers.restores.notify(project_id);
}

/// Asks the main process to go on with the agents of the windows that came back. A window left open in another
/// project counts as open, but a pause from before a restart can still stand.
pub fn resume_restored_tasks(app: &WindowsApp, project_id: &str) {
    // For a moment the windows of the project before this one can still be there.
    let board = app.board.get();
    let on_board: HashSet<&str> = board.tasks.iter().map(|task| task.id.as_str()).collect();
    for window in app.layers.board.get().live_windows() {
        if window.kind == WindowContentKind::TaskDetail && on_board.contains(window.anchor.as_str())
        {
            app.host.resume_on_open(&window.anchor, project_id);
        }
    }
}
