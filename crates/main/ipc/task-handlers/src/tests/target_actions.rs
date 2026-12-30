//! The app's own git actions, asked of a real git. A remote is a bare folder beside the checkout.
//! Only a command terminal is the target, with no agent in it, so no board is read.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::{FlagWriter, UsageAnalytics, UsageEvents};
use kangentic_analytics::outside::{Clock as AnalyticsClock, SystemFiles};
use kangentic_artifacts::artifacts::ArtifactError;
use kangentic_artifacts::artifacts::outside::{
    Announcements, ProjectDatabases, Projects, Sessions, Settings,
};
use kangentic_automations::app::{
    AnswerAgent, AnswerAgents, AnswerFolders, BackgroundAccounts, BackgroundRunAccount,
    CallRecords, Failure, InRunFolder,
};
use kangentic_automations::{AutomationAgent, BackgroundCalls};
use kangentic_db_repositories::RecordBackgroundCallInput;
use kangentic_git_worktrees::worktrees::Worktrees;
use kangentic_ipc_helpers::hide_project::PullRequestRefresh;
use kangentic_mobile_bridge_relay::push::notifier::BoardChanged;
use kangentic_pr::agent_delivery::AgentDelivery;
use kangentic_pr::git_actions::action_target::{
    GitActionSessions, GitActions, GitActionsParts, ResolvedGitTarget,
};
use kangentic_pr::git_actions::actions::GitActionsReporter;
use kangentic_pr::git_actions::draft_text::DraftWriter;
use kangentic_pr::linking::{PrLinks, PrLinksParts, ProjectContext, TaskLock, TaskLocks};
use kangentic_pr::refresh_scheduler::PrRefreshScheduler;
use kangentic_pr::report::PrReporter;
use kangentic_pty_lifecycle::turn_settled::SessionTurns;
use kangentic_shared_types::{
    ActivityState, AppConfig, ArtifactsConfig, GitActionResult, GitActionStep, GitActionTarget,
    GitCommitInput, GitCreatePullRequestInput, GitDiscardFileInput, GitDraftInput, GitDraftResult,
    GitStageFilesInput, Project, Session,
};
use rusqlite::Connection;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::bench::Bench;
use super::checkouts::{git, identity, registry, repository};
use super::cleanup_world::task;
use super::folders::{FaultyDisk, TempFolder, TokioClock, Unasked, worktrees_on};
use super::resumes::held_ones;
use super::world::{FakeApp, World};
use crate::git_actions::{AppTargetActions, TargetActions};

/// The rest of the app, which a command terminal's git actions never ask.
struct Unlinked;

impl ProjectDatabases for Unlinked {
    fn with_existing(&self, _: &str, _: &mut dyn FnMut(&Connection)) -> Result<(), ArtifactError> {
        unreachable!()
    }

    fn with_project(&self, _: &str, _: &mut dyn FnMut(&Connection)) -> Result<(), ArtifactError> {
        unreachable!()
    }
}

impl Projects for Unlinked {
    fn get(&self, _: &str) -> Result<Option<Project>, ArtifactError> {
        unreachable!()
    }

    fn has_any(&self) -> Result<bool, ArtifactError> {
        unreachable!()
    }

    fn current(&self) -> Option<String> {
        unreachable!()
    }
}

impl Settings for Unlinked {
    fn load(&self) -> AppConfig {
        unreachable!()
    }

    fn effective(&self, _: Option<&str>) -> AppConfig {
        unreachable!()
    }

    fn save_artifacts(&self, _: ArtifactsConfig) -> bool {
        unreachable!()
    }
}

#[async_trait]
impl Sessions for Unlinked {
    fn get(&self, _: &str) -> Option<Session> {
        unreachable!()
    }

    fn agent_name(&self, _: &str) -> Option<String> {
        unreachable!()
    }

    fn project_id(&self, _: &str) -> Option<String> {
        unreachable!()
    }

    fn task_id(&self, _: &str) -> Option<String> {
        unreachable!()
    }

    fn design_agent_for(&self, _: &str) -> Option<String> {
        unreachable!()
    }

    async fn raw_scrollback(&self, _: &str, _: Option<usize>) -> Result<String, ArtifactError> {
        unreachable!()
    }
}

impl Announcements for Unlinked {
    fn send_to_renderer(&self, _: &str, _: &[Value]) {
        unreachable!()
    }

    fn broadcast(&self, _: &str) {
        unreachable!()
    }

    fn board_changed(&self, _: BoardChanged) {
        unreachable!()
    }
}

impl TaskLocks for Unlinked {
    fn lock<'call>(&'call self, _: &'call str) -> BoxFuture<'call, TaskLock> {
        unreachable!()
    }
}

impl UsageEvents for Unlinked {
    fn track_event(&self, _: &str, _: Option<UmamiProps>) {
        unreachable!()
    }

