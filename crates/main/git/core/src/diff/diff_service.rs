//! `diff-service.ts`: what the Changes panel shows: which files changed, and both sides of one of them.

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, FileStat};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::map_with_concurrency::map_with_concurrency;
use kangentic_analytics::analytics::handled_report::ReportLevel;
use kangentic_shared_domain::git::{IMAGE_PREVIEW_MAX_BYTES, is_git_lfs_pointer};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Bytes, GitDiffFileEntry, GitDiffFilesInput, GitDiffFilesResult, GitDiffRange, GitDiffScope,
    GitDiffStatus, GitFileContentInput, GitFileContentResult, GitFileImageInput,
    GitImageContentResult, GitImageSide, Number, OrUnknown,
};
use serde::Serialize;

use crate::diff::line_count::count_lines::{
    FirstOfEachFailure, LINE_COUNT_CONCURRENCY, count_lines_in_files, is_missing_path_error,
};
use crate::diff::line_count::line_count_client::LINE_COUNT_TIMEOUT;
use crate::error::{GitError, PlainError};
use crate::git::{Git, node_error};
use crate::history::git_object_reader::{GitObjectRead, GitObjectReadOptions};
use crate::history::git_quoted_path::unquote_git_path;
use crate::process::git_client::{GitClient, GitDiffFile, into_text};
use crate::process::git_command_error::lines;
use crate::process::remote_git::{RemoteGitRunner, RemoteWorkingFile};
use crate::worktree::git_worktree_report::report;

/// `REMOTE_TEXT_MAX_BYTES`
const REMOTE_TEXT_MAX_BYTES: u64 = 64 * 1024 * 1024;

/// `UNTRACKED_OFFLOAD_THRESHOLD_BYTES`: new files with more than this in all are counted by the worker.
const UNTRACKED_OFFLOAD_THRESHOLD_BYTES: u64 = 2 * 1024 * 1024;

/// The commit with nothing in it, which every repository knows.
pub const EMPTY_TREE_HASH: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// `RECENT_WRITE_WINDOW_MS`: a file written this recently may change again and keep its time.
pub const RECENT_WRITE_WINDOW_MS: i32 = 2000;

/// `RACY_FINGERPRINT_SUFFIX`: marks the fingerprint of such a file, so that it never matches.
pub const RACY_FINGERPRINT_SUFFIX: &str = ":racy";

const BLOB_FINGERPRINT_PREFIX: &str = "blob:";

/// `ChurnSummary`
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChurnSummary {
    /// The lines added.
    pub lines_added: Number,
    /// The lines removed.
    pub lines_removed: Number,
    /// The files changed.
    pub files_changed: usize,
}

/// `DiffService`: the diffs of one folder. It remembers where the branch began.
pub struct DiffService {
    git: Git,
    git_directory: String,
    known: Mutex<Known>,
}

#[derive(Default)]
struct Known {
    /// Where the branch left each base.
    merge_bases: HashMap<String, String>,
    /// The commit before each.
    parents: HashMap<String, String>,
    head_was_unborn: bool,
}

/// What `git diff` is asked.
struct DiffArgs {
    summary: Vec<String>,
    name_status: Vec<String>,
    include_untracked: bool,
}

