//! `project-entry-search.ts`: finds a file or a folder of a project by a part of its name, for the `@` menu of a
//! message.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io;
use std::pin::pin;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{Either, LocalBoxFuture, Shared, select};
use indexmap::{IndexMap, IndexSet};
use kangentic_activity_tracking::Timers;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::EntryKind;
use kangentic_agent_common::process::{ChildEvent, CliStopMode, SpawnOptions};
use kangentic_agent_common::shared::map_with_concurrency::map_with_concurrency;
use kangentic_agent_common::shared::paths::to_forward_slash;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_launch::disk::Disk;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_i18n::compare_text;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    ProjectSearchEntriesInput, ProjectSearchEntriesResult, ProjectSearchEntry,
    ProjectSearchEntryKind,
};
use tokio::sync::oneshot;

use crate::blocking;
use crate::node_errors::node_failure;

const WORKSPACE_CACHE_TTL_MS: f64 = 15_000.0;
const WORKSPACE_CACHE_MAX_KEYS: usize = 4;
const WORKSPACE_INDEX_MAX_ENTRIES: usize = 25_000;
const WORKSPACE_SCAN_READDIR_CONCURRENCY: usize = 32;
const GIT_CHECK_IGNORE_MAX_STDIN_BYTES: usize = 256 * 1024;
const GIT_MAX_BUFFER_BYTES: usize = 64 * 1024 * 1024;
const GIT_TIMEOUT: Duration = Duration::from_secs(20);

const IGNORED_DIRECTORY_NAMES: [&str; 9] = [
    ".git",
    ".kangentic",
    "node_modules",
    ".next",
    ".turbo",
    "dist",
    "build",
    "out",
    ".cache",
];

/// What git said, and how it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitAnswer {
    pub code: i64,
    pub stdout: String,
}

/// `runGit`
pub trait WorkspaceGit {
    /// `None` when git did not start, took too long or said too much.
    fn run(
        &self,
        folder: &str,
        arguments: &[&str],
        stdin: Option<String>,
    ) -> Answered<Option<GitAnswer>>;
}

type Answered<Answer> = LocalBoxFuture<'static, Answer>;

/// Git, as this app starts it. Runs inside a tokio runtime.
pub struct OffMainGit {
    pub off_main: Arc<OffMain>,
    pub timers: Rc<Timers>,
}

impl WorkspaceGit for OffMainGit {
    fn run(
        &self,
        folder: &str,
        arguments: &[&str],
        stdin: Option<String>,
    ) -> Answered<Option<GitAnswer>> {
        let arguments: Vec<String> = arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect();
        let options = SpawnOptions {
            cwd: Some(folder.to_owned()),
            ..SpawnOptions::default()
        };
        let started = self.off_main.spawn_off_main("git", &arguments, &options);
        let (mut child, stopper) = (started.child, started.stopper);
        let timers = self.timers.clone();
        let (over, mut is_over) = oneshot::channel::<()>();
        let timer = timers.after(GIT_TIMEOUT, move || drop(over));
        if let Some(stdin) = stdin {
            child.handle.write_stdin(stdin.as_bytes());
        }
        child.handle.end_stdin();
        Box::pin(async move {
            let mut stdout = Vec::new();
            let answer = loop {
                let event = match select(pin!(child.events.recv()), &mut is_over).await {
                    Either::Left((event, _)) => event,
                    Either::Right(_) => {
                        stopper.stop(CliStopMode::Tree);
                        break None;
                    }
                };
                match event {
                    Some(ChildEvent::Stdout(chunk)) => {
                        if stdout.len() + chunk.len() > GIT_MAX_BUFFER_BYTES {
                            stopper.stop(CliStopMode::Tree);
                            break None;
                        }
                        stdout.extend(chunk);
                    }
                    Some(ChildEvent::Close(status)) => {
                        break Some(GitAnswer {
                            code: status.code.unwrap_or(1),
                            stdout: String::from_utf8_lossy(&stdout).into_owned(),
                        });
                    }
                    Some(ChildEvent::Failed(_)) | None => break None,
                    Some(_) => {}
                }
            };
            timers.clear(timer);
            answer
        })
    }
}

