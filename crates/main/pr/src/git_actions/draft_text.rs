//! `draft-text.ts`: an agent writes a commit message or the description of a pull request.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, Files};
use kangentic_automations::app::{AgentRun, AnswerFolders, Failure};
use kangentic_automations::{
    AutomationAgent, AutomationAgentJob, BackgroundCallMeta, BackgroundCalls,
    ResolvedAutomationAgent,
};
use kangentic_git_core::history::base_ref::is_option_shaped_ref;
use kangentic_git_core::process::spawn_with_abort::KeepOutput;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    BackgroundCallJob, GitDraftInput, GitDraftKind, GitDraftResult, Number,
};
use sha2::{Digest, Sha256};

use super::action_target::{GitActionError, GitActions, ResolvedGitTarget};
use super::draft_prompt::{DraftPromptInput, build_draft_prompt, clean_draft};
use super::run_git_captured::{CaptureOptions, run_git_captured};

const READ_TIMEOUT: Duration = Duration::from_secs(30);
/// How many new files are quoted.
const UNTRACKED_FILES_MAX: usize = 10;
/// How much of each. The original calls them characters, and counts bytes.
const UNTRACKED_FILE_MAX_BYTES: usize = 4_000;
/// How many drafts are kept, one for each folder and kind.
const MAX_KEPT_DRAFTS: usize = 32;

/// The start of each new file that is a plain file of text inside the checkout.
fn quote_new_files(
    files: &dyn Files,
    platform: Platform,
    directory: &str,
    names: &[String],
) -> Result<Vec<String>, std::io::Error> {
    let real_directory = files.real_path(directory)?;
    let quoted = names.iter().take(UNTRACKED_FILES_MAX).filter_map(|name| {
        let path = platform.join(&[directory, name]);
        // A link may lead out of the checkout, and a pipe is never read to its end.
        if files.link_stat(&path).ok()?.kind != EntryKind::File {
            return None;
        }
        // The folder above it may be a link. This leaves out a file here whose name starts with two dots too,
        // as the original does.
        let from_checkout = platform.relative(&real_directory, &files.real_path(&path).ok()?);
        if from_checkout.starts_with("..") || platform.is_absolute(&from_checkout) {
            return None;
        }
        let start = files.read_start(&path, UNTRACKED_FILE_MAX_BYTES).ok()?;
        let text = String::from_utf8_lossy(&start);
        (!text.contains('\0')).then(|| format!("--- new file {name}\n{text}"))
    });
    Ok(quoted.collect())
}

/// `[...].filter(Boolean).join('\n')`
fn joined(parts: [String; 2]) -> String {
    let parts: Vec<String> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    parts.join("\n")
}

/// What a branch adds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct DraftRange {
    pub diff: String,
    pub commits: String,
}

impl GitActions {
    /// `read(directory, args)`: what git prints, or nothing when it fails.
    async fn read_for_draft(
        &self,
        directory: &str,
        args: &[&str],
    ) -> Result<String, GitActionError> {
        let options = CaptureOptions {
            timeout: READ_TIMEOUT,
            keep_output: KeepOutput::Head,
        };
        let run = run_git_captured(self.git(), directory, args, options).await?;
        Ok(if run.worked() {
            run.stdout
        } else {
            String::new()
        })
    }

    /// `readUntracked(directory)`: the names of the new files, and the start of the first ones. Only the names
    /// for a folder on a host.
    async fn read_untracked(&self, directory: &str) -> Result<String, GitActionError> {
        let listed = ["ls-files", "--others", "--exclude-standard", "-z"];
        let names = self.read_for_draft(directory, &listed).await?;
        let names: Vec<String> = names
            .split('\0')
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect();
        if names.is_empty() {
            return Ok(String::new());
        }
        let mut parts = vec![format!("New files:\n{}", names.join("\n"))];
        let git = self.git();
        if git.remote_git_runner_for(directory).is_none() {
            let (files, platform) = (Arc::clone(&git.parts().files), git.parts().platform);
            let directory = directory.to_owned();
            let quoting = move || quote_new_files(&*files, platform, &directory, &names);
            let quoted = tokio::task::spawn_blocking(quoting).await;
            parts.extend(quoted.map_err(std::io::Error::other)??);
        }
        Ok(parts.join("\n"))
    }