impl DiffArgs {
    fn between(before: &str, after: &str) -> Self {
        Self {
            summary: words(&[before, after]),
            name_status: words(&["--name-status", before, after]),
            include_untracked: false,
        }
    }
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

/// `FileSideSource`
enum SideSource {
    /// What git has under a name such as `HEAD:a.ts`.
    Revision(String),
    /// The file itself.
    Disk {
        absolute_path: String,
        relative_path: String,
    },
}

impl DiffService {
    /// `new DiffService(gitDirectory)`
    #[must_use]
    pub fn new(git: Git, git_directory: impl Into<String>) -> Self {
        Self {
            git,
            git_directory: git_directory.into(),
            known: Mutex::default(),
        }
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn resolve_parent_ref(&self, git: &GitClient, commit_oid: &str) -> String {
        if let Some(parent) = self.known().parents.get(commit_oid) {
            return parent.clone();
        }
        let parent = format!("{commit_oid}^");
        // The first commit has none. Any other failure looks the same here, so it is not remembered.
        let Ok(output) = git.raw(&["rev-parse", "--verify", &parent]).await else {
            return EMPTY_TREE_HASH.to_owned();
        };
        let parent = js::trim(&output).to_owned();
        // As in the original, an empty answer counts as unknown the next time.
        if !parent.is_empty() {
            self.known()
                .parents
                .insert(commit_oid.to_owned(), parent.clone());
        }
        parent
    }

    async fn merge_base(&self, git: &GitClient, base_branch: &str) -> String {
        let head_was_unborn = {
            let known = self.known();
            if let Some(merge_base) = known.merge_bases.get(base_branch) {
                return merge_base.clone();
            }
            known.head_was_unborn
        };
        if head_was_unborn {
            if is_head_unborn(git).await {
                return EMPTY_TREE_HASH.to_owned();
            }
            self.known().head_was_unborn = false;
        }
        let on_remote = format!("origin/{base_branch}");
        let ref_base = async {
            match merge_base_of(git, &on_remote, "HEAD").await {
                Some(base) => Some(base),
                None => merge_base_of(git, base_branch, "HEAD").await,
            }
        };
        let (ref_base, creation_point) = tokio::join!(ref_base, branch_creation_point(git));
        let mut fork_point = ref_base.clone();
        if let Some(created_at) =
            creation_point.filter(|created_at| ref_base.as_ref() != Some(created_at))
            && merge_base_of(git, &created_at, "HEAD").await.as_ref() == Some(&created_at)
            && (ref_base.is_none()
                || merge_base_of(git, ref_base.as_deref().unwrap_or_default(), &created_at).await
                    == ref_base)
        {
            fork_point = Some(created_at);
        }
        let fork_point = fork_point.unwrap_or_else(|| "HEAD".to_owned());
        if fork_point == "HEAD" && is_head_unborn(git).await {
            self.known().head_was_unborn = true;
            return EMPTY_TREE_HASH.to_owned();
        }
        self.known()
            .merge_bases
            .insert(base_branch.to_owned(), fork_point.clone());
        fork_point
    }

    async fn diff_args(&self, git: &GitClient, input: &GitDiffFilesInput) -> DiffArgs {
        if let Some(commit_oid) = &input.commit_oid {
            let parent = self.resolve_parent_ref(git, commit_oid).await;
            return DiffArgs::between(&parent, commit_oid);
        }
        if let Some(range) = &input.range {
            return DiffArgs::between(&range.base, &range.head);
        }
        match scope_of(input.scope.as_ref()) {
            GitDiffScope::Working => DiffArgs {
                summary: Vec::new(),
                name_status: words(&["--name-status"]),
                include_untracked: true,
            },
            GitDiffScope::Staged => DiffArgs {
                summary: words(&["--cached"]),
                name_status: words(&["--cached", "--name-status"]),
                include_untracked: false,
            },
            GitDiffScope::Branch => {
                let merge_base = self.merge_base(git, &input.base_branch).await;
                DiffArgs {
                    summary: words(&[&merge_base]),
                    name_status: words(&["--name-status", &merge_base]),
                    include_untracked: true,
                }
            }
        }
    }

    /// `getDiffFiles(input)`: the changed files, and then the ones git does not track.
    pub async fn get_diff_files(
        &self,
        input: &GitDiffFilesInput,
    ) -> Result<GitDiffFilesResult, GitError> {
        if !is_safe_revision(input.commit_oid.as_deref(), input.range.as_ref()) {
            let refusal = "Refused a diff request whose commit or range is not a commit hash";
            return Err(PlainError::new(refusal).into());
        }
        let git = self.git.git_at(&self.git_directory).await?;
        let args = self.diff_args(&git, input).await;
        let status = async {
            if args.include_untracked {
                git.status().await.map(|status| status.not_added)
            } else {
                Ok(Vec::new())
            }
        };
        let (summary, name_status, not_added) = tokio::try_join!(
            git.diff_summary(&args.summary),
            git.diff(&args.name_status),
            status
        )?;
        let statuses = parse_name_status(&name_status);
        let mut files: Vec<GitDiffFileEntry> = summary
            .files
            .into_iter()
            .map(|file| entry_of(file, &statuses))
            .collect();
        let tracked: HashSet<&str> = files.iter().map(|file| file.path.as_str()).collect();
        let untracked: Vec<String> = not_added
            .into_iter()
            .filter(|path| !tracked.contains(path.as_str()))
            .collect();
        let untracked = self.count_untracked_entries(untracked).await?;
        let new_lines: Number = untracked.iter().map(|entry| entry.insertions).sum();
        files.extend(untracked);
        Ok(GitDiffFilesResult {
            files,
            total_insertions: Number::from(summary.insertions) + new_lines,
            total_deletions: summary.deletions.into(),
        })
    }

    async fn count_untracked_entries(
        &self,
        paths: Vec<String>,
    ) -> Result<Vec<GitDiffFileEntry>, GitError> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        if let Some(remote) = self.git.remote_git_runner_for(&self.git_directory) {
            let counts = remote.count_untracked(&paths).await?;
            if counts.len() < paths.len() {
                // What the original fails with, which has no check for it.
                let message = "Cannot read properties of undefined (reading 'insertions')";
                return Err(PlainError::new(message).into());
            }
            let counts = counts.iter().map(|count| (count.insertions, count.binary));
            return Ok(untracked_entries(paths, counts));
        }
        let platform = self.git.platform();
        let absolute_paths: Vec<String> = paths
            .iter()
            .map(|path| platform.join(&[&self.git_directory, path]))
            .collect();
        if self.is_much_to_count(&absolute_paths).await {
            let counted = self
                .git
                .line_count_client()
                .count_files(&absolute_paths, LINE_COUNT_TIMEOUT);
            if let Some(counts) = counted.await {
                let counts = counts.iter().map(|count| (count.insertions, count.binary));
                return Ok(untracked_entries(paths, counts));
            }
        }
        let told = FirstOfEachFailure::default();
        let counts = count_lines_in_files(&self.git.parts().files, &absolute_paths, |error| {
            if told.is_first(error) {
                let tags = [("stage", "untracked_count")];
                report(
                    self.git.worktree_reporter(),
                    error,
                    &tags,
                    ReportLevel::Warning,
                );
            }
        })
        .await;
        let counts = counts.iter().map(|count| (count.insertions, count.binary));
        Ok(untracked_entries(paths, counts))
    }

