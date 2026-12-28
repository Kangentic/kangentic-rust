//! The dialog that commits: `CommitDialog.tsx`.

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::git;
use kangentic_i18n::t;
use kangentic_shared_domain::git::commit_file_count;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    ConfigPatch, GitActionTarget, GitDraftInput, GitDraftKind, GitWorkState,
};
use kangentic_ui_common::dialogs::base_dialog::{
    BaseDialog, DialogFooterActions, DialogSaveAction, use_close_ref,
};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::GIT_COMMIT_HORIZONTAL;
use kangentic_ui_stores::Running;
use kangentic_ui_stores_board::screen::use_effect_on;

use super::draft_text_field::DraftTextField;
use crate::app::{TaskDetailApp, use_task_detail_app};
use crate::elsewhere::ToggleSwitch;

/// Keeps how a switch in a dialog was left.
pub(super) fn keep_setting(app: &TaskDetailApp, name: &str, is_on: bool) {
    let mut patch = ConfigPatch::default();
    patch.0.insert(name.to_owned(), is_on.into());
    drop(app.configs.update_config(patch));
}

/// The switch left of a dialog's buttons, with its words.
#[component]
pub(super) fn FooterSwitch(
    label: String,
    checked: bool,
    onchange: Callback<bool>,
    test_id: &'static str,
) -> Element {
    let switch = ToggleSwitch {
        checked,
        onchange,
        aria_label: label.clone(),
        test_id,
    };
    rsx! {
        label { class: "flex cursor-pointer select-none items-center gap-2 text-sm text-fg-secondary",
            {use_task_detail_app().elsewhere.toggle_switch(switch)}
            {label}
        }
    }
}

/// `oncommit` gets the message and whether to push after it, and says whether the dialog may close.
#[component]
pub fn CommitDialog(
    target: GitActionTarget,
    project_id: Option<String>,
    state: GitWorkState,
    can_draft: bool,
    oncommit: Callback<(String, bool), Running<bool>>,
    onclose: EventHandler<()>,
) -> Element {
    let app = use_task_detail_app();
    let mut message = use_signal(String::new);
    let mut drafting = use_signal(|| true);
    let mut committing = use_signal(|| false);
    let push_after = use_store(app.configs.store(), |state| {
        state.config.git_push_after_commit
    });
    let close = use_close_ref();

    let draft = use_callback({
        let app = app.clone();
        move |force: bool| {
            drafting.set(true);
            let asked = app.ask(git::DraftText {
                target: target.clone(),
                input: GitDraftInput {
                    kind: GitDraftKind::CommitMessage,
                    force: Some(force),
                    base_branch: None,
                },
                project_id: project_id.clone(),
            });
            // It ends with the dialog, which then has nothing to show.
            spawn(async move {
                // With no draft the person writes the message.
                if let Ok(result) = asked.await {
                    let takes_it = if force {
                        result.drafted
                    } else {
                        message.peek().is_empty()
                    };
                    if takes_it {
                        message.set(result.text);
                    }
                }
                drafting.set(false);
            });
        }
    });
    use_effect_on((), move |()| draft.call(false));

    let trimmed = js::trim(&message.read()).to_owned();
    let waiting_for_draft = drafting() && can_draft;
    let can_commit = !trimmed.is_empty() && !waiting_for_draft && !committing();
    let commit = use_callback({
        let close = close.clone();
        move |()| {
            if !can_commit {
                return;
            }
            committing.set(true);
            let committed = oncommit.call((trimmed.clone(), push_after));
            let close = close.clone();
            spawn(async move {
                let may_close = committed.await;
                committing.set(false);
                if may_close {
                    close.close();
                }
            });
        }
    });
    let keep_push_after =
        use_callback(move |is_on| keep_setting(&app, "gitPushAfterCommit", is_on));

    let cancel = close.clone();
    rsx! {
        BaseDialog {
            onclose,
            close_ref: close,
            title: rsx! {
                {t!("Commit changes")}
            },
            subtitle: rsx! {
                {t!(
                    "{fileCount, plural, one {# file} other {# files}} on {branch}",
                    fileCount = commit_file_count(&state),
                    branch = state.branch.as_deref().unwrap_or_default()
                )}
            },
            icon: rsx! {
                Icon { icon: GIT_COMMIT_HORIZONTAL, size: 16.0, class: "text-fg-muted" }
            },
            class: "w-[480px]",
            trap_focus: true,
            test_id: "git-commit-dialog",
            save: DialogSaveAction { onsave: commit, disabled: !can_commit },
            footer: rsx! {
                DialogFooterActions {
                    oncancel: move |()| cancel.close(),
                    onconfirm: commit,
                    confirm_label: t!("Commit", context: "git action"),
                    confirm_disabled: !can_commit,
                    confirm_test_id: "git-commit-confirm",
                    leading: rsx! {
                        FooterSwitch {
                            label: t!("Push after committing"),
                            checked: push_after,
                            onchange: keep_push_after,
                            test_id: "git-commit-push-after",
                        }
                    },
                }
            },
            DraftTextField {
                label: t!("Message", context: "commit message"),
                value: message(),
                onchange: move |text| message.set(text),
                drafting: waiting_for_draft,
                drafting_label: t!("Drafting a message..."),
                ondraft: can_draft.then(|| EventHandler::new(move |()| draft.call(true))),
                draft_tip: t!("Draft again"),
                disabled: committing(),
                test_id: "git-commit-message",
            }
        }
    }
}
