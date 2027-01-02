//! `fixtures/record/git.ts`

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::files::EntryKind;
use kangentic_agent_common::process::NodeError;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_git_core::GitError;
use kangentic_git_core::diff::diff_watcher::OnDiffChange;
use kangentic_git_core::error::{GitDirectoryMissingError, PlainError};
use kangentic_git_core::process::git_command_error::GitCommandError;
use kangentic_git_core::worktree::worktree_head::WorktreeHead;
use kangentic_git_worktrees::git::local_only_commits::{LocalBranch, PrMergeContext};
use kangentic_git_worktrees::git::remote_worktree::{
    RemotePendingChanges, RemoteWorktreeAnswer, RemoteWorktreeBackend, RemoteWorktreeOwnership,
    RemoteWorktreeRemoval, WorktreeOwner,
};
use kangentic_git_worktrees::state::task_changes::{
    TaskChangesResolution, TaskChangesResolveInput,
};
use kangentic_git_worktrees::worktree_manager::{
    CreationOptions, EnsureWorktreeResult, WorktreeGitConfig,
};
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::BoardEvents;
use kangentic_pr::git_actions::action_target::{GitActionError, ResolvedGitTarget};
use kangentic_shared_types::{
    AppConfig, GitActionResult, GitActionTarget, GitBlameInput, GitBlameResult,
    GitBranchSummaryInput, GitBranchSummaryResult, GitCommitGraphInput, GitCommitGraphResult,
    GitCommitInput, GitCreatePullRequestInput, GitDiffFilesInput, GitDiffFilesResult,
    GitDiscardFileInput, GitDraftInput, GitDraftResult, GitFileContentInput, GitFileContentResult,
    GitFileHistoryInput, GitFileHistoryResult, GitFileImageInput, GitFileSnapshot,
    GitImageContentResult, GitStageFilesInput, GitTaskChangesInput, GitWorkState,
    GitWorkStateInput, Task,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::bench::{Answer, Bench, Values, replay};
use super::sendable::{self, FakeIndex, later};
use super::world::{FakeApp, World};
use crate::app::{Failure, SenderPage, Settings, TaskBoardChange, TaskWriteAnnouncer};
use crate::git::git_actions::{GitActionMessages, TargetActions};
use crate::git::git_diff::{
    Checkouts, DiffReads, GitDiffMessages, GitDiffParts, ProbeOptions, WebLinks,
};

impl BoardEvents for FakeApp {
    fn board_changed(&self, project_id: &str, change: &TaskBoardChange) -> Result<(), Failure> {
        let event =
            json!([{ "projectId": project_id, "change": change.change, "ids": change.ids }]);
        self.ask("board-changed", event).map(drop)
    }
}

impl FakeApp {
    fn config(&self) -> Rc<AppConfig> {
        let mut config = AppConfig {
            knowledge_graph: self.quiet("knowledge-graph", ""),
            ..AppConfig::default()
        };
        config.git.default_base_branch = self
            .quiet("config-branch", "")
            .unwrap_or_else(|| "main".to_owned());
        config.git.auto_fetch = self.quiet("auto-fetch", "").unwrap_or(true);
        config.git.worktrees_enabled = self
            .quiet("worktrees-on", "")
            .unwrap_or(config.git.worktrees_enabled);
        config.agent.cli_paths = self.quiet("cli-paths", "").unwrap_or_default();
        if let Some(mode) = self.quiet("permission-mode", "") {
            config.agent.permission_mode = mode;
        }
        config.artifacts = self.quiet("artifacts", "").unwrap_or(config.artifacts);
        config.mcp_server.enabled = self.quiet("mcp-enabled", "").unwrap_or(true);
        Rc::new(config)
    }
}

impl Settings for FakeApp {
    fn effective(&self, project_path: &str) -> Rc<AppConfig> {
        self.tell::<()>("effective-config", json!([project_path]));
        self.config()
    }

    fn global(&self) -> Rc<AppConfig> {
        self.tell::<()>("global-config", json!([]));
        self.config()
    }

    fn default_base_branch(&self, _: &str) -> String {
        self.config().git.default_base_branch.clone()
    }
}

fn failed(error: Failure) -> GitActionError {
    GitError::Plain(PlainError::new(error.to_string())).into()
}

async fn act<T: DeserializeOwned>(
    app: &FakeApp,
    name: &str,
    target: &ResolvedGitTarget,
    input: &[Value],
) -> Result<T, GitActionError> {
    let values = std::iter::once(json!(target.directory)).chain(input.iter().cloned());
    let answer = app.later(name, values.collect()).await.map_err(failed)?;
    Ok(serde_json::from_value(answer).unwrap())
}

#[async_trait(?Send)]
impl TargetActions for FakeApp {
    fn resolve(
        &self,
        target: GitActionTarget,
        project_id: Option<&str>,
    ) -> Result<ResolvedGitTarget, GitActionError> {
        let resolved = self
            .ask("resolve", json!([target, project_id]))
            .map_err(failed)?;
        Ok(ResolvedGitTarget {
            target,
            project_id: resolved["projectId"].as_str().unwrap().to_owned(),
            project_path: String::new(),
            directory: resolved["directory"].as_str().unwrap().to_owned(),
            task: None,
            base_branch: String::new(),
            session_id: None,
        })
    }

    async fn commit(
        &self,
        target: &ResolvedGitTarget,
        input: &GitCommitInput,
    ) -> Result<GitActionResult, GitActionError> {
        act(self, "commit", target, &[json!(input)]).await
    }

    async fn push(&self, target: &ResolvedGitTarget) -> Result<GitActionResult, GitActionError> {
        act(self, "push", target, &[]).await
    }

    async fn pull_pull_request(
        &self,
        target: &ResolvedGitTarget,
    ) -> Result<GitActionResult, GitActionError> {
        act(self, "pull", target, &[]).await
    }

    async fn create_pull_request(
        &self,
        target: &ResolvedGitTarget,
        input: &GitCreatePullRequestInput,
    ) -> Result<GitActionResult, GitActionError> {
        act(self, "create-pull-request", target, &[json!(input)]).await
    }

    async fn stage(
        &self,
        target: &ResolvedGitTarget,
        input: &GitStageFilesInput,
    ) -> Result<(), GitActionError> {
        act(self, "stage", target, &[json!(input)]).await
    }

    async fn snapshot(
        &self,
        target: &ResolvedGitTarget,
        file: &str,
    ) -> Result<GitFileSnapshot, GitActionError> {
        act(self, "snapshot", target, &[json!(file)]).await
    }

    async fn discard(
        &self,
        target: &ResolvedGitTarget,
        input: &GitDiscardFileInput,
    ) -> Result<(), GitActionError> {
        act(self, "discard", target, &[json!(input)]).await
    }

    async fn draft(
        &self,
        target: &ResolvedGitTarget,
        input: &GitDraftInput,
    ) -> Result<GitDraftResult, GitActionError> {
        act(self, "draft", target, &[json!(input)]).await
    }
}

/// The error a failure's words stand for.
fn git_error(text: &str) -> GitError {
    if let Some(code) = text.strip_prefix("missing") {
        let code = code.trim_start();
        let cause = (!code.is_empty()).then(|| node_error(code));
        return GitDirectoryMissingError { cause }.into();
    }
    if text == "no repository" {
        let said = "fatal: not a git repository (or any of the parent directories): .git";
        return GitCommandError::new("", said, 128, &["status"], None).into();
    }
    PlainError::new(text).into()
}

fn node_error(code: &str) -> NodeError {
    NodeError {
        message: code.to_owned(),
        code: Some(code.to_owned()),
    }
}

async fn asked(name: &str, values: Value) -> Result<Value, GitError> {
    later(name, values).await.map_err(|text| git_error(&text))
}

async fn read<T: DeserializeOwned>(name: &str, input: impl Serialize) -> Result<T, GitError> {
    let answer = asked(name, json!([input])).await?;
    Ok(serde_json::from_value(answer).unwrap())
}

struct FakeDiffs(String);

impl FakeDiffs {
    fn read<T: DeserializeOwned + 'static>(
        &self,
        name: &'static str,
        input: impl Serialize,
    ) -> BoxFuture<'static, Result<T, GitError>> {
        let values = json!([self.0, input]);
        Box::pin(async move { Ok(serde_json::from_value(asked(name, values).await?).unwrap()) })
    }
}