    /// Adds sizes up until they are over the threshold, and looks at no file after that.
    async fn is_much_to_count(&self, absolute_paths: &[String]) -> bool {
        let total = AtomicU64::new(0);
        let is_over = || total.load(Ordering::Relaxed) > UNTRACKED_OFFLOAD_THRESHOLD_BYTES;
        let look = map_with_concurrency(absolute_paths, LINE_COUNT_CONCURRENCY, |path, _| {
            let (path, total) = (path.clone(), &total);
            async move {
                if !is_over()
                    && let Ok(stat) = self.git.on_disk(move |files| files.stat(&path)).await
                {
                    total.fetch_add(stat.size, Ordering::Relaxed);
                }
                Ok::<_, std::convert::Infallible>(())
            }
        });
        // No look fails: a file that is gone adds nothing.
        let _ = look.await;
        is_over()
    }

    /// `getChurnSummary(baseBranch)`
    pub async fn get_churn_summary(&self, base_branch: &str) -> Result<ChurnSummary, GitError> {
        let input = GitDiffFilesInput {
            worktree_path: None,
            project_path: self.git_directory.clone(),
            base_branch: base_branch.to_owned(),
            scope: Some(OrUnknown::Known(GitDiffScope::Branch)),
            commit_oid: None,
            range: None,
        };
        let result = self.get_diff_files(&input).await?;
        Ok(ChurnSummary {
            lines_added: result.total_insertions,
            lines_removed: result.total_deletions,
            files_changed: result.files.len(),
        })
    }

