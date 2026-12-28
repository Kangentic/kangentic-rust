//! What the panel reads of git, and which file it opens when what it read is another list.
//!
//! A read that started keeps to what was drawn when it started. What the original kept in a ref is a cell here.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::try_join;
use kangentic_artifact_viewer::bridge::messages::git;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    ChangesFileGroup, GitBranchSummaryInput, GitBranchSummaryResult, GitCommitGraphCommit,
    GitDiffFileEntry, GitDiffFilesInput, GitDiffRange, GitDiffScope, GitDiffStatus,
    GitFileContentInput, GitTaskChangesResult, Number, PopOutChangesFileParams, PopOutTaskParams,
    Task,
};
use kangentic_ui_changes_list::changes_scope::{LiveChangesScope, scope_for_group};
use kangentic_ui_pop_out::app::DiffContentScope;
use kangentic_ui_stores_board::open::DiffContent;
use kangentic_ui_stores_board::screen::Life;
use kangentic_ui_stores_board::{Sessions, Shared};

use crate::app::ChangesApp;
use crate::diff_content::{
    DiffContentCache, HoldsDiffContent, changes_file_seed_from, empty_diff_content,
    fetch_diff_content, is_same_diff_content,
};
use crate::diff_viewer::{ChangeDirection, ChangeFocus};
use crate::open_file_window::open_changes_file_window;

pub(super) type Files = Shared<Vec<GitDiffFileEntry>>;

/// The changed files as they were read last.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Listed {
    /// In the Working view these are the Changes group, and `staged` has the Staged Changes. Every other view leaves
    /// that one empty.
    pub files: Files,
    pub staged: Files,
    pub insertions: Number,
    pub deletions: Number,
    /// Whether the list is an answer, and not the empty one from before the first.
    pub loaded: bool,
}

impl Listed {
    pub fn of(&self, group: ChangesFileGroup) -> &Files {
        match group {
            ChangesFileGroup::Staged => &self.staged,
            ChangesFileGroup::Changes => &self.files,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.staged.is_empty()
    }
}

pub(super) fn has_file(files: &[GitDiffFileEntry], path: &str) -> bool {
    files.iter().any(|file| file.path == path)
}

/// The text of a file, with the file it was read for. That one can be another than the selected file, until the read
/// of that has an answer.
#[derive(Clone, PartialEq)]
pub(super) struct ShownContent {
    pub content: Shared<DiffContent>,
    pub file_path: String,
}

#[derive(Clone)]
struct CachedContent {
    content: Shared<DiffContent>,
    generation: u32,
}

impl HoldsDiffContent for CachedContent {
    fn content(&self) -> &DiffContent {
        &self.content
    }
}

/// What a finished task changed.
#[derive(Clone, PartialEq)]
pub(super) struct Completed {
    pub changes: Shared<GitTaskChangesResult>,
    /// Its files, as the list takes them.
    pub files: Files,
}

impl Completed {
    pub fn new(changes: Shared<GitTaskChangesResult>) -> Self {
        let entry = |file: &kangentic_shared_types::GitTaskChangesFile| GitDiffFileEntry {
            path: file.path.clone(),
            status: file.status,
            insertions: file.insertions,
            deletions: file.deletions,
            old_path: file.old_path.clone(),
            binary: file.binary,
        };
        let files = Shared::new(changes.files.iter().map(entry).collect());
        Self { changes, files }
    }