impl DiffReads for FakeDiffs {
    fn files<'a>(
        &'a self,
        input: &'a GitDiffFilesInput,
    ) -> BoxFuture<'a, Result<GitDiffFilesResult, GitError>> {
        self.read("files", input)
    }

    fn content<'a>(
        &'a self,
        input: &'a GitFileContentInput,
    ) -> BoxFuture<'a, Result<GitFileContentResult, GitError>> {
        self.read("content", input)
    }

    fn image<'a>(
        &'a self,
        input: &'a GitFileImageInput,
    ) -> BoxFuture<'a, Result<GitImageContentResult, GitError>> {
        self.read("image", input)
    }
}

/// A worktree on another computer.
struct FakeHost;

impl RemoteWorktreeBackend for FakeHost {
    fn ensure_worktree<'a>(
        &'a self,
        _: &'a Task,
        _: &'a WorktreeGitConfig,
        _: CreationOptions<'a>,
    ) -> RemoteWorktreeAnswer<'a, EnsureWorktreeResult> {
        unreachable!()
    }

    fn remove_worktree<'a>(
        &'a self,
        _: &'a str,
        _: &'a WorktreeOwner,
    ) -> RemoteWorktreeAnswer<'a, RemoteWorktreeRemoval> {
        unreachable!()
    }

    fn worktree_ownership<'a>(
        &'a self,
        _: &'a str,
        _: &'a WorktreeOwner,
    ) -> RemoteWorktreeAnswer<'a, RemoteWorktreeOwnership> {
        unreachable!()
    }

    fn pending_changes<'a>(
        &'a self,
        path: &'a str,
        owner: Option<&'a WorktreeOwner>,
    ) -> RemoteWorktreeAnswer<'a, RemotePendingChanges> {
        let owner = owner.map(|owner| json!({ "id": owner.id, "branch": owner.branch }));
        let answer = later("host-pending", json!([path, owner]));
        Box::pin(async move {
            let answer = answer.await.map_err(|text| git_error(&text))?;
            Ok(RemotePendingChanges {
                uncommitted_file_count: answer["uncommittedFileCount"].as_u64().unwrap(),
                current_branch: answer["currentBranch"].as_str().map(str::to_owned),
            })
        })
    }
}