    /// `getFileContent(input)`: both sides as text. A side that cannot be read is empty.
    pub async fn get_file_content(
        &self,
        input: &GitFileContentInput,
    ) -> Result<GitFileContentResult, GitError> {
        let language = infer_language(self.git.platform(), &input.file_path).to_owned();
        if !is_safe_content_input(input) {
            return Ok(GitFileContentResult {
                original: String::new(),
                modified: String::new(),
                language,
            });
        }
        let git = self.git.git_at(&self.git_directory).await?;
        let remote = self.git.remote_git_runner_for(&self.git_directory);
        let remote = remote.as_deref();
        let original = async {
            if !has_original(input.status) {
                return Ok(String::new());
            }
            let source = self.original_source(&git, input).await;
            self.read_side_as_text(&git, remote, source).await
        };
        let modified = async {
            if !has_modified(input.status) {
                return Ok(String::new());
            }
            let source = self.modified_source(input);
            self.read_side_as_text(&git, remote, source).await
        };
        let (original, modified) = tokio::try_join!(original, modified)?;
        Ok(GitFileContentResult {
            original,
            modified,
            language,
        })
    }

    /// `getImageContent(input)`: both sides as bytes. A side the status does not have is `None`.
    pub async fn get_image_content(
        &self,
        input: &GitFileImageInput,
    ) -> Result<GitImageContentResult, GitError> {
        let known = input.known_fingerprints.clone().unwrap_or_default();
        let input = &content_input_of(input);
        if !is_safe_content_input(input) {
            return Ok(GitImageContentResult {
                original: has_original(input.status).then_some(GitImageSide::Unreadable),
                modified: has_modified(input.status).then_some(GitImageSide::Unreadable),
            });
        }
        let git = self.git.git_at(&self.git_directory).await?;
        let remote = self.git.remote_git_runner_for(&self.git_directory);
        let remote = remote.as_deref();
        let original = async {
            if !has_original(input.status) {
                return Ok(None);
            }
            let source = self.original_source(&git, input).await;
            self.read_side_as_image(remote, source, known.original.as_deref())
                .await
                .map(Some)
        };
        let modified = async {
            if !has_modified(input.status) {
                return Ok(None);
            }
            let source = self.modified_source(input);
            self.read_side_as_image(remote, source, known.modified.as_deref())
                .await
                .map(Some)
        };
        let (original, modified) = tokio::try_join!(original, modified)?;
        Ok(GitImageContentResult { original, modified })
    }

    async fn original_source(&self, git: &GitClient, input: &GitFileContentInput) -> SideSource {
        let revision = if let Some(commit_oid) = &input.commit_oid {
            self.resolve_parent_ref(git, commit_oid).await
        } else if let Some(range) = &input.range {
            range.base.clone()
        } else {
            match scope_of(input.scope.as_ref()) {
                GitDiffScope::Working => String::new(),
                GitDiffScope::Staged => "HEAD".to_owned(),
                GitDiffScope::Branch => self.merge_base(git, &input.base_branch).await,
            }
        };
        let path = input.old_path.as_ref().unwrap_or(&input.file_path);
        SideSource::Revision(format!("{revision}:{path}"))
    }

    /// `resolveModifiedSource(input)`
    fn modified_source(&self, input: &GitFileContentInput) -> SideSource {
        let path = &input.file_path;
        if let Some(commit_oid) = &input.commit_oid {
            return SideSource::Revision(format!("{commit_oid}:{path}"));
        }
        if let Some(range) = &input.range {
            return SideSource::Revision(format!("{}:{path}", range.head));
        }
        if scope_of(input.scope.as_ref()) == GitDiffScope::Staged {
            return SideSource::Revision(format!(":{path}"));
        }
        let directory = input.worktree_path.as_ref().unwrap_or(&input.project_path);
        SideSource::Disk {
            absolute_path: self.git.platform().join(&[directory, path]),
            relative_path: path.clone(),
        }
    }