    fn listed(&self, nothing: Files) -> Listed {
        let totals = self.changes.totals.as_ref();
        let sum = |of: fn(&GitDiffFileEntry) -> Number| self.files.iter().map(of).sum();
        Listed {
            files: self.files.clone(),
            staged: nothing,
            insertions: totals
                .map_or_else(|| sum(|file| file.insertions), |totals| totals.insertions),
            deletions: totals.map_or_else(|| sum(|file| file.deletions), |totals| totals.deletions),
            loaded: true,
        }
    }
}

/// What the panel was drawn with last.
#[derive(Clone)]
pub(super) struct Drawn {
    pub entity_id: String,
    pub worktree_path: Option<String>,
    pub project_path: String,
    pub base_branch: String,
    pub task: Option<Shared<Task>>,
    pub file_pop_out: Option<PopOutTaskParams>,
    pub completed: Option<Completed>,
    pub commit: Option<String>,
    /// A finished task has none, only commits.
    pub live_scope: Option<LiveChangesScope>,
    /// Whether the staged changes are a list of their own.
    pub shows_groups: bool,
    pub selected_file: Option<String>,
    pub selected_group: ChangesFileGroup,
    /// The list the open file is in, so that a jump to the next file stays in it.
    pub files: Files,
}

impl Drawn {
    /// What the open file is read against.
    pub fn file_scope(&self) -> Option<GitDiffScope> {
        self.live_scope
            .map(|scope| scope_for_group(scope, self.selected_group))
    }

    /// The whole change of a finished task, while none of its commits is selected.
    pub fn range(&self) -> Option<GitDiffRange> {
        let completed = self.completed.as_ref().filter(|_| self.commit.is_none())?;
        completed.changes.range.clone()
    }

    pub fn content_scope(&self) -> DiffContentScope {
        DiffContentScope {
            worktree_path: self.worktree_path.clone(),
            project_path: self.project_path.clone(),
            base_branch: self.base_branch.clone(),
            scope: self.file_scope(),
            commit_oid: self.commit.clone(),
            range: self.range(),
        }
    }

    /// Names what a file was read for, so that no commit and no scope shows what was read for another.
    fn cache_key(&self, file_path: &str) -> String {
        if let Some(commit) = &self.commit {
            return format!("commit:{commit}:{file_path}");
        }
        match self.range() {
            Some(range) if !range.base.is_empty() && !range.head.is_empty() => {
                format!("range:{}..{}:{file_path}", range.base, range.head)
            }
            _ => {
                let scope = self.file_scope();
                format!(
                    "scope:{}:{file_path}",
                    scope.map_or("undefined", |scope| scope.as_str())
                )
            }
        }
    }

    fn files_input(&self, scope: Option<GitDiffScope>) -> GitDiffFilesInput {
        GitDiffFilesInput {
            worktree_path: self.worktree_path.clone(),
            project_path: self.project_path.clone(),
            base_branch: self.base_branch.clone(),
            scope: scope.map(Into::into),
            commit_oid: self.commit.clone(),
            range: None,
        }
    }

    fn summary_input(&self, refresh_remote: Option<bool>) -> GitBranchSummaryInput {
        GitBranchSummaryInput {
            worktree_path: self.worktree_path.clone(),
            project_path: self.project_path.clone(),
            base_branch: self.base_branch.clone(),
            refresh_remote,
        }
    }

    fn file(&self, path: &str) -> Option<&GitDiffFileEntry> {
        self.files.iter().find(|file| file.path == path)
    }
}

/// What decides which file is open once a list was read.
#[derive(Clone, PartialEq)]
pub(super) struct Restore {
    pub listed: Listed,
    pub selected_file: Option<String>,
    pub selected_group: ChangesFileGroup,
    pub shows_groups: bool,
    pub entity_id: String,
    pub asks_for_commit: bool,
}

pub(super) struct Reader {
    app: ChangesApp,
    sessions: Sessions,
    pub life: Life,
    drawn: RefCell<Drawn>,
    pub listed: Signal<Listed>,
    /// Why the first list could not be read. Its text is made where it is drawn.
    pub error: Signal<Option<CaughtError>>,
    pub content: Signal<Option<ShownContent>>,
    pub summary: Signal<Option<GitBranchSummaryResult>>,
    /// The commit that was picked here. One from the last time the app ran has none.
    pub picked_commit: Signal<Option<GitCommitGraphCommit>>,
    pub change_focus: Signal<Option<ChangeFocus>>,
    /// An old entry is shown at once, and read again. It is old when it is of another generation.
    cache: RefCell<DiffContentCache<CachedContent>>,
    generation: Cell<u32>,
    /// Whether a list was read at all. A failure after that keeps the list that shows.
    has_list: Cell<bool>,
    /// One read of the list at a time. Another one that was wanted meanwhile runs after it, once.
    is_reading: Cell<bool>,
    is_wanted_again: Cell<bool>,
    /// Goes up when a finished task's own files take the place of a commit's that are still read.
    list_generation: Cell<u32>,
    /// Whether a file was opened for the list that shows.
    is_restored: Cell<bool>,
    no_files: Files,
}

impl Reader {
    /// Call it in the component, as a hook.
    pub fn new(app: ChangesApp, sessions: Sessions, drawn: Drawn) -> Self {
        Self {
            app,
            sessions,
            life: Life::default(),
            drawn: RefCell::new(drawn),
            listed: Signal::new(Listed::default()),
            error: Signal::new(None),
            content: Signal::new(None),
            summary: Signal::new(None),
            picked_commit: Signal::new(None),
            change_focus: Signal::new(None),
            cache: RefCell::default(),
            generation: Cell::default(),
            has_list: Cell::default(),
            is_reading: Cell::default(),
            is_wanted_again: Cell::default(),
            list_generation: Cell::default(),
            is_restored: Cell::default(),
            no_files: Files::default(),
        }
    }