impl fmt::Debug for OffMainGit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("OffMainGit").finish_non_exhaustive()
    }
}

/// The names in a folder, each with what it is.
pub type FolderEntries = Vec<(String, EntryKind)>;

/// The folders of a project, read off the main thread.
pub trait WorkspaceFolders {
    /// `fs.readdir(folder, { withFileTypes: true })`
    fn entries_in(&self, folder: String) -> Answered<io::Result<FolderEntries>>;

    /// Which of these paths lead nowhere.
    fn missing(&self, paths: Vec<String>) -> Answered<HashSet<String>>;
}

/// The disk. Runs inside a tokio runtime.
pub struct DiskFolders(pub Arc<dyn Disk>);

impl WorkspaceFolders for DiskFolders {
    fn entries_in(&self, folder: String) -> Answered<io::Result<FolderEntries>> {
        let disk = self.0.clone();
        Box::pin(blocking(move || disk.entries_in(&folder)))
    }

    fn missing(&self, paths: Vec<String>) -> Answered<HashSet<String>> {
        let disk = self.0.clone();
        Box::pin(blocking(move || {
            let paths = paths.into_iter();
            paths.filter(|path| !disk.exists(path)).collect()
        }))
    }
}

impl fmt::Debug for DiskFolders {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DiskFolders")
            .finish_non_exhaustive()
    }
}

/// `SearchableWorkspaceEntry`
struct SearchableEntry {
    path: String,
    kind: ProjectSearchEntryKind,
    normalized_path: String,
}

impl SearchableEntry {
    fn new(path: String, kind: ProjectSearchEntryKind) -> Self {
        Self {
            normalized_path: path.to_lowercase(),
            path,
            kind,
        }
    }

    fn normalized_name(&self) -> &str {
        let name = self.normalized_path.rsplit_once('/');
        name.map_or(&self.normalized_path, |(_, name)| name)
    }

    /// `scoreEntry`: lower is better. `None` for an entry that does not match.
    fn score(&self, wanted: &Query) -> Option<usize> {
        let query = wanted.text.as_str();
        if query.is_empty() {
            return Some(usize::from(self.kind != ProjectSearchEntryKind::Directory));
        }
        let (path, name) = (self.normalized_path.as_str(), self.normalized_name());
        if name == query {
            Some(0)
        } else if path == query {
            Some(1)
        } else if name.starts_with(query) {
            Some(2)
        } else if path.starts_with(query) {
            Some(3)
        } else if path.contains(&wanted.below_folder) {
            Some(4)
        } else if name.contains(query) {
            Some(5)
        } else if path.contains(query) {
            Some(6)
        } else {
            let in_name = score_subsequence_match(name, query).map(|score| 100 + score);
            in_name.or_else(|| score_subsequence_match(path, query).map(|score| 200 + score))
        }
    }

    fn found(&self) -> ProjectSearchEntry {
        let parent = self.path.rsplit_once('/').map(|(parent, _)| parent);
        ProjectSearchEntry {
            path: self.path.clone(),
            kind: self.kind,
            parent_path: parent
                .filter(|parent| !parent.is_empty())
                .map(str::to_owned),
        }
    }
}