    /// `readCommitDiff(directory, stagedOnly)`
    pub(super) async fn read_commit_diff(
        &self,
        directory: &str,
        staged_only: bool,
    ) -> Result<String, GitActionError> {
        if staged_only {
            return self.read_for_draft(directory, &["diff", "--cached"]).await;
        }
        let tracked = self.read_for_draft(directory, &["diff", "HEAD"]).await?;
        Ok(joined([tracked, self.read_untracked(directory).await?]))
    }

    /// `readBaseRange(directory, baseBranch)`: against the remote's branch, or the one here without it.
    pub(super) async fn read_base_range(
        &self,
        directory: &str,
        base_branch: &str,
    ) -> Result<DraftRange, GitActionError> {
        if is_option_shaped_ref(base_branch) {
            return Ok(DraftRange::default());
        }
        for base in [format!("origin/{base_branch}"), base_branch.to_owned()] {
            let range = format!("{base}..HEAD");
            let args = ["log", "--format=%s%n%b", &range];
            let commits = run_git_captured(
                self.git(),
                directory,
                &args,
                CaptureOptions::within(READ_TIMEOUT),
            )
            .await?;
            if !commits.worked() {
                continue;
            }
            let diff = format!("{base}...HEAD");
            return Ok(DraftRange {
                commits: js::trim(&commits.stdout).to_owned(),
                diff: self.read_for_draft(directory, &["diff", &diff]).await?,
            });
        }
        Ok(DraftRange::default())
    }

    /// The middle of `draftGitText`: what to ask an agent. `None` when there is nothing to describe.
    pub(super) async fn draft_prompt(
        &self,
        resolved: &ResolvedGitTarget,
        input: &GitDraftInput,
        has_staged_files: bool,
    ) -> Result<Option<String>, GitActionError> {
        let directory = &resolved.directory;
        let range = match input.kind {
            GitDraftKind::PullRequestDescription => {
                let base = input.base_branch.as_ref().unwrap_or(&resolved.base_branch);
                self.read_base_range(directory, base).await?
            }
            GitDraftKind::CommitMessage => DraftRange {
                diff: self.read_commit_diff(directory, has_staged_files).await?,
                commits: String::new(),
            },
        };
        if range.diff.is_empty() && range.commits.is_empty() {
            return Ok(None);
        }
        let subjects = self
            .read_for_draft(directory, &["log", "-10", "--format=%s"])
            .await?;
        let subjects = subjects
            .split('\n')
            .map(|line| line.strip_suffix('\r').unwrap_or(line));
        let task = resolved.task.as_ref();
        Ok(Some(build_draft_prompt(&DraftPromptInput {
            kind: input.kind,
            diff: range.diff,
            commits: range.commits,
            recent_subjects: subjects
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect(),
            task_title: task.map(|task| task.title.clone()),
            task_description: task.map(|task| task.description.clone()),
        })))
    }
}

/// A draft, and what the agent read for it.
struct KeptDraft {
    /// The original keeps a SHA-1. Only this map ever sees it.
    prompt_hash: [u8; 32],
    text: String,
}

/// The newest drafts, by kind and folder. The newest is last.
#[derive(Default)]
struct KeptDrafts(IndexMap<String, KeptDraft>);

impl KeptDrafts {
    /// The draft that was written for this very prompt.
    fn text_for(&self, key: &str, prompt_hash: &[u8; 32]) -> Option<String> {
        let kept = self
            .0
            .get(key)
            .filter(|kept| kept.prompt_hash == *prompt_hash);
        kept.map(|kept| kept.text.clone())
    }

    fn keep(&mut self, key: String, draft: KeptDraft) {
        self.0.shift_remove(&key);
        self.0.insert(key, draft);
        if self.0.len() > MAX_KEPT_DRAFTS {
            self.0.shift_remove_index(0);
        }
    }
}

/// Has an agent write drafts, and keeps them. One for the whole app, on the thread of the agents.
pub struct DraftWriter {
    actions: GitActions,
    agent: Rc<AutomationAgent>,
    folders: Rc<dyn AnswerFolders>,
    calls: BackgroundCalls,
    drafts: RefCell<KeptDrafts>,
}

