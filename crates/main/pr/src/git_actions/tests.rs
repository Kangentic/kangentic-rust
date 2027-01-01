//! The git actions against what `fixtures/record-targets.ts` recorded.

mod real_git;

use std::path::Path;
use std::sync::Arc;

use futures_util::future::join_all;
use kangentic_agent_common::Platform;
use kangentic_git_core::Git;
use kangentic_git_worktrees::state::work_state::GitWorkDetail;
use kangentic_port_fixtures::load;
use kangentic_shared_types::{GitActionTarget, GitCreatePullRequestInput, GitStageFilesInput};
use serde_json::{Value, json};

use super::action_target::{GitActionError, GitActions, ResolvedGitTarget, refused};
use super::commit_and_push::{StepOutcome, push_destination};
use super::failure::GitActionFailure;
use super::stage_files::{checked_paths, staging_args};
use crate::test_support::agents::delivery_of;
use crate::test_support::board::{self, BoardWorld, read, replay_board, told};
use crate::test_support::play::{Step, World, outcome_of, replay_with};
use crate::test_support::{Answer, ScriptedGit};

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
    let actions = board::actions_of(&world, git);
    (world, actions)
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
        let board =
            json!({ "tasks": [{ "id": "t", "worktree_path": directory, "branch_name": branch }] });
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

/// `work` of the recorder: a checkout on `work`, with nothing staged and a remote, unless it says otherwise.
fn work_of(more: &Value) -> GitWorkDetail {
    let text = |name: &str| more[name].as_str().map(str::to_owned);
    let or = |name: &str, usual: Value| more.get(name).cloned().unwrap_or(usual);
    let remote = or("pushRemote", "origin".into());
    GitWorkDetail {
        state: read(json!({
            "branch": or("branch", "work".into()),
            "onBaseBranch": false,
            "uncommittedFileCount": 0,
            "stagedFileCount": or("stagedFileCount", 0.into()),
            "conflictedFileCount": 0,
            "unpushedCommitCount": 0,
            "aheadOfBaseCount": 0,
            "addsNothingToBase": false,
            "hasRemote": true,
            "pushTarget": more["pushTarget"],
            "pushRepository": more["pushRepository"],
            "pushBlockedBy": null,
            "pullRequestAhead": false,
            "canCreatePullRequest": false,
            "createPullRequestBlocked": null,
        })),
        push_remote: remote.as_str().map(str::to_owned),
        push_url: text("pushUrl"),
        pull_request_head_sha: text("pullRequestHeadSha"),
    }
}