/// `scoreSubsequenceMatch`: how far apart the letters of the query are in the value. In UTF-16 units.
fn score_subsequence_match(value: &str, query: &str) -> Option<usize> {
    let mut wanted = query.encode_utf16();
    let mut next = wanted.next()?;
    let mut first = None;
    let mut previous: Option<usize> = None;
    let mut gap_penalty = 0;
    for (index, unit) in value.encode_utf16().enumerate() {
        if unit != next {
            continue;
        }
        let first = *first.get_or_insert(index);
        gap_penalty += previous.map_or(0, |previous| index - previous - 1);
        previous = Some(index);
        match wanted.next() {
            Some(unit) => next = unit,
            None => {
                let query_length = js::length(query);
                let span_penalty = index - first + 1 - query_length;
                let length_penalty = (js::length(value) - query_length).min(64);
                return Some(first * 2 + gap_penalty * 3 + span_penalty + length_penalty);
            }
        }
    }
    None
}

struct Query {
    text: String,
    /// The text at the start of a name in the path.
    below_folder: String,
}

impl Query {
    /// `normalizeQuery`
    fn new(typed: &str) -> Self {
        let text = js::trim(typed)
            .trim_start_matches(['@', '.', '/'])
            .to_lowercase();
        Self {
            below_folder: format!("/{text}"),
            text,
        }
    }
}

/// `isPathInIgnoredDirectory`, which looks at the first folder only.
fn is_in_ignored_directory(relative_path: &str) -> bool {
    let first = relative_path.split('/').next().unwrap_or_default();
    IGNORED_DIRECTORY_NAMES.contains(&first)
}

fn null_separated(output: &str) -> impl Iterator<Item = &str> {
    output.split('\0').filter(|path| !path.is_empty())
}

/// `directoryAncestorsOf`
fn ancestors_of(relative_path: &str) -> Vec<String> {
    let names: Vec<&str> = relative_path
        .split('/')
        .filter(|name| !name.is_empty())
        .collect();
    (1..names.len())
        .map(|count| names[..count].join("/"))
        .collect()
}

/// `WorkspaceIndex`
struct WorkspaceIndex {
    scanned_at: f64,
    entries: Vec<SearchableEntry>,
    is_truncated: bool,
}

/// The folder of the project cannot be read.
#[derive(Clone)]
struct ScanFailed {
    message: String,
    cause: Caught,
}

type IndexResult = Result<Rc<WorkspaceIndex>, ScanFailed>;

/// What a search needs of the app.
pub struct EntrySearchParts {
    pub git: Rc<dyn WorkspaceGit>,
    pub folders: Rc<dyn WorkspaceFolders>,
    pub timers: Rc<Timers>,
    pub platform: Platform,
}

struct Inner {
    parts: EntrySearchParts,
    cache: RefCell<IndexMap<String, Rc<WorkspaceIndex>>>,
    /// The scans that run.
    building: RefCell<HashMap<String, Shared<Answered<IndexResult>>>>,
}

/// `searchProjectEntries`, with what the last projects hold. The app has one.
#[derive(Clone)]
pub struct ProjectEntrySearch(Rc<Inner>);

impl EntrySearchParts {
    async fn git(&self, folder: &str, arguments: &[&str]) -> Option<GitAnswer> {
        self.git.run(folder, arguments, None).await
    }

    async fn is_inside_git_work_tree(&self, folder: &str) -> bool {
        let answer = self
            .git(folder, &["rev-parse", "--is-inside-work-tree"])
            .await;
        answer.is_some_and(|answer| answer.code == 0 && js::trim(&answer.stdout) == "true")
    }

    /// Adds the paths of `chunk` that git ignores to `ignored`. Whether git could tell.
    async fn check_ignored(
        &self,
        folder: &str,
        chunk: &[&str],
        ignored: &mut HashSet<String>,
    ) -> bool {
        if chunk.is_empty() {
            return true;
        }
        let stdin = format!("{}\0", chunk.join("\0"));
        let arguments = ["check-ignore", "--no-index", "-z", "--stdin"];
        let answer = self.git.run(folder, &arguments, Some(stdin)).await;
        let Some(answer) = answer.filter(|answer| matches!(answer.code, 0 | 1)) else {
            return false;
        };
        ignored.extend(null_separated(&answer.stdout).map(to_forward_slash));
        true
    }