    pub fn draw(&self, drawn: Drawn) {
        self.drawn.replace(drawn);
    }

    fn drawn(&self) -> Drawn {
        self.drawn.borrow().clone()
    }

    /// Everything that was read of a file is old from now on.
    pub fn make_stale(&self) {
        self.generation.set(self.generation.get() + 1);
    }

    /// Another list is on its way, so a file is chosen again when it is there.
    pub fn start_over(&self) {
        self.is_restored.set(false);
        self.make_stale();
    }

    pub fn fetch_files(self: &Rc<Self>) {
        let (mut listed, mut error) = (self.listed, self.error);
        let drawn = self.drawn();
        if let Some(completed) = drawn.completed.as_ref().filter(|_| drawn.commit.is_none()) {
            self.list_generation.set(self.list_generation.get() + 1);
            listed.set(completed.listed(self.no_files.clone()));
            error.set(None);
            self.has_list.set(true);
            return;
        }
        if self.is_reading.replace(true) {
            self.is_wanted_again.set(true);
            return;
        }
        let generation = self.list_generation.get();
        if !self.has_list.get() && error.peek().is_some() {
            error.set(None);
        }
        // Both groups are read as one, so a file that is staged between the two is never in neither.
        let ask = |scope| {
            self.app.ask(git::DiffFiles {
                input: drawn.files_input(scope),
            })
        };
        let files = ask(drawn.live_scope.map(Into::into));
        let staged = drawn.shows_groups.then(|| ask(Some(GitDiffScope::Staged)));
        let this = Rc::clone(self);
        drop(self.app.start(async move {
            let staged = async move {
                match staged {
                    Some(staged) => staged.await.map(Some),
                    None => Ok(None),
                }
            };
            let read = try_join(files, staged).await;
            if this.life.is_over() {
                return;
            }
            let is_current = generation == this.list_generation.get();
            match read {
                Ok((files, staged)) if is_current => {
                    let of_staged =
                        |of: fn(&kangentic_shared_types::GitDiffFilesResult) -> Number| {
                            staged.as_ref().map_or_else(Number::default, of)
                        };
                    listed.set(Listed {
                        insertions: files.total_insertions
                            + of_staged(|staged| staged.total_insertions),
                        deletions: files.total_deletions
                            + of_staged(|staged| staged.total_deletions),
                        files: Shared::new(files.files),
                        staged: staged.map_or_else(
                            || this.no_files.clone(),
                            |staged| Shared::new(staged.files),
                        ),
                        loaded: true,
                    });
                    this.has_list.set(true);
                }
                Err(caught) if is_current && !this.has_list.get() => error.set(Some(caught)),
                _ => {}
            }
            this.is_reading.set(false);
            if this.is_wanted_again.take() {
                this.fetch_files();
            }
        }));
    }

