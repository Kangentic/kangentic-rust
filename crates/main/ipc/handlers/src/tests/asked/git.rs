//! The messages of `git-actions.ts`: each reaches its own action, in the checkout and the project the page named.

use std::rc::Rc;

use async_trait::async_trait;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_ipc_task_handlers::git::git_actions::{GitActionMessages, TargetActions};
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::TaskWriteAnnouncer;
use kangentic_pr::git_actions::action_target::{GitActionError, ResolvedGitTarget};
use kangentic_shared_types::{
    GitActionResult, GitActionTarget, GitCommitInput, GitCreatePullRequestInput,
    GitDiscardFileInput, GitDraftInput, GitDraftResult, GitFileSnapshot, GitStageFilesInput,
};
use serde_json::{Value, json};

use super::{app, told};
use crate::register_all::messages;
use crate::tests::bench::Bench;

/// Writes down what it is asked. Each action fails with its own name, which shows whose answer came back.
struct Actions(Rc<Bench>);

impl Actions {
    fn refuse<T>(&self, action: &str, asked: Value) -> Result<T, GitActionError> {
        self.0.log(asked);
        Err(GitActionError::from(RefusalError::new(action.to_owned())))
    }
}

#[async_trait(?Send)]
impl TargetActions for Actions {
    fn resolve(
        &self,
        target: GitActionTarget,
        project_id: Option<&str>,
    ) -> Result<ResolvedGitTarget, GitActionError> {
        self.0.log(json!(["resolve", target, project_id]));
        Ok(ResolvedGitTarget {
            target,
            project_id: "resolved-project".to_owned(),
            project_path: "/project".to_owned(),
            directory: "/checkout".to_owned(),
            task: None,
            base_branch: "main".to_owned(),
            session_id: None,
        })
    }

    async fn commit(
        &self,
        target: &ResolvedGitTarget,
        input: &GitCommitInput,
    ) -> Result<GitActionResult, GitActionError> {
        self.refuse("commit", json!(["commit", target.directory, input]))
    }

    async fn push(&self, target: &ResolvedGitTarget) -> Result<GitActionResult, GitActionError> {
        self.refuse("push", json!(["push", target.directory]))
    }

    async fn pull_pull_request(
        &self,
        target: &ResolvedGitTarget,
    ) -> Result<GitActionResult, GitActionError> {
        self.refuse("pull", json!(["pull", target.directory]))
    }

    async fn create_pull_request(
        &self,
        target: &ResolvedGitTarget,
        input: &GitCreatePullRequestInput,
    ) -> Result<GitActionResult, GitActionError> {
        self.refuse("create", json!(["create", target.directory, input]))
    }

    async fn stage(
        &self,
        target: &ResolvedGitTarget,
        input: &GitStageFilesInput,
    ) -> Result<(), GitActionError> {
        self.refuse("stage", json!(["stage", target.directory, input]))
    }

    async fn snapshot(
        &self,
        target: &ResolvedGitTarget,
        file: &str,
    ) -> Result<GitFileSnapshot, GitActionError> {
        self.refuse("snapshot", json!(["snapshot", target.directory, file]))
    }

    async fn discard(
        &self,
        target: &ResolvedGitTarget,
        input: &GitDiscardFileInput,
    ) -> Result<(), GitActionError> {
        self.refuse("discard", json!(["discard", target.directory, input]))
    }

    async fn draft(
        &self,
        target: &ResolvedGitTarget,
        input: &GitDraftInput,
    ) -> Result<GitDraftResult, GitActionError> {
        self.refuse("draft", json!(["draft", target.directory, input]))
    }
}

#[tokio::test]
async fn each_git_action_runs_in_the_checkout_of_the_named_project() {
    let task = json!({ "kind": "task", "taskId": "task-1" });
    let commit = json!({ "message": "Say why", "pushAfter": true });
    let create = json!({ "title": "T", "body": "B", "baseBranch": "main", "draft": true });
    let stage = json!({ "paths": ["a b.txt"], "staged": false });
    let discard = json!({ "path": "a b.txt", "expectedObjectId": "0123abc" });
    let draft = json!({ "kind": "commit-message", "force": true, "baseBranch": "next" });
    // The message, what the page sends besides the checkout and the project, the action, what the action gets, and
    // whether the task is announced as written.
    let rows: [(&str, Value, &str, Option<Value>, bool); 8] = [
        (
            "git:commit",
            json!({ "input": commit }),
            "commit",
            Some(commit.clone()),
            true,
        ),
        ("git:push", json!({}), "push", None, true),
        ("git:pullPullRequest", json!({}), "pull", None, true),
        (
            "git:createPullRequest",
            json!({ "input": create }),
            "create",
            Some(create.clone()),
            true,
        ),
        (
            "git:stageFiles",
            json!({ "input": stage }),
            "stage",
            Some(stage.clone()),
            false,
        ),
        (
            "git:fileSnapshot",
            json!({ "path": "c.rs" }),
            "snapshot",
            Some(json!("c.rs")),
            false,
        ),
        (
            "git:discardFile",
            json!({ "input": discard }),
            "discard",
            Some(discard.clone()),
            false,
        ),
        (
            "git:draftText",
            json!({ "input": draft }),
            "draft",
            Some(draft.clone()),
            false,
        ),
    ];
    for (name, mut params, action, given, announces) in rows {
        let bench = Bench::new();
        let fake = app(&bench);
        let part = Rc::new(GitActionMessages {
            actions: Rc::new(Actions(bench.clone())),
            announcer: TaskWriteAnnouncer {
                window: fake.clone(),
                board_events: fake.clone(),
                app: fake.clone(),
                reports: fake.clone(),
            },
        });
        params["target"] = task.clone();
        params["projectId"] = json!("project-1");

        let answer = told(|to| messages::git_actions(to, &part), name, params).await;

        assert_eq!(answer, Err(action.to_owned()), "{name}");
        let mut acted = vec![json!(action), json!("/checkout")];
        acted.extend(given);
        let events = bench.events();
        assert_eq!(events[0], json!(["resolve", task, "project-1"]), "{name}");
        assert_eq!(events[1], Value::Array(acted), "{name}");
        if announces {
            assert_eq!(events[2][0], "board-changed", "{name}");
            assert_eq!(events[2][1]["projectId"], "resolved-project", "{name}");
            assert_eq!(events[2][1]["ids"], json!(["task-1"]), "{name}");
            // The page that asked is not the main window, so the main window hears of the write.
            let told_main = json!(["send", "task:changedInOtherWindow", "resolved-project"]);
            assert_eq!(events[3], told_main, "{name}");
            assert_eq!(events.len(), 4, "{name}");
        } else {
            assert_eq!(events.len(), 2, "{name}");
        }
    }
}