#[async_trait(?Send)]
impl Checkouts for FakeApp {
    fn is_remote(&self, folder: &str) -> bool {
        self.quiet("is-remote", folder).unwrap_or(false)
    }

    fn host_worktree(&self, path: &str) -> Option<Arc<dyn RemoteWorktreeBackend>> {
        let is_there: Option<bool> = self.quiet("is-host-worktree", path);
        is_there.unwrap_or(false).then(|| Arc::new(FakeHost) as _)
    }

    fn open_diffs(&self, folder: &str) -> Arc<dyn DiffReads> {
        self.tell::<()>("open-diffs", json!([folder]));
        Arc::new(FakeDiffs(folder.to_owned()))
    }

    async fn stat(&self, path: &str) -> Result<EntryKind, NodeError> {
        match later("stat", json!([path])).await {
            Ok(kind) if kind == "directory" => Ok(EntryKind::Directory),
            Ok(_) => Ok(EntryKind::File),
            Err(text) => Err(node_error(text.strip_prefix("code ").unwrap())),
        }
    }

    async fn uncommitted_files(&self, folder: &str) -> Result<usize, GitError> {
        let count = asked("status", json!([folder])).await?;
        Ok(usize::try_from(count.as_u64().unwrap_or(0)).unwrap())
    }

    async fn raw(&self, folder: &str, args: &[&str]) -> Result<String, GitError> {
        let printed = asked(args[0], json!([folder, args[1..]])).await?;
        Ok(printed.as_str().unwrap_or_default().to_owned())
    }

