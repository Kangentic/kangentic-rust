//! What the buttons of a task's window do.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{AgentCommand, OrUnknown, SwimlaneRole, Task};
use kangentic_ui_backlog::issue_links::pending_issue_lookups::track_issue_lookup;
use kangentic_ui_stores::{Shared, rows};
use kangentic_ui_task_detail::TaskDetailHost;
use kangentic_ui_task_detail::task_detail_body::PendingAction;
use kangentic_ui_task_detail::use_branch_config::{BranchConfigState, use_branch_config};
use kangentic_ui_task_detail::use_task_actions::{
    AfterSave, TaskActions, TaskActionsInput, TaskForm, use_task_actions,
};
use kangentic_ui_task_detail::use_task_session_state::{TaskSessionInput, use_task_session_state};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::hooks::put_sessions;
use crate::play::check;
use crate::shared::Host;
use crate::stage::{Drawing, Played, Stage, host, read};

/// `LANES` of `fixtures/record/actions.ts`.
fn lanes() -> Value {
    let lane = |id: &str, position: u8, role: Option<&str>, name: &str| {
        json!({
            "id": id, "name": name, "description": null, "role": role, "position": position, "color": "#000000",
            "icon": null, "is_archived": false, "is_ghost": false, "permission_mode": null, "auto_spawn": false,
            "auto_command": null, "auto_command_mode": "immediate", "plan_exit_target_id": null,
            "agent_override": null, "model_override": null, "effort_override": null, "handoff_context": false,
            "session_target": "main", "session_spawn_strategy": "create_or_resume", "first_message_enabled": false,
            "first_message": null, "first_message_filter": null, "first_message_condition": null,
            "plan_approval": "manual", "max_agents": null, "created_at": "2026-01-01T00:00:00.000Z",
        })
    };
    json!([
        lane("todo", 0, Some("todo"), "To Do"),
        lane("executing", 1, None, "Executing"),
        lane("review", 2, None, "Code Review"),
        lane("done", 3, Some("done"), "Done"),
    ])
}