impl DraftWriter {
    /// Nothing is kept yet. `folders` and `calls` are those of the agent.
    #[must_use]
    pub fn new(
        actions: GitActions,
        agent: Rc<AutomationAgent>,
        folders: Rc<dyn AnswerFolders>,
        calls: BackgroundCalls,
    ) -> Self {
        Self {
            actions,
            agent,
            folders,
            calls,
            drafts: RefCell::default(),
        }
    }

    /// `draftGitText(context, resolved, input)`. Without an agent, or anything to describe, it is the title of
    /// the task for a commit and nothing for a pull request.
    ///
    /// # Errors
    /// When git cannot read the checkout, or the agent has no folder to run in.
    pub async fn draft_git_text(
        &self,
        resolved: &ResolvedGitTarget,
        input: &GitDraftInput,
    ) -> Result<GitDraftResult, GitActionError> {
        let title = resolved.task.as_ref().map(|task| task.title.clone());
        let fallback = GitDraftResult {
            text: match input.kind {
                GitDraftKind::CommitMessage => title.unwrap_or_default(),
                GitDraftKind::PullRequestDescription => String::new(),
            },
            drafted: false,
        };
        let settings = &self.actions.parts().links.parts().settings;
        let config = settings.effective(Some(&resolved.project_path));
        let Ok(agent) = self
            .agent
            .resolve(&config, AutomationAgentJob::Drafting)
            .await
        else {
            return Ok(fallback);
        };
        let work = self.actions.read_target_work(resolved).await?;
        let has_staged_files = work.state.staged_file_count > Number::from(0);
        let reading = self.actions.draft_prompt(resolved, input, has_staged_files);
        let Some(prompt) = reading.await? else {
            return Ok(fallback);
        };

        let kind = input.kind.as_str();
        let key = format!("{kind}\n{}", self.actions.key_of(&resolved.directory));
        let prompt_hash: [u8; 32] = Sha256::digest(&prompt).into();
        if input.force != Some(true)
            && let Some(text) = self.drafts.borrow().text_for(&key, &prompt_hash)
        {
            return Ok(GitDraftResult {
                text,
                drafted: true,
            });
        }
        let home = self
            .folders
            .home()
            .await
            .map_err(GitActionError::of_agents)?;
        let reply = match self.ask(&agent, resolved, prompt, home).await {
            Ok(reply) => reply,
            Err(error) => {
                self.agent.note_run_failed(agent.account.as_ref(), &error);
                return Ok(fallback);
            }
        };
        let text = clean_draft(&reply);
        if text.is_empty() {
            return Ok(fallback);
        }
        let kept = KeptDraft {
            prompt_hash,
            text: text.clone(),
        };
        self.drafts.borrow_mut().keep(key, kept);
        Ok(GitDraftResult {
            text,
            drafted: true,
        })
    }

