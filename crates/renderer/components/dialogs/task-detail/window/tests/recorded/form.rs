//! The form that changes a task. The components here are those of `fixtures/record/form.tsx`.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::Task;
use kangentic_ui_common::issue_links::issue_links_focus::request_issue_links_focus;
use kangentic_ui_stores::Shared;
use kangentic_ui_task_detail::task_detail_body::use_attachments::use_attachments;
use kangentic_ui_task_detail::task_detail_body::use_branch_config::use_branch_config;
use kangentic_ui_task_detail::use_task_actions::TaskForm;
use kangentic_ui_task_detail::{TaskDetailEditForm, TaskDetailHostProvider};
use serde_json::{Value, json};

use super::header::use_changed_host;
use super::shared::elsewhere::part;
use super::stage::{Shown, Stage, read};

/// What a form holds, by the names of the original.
pub fn form_line(form: &TaskForm) -> Value {
    json!(["form", {
        "agentOverride": form.agent_override.clone().unwrap_or_default(),
        "artifactChanges": form.artifact_changes,
        "description": form.description,
        "effortOverride": form.effort_override.clone().unwrap_or_default(),
        "issueLinkChanges": form.issue_link_changes,
        "labels": form.labels,
        "modelOverride": form.model_override.clone().unwrap_or_default(),
        "permissionOverride": form.permission_mode.as_ref().map_or_else(|| json!(""), |mode| json!(mode)),
        "prUrl": form.pr_url,
        "priority": form.priority,
        "profileId": form.profile_id,
        "runMode": form.run_mode,
        "title": form.title,
    }])
}

#[component]
fn Form(with: Value) -> Element {
    let host = use_changed_host(&with["host"]);
    rsx! {
        TaskDetailHostProvider { value: host, Holds { with } }
    }
}

/// Holds what is typed, as the window does.
#[component]
fn Holds(with: Value) -> Element {
    let task: Task = read(&with["task"]);
    let form = use_signal(|| TaskForm::of(&task));
    let attachments = use_attachments(&task.id);
    // Asks nothing of git: what the row asks is recorded in `ui-hooks`.
    let branch_config = Rc::new(use_branch_config(&task, &form.read().title, false, false));
    let mut held = form_line(&form.read())[1].clone();
    let shown = held.as_object_mut().unwrap();
    shown.shift_remove("description");
    let preview = attachments
        .preview()
        .map(|preview| preview.filename.clone());
    shown.insert("preview".to_owned(), json!(preview));
    let is = |name: &str| with[name] == true;
    rsx! {
        if !is("isClosed") {
            TaskDetailEditForm {
                task: Shared::new(task),
                form,
                attachments,
                branch_config,
                is_session_active: is("isSessionActive"),
                is_archived: is("isArchived"),
                is_in_todo: is("isInTodo"),
            }
        }
        {part("Form", held, None)}
    }
}

fn step(stage: &Stage, name: &str, values: &[Value]) {
    match name {
        "agents" => drop(
            stage
                .scene
                .agents
                .replace((read(&values[0]), read(&values[1]))),
        ),
        "askForIssues" => request_issue_links_focus("task-1"),
        "toasts" => stage.scene.note(json!(["toasts", stage.toasts()])),
        other => unreachable!("{other}"),
    }
}

pub const FORM: Shown = Shown {
    view: |with| {
        rsx! {
            Form { with: with.clone() }
        }
    },
    step,
};

#[test]
fn the_form_of_a_task_is_the_one_of_the_original() {
    super::play::check_drawn("task-detail-edit-form", FORM);
}

#[test]
fn the_form_holds_the_issues_that_are_added_and_removed() {
    super::play::check_drawn("edit-form-issues", FORM);
}