    async fn head(&self, folder: &str) -> WorktreeHead {
        match asked("head", json!([folder])).await.unwrap() {
            Value::Null => WorktreeHead {
                branch: Some("work".to_owned()),
                sha: Some("a1".to_owned()),
            },
            head => head_of(&head),
        }
    }

    async fn head_unqueued(&self, folder: &str) -> WorktreeHead {
        head_of(&asked("head-now", json!([folder])).await.unwrap())
    }

    async fn fetch_all_remotes(&self, folder: &str, non_interactive: bool) {
        asked("fetch", json!([folder, non_interactive]))
            .await
            .unwrap();
    }

    async fn fetch_ahead(&self, project_path: &str, base: &str) {
        self.tell::<()>("fetch-ahead", json!([project_path, base]));
    }

    async fn count_local_only(
        &self,
        folder: &str,
        of: &PrMergeContext,
        branch: Option<&LocalBranch>,
    ) -> Result<usize, GitError> {
        let number = of.number.map(kangentic_shared_types::Number::from);
        let branch = branch.map(|branch| [&branch.name, &branch.base_branch]);
        let values = json!([folder, number, of.state, of.url, of.head_shas, branch]);
        let count = asked("count", values).await?;
        Ok(usize::try_from(count.as_u64().unwrap_or(0)).unwrap())
    }

    async fn task_changes(
        &self,
        input: &TaskChangesResolveInput,
    ) -> Result<TaskChangesResolution, GitError> {
        let question = json!([{
            "repoPath": input.repo_path, "baseBranch": input.base_branch, "branchName": input.branch_name,
            "headSha": input.head_sha, "forkPointSha": input.fork_point_sha,
            "linkedCommitShas": input.linked_commit_shas,
        }]);
        let answer = asked("task-changes", question).await?;
        let part = |name: &str| answer[name].clone();
        Ok(TaskChangesResolution {
            range: serde_json::from_value(part("range")).unwrap(),
            commits: serde_json::from_value(part("commits")).unwrap(),
            truncated: serde_json::from_value(part("truncated")).unwrap(),
            files: serde_json::from_value(part("files")).unwrap(),
            totals: serde_json::from_value(part("totals")).unwrap(),
            empty_reason: serde_json::from_value(part("emptyReason")).unwrap(),
        })
    }

    async fn web_links<'a>(&'a self, folder: &str) -> Option<WebLinks<'a>> {
        let name = asked("web-links", json!([folder])).await.unwrap();
        Some(WebLinks {
            provider_name: name.as_str()?.to_owned(),
            url: Box::new(|sha| (sha != "odd").then(|| format!("https://example.com/{sha}"))),
        })
    }

    async fn missing_from_remotes(
        &self,
        folder: &str,
        shas: &[String],
    ) -> Option<IndexSet<String>> {
        let missing = asked("missing", json!([folder, shas])).await.unwrap();
        serde_json::from_value(missing).unwrap()
    }

    async fn sign_ins_missing(&self, links: &[String]) -> IndexMap<String, String> {
        read("sign-ins", links).await.unwrap()
    }

    async fn branch_summary(
        &self,
        input: &GitBranchSummaryInput,
    ) -> Result<GitBranchSummaryResult, GitError> {
        read("summary", input).await
    }

    async fn work_state(
        &self,
        input: &GitWorkStateInput,
    ) -> Result<Option<GitWorkState>, GitError> {
        read("work-state", input).await
    }

    async fn commit_graph(&self, input: &GitCommitGraphInput) -> GitCommitGraphResult {
        read("graph", input).await.unwrap()
    }

    async fn file_history(&self, input: &GitFileHistoryInput) -> GitFileHistoryResult {
        read("history", input).await.unwrap()
    }

    async fn blame(&self, input: &GitBlameInput) -> GitBlameResult {
        read("blame", input).await.unwrap()
    }
}

fn head_of(head: &Value) -> WorktreeHead {
    WorktreeHead {
        branch: head["branch"].as_str().map(str::to_owned),
        sha: head["sha"].as_str().map(str::to_owned),
    }
}