    /// `readSideAsText`: only another computer that cannot be asked is an error.
    async fn read_side_as_text(
        &self,
        git: &GitClient,
        remote: Option<&dyn RemoteGitRunner>,
        source: SideSource,
    ) -> Result<String, GitError> {
        let read = match source {
            SideSource::Revision(name) => git.show(&[name]).await,
            SideSource::Disk {
                absolute_path,
                relative_path,
            } => match remote {
                Some(remote) => remote
                    .read_working_file(&relative_path, REMOTE_TEXT_MAX_BYTES)
                    .await
                    .map(|file| match file {
                        RemoteWorkingFile::Bytes { bytes, .. } => into_text(bytes),
                        RemoteWorkingFile::TooLarge { .. } | RemoteWorkingFile::Missing => {
                            String::new()
                        }
                    }),
                None => {
                    let read = self.git.on_disk(move |files| {
                        let is_file = files.stat(&absolute_path)?.kind == EntryKind::File;
                        // Opening a pipe would wait for its other end.
                        if is_file {
                            files.read_text(&absolute_path)
                        } else {
                            Ok(String::new())
                        }
                    });
                    Ok(read.await.unwrap_or_default())
                }
            },
        };
        match read {
            Err(error @ GitError::RemoteUnavailable(_)) => Err(error),
            read => Ok(read.unwrap_or_default()),
        }
    }

    /// `readSideAsImage`: only another computer that cannot be asked is an error.
    async fn read_side_as_image(
        &self,
        remote: Option<&dyn RemoteGitRunner>,
        source: SideSource,
        known_fingerprint: Option<&str>,
    ) -> Result<GitImageSide, GitError> {
        let read = match source {
            SideSource::Revision(name) => self.read_revision_image(&name, known_fingerprint).await,
            SideSource::Disk {
                absolute_path,
                relative_path,
            } => match remote {
                Some(remote) => {
                    self.read_remote_image(remote, &relative_path, known_fingerprint)
                        .await
                }
                None => match self.read_disk_image(absolute_path, known_fingerprint).await {
                    Ok(side) => return Ok(side),
                    Err(error) => return Ok(unreadable(&error)),
                },
            },
        };
        match read {
            Ok(side) => Ok(side),
            Err(error @ GitError::RemoteUnavailable(_)) => Err(error),
            Err(error) => Ok(unreadable(&error)),
        }
    }

    async fn read_revision_image(
        &self,
        name: &str,
        known: Option<&str>,
    ) -> Result<GitImageSide, GitError> {
        let known = known.and_then(|known| known.strip_prefix(BLOB_FINGERPRINT_PREFIX));
        let options = GitObjectReadOptions {
            known_object_id: known.map(str::to_owned),
            max_bytes: IMAGE_PREVIEW_MAX_BYTES,
        };
        let read = self
            .git
            .read_git_object(&self.git_directory, name, &options)
            .await?;
        let fingerprint = |object_id: &str| format!("{BLOB_FINGERPRINT_PREFIX}{object_id}");
        Ok(match read {
            GitObjectRead::Missing => GitImageSide::Unreadable,
            GitObjectRead::Unchanged { object_id } => GitImageSide::Unchanged {
                fingerprint: fingerprint(&object_id),
            },
            GitObjectRead::TooLarge { object_id, size } => GitImageSide::TooLarge {
                size: size.into(),
                fingerprint: fingerprint(&object_id),
            },
            GitObjectRead::Blob { object_id, bytes } => {
                side_from_bytes(bytes, fingerprint(&object_id))
            }
        })
    }

    async fn read_disk_image(
        &self,
        path: String,
        known: Option<&str>,
    ) -> Result<GitImageSide, kangentic_agent_common::process::NodeError> {
        let looked_at = path.clone();
        let stat = self.git.on_disk(move |files| {
            files
                .stat(&looked_at)
                .map_err(|error| node_error(&error, "stat", &looked_at))
        });
        let stat = stat.await?;
        if stat.kind != EntryKind::File {
            return Ok(GitImageSide::Unreadable);
        }
        let fingerprint = match self.disk_fingerprint(stat.size, mtime_ms(&stat), known) {
            Ok(fingerprint) => fingerprint,
            Err(unchanged) => return Ok(unchanged),
        };
        if stat.size > IMAGE_PREVIEW_MAX_BYTES {
            return Ok(GitImageSide::TooLarge {
                size: stat.size.into(),
                fingerprint,
            });
        }
        let read = self.git.on_disk(move |files| {
            files
                .read(&path)
                .map_err(|error| node_error(&error, "open", &path))
        });
        Ok(side_from_bytes(read.await?, fingerprint))
    }

