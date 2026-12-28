//! `stage-files.ts`: stages and unstages files, and throws away the changes of one.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use indexmap::IndexSet;
use kangentic_agent_common::Platform;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    GitDiscardFileInput, GitFileSnapshot, GitStageFilesInput, GitStageFilesInputPaths,
};

use super::action_target::{GitActionError, GitActions, ResolvedGitTarget, refused};
use super::failure::failure_line;
use super::run_git_captured::{CaptureOptions, CapturedGitRun, Unfinished, run_git_captured};

const STAGE_TIMEOUT: Duration = Duration::from_secs(30);
const LITERAL: &str = "--literal-pathspecs";

/// `gitRefusal(run)`: why git did not do it.
fn git_refusal(run: &CapturedGitRun) -> GitActionError {
    match run.unfinished {
        Some(Unfinished::Timeout) => refused("Git did not finish in time"),
        Some(Unfinished::Unavailable) => refused(run.stderr_or("The host did not answer")),
        None => {
            let line = failure_line(run);
            refused(if line.is_empty() {
                "Git could not change this file".to_owned()
            } else {
                line
            })
        }
    }
}

/// `checkedPaths(paths)`: the paths as git reads them, each once. They stay inside the checkout.
///
/// # Errors
/// When none is named, or one is outside.
pub fn checked_paths(paths: &[String], platform: Platform) -> Result<Vec<String>, RefusalError> {
    let unnamed = || RefusalError::new("No file was named");
    let mut checked = IndexSet::new();
    for path in paths {
        if path.is_empty() {
            return Err(unnamed());
        }
        // Git's paths have slashes on every system.
        let normalized = if platform.is_windows() {
            Platform::Linux.normalize(&path.replace('\\', "/"))
        } else {
            Platform::Linux.normalize(path)
        };
        let bytes = normalized.as_bytes();
        let has_drive =
            matches!(bytes, [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic());
        if normalized == "." || normalized == "./" {
            return Err(unnamed());
        }
        if normalized.starts_with('/')
            || has_drive
            || normalized == ".."
            || normalized.starts_with("../")
        {
            return Err(RefusalError::new("That file is outside this checkout"));
        }
        checked.insert(normalized);
    }
    if checked.is_empty() {
        return Err(unnamed());
    }
    Ok(checked.into_iter().collect())
}

/// `stagingArgs(input, withHead)`: what git is told. A repository with no commit has no head to restore from.
///
/// # Errors
/// When a path is not one [`checked_paths`] takes.
pub fn staging_args(
    input: &GitStageFilesInput,
    with_head: bool,
    platform: Platform,
) -> Result<Vec<String>, RefusalError> {
    let named = match &input.paths {
        GitStageFilesInputPaths::List(paths) => Some(checked_paths(paths, platform)?),
        GitStageFilesInputPaths::All(_) => None,
    };
    let (command, everything): (&[&str], &str) = if input.staged {
        (&["add", "-A", "--"], ":/")
    } else if with_head {
        (&["restore", "--staged", "--"], ":/")
    } else {
        let remove = &["rm", "-r", "-f", "--cached", "-q", "--ignore-unmatch", "--"];
        (remove, ".")
    };
    let literal = named.is_some().then_some(LITERAL);
    let words = literal.into_iter().chain(command.iter().copied());
    let words = words.map(str::to_owned);
    Ok(words
        .chain(named.unwrap_or_else(|| vec![everything.to_owned()]))
        .collect())
}

impl GitActions {
    fn checked_path(&self, path: &str) -> Result<String, GitActionError> {
        let mut checked = checked_paths(&[path.to_owned()], self.git().parts().platform)?;
        Ok(checked.swap_remove(0))
    }

    async fn stage_run<Argument: AsRef<str> + Sync>(
        &self,
        directory: &str,
        args: &[Argument],
    ) -> Result<CapturedGitRun, GitActionError> {
        let options = CaptureOptions::within(STAGE_TIMEOUT);
        Ok(run_git_captured(self.git(), directory, args, options).await?)
    }

    /// `runOrRefuse(directory, args)`
    async fn run_or_refuse<Argument: AsRef<str> + Sync>(
        &self,
        directory: &str,
        args: &[Argument],
    ) -> Result<CapturedGitRun, GitActionError> {
        let run = self.stage_run(directory, args).await?;
        if run.worked() {
            Ok(run)
        } else {
            Err(git_refusal(&run))
        }
    }

    /// `inStagingQueue(directory, run)`: in turn, so that two never meet at git's index lock.
    async fn in_staging_queue<Answer>(
        &self,
        directory: &str,
        work: impl Future<Output = Result<Answer, GitActionError>>,
    ) -> Result<Answer, GitActionError> {
        let key = self.key_of(directory);
        let turns = Arc::clone(self.staging().entry(key.clone()).or_default());
        let turn = turns.lock().await;
        let answer = work.await;
        drop(turn);
        drop(turns);
        // The map has the last one when nobody waits. A new one needs the map to join.
        let mut staging = self.staging();
        if staging
            .get(&key)
            .is_some_and(|turns| Arc::strong_count(turns) == 1)
        {
            staging.remove(&key);
        }
        answer
    }

    /// `readCheckedOutBranch(directory)`
    async fn read_checked_out_branch(
        &self,
        directory: &str,
    ) -> Result<Option<String>, GitActionError> {
        let run = self
            .stage_run(directory, &["symbolic-ref", "--quiet", "--short", "HEAD"])
            .await?;
        match run.exit_code {
            Some(0) => Ok(printed(&run)),
            Some(1) => Ok(None),
            _ => Err(git_refusal(&run)),
        }
    }

    /// `readUsableTarget(resolved)`: refuses a checkout that staging must not touch now.
    async fn assert_stageable(&self, resolved: &ResolvedGitTarget) -> Result<(), GitActionError> {
        let directory = &resolved.directory;
        if self.is_directory_action_running(directory) {
            return Err(refused("Wait for the commit or push to finish"));
        }
        self.assert_folder_is_there(directory)?;
        let branch = self.read_checked_out_branch(directory).await?;
        self.assert_target_usable(resolved, branch.as_deref())
    }

    /// `hasHead(directory)`: whether there is a commit. A git that cannot say counts as yes.
    pub(super) async fn has_head(
        &self,
        directory: &str,
        options: CaptureOptions,
    ) -> Result<bool, GitActionError> {
        let args = ["rev-parse", "--verify", "--quiet", "HEAD"];
        let run = run_git_captured(self.git(), directory, &args, options).await?;
        Ok(run.exit_code != Some(1))
    }

    /// `stageFilesInTarget(resolved, input)`
    ///
    /// # Errors
    /// When a path is outside the checkout, the checkout must not be touched now, or git says no.
    pub async fn stage_files_in_target(
        &self,
        resolved: &ResolvedGitTarget,
        input: &GitStageFilesInput,
    ) -> Result<(), GitActionError> {
        let platform = self.git().parts().platform;
        if let GitStageFilesInputPaths::List(paths) = &input.paths {
            checked_paths(paths, platform)?;
        }
        let directory = &resolved.directory;
        self.in_staging_queue(directory, async {
            self.assert_stageable(resolved).await?;
            let with_head = input.staged
                || self
                    .has_head(directory, CaptureOptions::within(STAGE_TIMEOUT))
                    .await?;
            let args = staging_args(input, with_head, platform)?;
            self.run_or_refuse(directory, &args).await?;
            Ok(())
        })
        .await
    }

    /// `readObjectId(directory, file)`: what git calls the file as it is now. `None` when it is gone.
    async fn read_object_id(
        &self,
        directory: &str,
        file: &str,
    ) -> Result<Option<String>, GitActionError> {
        static MISSING: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new("no such file or directory|does not exist", "i"));
        let run = self
            .stage_run(directory, &[LITERAL, "hash-object", "--", file])
            .await?;
        if run.worked() {
            return Ok(printed(&run));
        }
        if run.unfinished.is_none() && MISSING.is_match(&run.stderr) {
            return Ok(None);
        }
        Err(git_refusal(&run))
    }

    /// `snapshotFileInTarget(resolved, file)`: the file as the user sees it, to compare before a discard.
    ///
    /// # Errors
    /// When the path is outside the checkout, or git cannot read the file.
    pub async fn snapshot_file_in_target(
        &self,
        resolved: &ResolvedGitTarget,
        file: &str,
    ) -> Result<GitFileSnapshot, GitActionError> {
        let path = self.checked_path(file)?;
        let object_id = self.read_object_id(&resolved.directory, &path).await?;
        Ok(GitFileSnapshot { path, object_id })
    }

    /// `discardFileInTarget(resolved, input)`: puts a file back as it is staged, and deletes one that git does
    /// not know. One that changed since the user saw it stays.
    ///
    /// # Errors
    /// When it stays, the checkout must not be touched now, or git says no.
    pub async fn discard_file_in_target(
        &self,
        resolved: &ResolvedGitTarget,
        input: &GitDiscardFileInput,
    ) -> Result<(), GitActionError> {
        let file = self.checked_path(&input.path)?;
        let (directory, file) = (&resolved.directory, file.as_str());
        self.in_staging_queue(directory, async {
            self.assert_stageable(resolved).await?;
            let listed = self
                .run_or_refuse(directory, &[LITERAL, "ls-files", "--", file])
                .await?;
            let is_tracked = printed(&listed).is_some();
            if self.read_object_id(directory, file).await? != input.expected_object_id {
                let name = Platform::Linux.basename(file);
                let message =
                    format!("{name} changed since it was shown. Look again before discarding.");
                return Err(refused(message));
            }
            let args: &[&str] = if is_tracked {
                &[LITERAL, "restore", "--worktree", "--", file]
            } else {
                &[LITERAL, "clean", "-f", "-q", "--", file]
            };
            self.run_or_refuse(directory, args).await?;
            Ok(())
        })
        .await
    }
}

/// `run.stdout.trim() || null`
fn printed(run: &CapturedGitRun) -> Option<String> {
    let text = js::trim(&run.stdout);
    (!text.is_empty()).then(|| text.to_owned())
}
