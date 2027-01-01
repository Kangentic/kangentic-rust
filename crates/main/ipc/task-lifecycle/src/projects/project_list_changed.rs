//! `project-list-changed.ts`

use crate::app::MainWindow;

/// `notifyProjectListChanged`: the sidebar reads the projects again.
pub fn notify_project_list_changed(window: &dyn MainWindow) {
    if !window.is_destroyed() {
        window.project_list_changed();
    }
}