thread_local! {
    static WATCHED: RefCell<HashMap<String, OnDiffChange>> = RefCell::default();
}

struct App {
    fake: Rc<FakeApp>,
    actions: GitActionMessages,
    diffs: Rc<GitDiffMessages>,
}

fn app(bench: &Rc<Bench>, world: World) -> App {
    let fake = FakeApp::new(bench, world);
    sendable::set_app(&fake);
    WATCHED.take();
    let parts = GitDiffParts {
        checkouts: fake.clone(),
        repos: fake.repos(),
        settings: fake.clone(),
        index: Arc::new(FakeIndex),
        timers: bench.timers.clone(),
        background: bench.clone(),
        reports: fake.clone(),
        watch: Box::new(|folder, changed| {
            sendable::app().tell::<()>("watch", json!([folder]));
            WATCHED.with_borrow_mut(|watched| watched.insert(folder.to_owned(), changed));
            let folder = folder.to_owned();
            Box::new(move || sendable::app().tell::<()>("unwatch", json!([folder])))
        }),
        tell_changed: Arc::new(|folder| {
            sendable::app().tell::<()>("broadcast", json!(["git:diffChanged", folder]));
        }),
    };
    App {
        actions: GitActionMessages {
            actions: fake.clone(),
            announcer: TaskWriteAnnouncer {
                window: fake.clone(),
                board_events: fake.clone(),
                app: fake.clone(),
                reports: fake.clone(),
            },
        },
        diffs: Rc::new(GitDiffMessages::new(parts)),
        fake,
    }
}

/// A refusal shows as one, with what it was made from.
fn shown(error: Failure) -> Failure {
    let Some(refusal) = error.downcast_ref::<RefusalError>() else {
        return error;
    };
    let cause = std::error::Error::source(refusal).map(|cause| format!(" ({cause})"));
    format!("refused: {refusal}{}", cause.unwrap_or_default()).into()
}

fn answer<T: Serialize, E: Into<Failure>>(
    work: impl Future<Output = Result<T, E>> + 'static,
) -> Answer {
    Answer::later(async move {
        let answer = work.await.map_err(|error| shown(error.into()))?;
        Ok(serde_json::to_value(answer)?)
    })
}

fn sure<T: Serialize>(work: impl Future<Output = T> + 'static) -> Answer {
    answer(async move { Ok::<_, Failure>(work.await) })
}

fn options_of(options: &Value) -> ProbeOptions {
    let part = |name: &str| options.get(name).cloned().unwrap_or_default();
    ProbeOptions {
        auto_cleanup: part("autoCleanup").as_bool(),
        pr_number: serde_json::from_value(part("prNumber")).unwrap(),
        pr_state: serde_json::from_value(part("prState")).unwrap(),
        pr_url: serde_json::from_value(part("prUrl")).unwrap(),
        pr_head_shas: serde_json::from_value::<Option<_>>(part("prHeadShas"))
            .unwrap()
            .unwrap_or_default(),
        non_interactive: part("nonInteractive").as_bool().unwrap_or(false),
        owner: options.get("owner").map(|owner| WorktreeOwner {
            id: owner["id"].as_str().unwrap().to_owned(),
            branch: owner["branch"].as_str().map(str::to_owned),
        }),
    }
}