    async fn read_remote_image(
        &self,
        remote: &dyn RemoteGitRunner,
        path: &str,
        known: Option<&str>,
    ) -> Result<GitImageSide, GitError> {
        let file = remote
            .read_working_file(path, IMAGE_PREVIEW_MAX_BYTES)
            .await?;
        let (size, mtime_ms) = match &file {
            RemoteWorkingFile::Missing => return Ok(GitImageSide::Unreadable),
            RemoteWorkingFile::Bytes { bytes, mtime_ms } => (bytes.len() as u64, *mtime_ms),
            RemoteWorkingFile::TooLarge { size, mtime_ms } => (*size, *mtime_ms),
        };
        let fingerprint = match self.disk_fingerprint(size, mtime_ms, known) {
            Ok(fingerprint) => fingerprint,
            Err(unchanged) => return Ok(unchanged),
        };
        Ok(match file {
            RemoteWorkingFile::Bytes { bytes, .. } => side_from_bytes(bytes, fingerprint),
            _ => GitImageSide::TooLarge {
                size: size.into(),
                fingerprint,
            },
        })
    }

    /// The fingerprint of a file by its size and time, or that it is the one the caller has.
    fn disk_fingerprint(
        &self,
        size: u64,
        mtime_ms: f64,
        known: Option<&str>,
    ) -> Result<String, GitImageSide> {
        let settled = format!("file:{size}:{}", Number::new(mtime_ms));
        let age_ms = Number::from(self.git.parts().clock.now_ms()).get() - mtime_ms;
        if age_ms < f64::from(RECENT_WRITE_WINDOW_MS) {
            return Ok(format!("{settled}{RACY_FINGERPRINT_SUFFIX}"));
        }
        if known == Some(settled.as_str()) {
            return Err(GitImageSide::Unchanged {
                fingerprint: settled,
            });
        }
        Ok(settled)
    }
}

fn unreadable(error: &(dyn Error + 'static)) -> GitImageSide {
    if !is_missing_path_error(error) {
        tracing::warn!("[DIFF] Could not read an image side: {error}");
    }
    GitImageSide::Unreadable
}

fn side_from_bytes(bytes: Vec<u8>, fingerprint: String) -> GitImageSide {
    let size = bytes.len().into();
    if is_git_lfs_pointer(&bytes) {
        GitImageSide::LfsPointer { size, fingerprint }
    } else {
        GitImageSide::Bytes {
            size,
            bytes: Bytes(bytes),
            fingerprint,
        }
    }
}

/// `stats.mtimeMs`, which Node adds up from whole seconds and the rest, so its last digits are these.
#[expect(
    clippy::cast_precision_loss,
    reason = "JavaScript has only this number, and rounds the same"
)]
fn mtime_ms(stat: &FileStat) -> f64 {
    const SECOND: i128 = 1_000_000_000;
    let seconds = stat.modified_ns.div_euclid(SECOND) as f64;
    let nanoseconds = stat.modified_ns.rem_euclid(SECOND) as f64;
    seconds * 1000.0 + nanoseconds / 1_000_000.0
}

/// `input.scope ?? 'branch'`. A scope nobody knows is read as the branch in every place.
fn scope_of(scope: Option<&OrUnknown<GitDiffScope>>) -> GitDiffScope {
    match scope {
        Some(OrUnknown::Known(scope)) => *scope,
        _ => GitDiffScope::Branch,
    }
}

fn has_original(status: GitDiffStatus) -> bool {
    !matches!(status, GitDiffStatus::A | GitDiffStatus::U)
}

fn has_modified(status: GitDiffStatus) -> bool {
    status != GitDiffStatus::D
}

