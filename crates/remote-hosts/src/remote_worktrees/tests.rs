use super::*;
use kangentic_analytics_push::analytics::handled_report::RanForBucket;
use kangentic_port_fixtures::{Case, load};
use kangentic_remote_link::protocol::messages::HostCommandResult;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Mutex;

use crate::disk::MemoryDisk;
use crate::host_git::HostGit;
use crate::lock;
use crate::testing::{FakeAccess, FakeHost, Reply, describe_error, outcome_of};

const SHELL: &str = "/data/shells/lab";
const REPO: &str = "/home/dev/api";

/// As the originals have them, whose own task ports them.
struct Names;

impl WorktreeNames for Names {
    fn folder_for(&self, task: &RemoteWorktreeTask) -> String {
        let last = |path: &String| {
            let last = path.split(['\\', '/']).rfind(|part| !part.is_empty());
            last.map(str::to_owned)
        };
        let folder = task.worktree_folder.clone();
        folder
            .or_else(|| task.worktree_path.as_ref().and_then(last))
            .unwrap_or_else(|| task.display_id.to_string())
    }

    fn number_taken_folder_for(&self, task: &RemoteWorktreeTask) -> String {
        format!("{}-{}", task.display_id, &task.id[..8])
    }

    fn worktrees_root_for(&self, project_path: &str) -> String {
        format!("{project_path}/.kangentic/worktrees")
    }

