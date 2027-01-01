//! `copy-entries.ts`: copies what the setting `git.copyFiles` names from the project into a worktree.
//!
//! The whole list is looked up before the first byte moves, so a list over a limit copies nothing. No link of
//! the project is entered, and nothing is written through a link of the worktree, which would reach the main
//! checkout.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, FileStat};
use kangentic_agent_common::shared::path_containment::relative_stays_inside;
use kangentic_git_core::error::PlainError;
use kangentic_git_core::worktree::worktree_errors::WorktreeCopyLimitError;
use kangentic_glob::Glob;
use serde::{Deserialize, Serialize};

use super::entry_path::{
    PRUNED_FOLDER_NAMES, absolute_path, glob_base_segments, glob_max_depth, has_glob_magic,
    is_at_or_under, is_claude_path, normalize_entry,
};
use crate::disk::{DiskError, DiskResult, LinkKind, WorktreeDisk};
use crate::error::WorktreeError;
use crate::removal::link_check::{has_link_on_path, is_link_entry};
use crate::worktrees::lock;

/// `CopyLimits`: how much one list may copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopyLimits {
    /// The most files.
    pub files: usize,
    /// The most bytes in them.
    pub bytes: u64,
    /// The most entries to look through.
    pub walked_entries: usize,
}

/// `COPY_LIMITS`
pub const COPY_LIMITS: CopyLimits = CopyLimits {
    files: 20_000,
    bytes: 2 * GIBIBYTE,
    walked_entries: 200_000,
};

const GIBIBYTE: u64 = 1024 * 1024 * 1024;
/// `COPY_CONCURRENCY`
const COPY_CONCURRENCY: usize = 8;
/// `MODIFIED_TIME_TOLERANCE_MS`, in nanoseconds.
const MODIFIED_TIME_TOLERANCE_NS: u128 = 1_000_000;

/// What to copy, and where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyEntriesRequest {
    /// The project's folder.
    pub project_path: String,
    /// The worktree's folder.
    pub worktree_path: String,
    /// The paths and globs of the setting.
    pub entries: Vec<String>,
    /// The folders a link fills in the worktree. Nothing is read from or written under one.
    pub linked_folders: Vec<String>,
}

/// What came of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyEntriesResult {
    /// Files that were copied.
    pub copied: u64,
    /// Files that were there already, with the same size and time.
    pub unchanged: u64,
    /// Links left out: one that leads out of its folder, or one this computer refused to make.
    pub skipped_links: u64,
}

type Outcome<T> = Result<T, WorktreeError>;

/// Fails once the copy was called off.
pub(crate) type CheckAborted<'a> = &'a (dyn Fn() -> Outcome<()> + Sync);

struct ListedEntry {
    name: String,
    stat: FileStat,
    is_link: bool,
}

/// `isUnreachable(error)`: a path to leave out, because it left or may not be read.
fn is_unreachable(error: &DiskError) -> bool {
    matches!(error.code(), "ENOENT" | "ENOTDIR" | "EACCES" | "EPERM")
}