    fn client_id(&self) -> Option<String> {
        None
    }
}

impl FlagWriter for Unlinked {
    fn write(&self, _: PathBuf, _: String) {
        unreachable!()
    }
}

impl AnalyticsClock for Unlinked {
    fn now(&self) -> i64 {
        0
    }
}

/// No terminal runs.
impl SessionTurns for Unlinked {
    fn activity(&self, _: &str) -> Option<ActivityState> {
        None
    }

    fn is_turn_held_by_background_work(&self, _: &str) -> bool {
        false
    }
}

impl GitActionSessions for Unlinked {
    fn list(&self) -> Vec<Session> {
        Vec::new()
    }

    fn command_cwd(&self, _: &str) -> Option<String> {
        None
    }

    fn live_session_of_task(&self, _: &str) -> Option<String> {
        None
    }

    fn has_live_session_in(&self, _: &str) -> bool {
        false
    }
}

/// No draft is asked for.
impl AnswerAgents for Unlinked {
    fn list(&self) -> Vec<Rc<dyn AnswerAgent>> {
        Vec::new()
    }
}

impl BackgroundAccounts for Unlinked {
    fn for_run<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> LocalBoxFuture<'a, Option<BackgroundRunAccount>> {
        unreachable!()
    }

    fn check_plan_after_failed_run(&self, _: &str) {
        unreachable!()
    }
}

impl AnswerFolders for Unlinked {
    fn home(&self) -> LocalBoxFuture<'_, Result<String, Failure>> {
        unreachable!()
    }

    fn with_run_folder(&self, _: InRunFolder) -> LocalBoxFuture<'_, Result<String, Failure>> {
        unreachable!()
    }
}

impl CallRecords for Unlinked {
    fn record(&self, _: &str, _: &RecordBackgroundCallInput) -> Result<(), Failure> {
        unreachable!()
    }
}

/// The app's git actions, as the core puts them together.
fn app_actions(folder: &TempFolder) -> AppTargetActions {
    app_actions_with(folder, Arc::new(Unlinked))
}

/// The pull requests of the app.
fn links_of(
    folder: &TempFolder,
    worktrees: &Worktrees,
    projects: Arc<dyn Projects>,
    settings: Arc<dyn Settings>,
) -> PrLinks {
    let pull_requests = registry(worktrees, &folder.at("data"));
    let usage = UsageAnalytics::new(
        Arc::new(Unlinked),
        Arc::new(Unlinked),
        Arc::new(SystemFiles),
        Box::new(Unlinked),
    );
    PrLinks::new(PrLinksParts {
        registry: pull_requests,
        remotes: Arc::new(worktrees.clone()),
        git: worktrees.git().clone(),
        clock: Arc::new(TokioClock::new()),
        databases: Arc::new(Unlinked),
        projects,
        project_context: Arc::new(|_: Option<&str>| -> Result<ProjectContext, ArtifactError> {
            unreachable!()
        }),
        settings,
        board_default_base_branch: Arc::new(|_: &str| None),
        sessions: Arc::new(Unlinked),
        announcements: Arc::new(Unlinked),
        locks: Arc::new(Unlinked),
        usage: Arc::new(usage),
        reports: Arc::new(PrReporter::new(Arc::new(Unasked))),
    })
}

fn app_actions_with(folder: &TempFolder, settings: Arc<dyn Settings>) -> AppTargetActions {
    let temp = folder.at("temp");
    std::fs::create_dir_all(&temp).unwrap();
    let disk = FaultyDisk::default();
    let worktrees = worktrees_on(&disk);
    let links = links_of(folder, &worktrees, Arc::new(Unlinked), settings);
    let actions = GitActions::new(GitActionsParts {
        links,
        sessions: Arc::new(Unlinked),
        default_base_branch: Arc::new(|_: &str| "main".to_owned()),
        worktrees,
        temp_directory: temp,
        reports: Arc::new(GitActionsReporter::new(Arc::new(Unasked))),
        longest_message: 4000,
    });

    let bench = Bench::new();
    let world: World = serde_json::from_value(json!({})).unwrap();
    let fake = FakeApp::new(&bench, world);
    let held = held_ones(&fake);
    let agents = AgentDelivery {
        messages: held.to_agents.clone(),
        held: held.messages.clone(),
        sessions: held.terminals.clone(),
        terminal: held.terminals.clone(),
        paste_verifier_of: Rc::new(|_| None),
        paste_errors: held.terminals.clone(),
        background: bench.clone(),
        error_facts: fake.clone(),
    };

    let calls = BackgroundCalls::new(
        Rc::new(Unlinked),
        bench.clone(),
        bench.clone(),
        bench.timers.clone(),
    );
    let answers = AutomationAgent::new(
        Rc::new(Unlinked),
        Rc::new(Unlinked),
        Rc::new(Unlinked),
        calls.clone(),
    );
    let drafts = DraftWriter::new(actions.clone(), Rc::new(answers), Rc::new(Unlinked), calls);
    AppTargetActions {
        actions,
        agents,
        drafts: Rc::new(drafts),
    }
}