fn window(stage: &Stage) -> TaskDetailHost {
    stage.listen_to_opened_tasks();
    stage.scene.listen_to_reports();
    TaskDetailHost {
        swimlanes: rows(read(&lanes())).into(),
        ..host(&stage.scene)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Shows {
    task: Task,
    role: Option<SwimlaneRole>,
    #[serde(default)]
    is_archived: bool,
    #[serde(default)]
    owns_os_window: bool,
    #[serde(default)]
    opened_on_form: bool,
}

fn chosen(value: &Value) -> Option<String> {
    let text: Option<String> = read(value);
    text.filter(|text| !text.is_empty())
}

/// Types in the fields of the form, by their names in the original.
fn type_in(form: &mut TaskForm, change: &Value) {
    for (name, value) in change.as_object().unwrap() {
        match name.as_str() {
            "title" => form.title = read(value),
            "description" => form.description = read(value),
            "prUrl" => form.pr_url = read(value),
            "labels" => form.labels = read(value),
            "priority" => form.priority = read(value),
            "agentOverride" => form.agent_override = chosen(value),
            "modelOverride" => form.model_override = chosen(value),
            "effortOverride" => form.effort_override = chosen(value),
            "permissionOverride" => {
                form.permission_mode = chosen(value).map(|mode| OrUnknown::from_text(&mode));
            }
            "profileId" => form.profile_id = read(value),
            "runMode" => form.run_mode = read(value),
            "artifactChanges" => form.artifact_changes = read(value),
            "issueLinkChanges" => form.issue_link_changes = read(value),
            other => unreachable!("{other}"),
        }
    }
}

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

/// What a scene can do in the window it drew last.
struct Window {
    stage: Stage,
    task: Shared<Task>,
    actions: TaskActions,
    branch: Rc<BranchConfigState>,
    form: Signal<TaskForm>,
    is_editing: Signal<bool>,
}

impl Window {
    fn view(&self) -> Value {
        let pending = self.actions.pending_action().map(|pending| match pending {
            PendingAction::Pausing => "pausing",
            PendingAction::Resuming => "resuming",
        });
        let (actions, branch) = (&self.actions, &self.branch);
        json!({
            "asks": [
                actions.asks_to_delete(), actions.asks_to_send_to_backlog(), actions.asks_to_enable_worktree(),
            ],
            "branch": [branch.base_branch, branch.custom_branch_name, branch.use_worktree],
            "isEditing": *self.is_editing.peek(),
            "pending": pending,
            "resumeError": actions.resume_error(),
            "saving": actions.saving(),
            "toasts": self.stage.toasts_in_full(),
            "toggling": actions.toggling(),
        })
    }

    fn act(&self, name: &str, values: &[Value]) {
        let actions = &self.actions;
        let scene = &self.stage.scene;
        let says_yes = || values[0] == true;
        let text = || values[0].as_str().unwrap();
        let (mut form, mut is_editing) = (self.form, self.is_editing);
        match name {
            "type" => type_in(&mut form.write(), &values[0]),
            "branch" => {
                let row = &self.branch.settings;
                if let Some(branch) = values[0].get("baseBranch") {
                    row.set_base_branch(branch.as_str().unwrap());
                }
                if let Some(branch) = values[0].get("customBranchName") {
                    row.set_custom_branch_name(branch.as_str().unwrap());
                }
                if let Some(uses) = values[0].get("useWorktree") {
                    row.set_use_worktree(uses.as_bool());
                }
            }
            "edit" => is_editing.set(true),
            "form" => scene.note(form_line(&form.peek())),
            "lookUp" => {
                let found = scene.call(vec!["call".into(), "host.lookUp".into()]);
                drop(track_issue_lookup(&self.task.id, async {
                    found.await.ok().and_then(|link| read(&link))
                }));
            }
            "openToast" => {
                let shown = self.stage.fake.toasts.get();
                let index: usize = read(&values[0]);
                if let Some(open) = &shown.toasts[index].on_open {
                    open.run();
                }
            }
            "toggle" => drop(actions.toggle()),
            "reset" => drop(actions.reset_session()),
            "command" => {
                let command = json!({
                    "name": text(), "displayName": text(), "description": "", "argumentHint": "", "source": "command",
                });
                drop(actions.select_command(&read::<AgentCommand>(&command)));
            }
            "moveTo" => drop(actions.move_to(text(), values.get(1) == Some(&json!(true)))),
            "cancel" => actions.cancel(&self.branch),
            "save" => {
                let ran = Rc::clone(scene);
                let then = match values.first().and_then(Value::as_str) {
                    Some("close") => AfterSave::Close,
                    Some("run") => AfterSave::Run(Callback::new(move |()| ran.note(json!(["ran"])))),
                    _ => AfterSave::Stay,
                };
                drop(actions.save(then));
            }
            "enableWorktree" => drop(actions.enable_worktree()),
            "keepWithoutWorktree" => actions.keep_without_worktree(),
            "askToDelete" => actions.set_asks_to_delete(says_yes()),
            "askToSend" => actions.set_asks_to_send_to_backlog(says_yes()),
            "sendToBacklog" => drop(actions.send_to_backlog()),
            "sendNow" => drop(actions.send_to_backlog_now()),
            "archive" => drop(actions.archive()),
            "delete" => {
                let deleting = actions.delete(says_yes());
                let hears = Rc::clone(scene);
                Host::spawn(
                    &**scene,
                    Box::pin(async move {
                        if let Err(error) = deleting.await {
                            hears.note(json!(["rejected", error.message]));
                        }
                    }),
                );
            }
            other => unreachable!("{other}"),
        }
    }
}

fn draw(props: &Value, stage: &Stage) -> Drawing {
    let shows: Shows = read(props);
    let form = use_signal(|| TaskForm::of(&shows.task));
    let is_editing = use_signal(|| false);
    let is_in_todo = shows.role == Some(SwimlaneRole::Todo);
    // Asks nothing of git: what the row asks is recorded in `ui-hooks`.
    let branch = Rc::new(use_branch_config(&shows.task, &form.read().title, false, false));
    let task = Shared::new(shows.task);
    let session = use_task_session_state(TaskSessionInput {
        task: task.clone(),
        is_editing: is_editing(),
        is_archived: shows.is_archived,
        is_in_todo,
        current_swimlane_role: shows.role,
        dormant: false,
    });
    let closes = Rc::clone(&stage.scene);
    let input = TaskActionsInput {
        task: task.clone(),
        onclose: use_callback(move |()| closes.note(json!(["closed"]))),
        owns_os_window: shows.owns_os_window,
        opened_on_form: shows.opened_on_form,
        form,
        is_editing,
        session,
        is_archived: shows.is_archived,
        is_in_todo,
    };
    let window = Rc::new(Window {
        stage: stage.clone(),
        task,
        actions: use_task_actions(input, &branch),
        branch,
        form,
        is_editing,
    });
    let shown = Rc::clone(&window);
    (
        Rc::new(move || shown.view()),
        Rc::new(move |name, values| window.act(name, values)),
    )
}

fn step(stage: &Stage, name: &str, values: &[Value]) {
    match name {
        "sessions" => put_sessions(stage, values),
        "toasts" => stage.scene.note(json!([stage.toasts_in_full()])),
        "skipDeleteConfirm" => {
            let skips = values[0] == true;
            drop(stage.fake.app.configs.store().set(|state| {
                state.config.change(|config| config.skip_delete_confirm = skips);
            }));
        }
        other => unreachable!("{other}"),
    }
}

fn check_actions(fixture: &str) {
    let played = Played {
        hook: draw,
        step,
        host: window,
    };
    check(fixture, played);
}

#[test]
fn a_session_pauses_and_resumes() {
    check_actions("action-toggles");
}

#[test]
fn a_task_moves_and_goes() {
    check_actions("action-moves");
}

#[test]
fn a_form_is_saved() {
    check_actions("action-saves");
}
