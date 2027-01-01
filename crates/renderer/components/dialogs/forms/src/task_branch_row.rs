use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::fields::field::Field;
use kangentic_ui_utils_text::tasks::worktree_placement::WorktreeBlocker;

use crate::branch_picker::{BranchPicker, BranchPickerVariant};
use crate::worktree_placement_control::{WorktreePlacement, WorktreePlacementControl};

/// The Branch field of a task: its branch with the base it starts from, and beside it where the task runs.
#[component]
pub fn TaskBranchRow(
    #[props(default)] custom_branch_name: String,
    /// Without it the name cannot be typed, as past To Do.
    set_custom_branch_name: Option<EventHandler<String>>,
    /// The branch a task past To Do has. `None` for one that runs in the project's folder.
    fixed_branch_name: Option<String>,
    /// The name the task gets when none is typed.
    branch_placeholder: Option<String>,
    branch_name_error: Option<String>,
    /// What the settings will do. None past To Do, where that is decided.
    branch_hint: Option<Element>,
    base_branch: String,
    set_base_branch: EventHandler<String>,
    /// Can be empty, which is `main`.
    default_base_branch: String,
    effective_worktree: bool,
    set_use_worktree: EventHandler<bool>,
    /// Whether there is a choice of where it runs.
    #[props(default = true)]
    show_worktree: bool,
    /// Why the project cannot have a worktree.
    worktree_blocker: Option<WorktreeBlocker>,
    /// The project whose branches are listed. `None` is the open one.
    project_id: Option<String>,
) -> Element {
    let is_editable = set_custom_branch_name.is_some();
    let fixed_name = fixed_branch_name.filter(|name| !is_editable && !name.is_empty());
    let has_name = is_editable || fixed_name.is_some();
    let has_error = branch_name_error
        .as_ref()
        .is_some_and(|error| !error.is_empty());
    let label = if has_name {
        t!("Branch")
    } else {
        t!("Base branch")
    };
    let default_branch = if default_base_branch.is_empty() {
        "main".to_owned()
    } else {
        default_base_branch
    };
    let shell = match (has_name, has_error) {
        (true, true) => {
            "flex min-w-0 flex-1 min-h-[34px] items-stretch divide-x divide-edge-input overflow-hidden rounded border bg-surface-control transition-colors border-danger"
        }
        (true, false) => {
            "flex min-w-0 flex-1 min-h-[34px] items-stretch divide-x divide-edge-input overflow-hidden rounded border bg-surface-control transition-colors border-edge-input"
        }
        (false, true) => {
            "flex min-h-[34px] items-stretch divide-x divide-edge-input overflow-hidden rounded border bg-surface-control transition-colors border-danger"
        }
        (false, false) => {
            "flex min-h-[34px] items-stretch divide-x divide-edge-input overflow-hidden rounded border bg-surface-control transition-colors border-edge-input"
        }
    };
    rsx! {
        Field {
            label: rsx! {
                {label}
            },
            error: branch_name_error,
            hint: branch_hint,
            div { class: "flex items-center gap-2", "data-testid": "task-branch-row",
                div { class: shell, "data-testid": "task-branch-shell",
                    if let Some(set_custom_branch_name) = set_custom_branch_name {
                        input {
                            "data-testid": "custom-branch-name-input",
                            r#type: "text",
                            placeholder: branch_placeholder,
                            value: custom_branch_name,
                            oninput: move |event| set_custom_branch_name.call(event.value()),
                            class: "min-w-0 flex-1 bg-transparent px-3 py-1.5 text-sm text-fg placeholder-fg-faint focus:outline-none focus:ring-1 focus:ring-inset focus:ring-accent",
                        }
                    }
                    if let Some(name) = fixed_name {
                        Tooltip {
                            label: name.clone(),
                            draw: move |tip: Vec<Attribute>| rsx! {
                                span {
                                    class: "flex min-w-0 flex-1 select-text items-center px-3 text-sm text-fg-muted",
                                    "data-testid": "task-branch-name",
                                    ..tip,
                                    span { class: "truncate", {name.clone()} }
                                }
                            },
                        }
                    }
                    BranchPicker {
                        variant: BranchPickerVariant::Segment,
                        value: base_branch,
                        default_branch,
                        onchange: set_base_branch,
                        project_id,
                        accepts_typed_ref: true,
                    }
                }
                if show_worktree {
                    WorktreePlacementControl {
                        value: if effective_worktree { WorktreePlacement::Worktree } else { WorktreePlacement::Project },
                        onchange: move |placement| set_use_worktree.call(placement == WorktreePlacement::Worktree),
                        blocked_reason: worktree_blocker.map(|blocker| blocker.message().show()),
                    }
                }
            }
        }
    }
}