    /// `filterGitIgnoredPaths`: all of them when git cannot tell.
    async fn without_ignored(&self, folder: &str, relative_paths: Vec<String>) -> Vec<String> {
        let mut ignored = HashSet::new();
        let mut chunk: Vec<&str> = Vec::new();
        let mut chunk_bytes = 0;
        let mut could_tell = true;
        for path in &relative_paths {
            let bytes = path.len() + 1;
            if !chunk.is_empty() && chunk_bytes + bytes > GIT_CHECK_IGNORE_MAX_STDIN_BYTES {
                could_tell = self.check_ignored(folder, &chunk, &mut ignored).await;
                (chunk, chunk_bytes) = (Vec::new(), 0);
            }
            if !could_tell {
                break;
            }
            chunk.push(path);
            chunk_bytes += bytes;
            if chunk_bytes >= GIT_CHECK_IGNORE_MAX_STDIN_BYTES {
                could_tell = self.check_ignored(folder, &chunk, &mut ignored).await;
                (chunk, chunk_bytes) = (Vec::new(), 0);
            }
            if !could_tell {
                break;
            }
        }
        if !could_tell
            || !self.check_ignored(folder, &chunk, &mut ignored).await
            || ignored.is_empty()
        {
            return relative_paths;
        }
        relative_paths
            .into_iter()
            .filter(|path| !ignored.contains(path))
            .collect()
    }

    /// `buildWorkspaceIndexFromGit`: `None` when the folder is not in a repository, or git cannot list it.
    async fn index_from_git(&self, folder: &str) -> Option<WorkspaceIndex> {
        if !self.is_inside_git_work_tree(folder).await {
            return None;
        }
        let arguments = [
            "ls-files",
            "-t",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
        ];
        let listed = self.git(folder, &arguments).await;
        let listed = listed.filter(|listed| listed.code == 0)?;
        // Each path comes after a letter and a space. `S` is a file that a sparse checkout may have left out.
        let tagged: Vec<(bool, String)> = null_separated(&listed.stdout)
            .map(|entry| {
                let path = entry.get(2..).unwrap_or_default();
                (entry.starts_with("S "), to_forward_slash(path))
            })
            .filter(|(_, path)| !path.is_empty() && !is_in_ignored_directory(path))
            .collect();
        let on_disk = |path: &str| self.platform.join(&[folder, path]);
        let in_doubt: Vec<String> = tagged
            .iter()
            .filter(|(may_be_missing, _)| *may_be_missing)
            .map(|(_, path)| on_disk(path))
            .collect();
        let missing = if in_doubt.is_empty() {
            HashSet::new()
        } else {
            self.folders.missing(in_doubt).await
        };
        // One path can be listed twice, and only one of the two needs the mark to leave both out.
        let listed = tagged
            .into_iter()
            .map(|(_, path)| path)
            .filter(|path| missing.is_empty() || !missing.contains(&on_disk(path)))
            .collect();
        let files = self.without_ignored(folder, listed).await;
        let directories: IndexSet<String> = files
            .iter()
            .flat_map(|path| ancestors_of(path))
            .filter(|path| !is_in_ignored_directory(path))
            .collect();
        let files: IndexSet<String> = files.into_iter().collect();
        let in_order = |paths: IndexSet<String>, kind| {
            let mut paths: Vec<String> = paths.into_iter().collect();
            paths.sort_by(|left, right| compare_text(left, right));
            paths
                .into_iter()
                .map(move |path| SearchableEntry::new(path, kind))
        };
        let count = directories.len() + files.len();
        let entries = in_order(directories, ProjectSearchEntryKind::Directory)
            .chain(in_order(files, ProjectSearchEntryKind::File));
        Some(WorkspaceIndex {
            scanned_at: self.timers.now_ms(),
            entries: entries.take(WORKSPACE_INDEX_MAX_ENTRIES).collect(),
            is_truncated: count > WORKSPACE_INDEX_MAX_ENTRIES,
        })
    }

