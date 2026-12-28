//! What a person does with git from a task. The components here are those of `fixtures/record/git.tsx`.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{
    ActivityReason, ActivityState, AppConfig, GitActionTarget, GitStageFilesInputPaths, Project,
    Session, Task,
};
use kangentic_ui_stores::Shared;
use kangentic_ui_task_detail::git::git_badge::{changes_badge_kind, changes_facts};
use kangentic_ui_task_detail::git::git_menu_items::GitMenuItems;
use kangentic_ui_task_detail::git::use_git_actions::{GitCheckout, use_git_actions};
use kangentic_ui_task_detail::git::use_staging_actions::{DiscardRestoresTo, use_staging_actions};
use serde_json::{Value, json};

use crate::shared::elsewhere::part;
use crate::stage::{Scene, Shown, Stage, read};

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn checkout(value: &Value) -> Option<GitCheckout> {
    value.is_object().then(|| GitCheckout {
        target: read::<GitActionTarget>(&value["target"]),
        project_id: text(&value["projectId"]),
        project_path: read(&value["projectPath"]),
        worktree_path: text(&value["worktreePath"]),
        base_branch: read(&value["baseBranch"]),
        task: read::<Option<Task>>(&value["task"]).map(Shared::new),
        session_id: text(&value["sessionId"]),
    })
}

#[component]
fn Actions(with: Value) -> Element {
    let scene = use_context::<Rc<Scene>>();
    let git = use_git_actions(checkout(&with["checkout"]), with["enabled"] != false);
    let pr_fix_count = usize::try_from(with["prFixCount"].as_u64().unwrap_or_default()).unwrap();
    let pr_ready = with["prReady"] == true;
    let state = git.state.as_ref();
    let facts = changes_facts(pr_fix_count, pr_ready, state);
    let shown = json!({
        "available": git.available,
        "nextStep": git.next_step,
        "busy": git.busy,
        "disabledReason": git.disabled_reason,
        "commitDisabledReason": git.commit_disabled_reason,
        "pushDisabledReason": git.push_disabled_reason,
        "pullDisabledReason": git.pull_disabled_reason,
        "pushTip": git.push_tip,
        "pullTip": git.pull_tip,
        "createPullRequestDisabledReason": git.create_pull_request_disabled_reason,
        "isKnown": state.is_some(),
        "badge": changes_badge_kind(pr_fix_count, pr_ready, state).map(|kind| format!("{kind:?}").to_lowercase()),
    });
    rsx! {
        {part("Git", shown, None)}
        for fact in facts {
            p { "data-testid": fact.id, {fact.icon} {fact.label} }
        }
        GitMenuItems { git: git.clone(), onclose: move |()| scene.note(json!(["closed"])) }
        button { "data-testid": "commit", onclick: move |_| git.open_commit.call(()) }
        button { "data-testid": "push", onclick: move |_| git.push.call(()) }
        button { "data-testid": "pull", onclick: move |_| git.pull_pull_request.call(()) }
        button { "data-testid": "create", onclick: move |_| git.open_create_pull_request.call(()) }
        {git.dialogs}
    }
}

#[component]
fn Staging(with: Value) -> Element {
    let scene = use_context::<Rc<Scene>>();
    let changed = use_callback(move |()| scene.note(json!(["changed"])));
    let staging = use_staging_actions(
        checkout(&with["checkout"]),
        with["gitBusy"] == true,
        changed,
    );
    let shown = json!({
        "available": staging.available,
        "busy": staging.busy,
        "disabledReason": staging.disabled_reason,
    });
    let stage = move |paths: Value, staged: bool| {
        let paths: GitStageFilesInputPaths = read(&paths);
        staging.stage.call((paths, staged));
    };
    let discard = move |path: &str, to: DiscardRestoresTo| {
        staging.request_discard.call((path.to_owned(), to))
    };
    rsx! {
        {part("Staging", shown, None)}
        button { "data-testid": "stage", onclick: move |_| stage(json!(["src/a.ts", "b.ts"]), true) }
        button { "data-testid": "unstage-all", onclick: move |_| stage(json!("all"), false) }
        button { "data-testid": "stage-none", onclick: move |_| stage(json!([]), true) }
        button { "data-testid": "discard-commit", onclick: move |_| discard("src/deep/a.ts", DiscardRestoresTo::Commit) }
        button { "data-testid": "discard-staged", onclick: move |_| discard("b.ts", DiscardRestoresTo::Staged) }
        button { "data-testid": "discard-deleted", onclick: move |_| discard("src/new.ts", DiscardRestoresTo::Deleted) }
        {staging.dialogs}
    }
}