fn send(app: &App, values: &Values<'_>) -> Answer {
    let page: Value = values.get(0);
    let sender = SenderPage {
        id: u32::try_from(page["id"].as_u64().unwrap()).unwrap(),
        is_destroyed: page["gone"].as_bool().unwrap_or(false),
    };
    let channel = values.text(1);
    let (actions, diffs) = (app.actions.clone(), app.diffs.clone());
    // The project comes after the target, or after what is to be done with it.
    macro_rules! action {
        (|$target:ident, $project:ident| $work:expr) => {{
            let ($target, project): (GitActionTarget, Option<String>) =
                (values.get(2), values.get(3));
            answer(async move {
                let $project = project.as_deref();
                $work.await
            })
        }};
        (|$target:ident, $input:ident: $kind:ty, $project:ident| $work:expr) => {{
            let ($target, $input): (GitActionTarget, $kind) = (values.get(2), values.get(3));
            let project: Option<String> = values.get(4);
            answer(async move {
                let $project = project.as_deref();
                $work.await
            })
        }};
    }
    macro_rules! read {
        ($method:ident) => {{
            let input = values.get(2);
            answer(async move { diffs.$method(&input).await })
        }};
        (sure $method:ident) => {{
            let input = values.get(2);
            sure(async move { diffs.$method(&input).await })
        }};
    }
    match channel.as_str() {
        "git:commit" => {
            action!(|target, input: GitCommitInput, project| actions
                .commit(sender, target, &input, project))
        }
        "git:push" => action!(|target, project| actions.push(sender, target, project)),
        "git:pullPullRequest" => {
            action!(|target, project| actions.pull_pull_request(sender, target, project))
        }
        "git:createPullRequest" => {
            action!(|target, input: GitCreatePullRequestInput, project| actions
                .create_pull_request(sender, target, &input, project))
        }
        "git:stageFiles" => {
            action!(|target, input: GitStageFilesInput, project| actions
                .stage_files(target, &input, project))
        }
        "git:fileSnapshot" => {
            action!(|target, input: String, project| actions.file_snapshot(target, &input, project))
        }
        "git:discardFile" => {
            action!(|target, input: GitDiscardFileInput, project| actions
                .discard_file(target, &input, project))
        }
        "git:draftText" => {
            action!(
                |target, input: GitDraftInput, project| actions.draft_text(target, &input, project)
            )
        }
        "git:diffFiles" => read!(diff_files),
        "git:fileContent" => read!(file_content),
        "git:fileImage" => read!(file_image),
        "git:diffSubscribe" | "git:diffUnsubscribe" => {
            let folder = values.text(2);
            if channel == "git:diffSubscribe" {
                diffs.subscribe(sender.id, &folder);
            } else {
                diffs.unsubscribe(sender.id, &folder);
            }
            Answer::Nothing
        }
        "git:checkPendingChanges" => read!(check_pending_changes),
        "git:prefetchRemotes" => read!(sure prefetch_remotes),
        "git:branchSummary" => read!(branch_summary),
        "git:workState" => read!(work_state),
        "git:prSignInsMissing" => read!(sure pr_sign_ins_missing),
        "git:worktreeHead" => read!(sure worktree_head),
        "git:commitGraph" => read!(sure commit_graph),
        "git:taskChanges" => read!(task_changes),
        "git:fileHistory" => read!(sure file_history),
        "git:blame" => read!(sure blame),
        other => panic!("nothing listens to {other}"),
    }
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    let diffs = app.diffs.clone();
    match method {
        "send" => return send(app, values),
        "now" => app.fake.now_answers(&values.text(0), values.get(1)),
        "close" => app.fake.close(&values.text(0)),
        "leave" => diffs.page_left(values.get(0)),
        "change" => {
            let changed = WATCHED.with_borrow(|watched| watched.get(&values.text(0)).cloned());
            if let Some(changed) = changed {
                changed();
            }
        }
        "probe" => {
            let (path, options) = (values.text(0), options_of(&values.get(1)));
            return sure(async move { diffs.probe_pending_changes(&path, &options).await });
        }
        "kept" => {
            let branch: Value = values.get(1);
            let branch = LocalBranch {
                name: branch["name"].as_str().unwrap().to_owned(),
                base_branch: branch["baseBranch"].as_str().unwrap().to_owned(),
            };
            let (path, options) = (values.text(0), options_of(&values.get(2)));
            return sure(async move { diffs.probe_kept_branch(&path, &branch, &options).await });
        }
        "read-changes" => {
            let input = GitTaskChangesInput {
                project_id: values.text(0),
                task_id: values.text(1),
            };
            let links = values.get(2);
            return answer(async move { diffs.read_task_changes(&input, links).await });
        }
        other => panic!("no method {other}"),
    }
    Answer::Nothing
}

#[test]
fn does_what_the_commit_panel_asks_and_tells_of_it() {
    replay("git-actions", app, call);
}