    /// One run of the agent, written down with what it cost.
    async fn ask(
        &self,
        agent: &ResolvedAutomationAgent,
        resolved: &ResolvedGitTarget,
        prompt: String,
        home: String,
    ) -> Result<String, Failure> {
        let task = resolved.task.as_ref();
        let meta = BackgroundCallMeta {
            project_id: Some(resolved.project_id.clone()),
            job: BackgroundCallJob::GitDraft,
            task_id: task.map(|task| task.id.clone()),
            swimlane_id: task.map(|task| task.swimlane_id.clone()),
            agent: agent.agent_name.clone(),
            requested_model: agent.model.clone(),
            effort: agent.effort.clone(),
        };
        let (folders, agent) = (Rc::clone(&self.folders), agent.clone());
        let started = self.calls.start(meta, |on_usage| async move {
            let work = move |run_directory| {
                let run = AgentRun {
                    prompt,
                    cli_path: agent.cli_path,
                    cwd: home,
                    run_directory,
                    model: agent.model,
                    effort: agent.effort,
                    account_env: agent.account.map(|account| account.env),
                    on_usage,
                };
                let adapter = agent.adapter;
                Box::pin(async move { adapter.answer(run).await }) as _
            };
            folders.with_run_folder(Box::new(work)).await
        });
        started.done.await
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use kangentic_agent_common::files::SystemFiles;
    use kangentic_git_worktrees::disk::{LinkKind, WorktreeDisk as _};
    use tempfile::TempDir;

    use super::*;

    fn link(to: &Path, link: &Path, kind: LinkKind) -> std::io::Result<()> {
        SystemFiles.make_link(to.to_str().unwrap(), link.to_str().unwrap(), kind)
    }

    #[test]
    fn keeps_the_newest_drafts() {
        let mut drafts = KeptDrafts::default();
        let draft = |text: &str| KeptDraft {
            prompt_hash: [1; 32],
            text: text.to_owned(),
        };
        for folder in 0..32 {
            drafts.keep(folder.to_string(), draft("old"));
        }
        // One that is written again is new, so the next oldest goes.
        drafts.keep("0".to_owned(), draft("new"));
        drafts.keep("32".to_owned(), draft("new"));
        assert_eq!(drafts.text_for("0", &[1; 32]).as_deref(), Some("new"));
        assert_eq!(drafts.text_for("0", &[2; 32]), None);
        assert_eq!(drafts.text_for("1", &[1; 32]), None);
        assert_eq!(drafts.text_for("2", &[1; 32]).as_deref(), Some("old"));
    }

    fn quoted(checkout: &Path, names: &[&str]) -> Vec<String> {
        let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        let checkout = checkout.to_str().unwrap();
        quote_new_files(&SystemFiles, Platform::current(), checkout, &names).unwrap()
    }

    #[test]
    fn quotes_the_start_of_new_text_files() {
        let checkout = TempDir::new().unwrap();
        let here = checkout.path();
        fs::create_dir(here.join("folder")).unwrap();
        fs::write(here.join("folder/caf\u{e9}.txt"), "one\ntwo\n").unwrap();
        fs::write(here.join("picture"), b"PNG\0rest").unwrap();
        // The cut goes through the two bytes of an accent.
        fs::write(
            here.join("long.txt"),
            format!("{}\u{e9}tail", "x".repeat(3_999)),
        )
        .unwrap();
        fs::write(here.join("..odd"), "left out, as in the original").unwrap();
        let names = [
            "folder/caf\u{e9}.txt",
            "folder",
            "picture",
            "gone",
            "long.txt",
            "..odd",
        ];
        assert_eq!(
            quoted(here, &names),
            [
                "--- new file folder/caf\u{e9}.txt\none\ntwo\n".to_owned(),
                format!("--- new file long.txt\n{}\u{fffd}", "x".repeat(3_999)),
            ]
        );
    }

    #[test]
    fn quotes_ten_files_at_most() {
        let checkout = TempDir::new().unwrap();
        let names: Vec<String> = (0..12).map(|index| format!("{index}.txt")).collect();
        for name in &names {
            fs::write(checkout.path().join(name), name).unwrap();
        }
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let quoted = quoted(checkout.path(), &names);
        assert_eq!(quoted.len(), 10);
        assert_eq!(quoted[9], "--- new file 9.txt\n9.txt");
    }

    #[test]
    fn never_quotes_what_a_link_leads_to() {
        let (checkout, outside) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let here = checkout.path();
        fs::write(outside.path().join("secret.txt"), "SECRET").unwrap();
        fs::write(here.join("plain.txt"), "plain").unwrap();
        // Windows lets an account make a link to a file only in developer mode, and a junction always.
        let file = link(
            &outside.path().join("secret.txt"),
            &here.join("link.txt"),
            LinkKind::File,
        );
        assert!(file.is_ok() || cfg!(windows), "a link cannot be made here");
        link(outside.path(), &here.join("linked"), LinkKind::Junction).unwrap();
        assert!(here.join("linked/secret.txt").exists());
        let names = ["link.txt", "linked", "linked/secret.txt", "plain.txt"];
        assert_eq!(quoted(here, &names), ["--- new file plain.txt\nplain"]);
    }

    #[test]
    fn fails_when_the_checkout_is_gone() {
        let names = ["a.txt".to_owned()];
        let gone = TempDir::new().unwrap().path().join("gone");
        let read = quote_new_files(
            &SystemFiles,
            Platform::current(),
            gone.to_str().unwrap(),
            &names,
        );
        assert!(read.is_err());
    }
}
