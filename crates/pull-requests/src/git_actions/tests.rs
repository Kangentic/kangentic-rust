//! The git actions against what `fixtures/record-targets.ts` recorded.

use std::path::Path;
use std::sync::Arc;

use futures_util::future::join_all;
use kangentic_agent_common::Platform;
use kangentic_git_core::Git;
use kangentic_port_fixtures::load;
use kangentic_pty_lifecycle::turn_settled::SessionTurns;
use kangentic_shared_types::{ActivityState, GitActionTarget, GitStageFilesInput, Session};
use serde_json::{Value, json};

use super::action_target::{
    GitActionError, GitActionSessions, GitActions, GitActionsParts, ResolvedGitTarget,
};
use super::stage_files::{checked_paths, staging_args};
use crate::test_support::board::{BoardWorld, in_place, links_of, read};
use crate::test_support::play::{Step, World, outcome_of, replay_with};
use crate::test_support::{Answer, ScriptedGit};

/// The sessions of a recording.
struct Sessions(Vec<Value>);

impl Sessions {
    fn of(&self, session_id: &str) -> &Value {
        self.0.iter().find(|session| session["id"] == session_id).unwrap()
    }
}

impl SessionTurns for Sessions {
    fn activity(&self, session_id: &str) -> Option<ActivityState> {
        let activity = &self.of(session_id)["activity"];
        activity.is_string().then(|| read(activity.clone()))
    }

    fn is_turn_held_by_background_work(&self, session_id: &str) -> bool {
        self.of(session_id)["held"] == true
    }
}

impl GitActionSessions for Sessions {
    fn list(&self) -> Vec<Session> {
        let whole = |session: &Value| {
            let mut whole = json!({ "pid": null, "shell": "", "startedAt": "", "exitCode": null, "resuming": false, "agentSessionId": null });
            let columns = session.as_object().unwrap().clone();
            whole.as_object_mut().unwrap().extend(columns);
            read(whole)
        };
        self.0.iter().map(whole).collect()
    }

    fn command_cwd(&self, session_id: &str) -> Option<String> {
        self.of(session_id)["commandCwd"].as_str().map(str::to_owned)
    }

    fn live_session_of_task(&self, task_id: &str) -> Option<String> {
        let is_live = |session: &&Value| session["status"] == "running" || session["status"] == "queued";
        let mut live = self.0.iter().filter(is_live);
        let session = live.find(|session| session["taskId"] == task_id)?;
        Some(session["id"].as_str().unwrap().to_owned())
    }
}

/// The git actions of a board, which is `given` of `record-targets.ts`.
fn actions_of(given: &Value, git: Git) -> (Arc<BoardWorld>, GitActions) {
    let mut board = given.clone();
    if let Some(base) = given.get("base") {
        board["git"] = json!({ "defaultBaseBranch": base });
    }
    let world = BoardWorld::open(&board);
    if let Some(open) = given.get("open") {
        *world.current.lock().unwrap() = open.as_str().map(str::to_owned);
    }
    let sessions = in_place(&given["sessions"], &world.root);
    let actions = GitActions::new(GitActionsParts {
        links: links_of(&world, git),
        sessions: Arc::new(Sessions(sessions.as_array().cloned().unwrap_or_default())),
    });
    (world, actions)
}

fn told(error: &GitActionError) -> Value {
    match error {
        GitActionError::Refused(error) => {
            json!({ "name": "RefusalError", "message": error.to_string(), "output": null })
        }
        other => panic!("{other:?}"),
    }
}

fn no_git() -> Git {
    ScriptedGit::remote(|line| panic!("{line}")).git
}

/// `at` of the recorder: a checkout, of the task of a worktree when it has a branch.
fn at(actions: &GitActions, directory: &str, branch: Option<&str>) -> ResolvedGitTarget {
    let target = GitActionTarget::Terminal {
        slot: "one".to_owned(),
    };
    let mut resolved = actions.resolve_git_target(target, Some("p")).unwrap();
    directory.clone_into(&mut resolved.directory);
    if let Some(branch) = branch {
        let board = json!({ "tasks": [{ "id": "t", "worktree_path": directory, "branch_name": branch }] });
        let target = GitActionTarget::Task {
            task_id: "t".to_owned(),
        };
        resolved.task = actions_of(&board, no_git())
            .1
            .resolve_git_target(target, Some("p"))
            .unwrap()
            .task;
    }
    resolved
}

#[test]
fn finds_the_checkout_of_a_target() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "resolve-git-target") {
        let (world, actions) = actions_of(&case.argument(0), no_git());
        let project_id = case.argument::<Option<String>>(2);
        let resolved = actions.resolve_git_target(case.argument(1), project_id.as_deref());
        let resolved = resolved.map(|resolved| {
            json!({
                "target": resolved.target,
                "projectId": resolved.project_id,
                "projectPath": resolved.project_path,
                "directory": resolved.directory,
                "baseBranch": resolved.base_branch,
                "sessionId": resolved.session_id,
                "task": resolved.task.map(|task| task.id),
            })
        });
        let outcome = outcome_of(resolved, told)
            .to_string()
            .replace(&world.root, "/repo");
        case.assert_returns(&serde_json::from_str::<Value>(&outcome).unwrap());
    }
}

