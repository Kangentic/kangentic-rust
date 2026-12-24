//! `src/main/remote/remote-worktrees.ts`: a task's worktree on a host. The host's git makes, counts and
//! removes it, and this computer holds an empty folder at the same place to stand in for it.
//!
//! A folder's name proves nothing, because two installations can share one host. Only the host says whose a
//! worktree is, by the mark it put there.

use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli_target::{SshRoot, local_path_to_host};
use kangentic_remote_link::protocol::messages::HostCommandRequest;
use kangentic_shared_domain::git::{stored_worktree_choice, task_uses_worktree};
use kangentic_shared_domain::js::{first_units, trim};
use kangentic_shared_domain::utils::{compute_auto_branch_name, slugify};
use kangentic_shared_types::{Number, WorktreeSkipReason};

use crate::disk::Disk;
use crate::error::{HostError, Result};
use crate::host_paths::RemoteProjectLookup;
use crate::host_transfer::{CommandAccessOf, HostCommandAccess, StopCheck, command};
use crate::report::{ReportSource, Reporter};
use crate::script_answer::{ScriptAnswer, ScriptFailure, line_value, read_answer, says, whole_number};
use crate::{Log, blocking};

mod scripts;
use scripts::{CREATE_SCRIPT, OWNERSHIP_SCRIPT, PENDING_SCRIPT, REMOVE_SCRIPT};

const CREATE_TIMEOUT_MS: f64 = 240_000.0;
const REMOVE_TIMEOUT_MS: f64 = 60_000.0;
const OWNERSHIP_TIMEOUT_MS: f64 = 30_000.0;
/// `slugify`'s own length.
const SLUG_LENGTH: usize = 20;

pub const WORKTREE_NOT_OURS_ERROR_NAME: &str = "WorktreeNotOursError";

/// What a worktree's creation reads of its task.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct RemoteWorktreeTask {
    pub id: String,
    pub title: String,
    pub display_id: Number,
    pub worktree_path: Option<String>,
    pub worktree_folder: Option<String>,
    pub branch_name: Option<String>,
    pub base_branch: Option<String>,
    pub use_worktree: Option<Number>,
}

/// The task a worktree has to belong to. The branch is the one on the task's row.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct WorktreeOwner {
    pub id: String,
    pub branch: Option<String>,
}

