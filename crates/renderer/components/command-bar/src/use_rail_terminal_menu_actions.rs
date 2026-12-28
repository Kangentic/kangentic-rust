//! What the menu of a row in the rail does. Most of it happens in the terminal's own window.

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::shell::OpenPath;
use kangentic_shared_domain::browser::command_terminal_browser_owner;
use kangentic_shared_domain::git::resolve_project_root;
use kangentic_shared_types::{BoardConfigGetShortcutsResultItem, SessionStatus, ShellPaneOwner};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores_board::sessions::{
    CommandTerminalWindowAction, command_terminal_changes_entity_id, select_shell_pane_open,
    transient_key,
};

use crate::command_terminal_browser::use_command_terminal_browser_alive;
use crate::command_terminal_menu_items::CommandTerminalMenuActions;
use crate::command_terminal_page::use_command_terminal_page;
use crate::command_terminal_shortcuts::{run_command_terminal_shortcut, runnable_shortcuts};

/// A terminal in the rail: its window and its slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RailCommandTerminal {
    pub window_id: String,
    pub slot: String,
}

/// What the rail does itself.
#[derive(Clone, PartialEq)]
pub struct RailMenuHandlers {
    /// Hears the id of the window.
    pub onbringtofront: Callback<String>,
    pub onstop: Callback<()>,
    pub stopping: bool,
    pub onrename: Callback<()>,
    pub rename_disabled_reason: Option<String>,
}

/// What the stores say of the terminal.
#[derive(Clone, PartialEq)]
struct Shown {
    changes_open: bool,
    browser_open: bool,
    shell_open: bool,
    branch: Option<String>,
    session_id: Option<String>,
    is_running: bool,
}

#[must_use]
pub fn use_rail_terminal_menu_actions(
    project_id: Option<&str>,
    terminal: &RailCommandTerminal,
    handlers: RailMenuHandlers,
) -> CommandTerminalMenuActions {
    let page = use_command_terminal_page();
    let project_id = project_id.map(str::to_owned);
    let raw_project_path = use_store(page.projects.store(), |state| {
        state
            .current_project
            .as_ref()
            .map(|project| project.path.clone())
    });
    let project_path = raw_project_path
        .as_deref()
        .filter(|path| !path.is_empty())
        .map(|path| resolve_project_root(path).to_owned());
    let shortcuts = use_store(&page.windows.board, |state| state.shortcuts.clone());
    let browser_alive = use_command_terminal_browser_alive(project_id.as_deref(), &terminal.slot);
    let shown = use_store(page.sessions.store(), {
        let (project_id, slot) = (project_id.clone(), terminal.slot.clone());
        move |state| {
            let owner = ShellPaneOwner::CommandTerminal { slot: slot.clone() };
            let project = project_id.as_deref();
            let entry =
                project.and_then(|id| state.transient_sessions.get(&transient_key(id, &slot)));
            let session_id = entry.map(|entry| entry.session_id.clone());
            let is_running = state.sessions.iter().any(|session| {
                Some(&session.id) == session_id.as_ref() && session.status == SessionStatus::Running
            });
            Shown {
                changes_open: project.is_some_and(|id| {
                    let changes_id = command_terminal_changes_entity_id(id, &slot);
                    state.changes_open_tasks.contains(&changes_id)
                }),
                browser_open: project.is_some_and(|id| {
                    let owner_key = command_terminal_browser_owner(id, &slot);
                    state.browser_open_tasks.contains(&owner_key)
                }),
                shell_open: select_shell_pane_open(state, project, &owner),
                branch: entry.and_then(|entry| entry.branch.clone()),
                session_id,
                is_running,
            }
        }
    });

    let bring_up_and = use_callback({
        let (page, project_id, terminal) = (page.clone(), project_id.clone(), terminal.clone());
        let onbringtofront = handlers.onbringtofront;
        move |action: CommandTerminalWindowAction| {
            let Some(project_id) = project_id.as_deref().filter(|id| !id.is_empty()) else {
                return;
            };
            onbringtofront.call(terminal.window_id.clone());
            page.sessions.set(|state| {
                state.request_command_terminal_window_action(project_id, &terminal.slot, action);
            });
        }
    });
    CommandTerminalMenuActions {
        onrename: handlers.onrename,
        rename_disabled_reason: handlers.rename_disabled_reason,
        onopenfolder: use_callback({
            let (page, project_path) = (page.clone(), project_path.clone());
            move |()| {
                if let Some(dir_path) = project_path.clone() {
                    drop(page.ask(OpenPath { dir_path }));
                }
            }
        }),
        oncommands: use_callback(move |()| {
            bring_up_and.call(CommandTerminalWindowAction::Commands)
        }),
        prompt_session_id: shown.session_id.filter(|_| shown.is_running),
        prompts_project_path: raw_project_path,
        onswitchbranch: use_callback(move |()| {
            bring_up_and.call(CommandTerminalWindowAction::SwitchBranch)
        }),
        changes_open: shown.changes_open,
        ontogglechanges: use_callback(move |()| {
            bring_up_and.call(CommandTerminalWindowAction::ToggleChanges);
        }),
        shell_open: shown.shell_open,
        ontoggleshell: use_callback(move |()| {
            bring_up_and.call(CommandTerminalWindowAction::ToggleShell)
        }),
        browser_open: shown.browser_open,
        ontogglebrowser: use_callback(move |()| {
            bring_up_and.call(CommandTerminalWindowAction::ToggleBrowser);
        }),
        browser_alive,
        onclosebrowser: use_callback({
            let (page, slot) = (page.clone(), terminal.slot.clone());
            move |()| {
                if let Some(project_id) = project_id.as_deref().filter(|id| !id.is_empty()) {
                    let owner_key = command_terminal_browser_owner(project_id, &slot);
                    page.others.close_browser_for_task(&owner_key, project_id);
                }
            }
        }),
        terminal_find: None,
        git: None,
        shortcuts: runnable_shortcuts(&shortcuts),
        onshortcut: use_callback({
            let (branch, project_path) = (shown.branch.clone(), project_path.clone());
            move |action: BoardConfigGetShortcutsResultItem| {
                run_command_terminal_shortcut(
                    &page,
                    &action.command,
                    project_path.as_deref(),
                    branch.as_deref(),
                );
            }
        }),
        project_path,
        stopping: handlers.stopping,
        onstop: handlers.onstop,
    }
}