/// A failure as the original writes it.
fn failure_json(outcome: StepOutcome) -> Value {
    match outcome {
        None => Value::Null,
        Some(GitActionFailure::User { step, message }) => {
            json!({ "for": "user", "step": step, "message": message })
        }
        Some(GitActionFailure::Agent { step, output }) => {
            json!({ "for": "agent", "step": step, "output": output })
        }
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
        "commit" => {
            let work = work_of(&step.given(0));
            let message: String = step.given(1);
            failure_json(actions.commit_changes("/repo", &work, &message).await?)
        }
        "destination" => push_destination(&work_of(&step.given(0))).map_or(Value::Null, |to| {
            json!({ "target": to.target, "label": to.label, "branch": to.branch, "publish": to.publish, "byUrl": to.by_url })
        }),
        "push" => failure_json(actions.push_commits("/repo", &work_of(&step.given(0))).await?),
        "pull" => {
            let is_occupied = step.given::<Option<bool>>(1) == Some(true);
            let before_merge = || if is_occupied { Err(refused("Occupied")) } else { Ok(()) };
            let work = work_of(&step.given(0));
            failure_json(actions.pull_pull_request_head("/repo", &work, before_merge).await?)
        }
        "commit diff" => json!(actions.read_commit_diff("/repo", step.given(0)).await?),
        "base range" => {
            let range = actions.read_base_range("/repo", &step.given::<String>(0)).await?;
            json!([range.commits, range.diff])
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

#[tokio::test]
async fn reads_what_a_draft_describes() {
    replay_with("draft-reads", staging, run).await;
}

#[tokio::test]
async fn commits_and_puts_the_index_back() {
    replay_with("commit-changes", staging, run).await;
}

#[tokio::test]
async fn knows_where_a_push_goes() {
    replay_with("push-destination", staging, run).await;
}

#[tokio::test]
async fn pushes_and_never_forces() {
    replay_with("push-commits", staging, run).await;
}

#[tokio::test]
async fn pulls_only_forward() {
    replay_with("pull-head", staging, run).await;
}

#[tokio::test]
async fn commits_for_a_task_or_a_terminal() {
    replay_board("action-commit").await;
}

#[tokio::test]
async fn starts_only_in_a_checkout_that_is_ready() {
    replay_board("action-checkout").await;
}

#[tokio::test]
async fn takes_a_failure_to_the_agent_or_the_user() {
    replay_board("action-failure").await;
}

#[tokio::test]
async fn pushes_and_remembers_the_branch() {
    replay_board("action-push").await;
}

#[tokio::test]
async fn pulls_what_the_pull_request_has() {
    replay_board("action-pull").await;
}

#[tokio::test]
async fn opens_a_pull_request() {
    replay_board("action-create").await;
}

#[tokio::test]
async fn has_an_agent_write_drafts() {
    replay_board("draft-text").await;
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
    let staged = actions
        .stage_files_in_target(&resolved, &everything())
        .await;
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
    let staged = actions
        .stage_files_in_target(&resolved, &everything())
        .await;
    assert_eq!(
        staged.unwrap_err().to_string(),
        "Git did not finish in time"
    );
    // The next one gets its turn, and nobody waits for a folder that nobody uses.
    assert!(actions.staging().is_empty());
}

/// An error that an agent's part made keeps its class and its words, which a report is sorted by.
#[test]
fn an_error_of_the_agents_keeps_its_own_class() {
    let broke = kangentic_analytics::analytics::caught::Caught::named("TypeError", "it broke");
    let GitActionError::Agents(kept) = GitActionError::of_agents(Box::new(broke)) else {
        panic!("it was not taken for an error of the agents");
    };
    assert_eq!(kept.error().name.as_deref(), Some("TypeError"));
    assert_eq!(kept.error().message, "it broke");
}

/// The push and the pull request would run on this computer for a checkout that is on another one.
#[tokio::test]
async fn refuses_a_pull_request_for_a_project_on_a_host() {
    let (world, actions) = actions_of(&json!({ "tasks": [] }), no_git());
    let resolved = at(&actions, "/repo", None);
    let input = GitCreatePullRequestInput {
        title: "Work".to_owned(),
        body: String::new(),
        base_branch: "main".to_owned(),
        draft: false,
    };
    let agents = delivery_of(&world);
    let refused = actions
        .create_pull_request_for_target(&agents, &resolved, &input)
        .await;
    assert_eq!(
        refused.err().map(|error| error.to_string()).as_deref(),
        Some("Not available for a project on a host yet")
    );
}

/// The user has to hear that the host is away, and not that the checkout is broken.
#[tokio::test]
async fn says_that_the_host_cannot_be_reached_in_its_own_words() {
    let git = ScriptedGit::remote(|_| Answer::Unreachable("The link is down.".to_owned())).git;
    let (world, actions) = actions_of(&json!({ "tasks": [] }), git);
    let resolved = at(&actions, "/repo", None);
    let agents = delivery_of(&world);
    let refused = actions.push_target(&agents, &resolved).await;
    assert_eq!(
        refused.err().map(|error| error.to_string()).as_deref(),
        Some("The link is down.")
    );
}

/// The pull request is made by then, so nothing but a report tells that its task did not get its state.
#[tokio::test]
async fn reports_a_new_pull_request_that_could_not_be_linked() {
    let board = json!({
        "tasks": [{ "id": "t", "branch_name": "work" }],
        "answers": [
            ["status --porcelain", "# branch.oid aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\u{0}# branch.head work\u{0}"],
            ["rev-list", "1\n"],
            ["> create", { "number": 7 }],
            ["number 7", { "number": 7, "ready": "ready" }],
            ["git push", ""],
        ],
    });
    // The write of the new link goes through. The one of what the look found does not.
    let full = "CREATE TRIGGER full BEFORE UPDATE ON tasks \
        WHEN NEW.pr_merge_readiness IS NOT NULL \
        BEGIN SELECT RAISE(ABORT, 'no readiness here'); END";
    let input = json!({ "title": "Add it", "body": "", "baseBranch": "main", "draft": false });
    let steps = json!([["sql", full], ["create", { "kind": "task", "taskId": "t" }, input]]);
    let told = board::play_board(board, steps).await;
    let created = &told[1];
    assert_eq!(created["answer"]["pullRequest"]["number"], 7, "{created}");
    let asked = created["asked"].as_array().unwrap();
    let is_report = |line: &Value| {
        line.as_str()
            .is_some_and(|line| line.starts_with("report link_created_pr "))
    };
    assert!(asked.iter().any(is_report), "{created}");
}

/// The push said "sent to the agent" by then, so the log is what is left of a message that is lost.
#[tokio::test]
async fn logs_a_message_that_neither_reached_the_agent_nor_was_held() {
    let board = json!({
        "tasks": [{ "id": "t", "branch_name": "work" }],
        "answers": [
            ["status --porcelain", "# branch.oid aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\u{0}# branch.head work\u{0}"],
            ["rev-list", "1\n"],
            ["git push", { "stderr": "! [rejected] HEAD -> work (non-fast-forward)\n" }],
        ],
        "sessions": [{
            "id": "s", "taskId": "t", "projectId": "p", "status": "running", "cwd": "/elsewhere",
            "activity": "idle", "launches": true,
        }],
        "pasteFails": "unwritten",
    });
    let full = "CREATE TRIGGER held BEFORE INSERT ON session_messages_sent \
        BEGIN SELECT RAISE(ABORT, 'nothing is held here'); END";
    let push = json!(["push", { "kind": "task", "taskId": "t" }]);
    let told = board::play_board(board, json!([["sql", full], push, ["wait", 1500]])).await;
    assert_eq!(told[1]["answer"]["outcome"], "sent-to-agent", "{}", told[1]);
    let said = json!(told).to_string();
    assert!(
        said.contains("[agent-message] Outcome handler threw for task t:"),
        "{said}"
    );
}