    /// Whether this file, read against this, is still the open one.
    fn is_open(&self, file_path: &str, scope: Option<GitDiffScope>) -> bool {
        if self.life.is_over() {
            return false;
        }
        // What was chosen since the last drawing counts too.
        let mut now = self.drawn();
        let state = self.sessions.get();
        if now.shows_groups {
            let group = state.changes_selected_group.get(&now.entity_id).copied();
            now.selected_group = group.unwrap_or(ChangesFileGroup::Changes);
        }
        state
            .changes_selected_file
            .get(&now.entity_id)
            .is_some_and(|selected| selected == file_path)
            && now.file_scope() == scope
    }

    pub fn fetch_content(self: &Rc<Self>, file_path: &str) {
        let mut shown = self.content;
        let drawn = self.drawn();
        let key = drawn.cache_key(file_path);
        let entry = drawn.file(file_path).cloned();
        let cached = self.cache.borrow_mut().get(&key).cloned();
        let generation = self.generation.get();
        if let Some(cached) = &cached {
            shown.set(Some(ShownContent {
                content: cached.content.clone(),
                file_path: file_path.to_owned(),
            }));
            if cached.generation == generation {
                return;
            }
        } else if entry.is_none() {
            return;
        }
        let scope = drawn.content_scope();
        let asked_scope = scope.scope;
        let is_binary = entry.as_ref().is_some_and(|entry| entry.binary);
        let input = GitFileContentInput {
            worktree_path: scope.worktree_path,
            project_path: scope.project_path,
            base_branch: scope.base_branch,
            file_path: file_path.to_owned(),
            // A file that left the list is read once more as a changed one.
            status: entry
                .as_ref()
                .map_or(GitDiffStatus::M, |entry| entry.status),
            old_path: entry.and_then(|entry| entry.old_path),
            scope: scope.scope.map(Into::into),
            commit_oid: scope.commit_oid,
            range: scope.range,
        };
        let (this, file_path) = (Rc::clone(self), file_path.to_owned());
        drop(self.app.start(async move {
            let before = cached.map(|cached| cached.content);
            let read =
                fetch_diff_content(&this.app.reads(), input, is_binary, before.as_deref()).await;
            let content = match read {
                Ok(content) => Shared::new(content),
                // What shows of the file stays.
                Err(_) if before.is_some() => return,
                Err(_) => {
                    if this.is_open(&file_path, asked_scope) {
                        shown.set(Some(ShownContent {
                            content: Shared::new(empty_diff_content()),
                            file_path,
                        }));
                    }
                    return;
                }
            };
            let entry = CachedContent {
                content: content.clone(),
                generation: if before.is_some() {
                    generation
                } else {
                    this.generation.get()
                },
            };
            this.cache.borrow_mut().set(key, entry);
            let is_same = before.is_some_and(|before| is_same_diff_content(&content, &before));
            if !is_same && this.is_open(&file_path, asked_scope) {
                shown.set(Some(ShownContent { content, file_path }));
            }
        }));
    }

    /// Reads the open file again, when there is one.
    pub fn fetch_open_content(self: &Rc<Self>) {
        let selected = self.drawn.borrow().selected_file.clone();
        if let Some(selected) = selected {
            self.fetch_content(&selected);
        }
    }

    /// Reads what the branch is, from what this computer knows. An answer for a checkout that is not shown any more
    /// is shown too, as in the original.
    pub fn fetch_summary(&self) {
        let drawn = self.drawn();
        if drawn.completed.is_some() {
            return;
        }
        self.show_summary(&drawn, None, self.life.clone());
    }

    /// The same, after a look at the remotes. The answer counts until `life` is over.
    pub fn refresh_summary(&self, life: Life) {
        self.show_summary(&self.drawn(), Some(true), life);
    }

    fn show_summary(&self, drawn: &Drawn, refresh_remote: Option<bool>, life: Life) {
        let mut summary = self.summary;
        let asked = self.app.ask(git::BranchSummary {
            input: drawn.summary_input(refresh_remote),
        });
        drop(self.app.start(async move {
            // After a failure the summary from before stays.
            if let Ok(read) = asked.await
                && !life.is_over()
            {
                summary.set(Some(read));
            }
        }));
    }