fn content_input_of(input: &GitFileImageInput) -> GitFileContentInput {
    GitFileContentInput {
        worktree_path: input.worktree_path.clone(),
        project_path: input.project_path.clone(),
        base_branch: input.base_branch.clone(),
        file_path: input.file_path.clone(),
        status: input.status,
        old_path: input.old_path.clone(),
        scope: input.scope.clone(),
        commit_oid: input.commit_oid.clone(),
        range: input.range.clone(),
    }
}

/// Kept: in the original a host that is out of reach is no error here, and the next base is tried.
async fn merge_base_of(git: &GitClient, first: &str, second: &str) -> Option<String> {
    let output = git.raw(&["merge-base", first, second]).await.ok()?;
    let oid = js::trim(&output);
    (!oid.is_empty()).then(|| oid.to_owned())
}

static CREATED_FROM: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new("^([0-9a-f]{40,64}) branch: Created from ", ""));

/// `branchCreationPoint(git)`: the commit the branch was made on, while git still remembers.
async fn branch_creation_point(git: &GitClient) -> Option<String> {
    let output = git
        .raw(&["symbolic-ref", "-q", "--short", "HEAD"])
        .await
        .ok()?;
    let branch = js::trim(&output);
    if branch.is_empty() {
        return None;
    }
    let reference = format!("refs/heads/{branch}");
    let log = git
        .raw(&["reflog", "show", "--format=%H %gs", &reference])
        .await
        .ok()?;
    let oldest = lines(js::trim(&log)).last()?;
    CREATED_FROM.group(oldest, 1).map(str::to_owned)
}

/// `isHeadUnborn(git)`: the repository has no commit. A git that fails does not say so.
async fn is_head_unborn(git: &GitClient) -> bool {
    git.raw(&["rev-parse", "--verify", "--quiet", "HEAD"])
        .await
        .is_ok_and(|output| js::trim(&output).is_empty())
}

/// What `--name-status` says of a file.
struct NamedStatus {
    status: GitDiffStatus,
    old_path: Option<String>,
}

/// `parseNameStatus(output)`
fn parse_name_status(output: &str) -> HashMap<String, NamedStatus> {
    let mut statuses = HashMap::new();
    for line in lines(output) {
        if js::trim(line).is_empty() {
            continue;
        }
        let mut fields = line.split('\t').map(unquote_git_path);
        let (Some(code), Some(path)) = (fields.next(), fields.next()) else {
            continue;
        };
        let new_path = fields.next().filter(|path| !path.is_empty());
        let (path, status, old_path) = match (code.chars().next(), new_path) {
            (Some('R'), Some(new_path)) => (new_path, GitDiffStatus::R, Some(path)),
            (Some('C'), Some(new_path)) => (new_path, GitDiffStatus::C, None),
            (Some('A'), _) => (path, GitDiffStatus::A, None),
            (Some('M'), _) => (path, GitDiffStatus::M, None),
            (Some('D'), _) => (path, GitDiffStatus::D, None),
            _ => continue,
        };
        statuses.insert(path, NamedStatus { status, old_path });
    }
    statuses
}

static BRACED_RENAME: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"^(.*)\{(.*) => (.*?)\}(.*)$", ""));
static BARE_RENAME: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new("^(.+) => (.+)$", ""));
static SLASHES: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\/{2,}", "g"));

/// `renamedSummaryPath(summaryPath)`: the new path of `src/{old => new}/a.ts`.
fn renamed_summary_path(summary_path: &str) -> String {
    if let Some(braced) = BRACED_RENAME.captures(summary_path) {
        let part = |group: usize| braced.get(group).map_or("", |part| part.as_str());
        let joined = format!("{}{}{}", part(1), part(3), part(4));
        let joined = SLASHES.replace_all(&joined, "/");
        return joined.strip_prefix('/').unwrap_or(&joined).to_owned();
    }
    BARE_RENAME
        .group(summary_path, 2)
        .unwrap_or(summary_path)
        .to_owned()
}

