//! The dialogs the board asks with.

use dioxus::prelude::*;
use kangentic_i18n::{Piece, pieces, t};
use kangentic_shared_types::{ConfigPatch, Number};
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::CHECK;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::board::PendingDoneConfirm;
use kangentic_ui_stores_board::screen::{BOARD, use_shown};
use serde_json::{Map, json};

use crate::board_page::use_board_page;
use crate::rich_text::{text_inside, without_tags};

const BRANCH_CODE_CLASS: &str = "font-mono text-[11px] bg-surface px-1 py-0.5 rounded break-all";
const CHECK_CLASS: &str = "text-emerald-500 mt-0.5 shrink-0";

#[component]
fn ConfigChangeDialog(
    project_id: String,
    onconfirm: EventHandler<bool>,
    oncancel: EventHandler<()>,
) -> Element {
    let page = use_board_page();
    let (project_name, is_cross_project) = use_store(page.projects.store(), move |state| {
        let project = state.project(&project_id);
        let is_cross_project = state.current_id() != Some(project_id.as_str());
        (
            project.map(|project| project.name.clone()),
            is_cross_project,
        )
    });
    let message = match project_name {
        _ if !is_cross_project => {
            t!("Changes detected in kangentic.json. Apply the updated board configuration?")
        }
        None => t!(
            "Changes detected in kangentic.json for \"Unknown project\". Apply the updated board configuration? This will switch to that project."
        ),
        Some(project_name) => t!(
            "Changes detected in kangentic.json for \"{projectName}\". Apply the updated board configuration? This will switch to that project.",
            projectName = project_name.as_str()
        ),
    };
    rsx! {
        ConfirmDialog {
            test_id: "config-change-dialog",
            title: t!("Board configuration changed"),
            message,
            confirm_label: t!("Apply"),
            cancel_label: t!("Dismiss"),
            show_dont_ask_again: true,
            dont_ask_again_label: t!("Always apply automatically"),
            onconfirm,
            oncancel,
        }
    }
}

/// A text whose element `<0>` is drawn by `inside`.
fn with_element(text: &str, inside: impl Fn(String) -> Element) -> Element {
    let parts = pieces(text).into_iter().map(|piece| match piece {
        Piece::Text(text) => rsx! {
            {text}
        },
        Piece::Element {
            name,
            inside: within,
        } if name == "0" => inside(text_inside(within)),
        Piece::Element { inside: within, .. } => rsx! {
            {text_inside(within)}
        },
    });
    rsx! {
        {parts}
    }
}

fn unpushed_commits(count: Number) -> String {
    t!(
        "{unpushedCommitCount, plural, one {{commitCountText} unpushed commit} other {{commitCountText} unpushed commits}}",
        unpushedCommitCount = count.get(),
        commitCountText = count.to_string()
    )
}

fn unverified() -> String {
    t!("Unable to verify pending changes. There may be unsaved work.")
}

#[component]
fn MoveConfirmMessage(
    uncommitted_file_count: Number,
    unpushed_commit_count: Number,
    has_worktree: bool,
    task_title: String,
) -> Element {
    let has_files = uncommitted_file_count.get() > 0.0;
    let has_commits = unpushed_commit_count.get() > 0.0;
    let question = if has_worktree {
        t!(
            "Resetting <0>\"{taskTitle}\"</0> will delete its worktree and destroy its session history.",
            taskTitle = task_title.as_str()
        )
    } else {
        t!(
            "Resetting <0>\"{taskTitle}\"</0> will destroy its session history.",
            taskTitle = task_title.as_str()
        )
    };
    rsx! {
        div { class: "space-y-2",
            p {
                {with_element(&question, |title| rsx! { span { class: "font-medium", {title} } })}
            }
            if has_files || has_commits {
                ul { class: "list-disc list-inside text-red-400 font-medium",
                    if has_files {
                        li {
                            {t!(
                                "{uncommittedFileCount, plural, one {{fileCountText} uncommitted file} other {{fileCountText} uncommitted files}}",
                                uncommittedFileCount = uncommitted_file_count.get(),
                                fileCountText = uncommitted_file_count.to_string()
                            )}
                        }
                    }
                    if has_commits {
                        li { {unpushed_commits(unpushed_commit_count)} }
                    }
                }
            } else {
                p { class: "text-red-400 font-medium", {unverified()} }
            }
        }
    }
}

