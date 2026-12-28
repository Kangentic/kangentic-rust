//! The dialog that creates a pull request: `CreatePullRequestDialog.tsx`.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::git;
use kangentic_i18n::{Piece, pieces, t};
use kangentic_shared_domain::git::task_git_base;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    GitBranchSummaryInput, GitCreatePullRequestInput, GitDraftInput, GitDraftKind,
    GitResolveRefResultOkKind, GitWorkState,
};
use kangentic_ui_common::dialogs::base_dialog::{
    BaseDialog, DialogFooterActions, DialogSaveAction, use_close_ref,
};
use kangentic_ui_common::field::{FIELD_CONTROL_CLASS, Field};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_hooks::use_base_ref_kind::use_base_ref_kind;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::GIT_PULL_REQUEST;
use kangentic_ui_stores::Running;
use kangentic_ui_stores_board::screen::use_effect_on;

use super::commit_dialog::{FooterSwitch, keep_setting};
use super::draft_text_field::DraftTextField;
use super::use_git_actions::GitCheckout;
use crate::app::use_task_detail_app;
use crate::elsewhere::SubtitleBranchPicker;

/// `oncreate` says whether the dialog may close.
#[component]
pub fn CreatePullRequestDialog(
    checkout: GitCheckout,
    state: GitWorkState,
    default_branch: String,
    can_draft: bool,
    oncreate: Callback<GitCreatePullRequestInput, Running<bool>>,
    onclose: EventHandler<()>,
) -> Element {
    let app = use_task_detail_app();
    let project_id = checkout.project_id.clone();
    let task_title = checkout.task.as_ref().map(|task| task.title.clone());
    let base_branch = checkout
        .task
        .as_ref()
        .map_or("", |task| task_git_base(task, ""));
    let mut title = use_signal(|| task_title.clone().unwrap_or_default());
    let mut body = use_signal(String::new);
    let mut chosen_base = use_signal(String::new);
    let mut drafting = use_signal(|| false);
    let mut creating = use_signal(|| false);
    let as_draft = use_store(app.configs.store(), |state| {
        state.config.git_create_pr_as_draft
    });
    let close = use_close_ref();

    // A pull request goes into a branch, never into a tag or a commit.
    let has_base = !js::trim(base_branch).is_empty();
    let base_kind = use_base_ref_kind(base_branch, project_id.as_deref(), has_base);
    let is_branch = base_kind.is_none_or(|base| base.kind == GitResolveRefResultOkKind::Branch);
    let starting_base = if is_branch && !base_branch.is_empty() {
        base_branch.to_owned()
    } else {
        default_branch
    };
    let into_branch = Some(chosen_base())
        .filter(|chosen| !chosen.is_empty())
        .unwrap_or_else(|| starting_base.clone());
    let newest_into_branch = use_hook(|| Rc::new(RefCell::new(String::new())));
    newest_into_branch.replace(into_branch.clone());

    // With no task the last commit gives the title.
    let summary_input = GitBranchSummaryInput {
        worktree_path: checkout.worktree_path.clone(),
        project_path: checkout.project_path.clone(),
        base_branch: checkout.base_branch.clone(),
        refresh_remote: None,
    };
    let asking = app.clone();
    use_effect_on((), move |()| {
        if task_title.is_some() {
            return;
        }
        let asked = asking.ask(git::BranchSummary {
            input: summary_input,
        });
        spawn(async move {
            // Without an answer the person writes the title.
            if let Ok(summary) = asked.await
                && title.peek().is_empty()
            {
                title.set(
                    summary
                        .last_commit
                        .map(|commit| commit.subject)
                        .unwrap_or_default(),
                );
            }
        });
    });

    let draft = use_callback({
        let (app, target, into_branch) =
            (app.clone(), checkout.target.clone(), into_branch.clone());
        move |()| {
            drafting.set(true);
            let asked = app.ask(git::DraftText {
                target: target.clone(),
                input: GitDraftInput {
                    kind: GitDraftKind::PullRequestDescription,
                    force: Some(!js::trim(&body.peek()).is_empty()),
                    base_branch: Some(into_branch.clone()),
                },
                project_id: project_id.clone(),
            });
            let (into_branch, newest) = (into_branch.clone(), Rc::clone(&newest_into_branch));
            spawn(async move {
                // A draft for another branch is of no use.
                if let Ok(result) = asked.await
                    && result.drafted
                    && *newest.borrow() == into_branch
                {
                    body.set(result.text);
                }
                drafting.set(false);
            });
        }
    });
    let can_create = !js::trim(&title.read()).is_empty() && !drafting() && !creating();
    let create = use_callback({
        let close = close.clone();
        move |()| {
            if !can_create {
                return;
            }
            creating.set(true);
            let created = oncreate.call(GitCreatePullRequestInput {
                title: js::trim(&title.peek()).to_owned(),
                body: body.peek().clone(),
                base_branch: into_branch.clone(),
                draft: as_draft,
            });
            let close = close.clone();
            spawn(async move {
                let may_close = created.await;
                creating.set(false);
                if may_close {
                    close.close();
                }
            });
        }
    });
    let choose_base = use_callback(move |branch| chosen_base.set(branch));
    let picker = app.elsewhere.subtitle_branch_picker(SubtitleBranchPicker {
        value: chosen_base(),
        default_branch: starting_base,
        onchange: choose_base,
        project_id: checkout.project_id.clone(),
    });
    let keep_as_draft = use_callback(move |is_on| keep_setting(&app, "gitCreatePrAsDraft", is_on));

    let head_branch = state.push_target.or(state.branch).unwrap_or_default();
    let cancel = close.clone();
    rsx! {
        BaseDialog {
            onclose,
            close_ref: close,
            title: rsx! {
                {t!("Create pull request")}
            },
            subtitle: rsx! {
                span { class: "flex min-w-0 items-center gap-1.5",
                    {subtitle(&pieces(&t!("<0>{headBranch}</0> into <1/>", headBranch = head_branch)), &picker)}
                }
            },
            icon: rsx! {
                Icon { icon: GIT_PULL_REQUEST, size: 16.0, class: "text-fg-muted" }
            },
            class: "w-[480px]",
            trap_focus: true,
            test_id: "git-create-pr-dialog",
            save: DialogSaveAction { onsave: create, disabled: !can_create },
            footer: rsx! {
                DialogFooterActions {
                    oncancel: move |()| cancel.close(),
                    onconfirm: create,
                    confirm_label: t!("Create pull request"),
                    confirm_disabled: !can_create,
                    confirm_test_id: "git-create-pr-confirm",
                    leading: rsx! {
                        FooterSwitch {
                            label: t!("Draft PR", context: "pull request state"),
                            checked: as_draft,
                            onchange: keep_as_draft,
                            test_id: "git-create-pr-draft",
                        }
                    },
                }
            },
            div { class: "space-y-3",
                Field {
                    label: rsx! {
                        {t!("Title", context: "pull request")}
                    },
                    input {
                        r#type: "text",
                        value: title(),
                        oninput: move |event| title.set(event.value()),
                        disabled: creating(),
                        class: FIELD_CONTROL_CLASS,
                        "data-testid": "git-create-pr-title",
                    }
                }
                DraftTextField {
                    label: t!("Description"),
                    value: body(),
                    onchange: move |text| body.set(text),
                    placeholder: t!("Optional", context: "pull request description"),
                    drafting: drafting(),
                    drafting_label: t!("Drafting a description..."),
                    ondraft: can_draft.then_some(draft),
                    draft_tip: t!("Draft a description"),
                    disabled: creating(),
                    test_id: "git-create-pr-body",
                }
            }
        }
    }
}

/// The line under the title. A language can put the two branches in another order.
fn subtitle(line: &[Piece], picker: &Element) -> Element {
    let line = line.iter().map(|piece| match piece {
        Piece::Text(text) => rsx! {
            {text.clone()}
        },
        Piece::Element { name, .. } if name == "1" => picker.clone(),
        Piece::Element { name, inside } if name == "0" => rsx! {
            span { class: "min-w-0 truncate", {subtitle(inside, picker)} }
        },
        Piece::Element { inside, .. } => subtitle(inside, picker),
    });
    rsx! {
        {line}
    }
}
