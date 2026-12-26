//! The two parts that the app draws for other crates and that are loaded when they are first shown: the Changes panel,
//! with the editor that shows a diff, and the window of a Command Terminal.
//!
//! The original loads the Changes panel ahead, once a task's window is open. Here it comes out of the program, in
//! milliseconds, so it is not in memory before somebody looks at changes.

use dioxus::prelude::*;
use kangentic_shared_types::GitActionTarget;
use kangentic_ui_changes::changes_panel::{ChangesGitTarget, ChangesPanel};
use kangentic_ui_changes_list::changes_panel_skeleton::ChangesPanelSkeleton;
use kangentic_ui_command_terminal::command_terminal_window::CommandTerminalWindow;
use kangentic_ui_command_terminal::elsewhere::CommandTerminalChanges;
use kangentic_ui_common::centered_spinner::CenteredSpinner;
use kangentic_ui_common::chunk;
use kangentic_ui_common::chunk_loader::{Chunk, Loaded};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::LOADER_CIRCLE;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::pop_out::app::ChangesPanel as OwnWindowChanges;
use kangentic_ui_task_detail::elsewhere::TaskChangesPanel;
use kangentic_ui_windows::ManagedWindow;

static CHANGES: Chunk<Changes> = chunk!("changes", draw_changes: Changes);
static TERMINAL_WINDOW: Chunk<TerminalWindow> = chunk!("terminal", draw_terminal_window: TerminalWindow);

/// The place that shows changes, with what it says about them.
#[derive(Clone, PartialEq)]
pub enum Changes {
    Task(TaskChangesPanel),
    /// With the text for when nothing changed.
    Dialog(OwnWindowChanges, String),
    OwnWindow(OwnWindowChanges),
    Terminal(CommandTerminalChanges),
}

#[component]
pub fn LateChanges(of: Changes) -> Element {
    let waits = match &of {
        Changes::Task(_) => rsx! {
            ChangesPanelSkeleton {}
        },
        Changes::OwnWindow(_) => rsx! {
            CenteredSpinner {}
        },
        Changes::Dialog(..) | Changes::Terminal(_) => rsx! {
            div { class: "flex items-center justify-center h-full",
                Icon { icon: LOADER_CIRCLE, size: 20.0, class: "animate-spin text-fg-muted" }
            }
        },
    };
    rsx! {
        Loaded { chunk: &CHANGES, given: of, waits }
    }
}

fn draw_changes(of: Changes) -> Element {
    match of {
        Changes::Task(panel) => {
            let split = panel.split.as_ref();
            rsx! {
                ChangesPanel {
                    entity_id: panel.entity_id,
                    showing: split.is_none_or(|split| split.showing),
                    is_focused: panel.is_focused,
                    scroll_key: panel.scroll_key,
                    project_path: panel.project_path,
                    worktree_path: panel.worktree_path,
                    base_branch: panel.base_branch,
                    panel_mode: split.map(|split| split.mode),
                    on_expand: split.map(|split| split.onexpand),
                    on_collapse: split.map(|split| split.oncollapse),
                    pane_settle_count: split.map_or(0, |split| split.settle_count),
                    task: panel.task,
                    completed_changes: panel.completed_changes,
                    pop_out_params: panel.pop_out_params.clone(),
                    file_pop_out_params: panel.pop_out_params,
                }
            }
        }
        Changes::Dialog(panel, empty_message) => rsx! {
            ChangesPanel {
                entity_id: panel.entity_id,
                scroll_key: panel.scroll_key,
                project_path: panel.project_path,
                worktree_path: panel.worktree_path,
                base_branch: panel.base_branch,
                empty_message,
                task: panel.task,
                completed_changes: panel.completed_changes,
                file_pop_out_params: panel.file_pop_out_params,
            }
        },
        Changes::OwnWindow(panel) => rsx! {
            ChangesPanel {
                entity_id: panel.entity_id,
                is_focused: true,
                scroll_key: panel.scroll_key,
                project_path: panel.project_path,
                worktree_path: panel.worktree_path,
                base_branch: panel.base_branch,
                task: panel.task,
                completed_changes: panel.completed_changes,
                file_pop_out_params: panel.file_pop_out_params,
            }
        },
        Changes::Terminal(panel) => {
            let checkout = panel.checkout;
            rsx! {
                ChangesPanel {
                    entity_id: panel.entity_id,
                    git_target: ChangesGitTarget {
                        target: GitActionTarget::Terminal { slot: checkout.slot },
                        project_id: checkout.project_id,
                        session_id: checkout.session_id,
                    },
                    project_path: checkout.project_path,
                    base_branch: checkout.base_branch,
                }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
struct TerminalWindow {
    window: Shared<ManagedWindow>,
    is_maximized: bool,
}

#[component]
pub fn LateTerminalWindow(window: Shared<ManagedWindow>, is_maximized: bool) -> Element {
    let waits = rsx! {
        div { class: "flex h-full w-full items-center justify-center",
            Icon { icon: LOADER_CIRCLE, size: 20.0, class: "animate-spin text-fg-muted" }
        }
    };
    rsx! {
        Loaded { chunk: &TERMINAL_WINDOW, given: TerminalWindow { window, is_maximized }, waits }
    }
}

fn draw_terminal_window(of: TerminalWindow) -> Element {
    rsx! {
        CommandTerminalWindow { managed_window: of.window, is_maximized: of.is_maximized }
    }
}