    fn is_safe_branch_name(&self, name: &str) -> bool {
        !name.is_empty() && !name.starts_with('-') && !name.contains("..")
    }
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum WorktreeCall {
    Ensure {
        #[serde(default)]
        task: serde_json::Map<String, Value>,
        enabled: Option<bool>,
        base: Option<String>,
        stop_after: Option<usize>,
    },
    Owner {
        path: String,
        owner: WorktreeOwner,
    },
    Remove {
        path: String,
        owner: WorktreeOwner,
    },
    Pending {
        path: String,
        owner: Option<WorktreeOwner>,
    },
}

type Told = Arc<Mutex<Vec<Value>>>;

struct TellReports(Told);

impl Reporter for TellReports {
    fn report(
        &self,
        source: ReportSource,
        error: &HostError,
        stage: &str,
        ran_for: Option<RanForBucket>,
    ) -> bool {
        assert_eq!((source, ran_for), (ReportSource::Host, None));
        let report = json!([describe_error(error), { "tags": { "stage": stage } }]);
        lock(&self.0).push(json!({ "report": report }));
        false
    }
}

fn worktrees(access: Arc<dyn HostCommandAccess>, disk: Arc<MemoryDisk>, told: &Told) -> HostWorktrees {
    let lines = told.clone();
    HostWorktrees {
        access,
        host_repo_path: REPO.to_owned(),
        shell_folder: SHELL.to_owned(),
        names: Arc::new(Names),
        disk,
        platform: Platform::Linux,
        log: Arc::new(move |line| lock(&lines).push(json!({ "log": line }))),
        reporter: Arc::new(TellReports(told.clone())),
    }
}

fn shown(result: EnsureWorktreeResult) -> Value {
    match result {
        EnsureWorktreeResult::Created(made) => json!({
            "worktreePath": made.worktree_path, "branchName": made.branch_name,
            "worktreeFolder": made.worktree_folder, "baseBranch": made.base_branch,
            "forkPointSha": made.fork_point_sha,
        }),
        EnsureWorktreeResult::Reused => json!({ "skipped": true, "reason": "reused" }),
        EnsureWorktreeResult::Skipped(reason) => json!({ "skipped": true, "reason": reason }),
    }
}

async fn call_worktrees(
    worktrees: &HostWorktrees,
    host: &Arc<FakeHost>,
    told: &Told,
    call: WorktreeCall,
) -> Result<Value> {
    Ok(match call {
        WorktreeCall::Ensure {
            task,
            enabled,
            base,
            stop_after,
        } => {
            let mut whole = json!({
                "id": "abcdef12-0000-4000-8000-000000000000", "title": "Fix login bug", "display_id": 7,
            });
            whole.as_object_mut().unwrap().extend(task);
            let task: RemoteWorktreeTask = serde_json::from_value(whole).unwrap();
            let stop = || {
                let is_over = stop_after.is_some_and(|after| host.asked().len() >= after);
                is_over.then(|| HostError::new("The task moved on."))
            };
            let on_phase = |phase: &str| lock(told).push(json!({ "phase": phase }));
            let git_config = WorktreeGitConfig {
                worktrees_enabled: enabled.unwrap_or(true),
                default_base_branch: base.as_deref().unwrap_or("main"),
            };
            let made = worktrees.ensure_worktree(&task, git_config, Some(&on_phase), Some(&stop));
            shown(made.await?)
        }
        WorktreeCall::Owner { path, owner } => match worktrees.worktree_ownership(&path, &owner).await? {
            RemoteWorktreeOwnership::Ours => "ours".into(),
            RemoteWorktreeOwnership::NotOurs => "not-ours".into(),
            RemoteWorktreeOwnership::Gone => "gone".into(),
        },
        WorktreeCall::Pending { path, owner } => {
            let pending = worktrees.pending_changes(&path, owner.as_ref()).await?;
            json!({ "uncommittedFileCount": pending.uncommitted_file_count, "currentBranch": pending.current_branch })
        }
        WorktreeCall::Remove { path, owner } => match worktrees.remove_worktree(&path, &owner).await {
            RemoteWorktreeRemoval::Removed => "removed".into(),
            RemoteWorktreeRemoval::NotOurs => "not-ours".into(),
            RemoteWorktreeRemoval::Failed => "failed".into(),
        },
    })
}

async fn replay(case: &Case) {
    use kangentic_agent_common::files::Files;
    let host = Arc::new(FakeHost::new(case.argument::<Vec<Reply>>(1)));
    let (disk, told) = (Arc::new(MemoryDisk::new(case.files())), Told::default());
    let worktrees = worktrees(Arc::new(FakeAccess(host.clone())), disk.clone(), &told);
    let outcome = call_worktrees(&worktrees, &host, &told, case.argument(0)).await;
    let mut result = outcome_of(&outcome);
    let is_here = |folder: &&str| disk.exists(&format!("{SHELL}/.kangentic/worktrees/{folder}"));
    let here: Vec<_> = ["7", "7-abcdef12", "old"].into_iter().filter(is_here).collect();
    result.insert("asked".to_owned(), json!(host.asked()));
    result.insert("told".to_owned(), json!(*lock(&told)));
    result.insert("here".to_owned(), json!(here));
    case.assert_returns(&result);
}

// runs-here: the host answers from a list, and no git starts.
#[tokio::test]
async fn makes_and_removes_worktrees_as_the_original_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "host-worktrees") {
        replay(&case).await;
    }
}

// runs-here: the host answers from a list, and no git starts.
#[tokio::test]
async fn takes_a_worktree_back_that_nothing_here_can_stand_in_for() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "host-worktrees-blocked") {
        replay(&case).await;
    }
}

#[test]
fn only_a_folder_right_below_the_worktrees_has_a_path() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "host-worktree-paths") {
        let (shell, repo): (String, String) = (case.argument(1), case.argument(2));
        let outcomes: Vec<_> = case
            .argument::<Vec<String>>(0)
            .iter()
            .map(|path| outcome_of(&host_worktree_path_for(path, &shell, &repo, Platform::Linux)))
            .collect();
        case.assert_returns(&outcomes);
    }
}

/// A host whose answers fit every script.
struct Willing {
    host_id: String,
    asked: Arc<Mutex<Vec<(String, HostCommandRequest)>>>,
    stdout: String,
}

impl HostCommandAccess for Willing {
    fn run_command(
        &self,
        request: HostCommandRequest,
    ) -> kangentic_remote_link::Later<Result<HostCommandResult>> {
        lock(&self.asked).push((self.host_id.clone(), request));
        Box::pin(std::future::ready(Ok(HostCommandResult {
            code: Some(0),
            stdout: self.stdout.clone(),
            stderr: String::new(),
            timed_out: false,
            error: None,
        })))
    }
}