/// One line of the summary, with what `--name-status` says of it.
fn entry_of(file: GitDiffFile, statuses: &HashMap<String, NamedStatus>) -> GitDiffFileEntry {
    let (name, insertions, deletions, binary) = match file {
        GitDiffFile::Text {
            file,
            insertions,
            deletions,
            ..
        } => (file, insertions, deletions, false),
        GitDiffFile::Binary { file, .. } => (file, 0, 0, true),
    };
    let path = if statuses.contains_key(&name) {
        name
    } else {
        renamed_summary_path(&name)
    };
    let named = statuses.get(&path);
    let status = match named {
        Some(named) => named.status,
        None if insertions > 0 && deletions == 0 => GitDiffStatus::A,
        None if insertions == 0 && deletions > 0 => GitDiffStatus::D,
        None => GitDiffStatus::M,
    };
    GitDiffFileEntry {
        old_path: named.and_then(|named| named.old_path.clone()),
        path,
        status,
        insertions: insertions.into(),
        deletions: deletions.into(),
        binary,
    }
}

fn untracked_entries(
    paths: Vec<String>,
    counts: impl Iterator<Item = (u64, bool)>,
) -> Vec<GitDiffFileEntry> {
    let entries = paths
        .into_iter()
        .zip(counts)
        .map(|(path, (insertions, binary))| GitDiffFileEntry {
            path,
            status: GitDiffStatus::U,
            insertions: insertions.into(),
            deletions: 0.into(),
            old_path: None,
            binary,
        });
    entries.collect()
}

fn is_hex(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// `isSafeRevisionInput`: what would be an option of git's is no commit.
fn is_safe_revision(commit_oid: Option<&str>, range: Option<&GitDiffRange>) -> bool {
    let is_full = |oid: &str| matches!(oid.len(), 40 | 64) && is_hex(oid);
    commit_oid.is_none_or(|oid| (4..=64).contains(&oid.len()) && is_hex(oid))
        && range.is_none_or(|range| is_full(&range.base) && is_full(&range.head))
}

/// `isRepoRelativePath(filePath)`, by the rules of every platform.
fn is_repo_relative_path(path: &str) -> bool {
    let has_drive = matches!(path.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic());
    !path.is_empty()
        && !path.starts_with(['/', '\\'])
        && !has_drive
        && path.split(['/', '\\']).all(|part| part != "..")
}

fn is_safe_content_input(input: &GitFileContentInput) -> bool {
    is_repo_relative_path(&input.file_path)
        && input.old_path.as_deref().is_none_or(is_repo_relative_path)
        && is_safe_revision(input.commit_oid.as_deref(), input.range.as_ref())
}

/// `inferLanguage(filePath)`: what the editor calls the language of a file.
fn infer_language(platform: Platform, path: &str) -> &'static str {
    let by_extension = match platform.extname(path).to_lowercase().as_str() {
        ".ts" | ".tsx" | ".mts" | ".cts" => "typescript",
        ".js" | ".jsx" | ".mjs" | ".cjs" => "javascript",
        ".json" | ".jsonc" => "json",
        ".css" => "css",
        ".scss" => "scss",
        ".less" => "less",
        ".html" | ".htm" => "html",
        ".xml" | ".svg" => "xml",
        ".md" | ".mdx" | ".markdown" => "markdown",
        ".yml" | ".yaml" => "yaml",
        ".py" => "python",
        ".rs" => "rust",
        ".go" => "go",
        ".java" => "java",
        ".rb" => "ruby",
        ".sh" | ".bash" | ".zsh" => "shell",
        ".ps1" => "powershell",
        ".sql" => "sql",
        ".graphql" | ".gql" => "graphql",
        ".dockerfile" => "dockerfile",
        ".c" | ".h" => "c",
        ".cpp" | ".hpp" | ".cc" => "cpp",
        ".cs" => "csharp",
        ".swift" => "swift",
        ".kt" | ".kts" => "kotlin",
        ".php" => "php",
        ".lua" => "lua",
        ".r" => "r",
        ".toml" => "toml",
        ".ini" => "ini",
        _ => "",
    };
    if !by_extension.is_empty() {
        return by_extension;
    }
    match platform.basename(path).to_lowercase().as_str() {
        "dockerfile" => "dockerfile",
        "makefile" => "makefile",
        _ => "plaintext",
    }
}

#[cfg(test)]
#[path = "../diff_service_tests.rs"]
mod tests;