fn input<Input: DeserializeOwned>(value: Value) -> Input {
    serde_json::from_value(value).unwrap()
}

fn terminal(project: &str, directory: &str) -> ResolvedGitTarget {
    ResolvedGitTarget {
        target: GitActionTarget::Terminal {
            slot: "one".to_owned(),
        },
        project_id: "p".to_owned(),
        project_path: project.to_owned(),
        directory: directory.to_owned(),
        task: None,
        base_branch: "main".to_owned(),
        session_id: None,
    }
}

/// A repository that keeps line ends as they are written.
fn checkout(folder: &TempFolder) -> String {
    let project = repository(folder);
    git(&project, &["config", "core.autocrlf", "false"]);
    project
}

fn text(path: &str, name: &str) -> String {
    std::fs::read_to_string(std::path::Path::new(path).join(name)).unwrap()
}

// runs-here: the only process is git, in temp folders. The remote is a folder.
#[tokio::test]
async fn a_push_lands_in_the_remote_and_never_throws_away_what_others_pushed() {
    let folder = TempFolder::new();
    let project = checkout(&folder);
    let origin = folder.at("origin.git");
    std::fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-q", "--bare", "-b", "main"]);
    git(&project, &["remote", "add", "origin", &origin]);
    git(&project, &["checkout", "-q", "-b", "work"]);
    let app = app_actions(&folder);
    let target = terminal(&project, &project);
    let on_origin = || git(&origin, &["rev-parse", "refs/heads/work"]);

    folder.write("project/a.txt", "mine\n");
    let stage: GitStageFilesInput = input(json!({ "paths": ["a.txt"], "staged": true }));
    app.stage(&target, &stage).await.unwrap();
    let commit: GitCommitInput = input(json!({ "message": "my work", "pushAfter": false }));
    let committed = app.commit(&target, &commit).await.unwrap();
    assert_eq!(committed, GitActionResult::Done { pull_request: None });
    assert_eq!(git(&project, &["log", "-1", "--format=%s"]), "my work");

    let pushed = app.push(&target).await.unwrap();
    assert_eq!(pushed, GitActionResult::Done { pull_request: None });
    assert_eq!(on_origin(), git(&project, &["rev-parse", "HEAD"]));

    let other = folder.at("other");
    std::fs::create_dir_all(&other).unwrap();
    git(&other, &["clone", "-q", &origin, "."]);
    identity(&other);
    git(&other, &["checkout", "-q", "work"]);
    git(&other, &["commit", "-q", "--allow-empty", "-m", "theirs"]);
    git(&other, &["push", "-q", "origin", "work"]);
    let theirs = on_origin();

    git(&project, &["commit", "-q", "--allow-empty", "-m", "second"]);
    let mine = git(&project, &["rev-parse", "HEAD"]);
    let GitActionResult::Failed { step, message } = app.push(&target).await.unwrap() else {
        panic!("a push that would throw away what others pushed")
    };
    assert_eq!(step, GitActionStep::Push);
    assert!(
        message.contains("fast-forward") || message.contains("failed to push"),
        "{message}"
    );
    assert_eq!(on_origin(), theirs);
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), mine);
}

// runs-here: the only process is git, in temp folders
#[tokio::test]
async fn a_discard_restores_one_file_of_the_folder_it_was_given_and_nothing_else() {
    let folder = TempFolder::new();
    let project = checkout(&folder);
    folder.write("project/a.txt", "kept\n");
    folder.write("project/b.txt", "kept\n");
    git(&project, &["add", "a.txt", "b.txt"]);
    git(&project, &["commit", "-q", "-m", "files"]);
    let tree = folder.at("project/.kangentic/worktrees/1");
    git(
        &project,
        &["worktree", "add", "-q", "-b", "task/one", &tree],
    );
    for name in ["a.txt", "b.txt"] {
        folder.write(&format!("project/{name}"), "of the project\n");
        folder.write(
            &format!("project/.kangentic/worktrees/1/{name}"),
            "of the task\n",
        );
    }
    let app = app_actions(&folder);
    let target = terminal(&project, &tree);

    let seen = app.snapshot(&target, "a.txt").await.unwrap();
    assert_eq!(seen.path, "a.txt");
    assert_eq!(seen.object_id, Some(git(&tree, &["hash-object", "a.txt"])));

    // A change after the confirm opened is not thrown away.
    folder.write("project/.kangentic/worktrees/1/a.txt", "newer\n");
    let asked: GitDiscardFileInput =
        input(json!({ "path": "a.txt", "expectedObjectId": seen.object_id }));
    let refusal = app.discard(&target, &asked).await.unwrap_err();
    assert_eq!(
        refusal.to_string(),
        "a.txt changed since it was shown. Look again before discarding."
    );
    assert_eq!(text(&tree, "a.txt"), "newer\n");

    let seen = app.snapshot(&target, "a.txt").await.unwrap();
    let asked: GitDiscardFileInput =
        input(json!({ "path": "a.txt", "expectedObjectId": seen.object_id }));
    app.discard(&target, &asked).await.unwrap();
    assert_eq!(text(&tree, "a.txt"), "kept\n");
    assert_eq!(text(&tree, "b.txt"), "of the task\n");
    assert_eq!(text(&project, "a.txt"), "of the project\n");
    assert_eq!(text(&project, "b.txt"), "of the project\n");

    // A path that leaves the folder is refused.
    let outside = git(&project, &["hash-object", "a.txt"]);
    let asked: GitDiscardFileInput =
        input(json!({ "path": "../../../a.txt", "expectedObjectId": outside }));
    assert!(app.discard(&target, &asked).await.is_err());
    assert_eq!(text(&project, "a.txt"), "of the project\n");
}