fn owner() -> WorktreeOwner {
    WorktreeOwner {
        id: "abcdef12-0000-4000-8000-000000000000".to_owned(),
        branch: Some("fix-login-bug-abcdef12".to_owned()),
    }
}

#[tokio::test]
async fn a_project_on_this_computer_has_no_host_worktrees() {
    let asked: Arc<Mutex<Vec<(String, HostCommandRequest)>>> = Arc::default();
    let requests = asked.clone();
    let resolver = RemoteWorktreeResolver {
        remote_of_project: Arc::new(|path| {
            Ok((path == SHELL).then(|| kangentic_shared_types::ProjectRemote {
                host_id: "host-1".to_owned(),
                path: REPO.to_owned(),
            }))
        }),
        access: Arc::new(move |host_id| {
            Arc::new(Willing {
                host_id: host_id.to_owned(),
                asked: requests.clone(),
                stdout: "KG:owner:ours\n".to_owned(),
            })
        }),
        names: Arc::new(Names),
        disk: Arc::new(MemoryDisk::default()),
        platform: Platform::Linux,
        log: Arc::new(|_| {}),
        reporter: Arc::new(crate::testing::NoReports),
    };
    for case in load(env!("CARGO_MANIFEST_DIR"), "host-worktree-projects") {
        let mut found = Vec::new();
        for project in case.argument::<Vec<String>>(0) {
            let path = format!("{SHELL}/.kangentic/worktrees/7");
            found.push(match resolver.worktrees_of(&project).unwrap() {
                Some(worktrees) => {
                    let ownership = worktrees.worktree_ownership(&path, &owner()).await.unwrap();
                    assert_eq!(ownership, RemoteWorktreeOwnership::Ours);
                    json!("ours")
                }
                None => Value::Null,
            });
        }
        let asked: Vec<_> = lock(&asked)
            .iter()
            .map(|(host_id, request)| json!([host_id, request.cwd, request.args[3]]))
            .collect();
        case.assert_returns(&json!({ "found": found, "asked": asked }));
    }
}

// runs-here: the scripts are read, not run.
#[tokio::test]
async fn its_scripts_are_the_originals() {
    let first = 96 * 1024;
    let asked: Arc<Mutex<Vec<(String, HostCommandRequest)>>> = Arc::default();
    let access = Arc::new(Willing {
        host_id: String::new(),
        asked: asked.clone(),
        stdout: format!(
            "KG:code:0\nKG:size:{}\nKG:id:git-1-2\nKG:owner:free\n",
            first * 1000
        ),
    });
    let git = HostGit {
        access: access.clone(),
        host_directory: "/x".to_owned(),
    };
    let worktrees = worktrees(access, Arc::default(), &Told::default());
    let task: RemoteWorktreeTask =
        serde_json::from_value(json!({ "id": owner().id, "title": "Fix login bug", "display_id": 7 }))
            .unwrap();
    let config = WorktreeGitConfig {
        worktrees_enabled: true,
        default_base_branch: "main",
    };
    let path = format!("{SHELL}/.kangentic/worktrees/7");
    let _ = git.run(&[], None).await;
    let _ = git.read_object("a", None, 1).await;
    let _ = git.read_working_file("a", 1).await;
    let _ = git.count_untracked(&["a"]).await;
    let _ = git.fingerprint().await;
    let _ = worktrees.ensure_worktree(&task, config, None, None).await;
    worktrees.remove_worktree(&path, &owner()).await;
    let _ = worktrees.worktree_ownership(&path, &owner()).await;
    let _ = worktrees.pending_changes(&path, Some(&owner())).await;
    let scripts: Vec<_> = lock(&asked)
        .iter()
        .map(|(_, request)| request.args[1].clone())
        .collect();
    for case in load(env!("CARGO_MANIFEST_DIR"), "host-git-scripts") {
        case.assert_returns(&scripts);
    }
}