#[component]
fn DoneConfirmMessage(pending: Shared<PendingDoneConfirm>) -> Element {
    let changes = &pending.changes;
    let (files, commits) = (
        changes.uncommitted_file_count,
        changes.unpushed_commit_count,
    );
    let branch = changes
        .current_branch
        .clone()
        .or_else(|| pending.task.branch_name.clone());
    let branch = branch.filter(|branch| !branch.is_empty());
    rsx! {
        div { class: "space-y-2",
            p { class: "font-medium text-fg break-words",
                {without_tags(&t!("\"{doneTaskTitle}\"", doneTaskTitle = pending.task.title.as_str()))}
            }
            if files.get() > 0.0 {
                ul {
                    class: "list-disc list-inside text-red-400 font-medium",
                    "data-testid": "done-confirm-uncommitted",
                    li {
                        {t!(
                            "{uncommittedFileCount, plural, one {{fileCountText} uncommitted file will be lost} other {{fileCountText} uncommitted files will be lost}}",
                            uncommittedFileCount = files.get(),
                            fileCountText = files.to_string()
                        )}
                    }
                }
            }
            if changes.has_pending_changes && files == Number::ZERO && commits == Number::ZERO {
                p { class: "text-red-400 font-medium", {unverified()} }
            }
            if commits.get() > 0.0 {
                ul {
                    class: "list-disc list-inside text-fg font-medium",
                    "data-testid": "done-confirm-unpushed",
                    li { {unpushed_commits(commits)} }
                }
            }
            ul { class: "space-y-1.5",
                li { class: "flex items-start gap-2",
                    Icon { icon: CHECK, size: 14.0, class: CHECK_CLASS }
                    span { {t!("Local worktree will be deleted")} }
                }
                if let Some(branch) = branch {
                    li {
                        class: "flex items-start gap-2",
                        "data-testid": "done-confirm-branch-fate",
                        Icon { icon: CHECK, size: 14.0, class: CHECK_CLASS }
                        span {
                            {with_element(
                                &t!("Branch <0>{displayBranch}</0> will be kept", displayBranch = branch.as_str()),
                                |branch| rsx! { code { class: BRANCH_CODE_CLASS, {branch} } },
                            )}
                        }
                    }
                }
                li { class: "flex items-start gap-2",
                    Icon { icon: CHECK, size: 14.0, class: CHECK_CLASS }
                    span { {t!("Session history will be kept")} }
                }
            }
            p { class: "text-fg-muted",
                {t!("If this task is resumed, the worktree will be recreated from the branch's last commit.")}
            }
        }
    }
}

#[component]
pub fn BoardDialogs() -> Element {
    let page = use_board_page();
    let config_change = use_shown(&BOARD, (), |state, ()| state.pending_config_change.clone());
    let move_confirm = use_shown(&BOARD, (), |state, ()| state.pending_move_confirm.clone());
    let done_confirm = use_shown(&BOARD, (), |state, ()| state.pending_done_confirm.clone());
    let manager = use_shown(&BOARD, (), |state, ()| {
        state
            .board_manager_open
            .then(|| state.board_manager_initial_id.clone())
    });

    let apply_config = use_callback({
        let page = page.clone();
        move |always: bool| {
            if always {
                let patch = Map::from_iter([("skipBoardConfigConfirm".to_owned(), json!(true))]);
                drop(page.configs.update_config(ConfigPatch(patch)));
            }
            drop(page.board.apply_config_change());
        }
    });
    let dismiss_config = use_callback({
        let page = page.clone();
        move |()| {
            page.board.set(|state| state.dismiss_config_change());
        }
    });
    let confirm_move = use_callback({
        let page = page.clone();
        move |_: bool| drop(page.board.confirm_pending_move())
    });
    let cancel_move = use_callback({
        let page = page.clone();
        move |()| page.board.cancel_pending_move()
    });
    let confirm_done = use_callback({
        let page = page.clone();
        move |_: bool| drop(page.board.confirm_pending_done())
    });
    let cancel_done = use_callback({
        let page = page.clone();
        move |()| page.board.cancel_pending_done()
    });
    let close_manager = use_callback({
        let page = page.clone();
        move |()| {
            page.board.set(|state| state.close_board_manager());
        }
    });
    let manager = manager.map(|initial_id| {
        page.others
            .board_manager_dialog(initial_id.as_deref(), close_manager)
    });
    rsx! {
        if let Some(project_id) = config_change {
            ConfigChangeDialog { project_id, onconfirm: apply_config, oncancel: dismiss_config }
        }
        if let Some(pending) = move_confirm {
            ConfirmDialog {
                title: t!("Reset task?"),
                variant: ConfirmVariant::Danger,
                confirm_label: t!("Reset", context: "Action"),
                cancel_label: t!("Keep Working"),
                message: rsx! {
                    MoveConfirmMessage {
                        uncommitted_file_count: pending.uncommitted_file_count,
                        unpushed_commit_count: pending.unpushed_commit_count,
                        has_worktree: pending.has_worktree,
                        task_title: pending.task_title.clone(),
                    }
                },
                onconfirm: confirm_move,
                oncancel: cancel_move,
            }
        }
        if let Some(pending) = done_confirm {
            ConfirmDialog {
                title: t!("Move to Done?"),
                variant: ConfirmVariant::Danger,
                confirm_label: t!("Move"),
                cancel_label: t!("Cancel"),
                message: rsx! {
                    DoneConfirmMessage { pending }
                },
                onconfirm: confirm_done,
                oncancel: cancel_done,
            }
        }
        {manager}
    }
}
