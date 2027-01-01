//! The form that changes a task: `TaskDetailEditForm.tsx`.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::board::task_description_limit::task_description_overage;
use kangentic_shared_types::{Number, Task, TaskArtifactChanges};
use kangentic_ui_backlog::issue_links::issue_link_draft::IssueLinkEdit;
use kangentic_ui_backlog::issue_links::issues_field::IssuesField;
use kangentic_ui_common::dialogs::attachment_chip_strip::{
    AttachmentChipItem, AttachmentChipStrip,
};
use kangentic_ui_common::dialogs::attachment_utils::is_image_media_type;
use kangentic_ui_common::dialogs::priority_labels_row::PriorityLabelsRow;
use kangentic_ui_common::fields::field::{FIELD_CONTROL_CLASS, Field};
use kangentic_ui_common::page;
use kangentic_ui_common::text::description_editor::DescriptionEditor;
use kangentic_ui_common::text::name_from_prompt_button::NameFromPromptButton;
use kangentic_ui_stores::Shared;

use crate::app::use_task_detail_app;
use crate::elsewhere::{
    AdvancedOverrides, ArtifactsField, BranchName, TaskBranchRow, TaskOverrides,
};
use crate::task_detail_body::use_attachments::{AttachmentWithPreview, AttachmentsState};
use crate::task_detail_body::use_branch_config::BranchConfigState;
use crate::task_detail_host::use_task_detail_host;
use crate::use_task_actions::TaskForm;

fn chip(attachment: &AttachmentWithPreview) -> AttachmentChipItem {
    AttachmentChipItem {
        id: attachment.file.id.clone(),
        filename: attachment.file.filename.clone(),
        media_type: attachment.file.media_type.clone(),
        preview_url: attachment.preview_url.clone(),
    }
}

/// The files of the task. They are a component of their own, because a picture is a text of up to 13 MB, which would
/// be copied and compared with each letter typed in the form.
#[component]
fn SavedFiles(attachments: AttachmentsState) -> Element {
    let saved = attachments.use_saved();
    let onopen = {
        let (attachments, saved) = (attachments.clone(), Rc::clone(&saved));
        move |id: String| {
            let Some(attachment) = saved.iter().find(|attachment| attachment.file.id == id) else {
                return;
            };
            if is_image_media_type(&attachment.file.media_type) {
                attachments.open_preview(attachment);
            } else {
                drop(attachments.open_external(attachment));
            }
        }
    };
    rsx! {
        AttachmentChipStrip {
            attachments: saved.iter().map(chip).collect::<Vec<_>>(),
            onopen,
            onremove: move |id: String| drop(attachments.remove(&id)),
        }
    }
}

fn overrides_of(form: &TaskForm) -> TaskOverrides {
    TaskOverrides {
        run_mode: form.run_mode.clone(),
        profile_id: form.profile_id.clone(),
        agent_override: form.agent_override.clone(),
        model_override: form.model_override.clone(),
        effort_override: form.effort_override.clone(),
        permission_mode: form.permission_mode.clone(),
    }
}