/// The names and places of worktrees, and which branch names git may be handed.
pub trait WorktreeNames: Send + Sync {
    /// `taskWorktreeFolderFor(task)`
    fn folder_for(&self, task: &RemoteWorktreeTask) -> String;
    /// `numberTakenFolderFor(task)`
    fn number_taken_folder_for(&self, task: &RemoteWorktreeTask) -> String;
    /// `worktreesRootFor(projectPath)`
    fn worktrees_root_for(&self, project_path: &str) -> String;
    /// `isSafeBranchName(name)`
    fn is_safe_branch_name(&self, name: &str) -> bool;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedWorktree {
    /// The folder on this computer that stands in for it.
    pub worktree_path: String,
    pub branch_name: String,
    pub worktree_folder: String,
    /// `None` for a branch that was there before.
    pub base_branch: Option<String>,
    pub fork_point_sha: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnsureWorktreeResult {
    Created(CreatedWorktree),
    /// The task has one already.
    Reused,
    Skipped(WorktreeSkipReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteWorktreeRemoval {
    Removed,
    /// The folder is another task's, or cannot be proved to be this one's. Nothing to try again.
    NotOurs,
    /// The host could not be asked, or git refused.
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteWorktreeOwnership {
    Ours,
    NotOurs,
    /// The host says that nothing is there.
    Gone,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingChanges {
    pub uncommitted_file_count: u64,
    /// `None` on a detached head.
    pub current_branch: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorktreeGitConfig<'a> {
    pub worktrees_enabled: bool,
    pub default_base_branch: &'a str,
}

/// Where a creation tells how far it is.
pub type OnPhase<'a> = &'a (dyn Fn(&str) + Send + Sync);

/// `hostWorktreePathFor`: the host's path of a worktree. Anything but a folder right below
/// `.kangentic/worktrees/` is refused, because a removal deletes it.
pub fn host_worktree_path_for(
    local_worktree_path: &str,
    shell_folder: &str,
    host_repo_path: &str,
    platform: Platform,
) -> Result<String> {
    let roots = [SshRoot {
        local: shell_folder.to_owned(),
        host: host_repo_path.to_owned(),
    }];
    let host_path = local_path_to_host(local_worktree_path, &roots, platform);
    let prefix = format!("{}/.kangentic/worktrees/", host_repo_path.trim_end_matches('/'));
    match host_path.strip_prefix(&prefix) {
        Some(folder) if !folder.contains('/') && !matches!(folder, "" | "." | "..") => Ok(host_path),
        _ => Err(HostError::new(format!(
            "Refusing to touch {host_path} on the host: it is not a worktree folder of this project."
        ))),
    }
}

/// Why a folder is not the task's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NotOurs {
    OtherTask,
    OtherBranch,
    /// Files with no worktree.
    Husk,
}

impl NotOurs {
    fn from_host(word: &str) -> Option<Self> {
        match word {
            "other-task" => Some(Self::OtherTask),
            "other-branch" => Some(Self::OtherBranch),
            "husk" => Some(Self::Husk),
            _ => None,
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::OtherTask => "other-task",
            Self::OtherBranch => "other-branch",
            Self::Husk => "husk",
        }
    }

    fn error(self, folder: &str, branch: &str) -> HostError {
        let new_folder = "move this task to To Do, which starts it over in a folder of its own";
        let message = match self {
            Self::OtherTask => format!(
                "Worktree folder {folder} on the host belongs to another task, from another Kangentic installation. To go on, {new_folder}."
            ),
            Self::OtherBranch => format!(
                "Worktree folder {folder} on the host is not on this task's branch, and nothing marks it as this task's. If it is, switch it back to {branch}. If not, {new_folder}."
            ),
            Self::Husk => format!(
                "Worktree folder {folder} on the host holds files but no git worktree, so it was left alone. Clear the folder on the host, or {new_folder}."
            ),
        };
        HostError::refusal_named(WORKTREE_NOT_OURS_ERROR_NAME, message)
    }
}

enum OwnerState {
    Ours,
    Gone,
    NotOurs(NotOurs),
}

/// The words of a script that failed.
fn failure_text(answer: &ScriptAnswer) -> Option<String> {
    Some(match answer.failure.as_ref()? {
        ScriptFailure::NotRun(error) | ScriptFailure::Said(error) => error.clone(),
        ScriptFailure::TimedOut => "Git on the host took too long to answer.".to_owned(),
        ScriptFailure::Exited { stderr, .. } if !stderr.is_empty() => stderr.clone(),
        ScriptFailure::Exited { code, .. } => format!("The host's shell exited with {code}."),
    })
}

/// The value of a line, or nothing at all.
fn value<'a>(lines: &'a [String], key: &str) -> &'a str {
    trim(line_value(lines, key).unwrap_or_default())
}

fn some_text(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

/// The branches a new one may start from, best first, and whether the task named one itself.
fn base_candidates<'a>(task: &'a RemoteWorktreeTask, default_base_branch: &'a str) -> (Vec<&'a str>, bool) {
    let named = task.base_branch.as_deref().map(trim);
    if let Some(named) = named.filter(|named| !named.is_empty()) {
        return (vec![named], true);
    }
    let mut candidates = Vec::new();
    for name in [trim(default_base_branch), "main", "master"] {
        if !name.is_empty() && !candidates.contains(&name) {
            candidates.push(name);
        }
    }
    (candidates, false)
}

/// The worktrees of one project on a host.
#[derive(Clone)]
pub struct HostWorktrees {
    pub access: Arc<dyn HostCommandAccess>,
    pub host_repo_path: String,
    /// The folder on this computer that stands in for the project.
    pub shell_folder: String,
    pub names: Arc<dyn WorktreeNames>,
    pub disk: Arc<dyn Disk>,
    pub platform: Platform,
    pub log: Log,
    pub reporter: Arc<dyn Reporter>,
}

impl HostWorktrees {
    async fn run(&self, script: &str, args: &[&str], timeout_ms: f64) -> Result<ScriptAnswer> {
        let args = [&["-c", script, "kangentic-worktree"], args].concat();
        let request = HostCommandRequest {
            cwd: Some(self.host_repo_path.clone()),
            ..command("sh", &args, timeout_ms)
        };
        self.access.run_command(request).await.map(read_answer)
    }

    fn host_path_of(&self, worktree_path: &str) -> Result<String> {
        host_worktree_path_for(
            worktree_path,
            &self.shell_folder,
            &self.host_repo_path,
            self.platform,
        )
    }

    fn local_path_of(&self, folder: &str) -> String {
        let root = self.names.worktrees_root_for(&self.shell_folder);
        self.platform.join(&[&root, folder])
    }

    /// Makes the task's worktree on the host, or says why it makes none.
    pub async fn ensure_worktree(
        &self,
        task: &RemoteWorktreeTask,
        git_config: WorktreeGitConfig<'_>,
        on_phase: Option<OnPhase<'_>>,
        stop: Option<StopCheck<'_>>,
    ) -> Result<EnsureWorktreeResult> {
        let choice = stored_worktree_choice(task.use_worktree);
        if !task_uses_worktree(git_config.worktrees_enabled, choice) {
            return Ok(EnsureWorktreeResult::Skipped(WorktreeSkipReason::Disabled));
        }
        let folder = self.names.folder_for(task);
        let task_path = self.local_path_of(&folder);
        self.host_path_of(&task_path)?;
        let short_id = first_units(&task.id, 8);
        let branch_name = task.branch_name.clone().unwrap_or_else(|| {
            let slug = slugify(&task.title, SLUG_LENGTH);
            compute_auto_branch_name(if slug.is_empty() { "task" } else { &slug }, short_id)
        });
        let owner = WorktreeOwner {
            id: task.id.clone(),
            branch: Some(branch_name.clone()),
        };
        let has = |text: &Option<String>| text.as_deref().is_some_and(|text| !text.is_empty());
        if has(&task.worktree_path) {
            match self.owner_state(&task_path, &owner).await? {
                OwnerState::Ours => return Ok(EnsureWorktreeResult::Reused),
                OwnerState::Gone => {}
                OwnerState::NotOurs(state) => return Err(state.error(&folder, &branch_name)),
            }
        }
        if let Some(on_phase) = on_phase {
            on_phase("creating-worktree");
        }
        let stopped = || stop.and_then(|stop| stop());
        if let Some(reason) = stopped() {
            return Err(reason);
        }
        let (candidates, is_explicit) = base_candidates(task, git_config.default_base_branch);
        for name in [&[branch_name.as_str()], candidates.as_slice()].concat() {
            if !self.names.is_safe_branch_name(name) {
                return Err(HostError::refusal(format!(
                    "Could not make the worktree on the host: \"{name}\" is not a usable branch name."
                )));
            }
        }
        let is_first = !has(&task.worktree_path) && !has(&task.worktree_folder);
        let spare_folder = if is_first {
            self.names.number_taken_folder_for(task)
        } else {
            String::new()
        };
        // A branch a person named can be the other installation's too, so at a first creation it proves nothing.
        let proves = !is_first || branch_name.ends_with(&format!("-{short_id}"));
        let fixed = [
            self.host_repo_path.as_str(),
            &task.id,
            &branch_name,
            if is_explicit { "1" } else { "0" },
            if proves { &branch_name } else { "" },
            if is_first { "first" } else { "recorded" },
            &folder,
            &spare_folder,
        ];
        let args = [&fixed, candidates.as_slice()].concat();
        let answer = self.run(CREATE_SCRIPT, &args, CREATE_TIMEOUT_MS).await?;
        let lines = &answer.lines;
        let is_created = says(lines, "created");
        let created_folder = value(lines, "folder");
        let is_known_folder =
            !created_folder.is_empty() && (created_folder == folder || created_folder == spare_folder);
        let local_path = self.local_path_of(created_folder);
        if let Some(reason) = stopped() {
            // The task let go meanwhile, so nothing else will ever take this worktree away.
            if is_created && is_known_folder {
                self.remove_worktree(&local_path, &owner).await;
            }
            return Err(reason);
        }
        if let Some(error) = failure_text(&answer) {
            return Err(HostError::refusal(format!(
                "Could not make the worktree on the host: {error}"
            )));
        }
        if let Some(reason) = lines.iter().find_map(|line| line.strip_prefix("skip:")) {
            return match reason {
                "not-a-repo" => Ok(EnsureWorktreeResult::Skipped(WorktreeSkipReason::NotARepo)),
                "nested-worktree" => Ok(EnsureWorktreeResult::Skipped(WorktreeSkipReason::NestedWorktree)),
                "no-commits" => Ok(EnsureWorktreeResult::Skipped(WorktreeSkipReason::NoCommits)),
                _ => Err(HostError::new(format!(
                    "The host's git answered with an unknown reason: {reason}"
                ))),
            };
        }
        if let Some(state) = NotOurs::from_host(value(lines, "refused")) {
            return Err(state.error(&folder, &branch_name));
        }
        if !is_created {
            return Err(HostError::new(
                "The host did not say the worktree was made, so it was not recorded.",
            ));
        }
        if !is_known_folder {
            return Err(HostError::new(
                "The host did not say which folder the worktree is in, so it was not recorded.",
            ));
        }
        let add_exit = value(lines, "add-exit");
        if !add_exit.is_empty() {
            let said = value(lines, "add-said");
            (self.log)(&format!(
                "[WORKTREE] git worktree add on the host exited {add_exit} after it finished {created_folder}, as a failing post-checkout hook makes it do. The worktree is whole, so it is used. Git wrote: {said}"
            ));
        }
        let (disk, path) = (self.disk.clone(), local_path.clone());
        if let Err(error) = blocking(move || disk.create_directories(&path)).await {
            self.remove_worktree(&local_path, &owner).await;
            return Err(HostError::file(&error, "mkdir", &local_path));
        }
        Ok(EnsureWorktreeResult::Created(CreatedWorktree {
            branch_name: some_text(value(lines, "branch")).unwrap_or(branch_name),
            worktree_folder: created_folder.to_owned(),
            base_branch: some_text(value(lines, "base")),
            fork_point_sha: some_text(value(lines, "sha")),
            worktree_path: local_path,
        }))
    }

    /// Whose the worktree is, as the host says. A host that cannot say is an error.
    pub async fn worktree_ownership(
        &self,
        worktree_path: &str,
        owner: &WorktreeOwner,
    ) -> Result<RemoteWorktreeOwnership> {
        Ok(match self.owner_state(worktree_path, owner).await? {
            OwnerState::Ours => RemoteWorktreeOwnership::Ours,
            OwnerState::Gone => RemoteWorktreeOwnership::Gone,
            OwnerState::NotOurs(_) => RemoteWorktreeOwnership::NotOurs,
        })
    }

    async fn owner_state(&self, worktree_path: &str, owner: &WorktreeOwner) -> Result<OwnerState> {
        let host_path = self.host_path_of(worktree_path)?;
        let args = [&host_path, &owner.id, owner.branch.as_deref().unwrap_or_default()];
        let answer = self.run(OWNERSHIP_SCRIPT, &args, OWNERSHIP_TIMEOUT_MS).await?;
        if let Some(error) = failure_text(&answer) {
            return Err(HostError::refusal(error));
        }
        match value(&answer.lines, "owner") {
            "ours" => Ok(OwnerState::Ours),
            "free" => Ok(OwnerState::Gone),
            state => NotOurs::from_host(state)
                .map(OwnerState::NotOurs)
                .ok_or_else(|| HostError::new("The host did not say whose the worktree is.")),
        }
    }

    /// What a removal would destroy. Another task's worktree counts as nothing, and with no owner every file
    /// counts.
    pub async fn pending_changes(
        &self,
        worktree_path: &str,
        owner: Option<&WorktreeOwner>,
    ) -> Result<PendingChanges> {
        let host_path = self.host_path_of(worktree_path)?;
        let id = owner.map_or("", |owner| &owner.id);
        let branch = owner.and_then(|owner| owner.branch.as_deref());
        let args = [host_path.as_str(), id, branch.unwrap_or_default()];
        let answer = self.run(PENDING_SCRIPT, &args, REMOVE_TIMEOUT_MS).await?;
        if let Some(error) = failure_text(&answer) {
            return Err(HostError::refusal(error));
        }
        let count = whole_number(value(&answer.lines, "uncommitted"));
        Ok(PendingChanges {
            uncommitted_file_count: count
                .ok_or_else(|| HostError::new("The host did not say how many files are changed."))?,
            current_branch: some_text(value(&answer.lines, "branch")),
        })
    }

    /// Removes the worktree from the host, and then what stands in for it here.
    pub async fn remove_worktree(&self, worktree_path: &str, owner: &WorktreeOwner) -> RemoteWorktreeRemoval {
        let host_path = match self.host_path_of(worktree_path) {
            Ok(host_path) => host_path,
            Err(error) => {
                self.reporter
                    .report(ReportSource::Host, &error, "worktree_path", None);
                (self.log)(&format!("[WORKTREE] {error}"));
                return RemoteWorktreeRemoval::Failed;
            }
        };
        let branch = owner.branch.as_deref().unwrap_or_default();
        let args = [self.host_repo_path.as_str(), &host_path, &owner.id, branch];
        let answer = match self.run(REMOVE_SCRIPT, &args, REMOVE_TIMEOUT_MS).await {
            Ok(answer) => answer,
            Err(error) => {
                (self.log)(&format!(
                    "[WORKTREE] could not reach the host to remove {host_path}: {error}"
                ));
                return RemoteWorktreeRemoval::Failed;
            }
        };
        let error = failure_text(&answer);
        let not_ours = NotOurs::from_host(value(&answer.lines, "not-ours")).filter(|_| error.is_none());
        let removal = if let Some(state) = not_ours {
            let state = state.as_str();
            (self.log)(&format!(
                "[WORKTREE] left {host_path} on the host: it is not provably this task's ({state})"
            ));
            RemoteWorktreeRemoval::NotOurs
        } else if error.is_some() || !says(&answer.lines, "removed") {
            let why = error.unwrap_or_else(|| "the host did not confirm it".to_owned());
            (self.log)(&format!(
                "[WORKTREE] could not remove {host_path} on the host: {why}"
            ));
            return RemoteWorktreeRemoval::Failed;
        } else {
            RemoteWorktreeRemoval::Removed
        };
        let (disk, path) = (self.disk.clone(), worktree_path.to_owned());
        // An empty folder that is left here does no harm.
        let _ = blocking(move || disk.remove_tree(&path)).await;
        removal
    }
}

/// `createRemoteWorktreeResolver`: finds the worktrees of a project by its folder on this computer.
#[derive(Clone)]
pub struct RemoteWorktreeResolver {
    pub remote_of_project: RemoteProjectLookup,
    pub access: CommandAccessOf,
    pub names: Arc<dyn WorktreeNames>,
    pub disk: Arc<dyn Disk>,
    pub platform: Platform,
    pub log: Log,
    pub reporter: Arc<dyn Reporter>,
}

impl RemoteWorktreeResolver {
    /// `None` for a project on this computer.
    pub fn worktrees_of(&self, project_path: &str) -> Result<Option<HostWorktrees>> {
        let remote = (self.remote_of_project)(project_path)?;
        Ok(remote.map(|remote| HostWorktrees {
            access: (self.access)(&remote.host_id),
            host_repo_path: remote.path,
            shell_folder: project_path.to_owned(),
            names: self.names.clone(),
            disk: self.disk.clone(),
            platform: self.platform,
            log: self.log.clone(),
            reporter: self.reporter.clone(),
        }))
    }
}

#[cfg(test)]
mod tests;
