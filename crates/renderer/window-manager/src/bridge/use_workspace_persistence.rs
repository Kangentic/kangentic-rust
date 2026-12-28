//! Saves the open project's windows when they change, and once more when the page goes.

use kangentic_shared_types::SerializedWorkspace;
use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_hooks::reactive::use_effect_with;
use kangentic_ui_stores_board::Subscription;

use crate::app::WindowsApp;
use crate::persistence::workspace_saver::{WorkspaceSaver, WorkspaceTarget};

struct ProjectWorkspace(WindowsApp);

impl WorkspaceTarget for ProjectWorkspace {
    fn project_id(&self) -> Option<String> {
        self.0.current_project_id()
    }

    fn workspace(&self) -> SerializedWorkspace {
        self.0.layers.board.serialize_workspace()
    }

    fn save(&self, project_id: &str, workspace: SerializedWorkspace) {
        self.0
            .host
            .save_workspace_for_project(project_id, workspace);
    }

    fn save_now(&self, project_id: &str, workspace: SerializedWorkspace) {
        self.0
            .host
            .flush_workspace_for_project(project_id, workspace);
    }
}

/// Saves the windows after each change until the second one is dropped. The first saves them at once.
#[must_use]
pub fn start_workspace_persistence(app: &WindowsApp) -> (WorkspaceSaver, Subscription) {
    let saver = WorkspaceSaver::new(ProjectWorkspace(app.clone()), app.timers.clone());
    let follows = app.layers.board.store().subscribe({
        let saver = saver.clone();
        move |_, _| saver.on_change()
    });
    (saver, follows)
}

pub fn use_workspace_persistence(app: &WindowsApp) {
    let app = app.clone();
    use_effect_with((), move |()| {
        let (saver, follows) = start_workspace_persistence(&app);
        let before_unload = page::window()
            .map(|window| Listener::bubble(&window, "beforeunload", move |_| saver.flush()));
        Some(Subscription::new(move || drop((before_unload, follows))))
    });
}