    /// What is in one folder, in order. `None` for a folder below the first that cannot be read.
    async fn read_folder(
        &self,
        root: &str,
        relative: &str,
    ) -> Result<Option<FolderEntries>, ScanFailed> {
        let folder = if relative.is_empty() {
            root.to_owned()
        } else {
            self.platform.join(&[root, relative])
        };
        match self.folders.entries_in(folder.clone()).await {
            Ok(mut entries) => {
                if !self.platform.is_windows() {
                    entries.sort_by(|(left, _), (right, _)| left.cmp(right));
                }
                entries.sort_by(|(left, _), (right, _)| compare_text(left, right));
                Ok(Some(entries))
            }
            Err(error) if relative.is_empty() => {
                let cause = node_failure(&error, "scandir", &folder);
                Err(ScanFailed {
                    message: format!("Unable to scan workspace entries at '{root}': {cause}"),
                    cause,
                })
            }
            Err(_) => Ok(None),
        }
    }

    /// `buildWorkspaceIndex`
    async fn build_index(&self, folder: &str) -> Result<WorkspaceIndex, ScanFailed> {
        if let Some(index) = self.index_from_git(folder).await {
            return Ok(index);
        }
        let asks_git = self.is_inside_git_work_tree(folder).await;
        let mut pending = vec![String::new()];
        let mut entries = Vec::new();
        let mut is_truncated = false;
        while !pending.is_empty() && !is_truncated {
            let read = map_with_concurrency(
                std::mem::take(&mut pending),
                WORKSPACE_SCAN_READDIR_CONCURRENCY,
                |relative: String, _| async move {
                    let read = self.read_folder(folder, &relative).await?;
                    Ok((relative, read.unwrap_or_default()))
                },
            )
            .await?;
            let mut candidates = Vec::new();
            for (relative, found) in read {
                for (name, kind) in found {
                    let is_directory = kind == EntryKind::Directory;
                    if !is_directory && kind != EntryKind::File
                        || is_directory && IGNORED_DIRECTORY_NAMES.contains(&name.as_str())
                    {
                        continue;
                    }
                    let path = if relative.is_empty() {
                        to_forward_slash(&name)
                    } else {
                        to_forward_slash(&self.platform.join(&[&relative, &name]))
                    };
                    if !is_in_ignored_directory(&path) {
                        candidates.push((path, is_directory));
                    }
                }
            }
            let allowed: Option<HashSet<String>> = if asks_git {
                let paths = candidates.iter().map(|(path, _)| path.clone()).collect();
                Some(
                    self.without_ignored(folder, paths)
                        .await
                        .into_iter()
                        .collect(),
                )
            } else {
                None
            };
            for (path, is_directory) in candidates {
                if allowed
                    .as_ref()
                    .is_some_and(|allowed| !allowed.contains(&path))
                {
                    continue;
                }
                let kind = if is_directory {
                    pending.push(path.clone());
                    ProjectSearchEntryKind::Directory
                } else {
                    ProjectSearchEntryKind::File
                };
                entries.push(SearchableEntry::new(path, kind));
                if entries.len() >= WORKSPACE_INDEX_MAX_ENTRIES {
                    is_truncated = true;
                    break;
                }
            }
        }
        Ok(WorkspaceIndex {
            scanned_at: self.timers.now_ms(),
            entries,
            is_truncated,
        })
    }
}

/// `compareRankedWorkspaceEntries`
fn compare_ranked(left: (&SearchableEntry, usize), right: (&SearchableEntry, usize)) -> Ordering {
    left.1
        .cmp(&right.1)
        .then_with(|| compare_text(&left.0.path, &right.0.path))
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a list has fewer entries than that"
)]
const fn as_number(count: usize) -> f64 {
    count as f64
}

