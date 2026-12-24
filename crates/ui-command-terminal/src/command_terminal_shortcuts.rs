//! The project's shortcuts, as a Command Terminal runs them.

use kangentic_artifact_viewer::bridge::messages::shell::Exec;
use kangentic_shared_domain::js;
use kangentic_shared_types::BoardConfigGetShortcutsResultItem;
use kangentic_ui_helpers_text::template_vars::{ShortcutContext, resolve_shortcut_command};

use crate::command_terminal_page::CommandTerminalPage;

/// Runs a shortcut in the project's folder. There is no task, so its title is empty.
pub fn run_command_terminal_shortcut(
    page: &CommandTerminalPage,
    command: &str,
    project_path: Option<&str>,
    branch: Option<&str>,
) {
    let cwd = project_path.unwrap_or_default().to_owned();
    let command = resolve_shortcut_command(
        command,
        &ShortcutContext {
            cwd: cwd.clone(),
            branch_name: branch.unwrap_or_default().to_owned(),
            task_title: String::new(),
            project_path: cwd.clone(),
        },
    );
    drop(page.ask(Exec { command, cwd }));
}

/// A shortcut's label, as the test ids of its button and its menu item have it.
pub(crate) fn shortcut_test_name(label: &str) -> String {
    js::join_spaces(&label.to_lowercase()).replace(' ', "-")
}

/// The shortcuts that have something to run.
#[must_use]
pub fn runnable_shortcuts(
    shortcuts: &[BoardConfigGetShortcutsResultItem],
) -> Vec<BoardConfigGetShortcutsResultItem> {
    let runnable = shortcuts.iter().filter(|action| !action.command.is_empty());
    runnable.cloned().collect()
}