// runs-here: the only process is git, in temp folders
#[tokio::test]
async fn a_terminal_has_no_pull_request_to_pull_and_one_needs_a_title() {
    let folder = TempFolder::new();
    let project = checkout(&folder);
    let app = app_actions(&folder);
    let target = terminal(&project, &project);

    let refusal = app.pull_pull_request(&target).await.unwrap_err();
    assert_eq!(
        refusal.to_string(),
        "Only a task has a pull request to pull from"
    );

    let asked: GitCreatePullRequestInput =
        input(json!({ "title": "   ", "body": "", "baseBranch": "main", "draft": false }));
    let refusal = app.create_pull_request(&target, &asked).await.unwrap_err();
    assert_eq!(refusal.to_string(), "The pull request needs a title");
}

/// The defaults of the app.
struct Defaults;

impl Settings for Defaults {
    fn load(&self) -> AppConfig {
        AppConfig::default()
    }

    fn effective(&self, _: Option<&str>) -> AppConfig {
        AppConfig::default()
    }

    fn save_artifacts(&self, _: ArtifactsConfig) -> bool {
        unreachable!()
    }
}

/// With no agent to write a commit message, the task's title stands in for one, marked as not written.
// runs-here: every agent is a stand-in and no program is started.
#[tokio::test]
async fn a_draft_with_no_agent_to_write_it_is_the_title_of_the_task() {
    let folder = TempFolder::new();
    let app = app_actions_with(&folder, Arc::new(Defaults));
    let mut target = terminal("/app", "/app");
    target.task = Some(task(&json!({ "title": "Add the button" })));
    let asked: GitDraftInput = input(json!({ "kind": "commit-message" }));
    let drafted = app.draft(&target, &asked).await.unwrap();
    assert_eq!(
        drafted,
        GitDraftResult {
            text: "Add the button".to_owned(),
            drafted: false,
        }
    );
}

/// Counts how often the app is asked which project is open, which a look at the pull requests begins with.
#[derive(Default)]
struct Looks(AtomicUsize);

impl Projects for Looks {
    fn get(&self, _: &str) -> Result<Option<Project>, ArtifactError> {
        unreachable!()
    }

    fn has_any(&self) -> Result<bool, ArtifactError> {
        unreachable!()
    }

    fn current(&self) -> Option<String> {
        self.0.fetch_add(1, Ordering::Relaxed);
        None
    }
}

#[tokio::test]
async fn the_pull_requests_of_a_hidden_project_are_not_looked_at() {
    let folder = TempFolder::new();
    let worktrees = worktrees_on(&FaultyDisk::default());
    let looks = Arc::new(Looks::default());
    let links = links_of(&folder, &worktrees, looks.clone(), Arc::new(Defaults));
    let scheduler = PrRefreshScheduler::new(links);
    let project: Project = input(json!({
        "id": "p", "name": "Project", "path": "/app", "github_url": null, "default_agent": "claude",
        "default_model": null, "default_effort": null, "group_id": null, "position": 0,
        "last_opened": "2026-01-01T00:00:00.000Z", "created_at": "2026-01-01T00:00:00.000Z",
    }));

    scheduler.start_for_project(&project);
    PullRequestRefresh::stop(&scheduler, "another");
    tokio::task::yield_now().await;
    assert_eq!(looks.0.load(Ordering::Relaxed), 1);

    scheduler.start_for_project(&project);
    PullRequestRefresh::stop(&scheduler, "p");
    tokio::task::yield_now().await;
    assert_eq!(looks.0.load(Ordering::Relaxed), 1);
}