/// `insertRankedEntry`
fn insert_ranked<'a>(
    ranked: &mut Vec<(&'a SearchableEntry, usize)>,
    candidate: (&'a SearchableEntry, usize),
    limit: f64,
) {
    if limit <= 0.0 {
        return;
    }
    let place = ranked.partition_point(|known| compare_ranked(candidate, *known).is_ge());
    if as_number(ranked.len()) < limit {
        ranked.insert(place, candidate);
    } else if as_number(place) < limit {
        ranked.insert(place, candidate);
        ranked.pop();
    }
}

impl ProjectEntrySearch {
    #[must_use]
    pub fn new(parts: EntrySearchParts) -> Self {
        Self(Rc::new(Inner {
            parts,
            cache: RefCell::default(),
            building: RefCell::default(),
        }))
    }

    /// `clearProjectEntrySearchCache`: forgets what a folder holds, or all of them.
    pub fn clear(&self, folder: Option<&str>) {
        let (mut cache, mut building) = (self.0.cache.borrow_mut(), self.0.building.borrow_mut());
        if let Some(folder) = folder.filter(|folder| !folder.is_empty()) {
            let folder = self.0.parts.platform.resolve(&[folder]);
            cache.shift_remove(&folder);
            building.remove(&folder);
        } else {
            cache.clear();
            building.clear();
        }
    }

    /// `getWorkspaceIndex`: what was found less than 15 seconds ago, or else a new look that everyone who asks
    /// meanwhile shares.
    async fn index(&self, folder: &str) -> IndexResult {
        let inner = &self.0;
        let cached = inner.cache.borrow().get(folder).cloned();
        let now = inner.parts.timers.now_ms();
        if let Some(cached) =
            cached.filter(|cached| now - cached.scanned_at < WORKSPACE_CACHE_TTL_MS)
        {
            return Ok(cached);
        }
        let running = inner.building.borrow().get(folder).cloned();
        let building = running.unwrap_or_else(|| {
            let (inner, folder) = (inner.clone(), folder.to_owned());
            let key = folder.clone();
            let building: Answered<IndexResult> = Box::pin({
                let inner = inner.clone();
                async move {
                    let built = inner.parts.build_index(&folder).await.map(Rc::new);
                    if let Ok(index) = &built {
                        let mut cache = inner.cache.borrow_mut();
                        cache.insert(folder.clone(), index.clone());
                        while cache.len() > WORKSPACE_CACHE_MAX_KEYS {
                            cache.shift_remove_index(0);
                        }
                    }
                    // Kept from the original: after `clear`, this can be the entry of a later look.
                    inner.building.borrow_mut().remove(&folder);
                    built
                }
            });
            let building = building.shared();
            inner.building.borrow_mut().insert(key, building.clone());
            building
        });
        building.await
    }

    /// `searchProjectEntries`: the best matches first.
    ///
    /// # Errors
    /// When the folder of the project cannot be read.
    pub async fn search(
        &self,
        input: &ProjectSearchEntriesInput,
    ) -> Result<ProjectSearchEntriesResult, RefusalError> {
        let folder = self.0.parts.platform.resolve(&[&input.cwd]);
        let index = self.index(&folder).await;
        let index =
            index.map_err(|failed| RefusalError::with_cause(failed.message, failed.cause))?;
        let query = Query::new(&input.query);
        let limit = input.limit.get().floor();
        let limit = if limit < 0.0 { 0.0 } else { limit };
        let mut ranked = Vec::new();
        let mut matched = 0;
        for entry in &index.entries {
            if let Some(score) = entry.score(&query) {
                matched += 1;
                insert_ranked(&mut ranked, (entry, score), limit);
            }
        }
        Ok(ProjectSearchEntriesResult {
            entries: ranked.into_iter().map(|(entry, _)| entry.found()).collect(),
            truncated: index.is_truncated || as_number(matched) > limit,
        })
    }
}

impl fmt::Debug for ProjectEntrySearch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectEntrySearch")
            .finish_non_exhaustive()
    }
}