#[test]
fn waits_for_the_agent_of_the_checkout() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "target-ready") {
        let (world, actions) = actions_of(&case.argument(0), no_git());
        let mut resolved = at(&actions, &world.root, Some("work"));
        match case.argument::<Option<Value>>(3) {
            None => resolved.task = None,
            Some(columns) => {
                let task = resolved.task.as_mut().unwrap();
                task.worktree_path = columns["worktree_path"].as_str().map(str::to_owned);
                task.branch_name = columns["branch_name"].as_str().map(str::to_owned);
            }
        }
        let branch = case.argument::<Option<String>>(2);
        let ready = actions.assert_target_ready(&resolved, branch.as_deref());
        case.assert_returns(&outcome_of(ready.map(|()| Value::Null), told));
    }
}

#[test]
fn checks_paths_like_the_original() {
    for platform in [Platform::Windows, Platform::Linux] {
        let recording = format!("checked-paths-{platform}");
        for case in load(env!("CARGO_MANIFEST_DIR"), &recording) {
            case.assert_result(&checked_paths(&case.argument::<Vec<String>>(0), platform));
        }
    }
}

#[test]
fn tells_git_what_to_stage() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "staging-args") {
        let input: GitStageFilesInput = read(json!({
            "paths": case.argument::<Value>(0),
            "staged": case.argument::<bool>(1),
        }));
        case.assert_returns(&staging_args(&input, case.argument(2), Platform::Linux).unwrap());
    }
}

async fn staging(_world: Arc<World>, git: Git) -> GitActions {
    actions_of(&json!({ "tasks": [] }), git).1
}

/// `step` of the recorder.
async fn answer(actions: &GitActions, step: &Step) -> Result<Value, GitActionError> {
    let checkout = |branch: Option<String>| at(actions, "/repo", branch.as_deref());
    Ok(match step.method.as_str() {
        "stage" => {
            let resolved = checkout(step.given(1));
            actions.stage_files_in_target(&resolved, &step.given(0)).await?;
            Value::Null
        }
        "snapshot" => {
            let file: String = step.given(0);
            json!(actions.snapshot_file_in_target(&checkout(None), &file).await?)
        }
        "discard" => {
            let resolved = checkout(step.given(1));
            actions.discard_file_in_target(&resolved, &step.given(0)).await?;
            Value::Null
        }
        "during" => {
            let directory = step.given::<Option<String>>(1);
            let inner = Step::of(step.given(0));
            let work = Box::pin(answer(actions, &inner));
            let directory = directory.as_deref().unwrap_or("/repo");
            actions.with_directory_action(directory, work).await?
        }
        "together" => {
            let steps: Vec<Step> = step.given.iter().cloned().map(Step::of).collect();
            let all = steps
                .iter()
                .map(async |step| outcome_of(answer(actions, step).await, told));
            Box::pin(join_all(all)).await.into()
        }
        other => panic!("{other}"),
    })
}

async fn run(actions: &GitActions, step: &Step, _world: &World) -> Value {
    outcome_of(answer(actions, step).await, told)
}

#[tokio::test]
async fn stages_and_unstages() {
    replay_with("stage-files", staging, run).await;
}

#[tokio::test]
async fn reads_a_file_as_the_user_sees_it() {
    replay_with("snapshot-file", staging, run).await;
}

#[tokio::test]
async fn discards_only_what_the_user_saw() {
    replay_with("discard-file", staging, run).await;
}

fn everything() -> GitStageFilesInput {
    read(json!({ "paths": "all", "staged": true }))
}

#[tokio::test]
async fn refuses_a_folder_that_is_gone() {
    let git = ScriptedGit::local(|line| panic!("{line}")).git;
    let (world, actions) = actions_of(&json!({ "tasks": [] }), git);
    let gone = format!("{}/gone", world.root);
    assert!(!Path::new(&gone).exists());
    let resolved = at(&actions, &gone, None);
    let staged = actions.stage_files_in_target(&resolved, &everything()).await;
    let ready = actions.assert_target_ready(&resolved, Some("work"));
    for refusal in [staged, ready] {
        assert_eq!(refusal.unwrap_err().to_string(), "The folder is gone");
    }
}

#[tokio::test(start_paused = true)]
async fn gives_up_on_a_git_that_does_not_end() {
    let git = ScriptedGit::local(|_| Answer::Never).git;
    let (world, actions) = actions_of(&json!({ "tasks": [] }), git);
    let resolved = at(&actions, &world.root, None);
    let staged = actions.stage_files_in_target(&resolved, &everything()).await;
    assert_eq!(staged.unwrap_err().to_string(), "Git did not finish in time");
    // The next one gets its turn, and nobody waits for a folder that nobody uses.
    assert!(actions.staging().is_empty());
}