    /// Something changed in the folder.
    pub fn hear_change(self: &Rc<Self>) {
        self.make_stale();
        self.fetch_summary();
        // What a commit changed stays the same.
        if self.drawn.borrow().commit.is_none() {
            self.fetch_files();
            self.fetch_open_content();
        }
    }

    /// Files were staged, unstaged or discarded here.
    pub fn hear_staging(self: &Rc<Self>) {
        self.make_stale();
        self.fetch_files();
        self.fetch_open_content();
    }

    /// Opens a file, or none. Without a group it stays in the one of the open file.
    fn select(&self, file_path: Option<&str>, group: Option<ChangesFileGroup>) {
        let (entity_id, drawn_group) = {
            let drawn = self.drawn.borrow();
            (drawn.entity_id.clone(), drawn.selected_group)
        };
        let group = group.unwrap_or(drawn_group);
        self.sessions
            .set_changes_selected_file(&entity_id, file_path, Some(group));
    }

    /// Opens the file that was open the last time, or the first one, once there is a list.
    pub fn restore(self: &Rc<Self>, with: &Restore) {
        let Listed {
            files,
            staged,
            loaded,
            ..
        } = &with.listed;
        let loaded = *loaded;
        let selected = with.selected_file.as_deref();
        let own_files = with.listed.of(with.selected_group);
        let other_group = match with.selected_group {
            ChangesFileGroup::Staged => ChangesFileGroup::Changes,
            ChangesFileGroup::Changes => ChangesFileGroup::Staged,
        };
        let is_listed = selected.is_some_and(|selected| has_file(own_files, selected));
        let is_in_other = with.shows_groups
            && selected.is_some_and(|selected| has_file(with.listed.of(other_group), selected));
        // It was staged or taken out again, so the panel follows it. The other group reads it again.
        if loaded && !is_listed && is_in_other {
            self.select(selected, Some(other_group));
            return;
        }
        let is_gone = with.shows_groups && loaded && selected.is_some() && !is_listed;
        if is_gone || (with.listed.is_empty() && loaded) {
            self.is_restored.set(false);
        }
        if self.is_restored.get() || !self.has_list.get() || with.asks_for_commit {
            return;
        }
        if let Some(selected) = selected.filter(|_| is_listed) {
            self.is_restored.set(true);
            self.fetch_content(selected);
            return;
        }
        // The staged ones stand above the others.
        let first = match staged.first().filter(|_| with.shows_groups) {
            Some(first) => Some((first, ChangesFileGroup::Staged)),
            None => files
                .first()
                .map(|first| (first, ChangesFileGroup::Changes)),
        };
        if let Some((first, group)) = first {
            self.is_restored.set(true);
            self.select(Some(&first.path), Some(group));
            // With another group it is read once that is drawn.
            if group == with.selected_group {
                self.fetch_content(&first.path);
            }
            return;
        }
        // Not marked as restored: a file that comes later still opens by itself.
        if selected.is_some() && loaded {
            self.select(None, None);
        }
    }

    pub fn select_commit(&self, commit: GitCommitGraphCommit) {
        let entity_id = self.drawn.borrow().entity_id.clone();
        let hash = commit.hash.clone();
        let mut picked = self.picked_commit;
        picked.set(Some(commit));
        self.sessions
            .set_changes_selected_commit(&entity_id, Some(&hash));
    }

    pub fn clear_commit(&self) {
        let entity_id = self.drawn.borrow().entity_id.clone();
        self.sessions.set_changes_selected_commit(&entity_id, None);
    }

    /// Goes to a file as it was in one commit of its own history.
    pub fn select_history_commit(&self, file_path: &str, commit: GitCommitGraphCommit) {
        self.select_commit(commit);
        self.select(Some(file_path), None);
    }