/// Everything typed here goes in `form`, which the window holds and [`use_task_actions`] saves.
///
/// [`use_task_actions`]: crate::use_task_actions::use_task_actions
#[component]
pub fn TaskDetailEditForm(
    task: Shared<Task>,
    form: Signal<TaskForm>,
    attachments: AttachmentsState,
    branch_config: Rc<BranchConfigState>,
    is_session_active: bool,
    is_archived: bool,
    is_in_todo: bool,
) -> Element {
    let mut form = form;
    let (app, host) = (use_task_detail_app(), use_task_detail_host());
    let set_title = use_callback(move |title: String| form.write().title = title);
    let set_artifacts =
        use_callback(move |changes: TaskArtifactChanges| form.write().artifact_changes = changes);
    let set_overrides = use_callback(move |overrides: TaskOverrides| {
        let mut form = form.write();
        form.run_mode = overrides.run_mode;
        form.profile_id = overrides.profile_id;
        form.agent_override = overrides.agent_override;
        form.model_override = overrides.model_override;
        form.effort_override = overrides.effort_override;
        form.permission_mode = overrides.permission_mode;
    });
    let set_branch_name = use_callback({
        let settings = branch_config.settings.clone();
        move |name: String| settings.set_custom_branch_name(&name)
    });
    let set_base_branch = use_callback({
        let settings = branch_config.settings.clone();
        move |branch: String| settings.set_base_branch(&branch)
    });
    let set_use_worktree = use_callback({
        let settings = branch_config.settings.clone();
        move |uses: bool| settings.set_use_worktree(Some(uses))
    });

    // What starts the agent can be changed only while none runs.
    let can_change_start = !is_session_active && !is_archived;
    let branch_row = |name: BranchName, show_worktree: bool| {
        app.elsewhere.task_branch_row(TaskBranchRow {
            name,
            base_branch: branch_config.base_branch.clone(),
            onbasebranch: set_base_branch,
            default_base_branch: branch_config.default_base_branch.clone(),
            effective_worktree: branch_config.effective_worktree,
            onuseworktree: set_use_worktree,
            show_worktree,
            worktree_blocker: branch_config.blocker,
        })
    };
    let shown = form.read().clone();
    let mention_search_cwd = task
        .worktree_path
        .clone()
        .or_else(|| Some(host.project_path.clone()).filter(|path| !path.is_empty()));
    let (over, leave, drops, pastes) = (
        attachments.clone(),
        attachments.clone(),
        attachments.clone(),
        attachments.clone(),
    );
    rsx! {
        div {
            class: "space-y-3 relative flex flex-col flex-1",
            ondragover: move |event| over.drag_over(&event),
            ondragleave: move |event| leave.drag_leave(&event),
            ondrop: move |event| drops.drop_files(&event),
            div { class: "flex items-center gap-2",
                input {
                    onmounted: move |event| {
                        if let Some(input) = page::mounted(&event) {
                            page::focus(&input);
                        }
                    },
                    r#type: "text",
                    placeholder: t!("Task title"),
                    value: shown.title.clone(),
                    oninput: move |event| set_title.call(event.value()),
                    class: "flex-1 min-w-0 bg-surface-control border border-edge-input rounded px-3 py-2 text-sm text-fg placeholder-fg-faint focus:outline-none focus:border-accent",
                }
                NameFromPromptButton { description: shown.description.clone(), ontitle: set_title }
            }
            DescriptionEditor {
                value: shown.description.clone(),
                onchange: move |description| form.write().description = description,
                onpaste: move |event| pastes.paste(&event),
                test_id: "task-description",
                mention_search_cwd,
                class: "flex-1",
                compact: true,
            }
            {
                let overage = task_description_overage(&shown.description, Some(&task.description));
                app.elsewhere.description_limit_note(overage)
            }
            SavedFiles { attachments: attachments.clone() }
            PriorityLabelsRow {
                priority: shown.priority.as_i64().unwrap_or_default(),
                onprioritychange: move |priority: i64| form.write().priority = Number::from(priority),
                labels: shown.labels.clone(),
                onlabelschange: move |labels| form.write().labels = labels,
                test_id_prefix: "task-",
            }
            // A task in To Do has no pull request yet. After it, its branch has the name it has.
            if is_in_todo {
                if can_change_start {
                    {
                        let name = BranchName::Typed {
                            name: branch_config.custom_branch_name.clone(),
                            onchange: set_branch_name,
                            placeholder: branch_config.branch_placeholder.clone(),
                            error: branch_config.branch_name_error.map(|error| error.show()),
                            hint: branch_config.branch_hint.clone(),
                        };
                        branch_row(name, branch_config.worktrees_enabled)
                    }
                }
            } else {
                div { class: "flex gap-3", "data-testid": "task-git-row",
                    if can_change_start {
                        div { class: "min-w-0 flex-1",
                            {
                                let name = BranchName::Fixed(task.branch_name.clone());
                                branch_row(name, branch_config.offers_worktree_past_todo)
                            }
                        }
                    }
                    Field {
                        label: rsx! {
                            {t!("Pull request")}
                        },
                        class: "min-w-0 flex-1",
                        input {
                            r#type: "url",
                            placeholder: "https://github.com/owner/repo/pull/123",
                            value: shown.pr_url.clone(),
                            oninput: move |event| form.write().pr_url = event.value(),
                            class: FIELD_CONTROL_CLASS,
                            "data-testid": "pr-url-input",
                        }
                    }
                }
            }
            {
                app.elsewhere
                    .artifacts_field(ArtifactsField {
                        task_id: task.id.clone(),
                        artifacts: task.artifacts.clone(),
                        changes: shown.artifact_changes.clone(),
                        onchange: set_artifacts,
                    })
            }
            IssuesField {
                task_id: task.id.clone(),
                project_id: Some(host.project_id.clone()).filter(|id| !id.is_empty()),
                issue_links: task.issue_links.clone(),
                changes: shown.issue_link_changes.clone(),
                onchange: move |edit: IssueLinkEdit| {
                    let changes = edit.apply(&form.peek().issue_link_changes);
                    form.write().issue_link_changes = changes;
                },
            }
            if can_change_start {
                {
                    app.elsewhere
                        .advanced_overrides(AdvancedOverrides {
                            swimlane_id: task.swimlane_id.clone(),
                            overrides: overrides_of(&shown),
                            onchange: set_overrides,
                        })
                }
            }
            if attachments.is_drag_over() {
                div { class: "absolute inset-0 bg-accent/10 border-2 border-dashed border-accent rounded-lg flex items-center justify-center z-10 pointer-events-none",
                    span { class: "text-sm text-accent-fg font-medium", {t!("Drop files here")} }
                }
            }
        }
    }
}