/// The settings with those of `change` in place of theirs.
fn changed_config(config: &AppConfig, change: &Value) -> Shared<AppConfig> {
    let mut config = serde_json::to_value(config).unwrap();
    for (name, value) in change.as_object().unwrap() {
        match name.as_str() {
            "automation" | "agentList" => {}
            "defaultBaseBranch" => config["git"][name] = value.clone(),
            _ => config[name] = value.clone(),
        }
    }
    Shared::new(read(&config))
}

fn step(stage: &Stage, name: &str, values: &[Value]) {
    let app = &stage.fake.app;
    match name {
        "config" => drop(app.configs.store().set(|state| {
            state.config = changed_config(&state.config, &values[0]);
            let mut global = serde_json::to_value(&*state.global_config).unwrap();
            global.as_object_mut().unwrap().shift_remove("automation");
            if let Some(automation) = values[0].get("automation") {
                global["automation"] = automation.clone();
            }
            state.global_config = Shared::new(read(&global));
            let agents = values[0].get("agentList");
            state.agent_list = Shared::new(agents.map(read).unwrap_or_default());
        })),
        "projects" => drop(app.projects.set(|state| {
            let projects: Vec<Project> = read(&values[0]);
            state.projects = Shared::new(projects.into_iter().map(Shared::new).collect());
        })),
        "agent" => drop(app.replica.set(|state| {
            let agent = &values[0];
            let activity: Option<ActivityState> = read(&agent["activity"]);
            let activity = activity.map(|activity| ("s1".to_owned(), activity));
            state.session_activity = Shared::new(activity.into_iter().collect());
            // The original reads the kind alone, so the scenes give no more. Here a reason is whole.
            let reason: Option<ActivityReason> = agent.get("reason").map(|reason| {
                let mut whole = json!({ "since": 0, "ids": [] });
                whole.as_object_mut().unwrap().extend(reason.as_object().unwrap().clone());
                read(&whole)
            });
            let reason = reason.map(|reason| ("s1".to_owned(), Shared::new(reason)));
            state.session_activity_reason = Shared::new(reason.into_iter().collect());
            let session = agent.get("status").map(|status| {
                let session: Session = read(&json!({
                    "id": "s1", "taskId": "task-1", "projectId": "p1", "pid": 7, "status": status, "shell": "bash",
                    "cwd": "/mock/wt", "startedAt": "2026-10-20T17:00:00.000Z", "exitCode": null, "resuming": false, "agentSessionId": null,
                }));
                Shared::new(session)
            });
            state.sessions = Shared::new(session.into_iter().collect());
        })),
        "toasts" => stage.scene.note(json!(["toasts", stage.toasts()])),
        "openToast" => {
            let toasts = stage.fake.toasts.get();
            toasts.toasts.last().unwrap().on_open.as_ref().unwrap().run();
        }
        other => unreachable!("{other}"),
    }
}

pub const ACTIONS: Shown = Shown {
    view: |with| {
        rsx! {
            Actions { with: with.clone() }
        }
    },
    step,
};

pub const STAGING: Shown = Shown {
    view: |with| {
        rsx! {
            Staging { with: with.clone() }
        }
    },
    step,
};

#[test]
fn the_git_actions_of_a_checkout_are_those_of_the_original() {
    crate::play::check_drawn("git-actions", ACTIONS);
}

#[test]
fn the_files_of_a_checkout_are_staged_and_discarded_as_in_the_original() {
    crate::play::check_drawn("staging-actions", STAGING);
}

/// `6 * 20 + 18`, and `14 * 20 + 18`: the bounds of `DraftTextField.tsx`.
#[test]
fn a_draft_is_as_high_as_its_text_between_six_and_fourteen_lines() {
    use kangentic_ui_task_detail::git::draft_text_field::field_height;

    assert_eq!(field_height(0), 138);
    assert_eq!(field_height(136), 138);
    assert_eq!(field_height(137), 139);
    assert_eq!(field_height(296), 298);
    assert_eq!(field_height(297), 298);
}