    /// Opens a file that was clicked, or that a link leads to.
    pub fn open_file(self: &Rc<Self>, file_path: &str, group: Option<ChangesFileGroup>) {
        let drawn = self.drawn();
        // With no diff of the whole change, a file opens in the newest commit that touched it.
        if let Some(completed) = &drawn.completed
            && completed.changes.range.is_none()
            && drawn.commit.is_none()
        {
            let changes = &completed.changes;
            let file = changes.files.iter().find(|file| file.path == file_path);
            let newest = file.and_then(|file| file.newest_commit_sha.as_ref());
            let commit = newest
                .and_then(|newest| changes.commits.iter().find(|commit| commit.hash == *newest));
            if let Some(commit) = commit {
                self.select(Some(file_path), None);
                self.select_commit(commit.clone());
            }
            return;
        }
        let group = group.unwrap_or(drawn.selected_group);
        self.select(Some(file_path), Some(group));
        // With another group it is read once that is drawn.
        if group == drawn.selected_group {
            self.fetch_content(file_path);
        }
    }

    /// Goes on into the file beside the open one, past its last or its first change.
    pub fn cross_file(self: &Rc<Self>, direction: ChangeDirection) {
        let drawn = self.drawn();
        let Some(current) = drawn.selected_file else {
            return;
        };
        let Some(index) = drawn.files.iter().position(|file| file.path == current) else {
            return;
        };
        let mut focus = self.change_focus;
        match direction {
            ChangeDirection::Next => {
                let Some(next) = drawn.files.get(index + 1) else {
                    return;
                };
                self.sessions
                    .mark_changes_file_viewed(&drawn.entity_id, &current);
                focus.set(Some(ChangeFocus::First));
                self.open_file(&next.path, None);
            }
            ChangeDirection::Previous => {
                let Some(previous) = index
                    .checked_sub(1)
                    .and_then(|index| drawn.files.get(index))
                else {
                    return;
                };
                focus.set(Some(ChangeFocus::Last));
                self.open_file(&previous.path, None);
            }
        }
    }

    /// Goes to the next or the previous file, whatever changed in this one.
    pub fn navigate_file(self: &Rc<Self>, direction: ChangeDirection) {
        let drawn = self.drawn();
        let Some(last) = drawn.files.len().checked_sub(1) else {
            return;
        };
        let current = drawn.selected_file.as_deref();
        let index =
            current.and_then(|current| drawn.files.iter().position(|file| file.path == current));
        let target = match (direction, index) {
            (ChangeDirection::Next, None) => 0,
            (ChangeDirection::Next, Some(index)) => (index + 1).min(last),
            (ChangeDirection::Previous, None) => last,
            (ChangeDirection::Previous, Some(index)) => index.saturating_sub(1),
        };
        let target = &drawn.files[target].path;
        if current != Some(target.as_str()) {
            self.open_file(target, None);
        }
    }

    /// Shows a file's diff in a window of its own. It gets the text, when the panel has it and it is not old.
    pub fn open_file_window(&self, file_path: &str) {
        let drawn = self.drawn();
        let (Some(params), Some(task)) = (&drawn.file_pop_out, &drawn.task) else {
            return;
        };
        let Some(entry) = drawn.file(file_path) else {
            return;
        };
        let cached = self
            .cache
            .borrow_mut()
            .get(&drawn.cache_key(file_path))
            .cloned();
        let seed = cached
            .filter(|cached| cached.generation == self.generation.get())
            .and_then(|cached| changes_file_seed_from(file_path, &cached.content));
        let params = PopOutChangesFileParams {
            task_id: params.task_id.clone(),
            project_id: params.project_id.clone(),
            file_path: file_path.to_owned(),
            scope: drawn.file_scope().filter(|_| drawn.commit.is_none()),
            commit_oid: drawn.commit.clone(),
            range: drawn.range(),
            project_path: drawn.project_path.clone(),
            worktree_path: drawn.worktree_path.clone(),
            base_branch: drawn.base_branch.clone(),
            status: entry.status,
            old_path: entry.old_path.clone(),
            binary: entry.binary,
            task_display_id: task.display_id,
            task_title: task.title.clone(),
        };
        let app = self.app.clone();
        drop(self.app.start(async move {
            let window = Rc::clone(&app.window);
            let tell = move |toast| window.add_toast(toast);
            open_changes_file_window(&app.core, tell, params, seed.as_ref()).await;
        }));
    }
}