/// What an answer of the disk says, or nothing when the path is to be left out.
fn reachable<T>(answer: DiskResult<T>) -> DiskResult<Option<T>> {
    match answer {
        Ok(answer) => Ok(Some(answer)),
        Err(error) if is_unreachable(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

/// `nocase` of `path.matchesGlob`
fn ignores_case(platform: Platform) -> bool {
    platform != Platform::Linux
}

fn join_relative(directory: &str, name: &str) -> String {
    if directory.is_empty() {
        name.to_owned()
    } else {
        format!("{directory}/{name}")
    }
}

/// `path.posix.dirname(relative)`, with nothing for the root.
fn folder_of(relative: &str) -> &str {
    relative.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// `count.toLocaleString('en-US')`
fn with_commas(count: usize) -> String {
    let digits = count.to_string();
    let mut written = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            written.push(',');
        }
        written.push(digit);
    }
    written
}

fn over_limit(message: String) -> WorktreeError {
    WorktreeCopyLimitError::new(message, None).into()
}

struct PlannedLink {
    relative: String,
    target: String,
}

/// `CopyPlanner`
struct Planner<'a> {
    disk: &'a dyn WorktreeDisk,
    platform: Platform,
    request: &'a CopyEntriesRequest,
    limits: CopyLimits,
    check_aborted: CheckAborted<'a>,
    files: IndexMap<String, FileStat>,
    directories: IndexSet<String>,
    links: Vec<PlannedLink>,
    bytes: u64,
    walked: usize,
    skipped_links: u64,
}

impl Planner<'_> {
    fn source(&self, relative: &str) -> String {
        absolute_path(self.platform, &self.request.project_path, relative)
    }

    fn has_link_on(&self, relative: &str) -> bool {
        has_link_on_path(
            self.disk,
            self.platform,
            &self.request.project_path,
            relative,
        )
    }

    fn add_entry(&mut self, raw_entry: &str) -> Outcome<()> {
        let Some(entry) = normalize_entry(raw_entry) else {
            tracing::warn!("[WORKTREE] Skipped a copy entry outside the project: {raw_entry}");
            return Ok(());
        };
        // A path that is there under its own name is that path: `app/[id]/page.tsx` does not match itself.
        let is_glob = has_glob_magic(&entry) && self.disk.lstat(&self.source(&entry)).is_err();
        if is_glob {
            self.add_glob(&entry)
        } else {
            self.add_literal(&entry)
        }
    }

    fn is_linked(&self, relative: &str) -> bool {
        let folders = &self.request.linked_folders;
        folders
            .iter()
            .any(|folder| is_at_or_under(relative, folder))
    }

    /// The file or folder of an entry. A file it names through a link is that file, and a folder behind a link
    /// is nothing.
    fn literal_stat(&self, source: &str) -> DiskResult<Option<FileStat>> {
        let stat = self.disk.lstat(source)?;
        if !is_link_entry(self.disk, self.platform, source, &stat)? {
            return Ok(Some(stat));
        }
        let stat = self.disk.stat_path(source)?;
        Ok((stat.kind != EntryKind::Directory).then_some(stat))
    }

    fn add_literal(&mut self, entry: &str) -> Outcome<()> {
        if is_claude_path(entry) || self.is_linked(entry) {
            return Ok(());
        }
        let Some(stat) = reachable(self.literal_stat(&self.source(entry)))?.flatten() else {
            return Ok(());
        };
        match stat.kind {
            EntryKind::Directory if !self.has_link_on(folder_of(entry)) => {
                self.add_tree(entry, entry)
            }
            EntryKind::File => self.add_file(entry.to_owned(), stat, entry),
            _ => Ok(()),
        }
    }

    fn add_glob(&mut self, text: &str) -> Outcome<()> {
        let base = glob_base_segments(text).join("/");
        if self.has_link_on(&base) {
            return Ok(());
        }
        let max_depth = glob_max_depth(text);
        let mut glob = None;
        let mut pending = vec![base];
        while let Some(directory) = pending.pop() {
            for child in self.list_directory(&directory, text)? {
                let relative = join_relative(&directory, &child.name);
                // A link a glob reaches names something elsewhere, so it stays out.
                if self.is_skipped(&child.name, &relative) || child.is_link {
                    continue;
                }
                // Read here, because the original refuses a glob at the first path it holds against it.
                let glob = match &glob {
                    Some(glob) => glob,
                    None => {
                        let read = Glob::new(text, ignores_case(self.platform))
                            .map_err(|error| PlainError::new(error.to_string()))?;
                        glob.insert(read)
                    }
                };
                let matches = glob.matches(&relative);
                match child.stat.kind {
                    EntryKind::Directory if matches => self.add_tree(&relative, text)?,
                    EntryKind::Directory => {
                        let depth = relative.split('/').count();
                        if max_depth.is_none_or(|max_depth| depth < max_depth) {
                            pending.push(relative);
                        }
                    }
                    EntryKind::File if matches => self.add_file(relative, child.stat, text)?,
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn add_tree(&mut self, root: &str, entry: &str) -> Outcome<()> {
        self.directories.insert(root.to_owned());
        let mut pending = vec![root.to_owned()];
        while let Some(directory) = pending.pop() {
            for child in self.list_directory(&directory, entry)? {
                let relative = join_relative(&directory, &child.name);
                if self.is_skipped(&child.name, &relative) {
                    continue;
                }
                match child.stat.kind {
                    _ if child.is_link => self.add_link(relative, root),
                    EntryKind::Directory => {
                        self.directories.insert(relative.clone());
                        pending.push(relative);
                    }
                    EntryKind::File => self.add_file(relative, child.stat, entry)?,
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn is_skipped(&self, name: &str, relative: &str) -> bool {
        PRUNED_FOLDER_NAMES.contains(&name.to_lowercase().as_str())
            || is_claude_path(relative)
            || self.is_linked(relative)
    }

    fn list_directory(&mut self, relative: &str, entry: &str) -> Outcome<Vec<ListedEntry>> {
        (self.check_aborted)()?;
        let directory = self.source(relative);
        let Some(names) = reachable(self.disk.readdir(&directory, self.platform))? else {
            return Ok(Vec::new());
        };
        self.walked += names.len();
        let most = self.limits.walked_entries;
        if self.walked > most {
            let most = with_commas(most);
            return Err(over_limit(format!(
                "{entry} has over {most} entries to search"
            )));
        }
        let mut listed = Vec::with_capacity(names.len());
        for name in names {
            let child = self.platform.join(&[&directory, &name]);
            let looked_at = self.disk.lstat(&child).and_then(|stat| {
                let is_link = is_link_entry(self.disk, self.platform, &child, &stat)?;
                Ok((stat, is_link))
            });
            if let Some((stat, is_link)) = reachable(looked_at)? {
                listed.push(ListedEntry {
                    name,
                    stat,
                    is_link,
                });
            }
        }
        Ok(listed)
    }

    fn add_file(&mut self, relative: String, stat: FileStat, entry: &str) -> Outcome<()> {
        if self.files.contains_key(&relative) {
            return Ok(());
        }
        self.bytes += stat.size;
        self.files.insert(relative, stat);
        let CopyLimits { files, bytes, .. } = self.limits;
        if self.files.len() > files {
            return Err(over_limit(format!(
                "{entry} has over {} files",
                with_commas(files)
            )));
        }
        if self.bytes > bytes {
            #[expect(
                clippy::cast_precision_loss,
                reason = "JavaScript has it as a double too"
            )]
            let gibibytes = bytes as f64 / GIBIBYTE as f64;
            return Err(over_limit(format!("{entry} is over {gibibytes} GiB")));
        }
        Ok(())
    }

    /// Only a relative link that stays in the folder being copied means the same in the copy.
    fn add_link(&mut self, relative: String, root: &str) {
        let source = self.source(&relative);
        let platform = self.platform;
        let stays_inside = |target: &str| {
            let leads_to = platform.resolve(&[&platform.dirname(&source), target]);
            let from_root = platform.relative(&self.source(root), &leads_to);
            !platform.is_absolute(target)
                && !from_root.is_empty()
                && relative_stays_inside(&from_root, platform)
        };
        match self.disk.readlink(&source) {
            Ok(target) if stays_inside(&target) => {
                self.links.push(PlannedLink { relative, target })
            }
            _ => self.skipped_links += 1,
        }
    }
}

/// `forEachConcurrently(items, work, signal)`: eight at a time, and none is still running when it answers.
fn for_each<Item: Sync>(
    items: &[Item],
    check_aborted: CheckAborted<'_>,
    work: impl Fn(&Item) -> Outcome<()> + Sync,
) -> Outcome<()> {
    let next = AtomicUsize::new(0);
    let failure: Mutex<Option<WorktreeError>> = Mutex::default();
    let run = || {
        while lock(&failure).is_none() {
            let Some(item) = items.get(next.fetch_add(1, Ordering::SeqCst)) else {
                return;
            };
            if let Err(error) = check_aborted().and_then(|()| work(item)) {
                lock(&failure).get_or_insert(error);
            }
        }
    };
    if items.len() < 2 {
        run();
    } else {
        std::thread::scope(|scope| {
            for _ in 0..COPY_CONCURRENCY.min(items.len()) {
                scope.spawn(run);
            }
        });
    }
    lock(&failure).take().map_or(Ok(()), Err)
}

/// `WorktreeWriter`
struct Writer<'a> {
    disk: &'a dyn WorktreeDisk,
    platform: Platform,
    request: &'a CopyEntriesRequest,
    /// Whether each folder is one to write in.
    directories: Mutex<HashMap<String, bool>>,
}

enum Copied {
    Yes,
    Unchanged,
    Skipped,
}

impl Writer<'_> {
    fn destination(&self, relative: &str) -> String {
        absolute_path(self.platform, &self.request.worktree_path, relative)
    }

    fn source(&self, relative: &str) -> String {
        absolute_path(self.platform, &self.request.project_path, relative)
    }

    /// Makes a folder of the worktree. False when a link or a file has its place, because nothing is written
    /// through one.
    fn ensure_directory(&self, relative: &str) -> DiskResult<bool> {
        // The others wait, so a second file never finds the folder of the first half made.
        self.make_directory(&mut lock(&self.directories), relative)
    }

    fn make_directory(
        &self,
        known: &mut HashMap<String, bool>,
        relative: &str,
    ) -> DiskResult<bool> {
        if relative.is_empty() {
            return Ok(true);
        }
        if let Some(is_usable) = known.get(relative) {
            return Ok(*is_usable);
        }
        let is_usable = self.make_directory(known, folder_of(relative))?
            && self.make_one_directory(relative)?;
        known.insert(relative.to_owned(), is_usable);
        Ok(is_usable)
    }

    fn make_one_directory(&self, relative: &str) -> DiskResult<bool> {
        let destination = self.destination(relative);
        if let Some(stat) = self.lstat_if_present(&destination)? {
            let is_link = is_link_entry(self.disk, self.platform, &destination, &stat);
            return Ok(stat.kind == EntryKind::Directory && !is_link?);
        }
        match self.disk.mkdir(&destination) {
            Err(error) if !error.is("EEXIST") => Err(error),
            _ => Ok(true),
        }
    }

    fn lstat_if_present(&self, path: &str) -> DiskResult<Option<FileStat>> {
        match self.disk.lstat(path) {
            Ok(stat) => Ok(Some(stat)),
            Err(error) if error.is("ENOENT") => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// `copyFile(request, writer, relative, stats)`
    fn copy_file(&self, relative: &str, stat: &FileStat) -> DiskResult<Copied> {
        if !self.ensure_directory(folder_of(relative))? {
            return Ok(Copied::Skipped);
        }
        let (source, destination) = (self.source(relative), self.destination(relative));
        if let Some(existing) = self.lstat_if_present(&destination)? {
            if existing.kind != EntryKind::File {
                return Ok(Copied::Skipped);
            }
            let apart = (existing.modified_ns - stat.modified_ns).unsigned_abs();
            if existing.size == stat.size && apart <= MODIFIED_TIME_TOLERANCE_NS {
                return Ok(Copied::Unchanged);
            }
            // The first copy took over that nobody may write it, and a copy over it fails.
            if self.disk.may_not_be_written(&destination)? {
                self.disk.unlink_path(&destination)?;
            }
        }
        // Before the copy reads it, and while it is there.
        let accessed_ns = self.disk.last_read(&source);
        match self.disk.copy_file(&source, &destination) {
            // A cache changes while it is read, and a file that left is no failure.
            Err(error) if error.is("ENOENT") => return Ok(Copied::Skipped),
            answer => answer?,
        }
        self.disk
            .utimes(&destination, accessed_ns, stat.modified_ns)?;
        Ok(Copied::Yes)
    }

    /// `makeLink(request, writer, link)`: whether it is there. Windows refuses one without Developer Mode.
    fn make_link(&self, link: &PlannedLink) -> DiskResult<bool> {
        if !self.ensure_directory(folder_of(&link.relative))? {
            return Ok(false);
        }
        let destination = self.destination(&link.relative);
        if self.lstat_if_present(&destination)?.is_some() {
            return Ok(true);
        }
        let folder = self.platform.dirname(&self.source(&link.relative));
        let leads_to = self.platform.resolve(&[&folder, &link.target]);
        // One that leads nowhere is made as a link to a file.
        let kind = match self.disk.stat_path(&leads_to) {
            Ok(stat) if stat.kind == EntryKind::Directory => LinkKind::Directory,
            _ => LinkKind::File,
        };
        Ok(self.disk.symlink(&link.target, &destination, kind).is_ok())
    }
}

/// `copyEntries(request, signal, limits)`. It blocks, and nothing it started is still running when it answers.
///
/// # Errors
/// When the list is over a limit, the disk fails, a glob is no glob, or the copy was called off.
pub(crate) fn copy_entries(
    disk: &dyn WorktreeDisk,
    platform: Platform,
    request: &CopyEntriesRequest,
    limits: CopyLimits,
    check_aborted: CheckAborted<'_>,
) -> Outcome<CopyEntriesResult> {
    let mut plan = Planner {
        disk,
        platform,
        request,
        limits,
        check_aborted,
        files: IndexMap::new(),
        directories: IndexSet::new(),
        links: Vec::new(),
        bytes: 0,
        walked: 0,
        skipped_links: 0,
    };
    for entry in &request.entries {
        plan.add_entry(entry)?;
    }

    let writer = Writer {
        disk,
        platform,
        request,
        directories: Mutex::default(),
    };
    let directories: Vec<&String> = plan.directories.iter().collect();
    for_each(&directories, check_aborted, |directory| {
        writer.ensure_directory(directory)?;
        Ok(())
    })?;
    let result = Mutex::new(CopyEntriesResult {
        skipped_links: plan.skipped_links,
        ..CopyEntriesResult::default()
    });
    let files: Vec<(&String, &FileStat)> = plan.files.iter().collect();
    for_each(&files, check_aborted, |(relative, stat)| {
        match writer.copy_file(relative, stat)? {
            Copied::Yes => lock(&result).copied += 1,
            Copied::Unchanged => lock(&result).unchanged += 1,
            Copied::Skipped => {}
        }
        Ok(())
    })?;
    for_each(&plan.links, check_aborted, |link| {
        if !writer.make_link(link)? {
            lock(&result).skipped_links += 1;
        }
        Ok(())
    })?;
    let result = *lock(&result);
    Ok(result)
}

/// The cases of `tests/unit/worktree-copy-entries.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FaultyDisk, TempFolder, make_link};
    use kangentic_agent_common::shared::abort_utils::AbortError;
    use std::sync::Arc;
    use std::time::{Duration, SystemTime};

    #[test]
    fn a_glob_minds_the_case_on_linux_only() {
        let answers = [Platform::Windows, Platform::MacOs, Platform::Linux].map(ignores_case);
        assert_eq!(answers, [true, true, false]);
    }

    /// A project and its worktree beside each other in a temp folder.
    struct Setup {
        folder: TempFolder,
        disk: FaultyDisk,
        limits: CopyLimits,
        linked: Vec<String>,
    }

    fn setup(files: &[&str]) -> Setup {
        let folder = TempFolder::new();
        folder.make_folder("project");
        folder.make_folder("worktree");
        for file in files {
            folder.write(&format!("project/{file}"), "contents");
        }
        Setup {
            folder,
            disk: FaultyDisk::default(),
            limits: COPY_LIMITS,
            linked: Vec::new(),
        }
    }

    impl Setup {
        fn request(&self, entries: &[&str]) -> CopyEntriesRequest {
            CopyEntriesRequest {
                project_path: self.folder.at("project"),
                worktree_path: self.folder.at("worktree"),
                entries: entries.iter().map(|entry| (*entry).to_owned()).collect(),
                linked_folders: self.linked.clone(),
            }
        }

        fn copy(&self, entries: &[&str]) -> CopyEntriesResult {
            self.try_copy(entries).unwrap()
        }

        fn try_copy(&self, entries: &[&str]) -> Outcome<CopyEntriesResult> {
            let request = self.request(entries);
            copy_entries(
                &self.disk,
                Platform::current(),
                &request,
                self.limits,
                &|| Ok(()),
            )
        }

        /// Every file and folder in the worktree.
        fn copied(&self) -> Vec<String> {
            let mut found = Vec::new();
            let mut pending = vec![String::new()];
            while let Some(folder) = pending.pop() {
                for name in self.folder.names_in(&format!("worktree/{folder}")) {
                    let relative = join_relative(&folder, &name);
                    let path = self.folder.at(&format!("worktree/{relative}"));
                    if std::fs::symlink_metadata(path).unwrap().is_dir() {
                        pending.push(relative.clone());
                    }
                    found.push(relative);
                }
            }
            found.sort();
            found
        }

        fn contents_of(&self, relative: &str) -> String {
            std::fs::read_to_string(self.folder.at(relative)).unwrap()
        }

        /// Makes a link in the project, unless this computer refuses one without Developer Mode.
        fn link(&self, target: &str, link: &str, kind: LinkKind) -> bool {
            let disk: &dyn WorktreeDisk = &self.disk;
            disk.symlink(target, &self.folder.at(link), kind).is_ok()
        }

        fn touch(&self, relative: &str, time: SystemTime) {
            let file = std::fs::File::options()
                .write(true)
                .open(self.folder.at(relative))
                .unwrap();
            file.set_modified(time).unwrap();
        }
    }

    #[test]
    fn copies_a_folder_whole() {
        let setup = setup(&["config/local/a.json", "config/local/deep/b.json"]);
        setup.folder.make_folder("project/config/empty");
        assert_eq!(setup.copy(&["config"]).copied, 2);
        let expected = [
            "config",
            "config/empty",
            "config/local",
            "config/local/a.json",
            "config/local/deep",
            "config/local/deep/b.json",
        ];
        assert_eq!(setup.copied(), expected);
    }

    #[test]
    fn copies_what_a_glob_matches_and_nothing_else() {
        let setup = setup(&[
            "app.local.json",
            "app.dev.json",
            "app.prod.json",
            "packages/one/x.local.json",
        ]);
        setup.copy(&["*.{local,dev}.json"]);
        assert_eq!(setup.copied(), ["app.dev.json", "app.local.json"]);
    }

    #[test]
    fn finds_a_glob_at_any_depth_and_copies_a_folder_it_matches_whole() {
        let setup = setup(&[
            ".env",
            "packages/one/.env",
            "packages/one/dist/bundle.js",
            "packages/one/src/main.js",
            "packages/two/dist/nested/bundle.js",
        ]);
        assert_eq!(setup.copy(&["**/.env", "packages/*/dist"]).copied, 4);
        assert!(!setup.folder.exists("worktree/packages/one/src"));
    }

    #[test]
    fn counts_a_file_once_and_leaves_out_what_is_missing() {
        let setup = setup(&["config/a.json", "package.json"]);
        assert_eq!(
            setup
                .copy(&["config", "config/*.json", "config/a.json"])
                .copied,
            1
        );
        // The last one is under a file, for which Windows and Linux have different errors.
        let result = setup.copy(&[
            "missing",
            "missing/*.json",
            "*.nothing",
            "package.json/x",
            "package.json",
        ]);
        assert_eq!(result.copied, 1);
    }

    #[test]
    fn never_leaves_the_project() {
        let setup = setup(&[]);
        setup.folder.write("secret.txt", "secret");
        setup.copy(&["../secret.txt", &setup.folder.at("secret.txt")]);
        assert!(setup.copied().is_empty());
        let mut names = setup.folder.names_in("");
        names.sort();
        assert_eq!(names, ["project", "secret.txt", "worktree"]);
    }

    #[test]
    fn walks_past_the_folders_no_copy_enters() {
        let setup = setup(&[
            ".env",
            ".git/.env",
            ".kangentic/worktrees/other/.env",
            ".kangentic/removed-worktrees/gone/.env",
            "node_modules/some-package/.env",
            "tools/Node_Modules/some-package/.env",
            "packages/app/index.js",
            "packages/app/node_modules/dep/index.js",
        ]);
        setup.copy(&["**/.env", "**/*"]);
        assert_eq!(setup.copied()[0], ".env");
        let expected = [
            ".env",
            "packages",
            "packages/app",
            "packages/app/index.js",
            "tools",
        ];
        assert_eq!(setup.copied(), expected);
    }

    #[test]
    fn skips_the_claude_folder_of_the_project_only() {
        let setup = setup(&[
            ".claude/settings.local.json",
            "settings.json",
            "packages/app/.claude/keep.json",
        ]);
        setup.copy(&[
            ".claude",
            ".claude/settings.local.json",
            "**/*.json",
            ".claude/*.json",
            "packages",
        ]);
        assert!(!setup.folder.exists("worktree/.claude"));
        assert!(setup.folder.exists("worktree/settings.json"));
        assert!(
            setup
                .folder
                .exists("worktree/packages/app/.claude/keep.json")
        );
    }

    #[test]
    fn copies_nothing_a_linked_folder_has() {
        let mut setup = setup(&[
            "data/models/big.bin",
            "data/other.txt",
            "node_modules/dep/index.js",
        ]);
        setup.linked = vec!["data/models".to_owned(), "node_modules".to_owned()];
        setup.copy(&["data", "data/models/big.bin", "node_modules/dep/index.js"]);
        assert_eq!(setup.copied(), ["data", "data/other.txt"]);
    }

    #[test]
    fn never_writes_through_a_link_of_the_worktree() {
        let setup = setup(&["shared/file.txt", "shared/new.txt", "shared/deep/new.txt"]);
        setup.folder.write("main/file.txt", "the main checkout");
        make_link(&setup.folder, "main", "worktree/shared", LinkKind::Junction);
        assert_eq!(setup.copy(&["shared"]).copied, 0);
        assert_eq!(setup.contents_of("main/file.txt"), "the main checkout");
        assert_eq!(setup.folder.names_in("main"), ["file.txt"]);
    }

    #[test]
    fn never_follows_a_link_of_the_project() {
        let setup = setup(&["config/a.json"]);
        setup.folder.write("outside/private/secret.txt", "private");
        setup.folder.write("outside/data.json", "{}");
        make_link(
            &setup.folder,
            "outside",
            "project/config/escape",
            LinkKind::Junction,
        );
        make_link(
            &setup.folder,
            "outside",
            "project/shared",
            LinkKind::Junction,
        );
        let result = setup.copy(&[
            "config",
            "**/secret.txt",
            "config/escape/private",
            "shared",
            "shared/*.json",
        ]);
        assert_eq!((result.copied, result.skipped_links), (1, 1));
        assert_eq!(setup.copied(), ["config", "config/a.json"]);
        // A file it names itself is copied, wherever the way to it leads.
        setup.copy(&["shared/data.json"]);
        assert_eq!(setup.contents_of("worktree/shared/data.json"), "{}");
    }

    #[test]
    fn makes_a_link_again_that_stays_in_the_copied_folder() {
        let setup = setup(&[
            "tool/lib/cli.js",
            "tool/..data/value.txt",
            "tool/bin/other.js",
        ]);
        let up = ["..", "lib", "cli.js"].join(Platform::current().separator());
        if !setup.link(&up, "project/tool/bin/cli", LinkKind::File)
            || !setup.link("..data", "project/tool/current", LinkKind::Directory)
            || !setup.link("gone", "project/tool/dangling", LinkKind::File)
        {
            return;
        }
        let disk: &dyn WorktreeDisk = &setup.disk;
        setup.disk.fail_always("symlink", "cli", "EPERM");
        let refused = setup.copy(&["tool"]);
        assert_eq!((refused.copied, refused.skipped_links), (3, 1));
        assert!(!setup.folder.exists("worktree/tool/bin/cli"));
        setup.disk.heal();
        let result = setup.copy(&["tool"]);
        assert_eq!((result.unchanged, result.skipped_links), (3, 0));
        let read = |link: &str| disk.readlink(&setup.folder.at(link)).unwrap();
        assert_eq!(read("worktree/tool/bin/cli"), up);
        assert_eq!(read("worktree/tool/current"), "..data");
        assert_eq!(read("worktree/tool/dangling"), "gone");
        assert_eq!(
            setup.contents_of("worktree/tool/current/value.txt"),
            "contents"
        );
        // From a folder further in, the same link leads out of what is copied.
        let inner = Setup {
            folder: TempFolder::new(),
            ..setup
        };
        inner.folder.write("project/tool/lib/cli.js", "contents");
        inner.folder.make_folder("project/tool/bin");
        inner.folder.make_folder("worktree");
        assert!(inner.link(&up, "project/tool/bin/cli", LinkKind::File));
        assert_eq!(inner.copy(&["tool/bin"]).skipped_links, 1);
    }

    #[test]
    fn copies_the_file_behind_a_link_an_entry_names() {
        let setup = setup(&[]);
        setup.folder.write("shared.env", "shared");
        if !setup.link(
            &setup.folder.at("shared.env"),
            "project/.env",
            LinkKind::File,
        ) {
            return;
        }
        setup.copy(&[".env"]);
        let copied = std::fs::symlink_metadata(setup.folder.at("worktree/.env")).unwrap();
        assert!(copied.is_file());
        assert_eq!(setup.contents_of("worktree/.env"), "shared");
    }

    #[test]
    fn takes_a_name_that_is_there_for_itself_and_else_for_a_glob() {
        let setup = setup(&["app/[id]/page.tsx", "app/i/page.tsx", "app/d/page.tsx"]);
        assert_eq!(setup.copy(&["app/[id]/page.tsx"]).copied, 1);
        assert!(setup.folder.exists("worktree/app/[id]/page.tsx"));
        assert_eq!(setup.copy(&["app/[ab]/page.tsx"]).copied, 0);
        assert_eq!(setup.copy(&["app/[ad]/page.tsx"]).copied, 1);
        assert!(!setup.folder.exists("worktree/app/i"));
    }

    #[test]
    fn copies_again_only_what_changed() {
        let setup = setup(&["config/a.json", "config/b.json"]);
        assert_eq!(setup.copy(&["config"]).copied, 2);
        let again = setup.copy(&["config"]);
        assert_eq!((again.copied, again.unchanged), (0, 2));
        assert_eq!(setup.disk.calls("copyfile").len(), 2);

        setup.folder.write("project/config/b.json", "three");
        setup.touch(
            "project/config/b.json",
            SystemTime::now() + Duration::from_mins(1),
        );
        let after = setup.copy(&["config"]);
        assert_eq!((after.copied, after.unchanged), (1, 1));
        assert_eq!(setup.contents_of("worktree/config/b.json"), "three");

        // The same size with another time.
        setup.folder.write("worktree/config/a.json", "CONTENTS");
        setup.touch("worktree/config/a.json", SystemTime::UNIX_EPOCH);
        assert_eq!(setup.copy(&["config"]).copied, 1);
        assert_eq!(setup.contents_of("worktree/config/a.json"), "contents");
    }

    #[test]
    fn replaces_a_read_only_copy_whose_source_changed() {
        let setup = setup(&["config.json"]);
        setup.folder.set_read_only("project/config.json");
        assert_eq!(setup.copy(&["config.json"]).copied, 1);
        let disk: &dyn WorktreeDisk = &setup.disk;
        assert!(
            disk.is_read_only(&setup.folder.at("worktree/config.json"))
                .unwrap()
        );
        assert_eq!(setup.copy(&["config.json"]).unchanged, 1);

        disk.unlink_path(&setup.folder.at("project/config.json"))
            .unwrap();
        setup.folder.write("project/config.json", "three");
        setup.touch(
            "project/config.json",
            SystemTime::now() + Duration::from_mins(1),
        );
        setup.folder.set_read_only("project/config.json");
        assert_eq!(setup.copy(&["config.json"]).copied, 1);
        assert_eq!(setup.contents_of("worktree/config.json"), "three");
        for name in ["project/config.json", "worktree/config.json"] {
            disk.chmod(&setup.folder.at(name), 0o666).unwrap();
        }
    }

    #[test]
    fn a_list_over_a_limit_copies_nothing() {
        let mut setup = setup(&[".env", "datasets/a.bin", "datasets/b.bin", "datasets/c.bin"]);
        let message = |setup: &Setup, entries: &[&str]| {
            let error = setup.try_copy(entries).unwrap_err();
            assert!(setup.copied().is_empty());
            assert!(matches!(error, WorktreeError::CopyLimit(_)));
            error.to_string()
        };
        setup.limits.files = 3;
        assert_eq!(
            message(&setup, &[".env", "datasets"]),
            "datasets has over 3 files"
        );
        setup.limits.files = COPY_LIMITS.files;
        setup.limits.bytes = 0;
        assert_eq!(message(&setup, &["datasets"]), "datasets is over 0 GiB");
        setup.limits.bytes = COPY_LIMITS.bytes;
        setup.limits.walked_entries = 3;
        assert_eq!(
            message(&setup, &["**/.nothing"]),
            "**/.nothing has over 3 entries to search"
        );
        setup.limits.files = 3;
        assert_eq!(setup.copy(&["datasets"]).copied, 3);
        assert_eq!(with_commas(COPY_LIMITS.files), "20,000");
        assert_eq!(with_commas(COPY_LIMITS.walked_entries), "200,000");
    }

    #[test]
    fn stops_when_it_is_called_off() {
        let setup = setup(&["config/a.json"]);
        let request = setup.request(&["config"]);
        let called_off = || Err(AbortError.into());
        let answer = copy_entries(
            &setup.disk,
            Platform::current(),
            &request,
            COPY_LIMITS,
            &called_off,
        );
        assert!(matches!(answer, Err(WorktreeError::Aborted(_))));
        assert!(setup.copied().is_empty());
    }

    #[test]
    fn fails_with_the_disk_once_nothing_runs() {
        let files: Vec<String> = (0..20)
            .map(|index| format!("config/{index}.json"))
            .collect();
        let files: Vec<&str> = files.iter().map(String::as_str).collect();
        let setup = setup(&files);
        let (running, began) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        for index in 0..20 {
            let running = Arc::clone(&running);
            let (began, name) = (Arc::clone(&began), format!("{index}.json"));
            let name = Platform::current().join(&["config", &name]);
            setup.disk.on("utime", &name, move || {
                began.fetch_add(1, Ordering::SeqCst);
                running.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(2));
                running.fetch_sub(1, Ordering::SeqCst);
            });
        }
        // The last one, so that others were on their way.
        let last = Platform::current().join(&["config", "9.json"]);
        setup.disk.fail_always("copyfile", &last, "EBUSY");
        let error = setup.try_copy(&["config"]).unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("EBUSY: resource busy or locked")
        );
        assert!(began.load(Ordering::SeqCst) > 0);
        assert_eq!(running.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn leaves_out_a_file_that_left_while_it_copied() {
        let setup = setup(&["config/a.json", "config/b.json"]);
        setup.disk.fail_always("copyfile", "a.json", "ENOENT");
        assert_eq!(setup.copy(&["config"]).copied, 1);
        assert_eq!(setup.copied(), ["config", "config/b.json"]);
    }

    #[test]
    fn a_source_that_goes_after_its_copy_leaves_the_copy() {
        let setup = setup(&["config/a.json"]);
        let source = setup.folder.at("project/config/a.json");
        let read_at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let file = std::fs::File::options().write(true).open(&source).unwrap();
        file.set_times(std::fs::FileTimes::new().set_accessed(read_at))
            .unwrap();
        drop(file);
        let name = Platform::current().join(&["config", "a.json"]);
        setup.disk.on("utime", &name, move || {
            std::fs::remove_file(source).unwrap()
        });
        assert_eq!(setup.copy(&["config"]).copied, 1);
        let copy = std::fs::metadata(setup.folder.at("worktree/config/a.json")).unwrap();
        assert_eq!(copy.accessed().unwrap(), read_at);
    }

    /// The original makes one folder at a time, so a worktree that went does not come back half made.
    #[test]
    fn makes_no_worktree_that_is_gone() {
        let setup = setup(&["config/a.json"]);
        std::fs::remove_dir(setup.folder.at("worktree")).unwrap();
        let error = setup.try_copy(&["config"]).unwrap_err().to_string();
        assert!(
            error.starts_with("ENOENT: no such file or directory, mkdir"),
            "{error}"
        );
        assert!(!setup.folder.exists("worktree"));
    }

    #[test]
    fn stops_between_two_files() {
        let files: Vec<String> = (0..60)
            .map(|index| format!("config/{index}.json"))
            .collect();
        let files: Vec<&str> = files.iter().map(String::as_str).collect();
        let setup = setup(&files);
        let is_called_off = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let call_off = Arc::clone(&is_called_off);
        setup.disk.on("copyfile", ".json", move || {
            call_off.store(true, Ordering::SeqCst)
        });
        let check = || {
            if is_called_off.load(Ordering::SeqCst) {
                Err(AbortError.into())
            } else {
                Ok(())
            }
        };
        let request = setup.request(&["config"]);
        let answer = copy_entries(
            &setup.disk,
            Platform::current(),
            &request,
            COPY_LIMITS,
            &check,
        );
        assert!(matches!(answer, Err(WorktreeError::Aborted(_))));
        let begun = setup.disk.calls("copyfile").len();
        assert!((1..60).contains(&begun), "{begun}");
    }

    #[test]
    fn leaves_out_an_absolute_link_though_it_stays_inside() {
        let setup = setup(&["tool/lib/cli.js"]);
        let target = setup.folder.at("project/tool/lib");
        if !setup.link(&target, "project/tool/current", LinkKind::Directory) {
            return;
        }
        let result = setup.copy(&["tool"]);
        assert_eq!((result.copied, result.skipped_links), (1, 1));
        assert!(!setup.folder.exists("worktree/tool/current"));
    }

    /// Windows does not follow one with a `/`, and Node writes the other.
    #[cfg(windows)]
    #[test]
    fn a_relative_link_leads_somewhere_on_windows() {
        let setup = setup(&["tool/lib/cli.js"]);
        if setup.link("lib/cli.js", "project/tool/cli", LinkKind::File) {
            let disk: &dyn WorktreeDisk = &setup.disk;
            let read = disk.readlink(&setup.folder.at("project/tool/cli")).unwrap();
            assert_eq!(read, r"lib\cli.js");
            assert_eq!(setup.contents_of("project/tool/cli"), "contents");
        }
    }

    /// Only what left or may not be read is left out. A disk that fails otherwise ends the copy.
    #[test]
    fn a_disk_that_fails_ends_the_copy() {
        let setup = setup(&["config/a.json", "config/b.json"]);
        let fails = |call: &'static str, name: &str, code: &'static str| {
            setup.disk.fail_always(call, name, code);
            let failed = setup.try_copy(&["config"]).unwrap_err().to_string();
            setup.disk.heal();
            assert!(failed.starts_with(code), "{call} {name}: {failed}");
        };
        fails("scandir", "config", "EBUSY");
        setup.copy(&["config"]);
        // The place it goes to, which cannot be looked at.
        let there = Platform::current().join(&["worktree", "config", "a.json"]);
        fails("lstat", &there, "EPERM");
        assert_eq!(setup.copy(&["config"]).unchanged, 2);
    }

    #[test]
    fn a_file_never_takes_the_place_of_a_folder() {
        let setup = setup(&["config/a.json"]);
        setup
            .folder
            .write("worktree/config/a.json/kept.txt", "kept");
        assert_eq!(setup.copy(&["config"]).copied, 0);
        assert_eq!(setup.contents_of("worktree/config/a.json/kept.txt"), "kept");
    }

    #[test]
    fn a_link_never_goes_through_a_link_of_the_worktree() {
        let setup = setup(&["shared/inner/file.txt"]);
        if !setup.link("file.txt", "project/shared/inner/link", LinkKind::File) {
            return;
        }
        setup.folder.make_folder("main");
        make_link(&setup.folder, "main", "worktree/shared", LinkKind::Junction);
        let result = setup.copy(&["shared"]);
        assert_eq!((result.copied, result.skipped_links), (0, 1));
        assert!(setup.folder.names_in("main").is_empty());
    }

    /// It is neither a file nor a folder, and reading it would wait for ever.
    #[cfg(unix)]
    #[test]
    fn what_is_no_file_is_left_out() {
        let setup = setup(&["config/a.json"]);
        let socket = setup.folder.at("project/config/agent.sock");
        let _listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
        assert_eq!(setup.copy(&["config"]).copied, 1);
        assert_eq!(setup.copied(), ["config", "config/a.json"]);
    }
}