#[test]
fn reads_a_checkout_and_says_which_folder_is_wrong() {
    replay("git-reads", app, call);
}

#[test]
fn reads_what_a_task_changed() {
    replay("git-task-changes", app, call);
}

#[test]
fn counts_what_a_removed_checkout_would_lose() {
    replay("git-pending-changes", app, call);
}

/// What is fetched ahead of the start of each task, and of a new one. 0.74.0 has no such fetch.
#[test]
fn fetches_what_a_start_would_fetch() {
    const PLAIN: Option<&str> = Some("plain");
    let row = |id: &str, more: &str, values: &str| {
        format!(
            "INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at, display_id{more}) \
             SELECT '{id}', 'Fix it', id, 0, 't', 't', (SELECT COUNT(*) FROM tasks){values} FROM swimlanes LIMIT 1"
        )
    };
    let rows = [
        row("plain", "", ""),
        row("based", ", base_branch", ", 'größe'"),
        row("placed", ", worktree_path", ", '/p/w'"),
        row("here", ", use_worktree", ", 0"),
        row(
            "named",
            ", use_worktree, base_branch, branch_name",
            ", 0, 'next', 'mine'",
        ),
        row("based-here", ", use_worktree, base_branch", ", 0, 'next'"),
        row("blanks", ", base_branch", ", ' größe '"),
        // The app named this branch itself, so a start in the project's folder does not check it out.
        row(
            "automatic",
            ", use_worktree, base_branch, branch_name",
            ", 0, 'next', 'fix-it-automati'",
        ),
        row(
            "empty",
            ", worktree_path, base_branch, branch_name",
            ", '', '', ''",
        ),
        row(
            "empty-here",
            ", use_worktree, base_branch, branch_name",
            ", 0, '  ', ''",
        ),
    ];
    let world = json!({
        "open": { "id": "q", "path": "/q" },
        "projects": [{ "id": "p", "path": "/p" }, { "id": "q", "path": "/q" }],
        "sql": { "p": rows },
        "answers": { "config-branch": "trunk" },
    });
    let bench = Bench::new();
    let app = app(&bench, serde_json::from_value(world).unwrap());
    let fetched = |project: &'static str, task: Option<&'static str>| {
        let diffs = Rc::clone(&app.diffs);
        let asked = async move { diffs.ready_base_branch(project, task).await.unwrap() };
        bench.log.take();
        asked.now_or_never().unwrap();
        let events = bench.log.take();
        let mut fetched = events
            .iter()
            .filter(|event| event[0] == "fetch-ahead")
            .map(|event| {
                format!(
                    "{} {}",
                    event[1].as_str().unwrap(),
                    event[2].as_str().unwrap()
                )
            });
        let branch = fetched.next();
        assert!(fetched.next().is_none());
        branch
    };
    let of = |branch: &str| Some(format!("/p {branch}"));
    assert_eq!(fetched("p", None), of("trunk"));
    assert_eq!(fetched("p", PLAIN), of("trunk"));
    assert_eq!(fetched("p", Some("based")), of("größe"));
    assert_eq!(fetched("p", Some("blanks")), of("größe"));
    assert_eq!(fetched("p", Some("automatic")), of("next"));
    assert_eq!(fetched("p", Some("empty")), of("trunk"));
    for nothing in ["placed", "here", "gone", "empty-here"] {
        assert_eq!(fetched("p", Some(nothing)), None, "{nothing}");
    }
    assert_eq!(fetched("p", Some("named")), of("mine"));
    assert_eq!(fetched("p", Some("based-here")), of("next"));
    assert_eq!(fetched("nowhere", None), None);

    app.fake.now_answers("worktrees-on", json!(false));
    assert_eq!(fetched("p", None), None);
    assert_eq!(fetched("p", PLAIN), None);
    app.fake.now_answers("worktrees-on", json!(true));
    app.fake.now_answers("is-remote", json!(true));
    assert_eq!(fetched("p", PLAIN), None);
    app.fake.now_answers("is-remote", json!(false));
    app.fake.now_answers("auto-fetch", json!(false));
    assert_eq!(fetched("p", PLAIN), None);
}
