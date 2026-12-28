use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::git::{
    DiffFiles, OnDiffChanged, SubscribeDiff, UnsubscribeDiff,
};
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    GitDiffFileEntry, GitDiffFilesInput, GitDiffRange, GitFileContentInput, Number, OrUnknown,
    PopOutChangesFileParams,
};
use serde_json::Value;

use super::changes_file_diff_pane::{ChangesFileDiffPane, DisplayedFileDiffContent};
use crate::app::{DiffContentScope, LinkedFiles, PopOutApp, use_pop_out_app};
use kangentic_ui_stores_board::open::DiffContent;
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use kangentic_ui_stores_board::{Ids, Shared, Subscription};

/// The file as the opener knew it.
fn build_seed_entry(params: &PopOutChangesFileParams) -> GitDiffFileEntry {
    GitDiffFileEntry {
        path: params.file_path.clone(),
        status: params.status,
        insertions: Number::from(0),
        deletions: Number::from(0),
        old_path: params.old_path.clone(),
        binary: params.binary,
    }
}

/// Whether a text is there and not empty.
pub(super) fn is_named(text: Option<&String>) -> bool {
    text.is_some_and(|text| !text.is_empty())
}

fn content_scope(params: &PopOutChangesFileParams) -> DiffContentScope {
    let is_whole = |range: &GitDiffRange| !range.base.is_empty() && !range.head.is_empty();
    DiffContentScope {
        worktree_path: params.worktree_path.clone(),
        project_path: params.project_path.clone(),
        base_branch: params.base_branch.clone(),
        scope: params.scope,
        commit_oid: params.commit_oid.clone(),
        range: params.range.clone().filter(is_whole),
    }
}

/// Which file, between which two states of the repository.
#[derive(Clone, PartialEq)]
struct FileOfDiff {
    scope: DiffContentScope,
    file_path: String,
}

/// Reads the file's diff, and shows what the last read found.
struct FileReader {
    app: PopOutApp,
    /// The window's. A read goes on after it, and shows nothing then.
    life: Life,
    of: RefCell<FileOfDiff>,
    generation: Cell<u32>,
    last_result: RefCell<Option<Shared<DiffContent>>>,
    has_answered: Cell<bool>,
    /// `None` when the file has no changes.
    entry: Signal<Option<GitDiffFileEntry>>,
    content: Signal<Option<DisplayedFileDiffContent>>,
    load_error: Signal<Option<String>>,
    listed_files: Signal<Vec<GitDiffFileEntry>>,
}

impl FileReader {
    fn show<Part: 'static>(&self, mut part: Signal<Part>, value: Part) {
        if !self.life.is_over() {
            part.set(value);
        }
    }

    /// `seed_entry` is the file as somebody already knew it, so that its content is read before the list of
    /// files is there.
    fn read(self: &Rc<Self>, seed_entry: Option<GitDiffFileEntry>) {
        let reader = Rc::clone(self);
        drop(self.app.start(async move {
            let generation = reader.generation.get() + 1;
            reader.generation.set(generation);
            let of = reader.of.borrow().clone();
            let Err(error) = reader.read_files(generation, &of, seed_entry).await else {
                return;
            };
            if generation != reader.generation.get() {
                return;
            }
            if !reader.has_answered.get() {
                reader.last_result.replace(None);
                reader.show(reader.content, None);
            }
            let text = reader.app.stores.describe_error(&error);
            reader.show(reader.load_error, Some(text));
        }));
    }

    async fn read_files(
        self: &Rc<Self>,
        generation: u32,
        of: &FileOfDiff,
        seed_entry: Option<GitDiffFileEntry>,
    ) -> Result<(), CaughtError> {
        let seed_content = seed_entry.clone().map(|entry| {
            let (reader, of) = (Rc::clone(self), of.clone());
            self.app
                .start(async move { reader.apply_content(generation, &of, &entry).await })
        });
        let scope = of.scope.clone();
        let files = self.app.ask(DiffFiles {
            input: GitDiffFilesInput {
                worktree_path: scope.worktree_path,
                project_path: scope.project_path,
                base_branch: scope.base_branch,
                scope: scope.scope.map(OrUnknown::Known),
                commit_oid: scope.commit_oid,
                range: scope.range,
            },
        });
        let files = files.await?.files;
        let seed_failed = match seed_content {
            Some(content) => content.await.is_err(),
            None => false,
        };
        if generation != self.generation.get() {
            return Ok(());
        }
        let matched = files.iter().find(|file| file.path == of.file_path).cloned();
        self.show(self.listed_files, files);
        self.show(self.entry, matched.clone());
        let Some(matched) = matched else {
            self.last_result.replace(None);
            self.has_answered.set(true);
            self.show(self.content, None);
            self.show(self.load_error, None);
            return Ok(());
        };
        let seed_matches = seed_entry
            .is_some_and(|seed| seed.status == matched.status && seed.old_path == matched.old_path);
        if !seed_matches || seed_failed {
            self.apply_content(generation, of, &matched).await?;
        }
        Ok(())
    }

    async fn apply_content(
        &self,
        generation: u32,
        of: &FileOfDiff,
        entry: &GitDiffFileEntry,
    ) -> Result<(), CaughtError> {
        let scope = of.scope.clone();
        let input = GitFileContentInput {
            worktree_path: scope.worktree_path,
            project_path: scope.project_path,
            base_branch: scope.base_branch,
            file_path: of.file_path.clone(),
            status: entry.status,
            old_path: entry.old_path.clone(),
            scope: scope.scope.map(OrUnknown::Known),
            commit_oid: scope.commit_oid,
            range: scope.range,
        };
        let known = self.last_result.borrow().clone();
        let result = self
            .app
            .screens
            .fetch_diff_content(input, entry.binary, known);
        let result = Shared::new(result.await?);
        if generation != self.generation.get() {
            return Ok(());
        }
        let shown = self.last_result.replace(Some(result.clone()));
        if !shown.is_some_and(|shown| self.app.screens.is_same_diff_content(&shown, &result)) {
            let file_path = of.file_path.clone();
            self.show(
                self.content,
                Some(DisplayedFileDiffContent { result, file_path }),
            );
        }
        self.has_answered.set(true);
        self.show(self.load_error, None);
        Ok(())
    }
}

#[component]
pub fn PopOutChangesFileRoot(
    params: PopOutChangesFileParams,
    /// What the opener showed of this file.
    seed: Option<Value>,
) -> Element {
    let app = use_pop_out_app();
    let of = FileOfDiff {
        scope: content_scope(&params),
        file_path: params.file_path.clone(),
    };
    let entry = use_signal(|| Some(build_seed_entry(&params)));
    let content = use_signal(|| {
        let result = app
            .screens
            .diff_content_from_seed(seed.as_ref()?, &params.file_path)?;
        Some(DisplayedFileDiffContent {
            result: Shared::new(result),
            file_path: params.file_path.clone(),
        })
    });
    let load_error = use_signal(|| None::<String>);
    let listed_files = use_signal(Vec::<GitDiffFileEntry>::new);
    let reader = use_hook(|| {
        Rc::new(FileReader {
            app: app.clone(),
            life: Life::default(),
            of: RefCell::new(of.clone()),
            generation: Cell::new(0),
            last_result: RefCell::new(
                content
                    .peek()
                    .as_ref()
                    .map(|content| content.result.clone()),
            ),
            has_answered: Cell::new(false),
            entry,
            content,
            load_error,
            listed_files,
        })
    });
    use_effect_on((), {
        let reader = Rc::clone(&reader);
        move |()| reader.life.clone().end_on_drop()
    });
    reader.of.replace(of.clone());
    let seed_entry = use_hook(|| Rc::new(Cell::new(Some(build_seed_entry(&params)))));
    // The original reads again for another half of a range too, which the scope does not hold.
    use_effect_on((of.clone(), params.range.clone()), {
        let reader = Rc::clone(&reader);
        move |_| reader.read(seed_entry.take())
    });
    use_diff_watch(&of.scope, &reader);
    let linked_files = use_linked_files(&params, listed_files);

    let Some(entry) = entry() else {
        return rsx! {
            div {
                class: "flex items-center justify-center h-full text-sm text-fg-disabled",
                "data-testid": "changes-file-popout-empty",
                {t!("No changes for this file")}
            }
        };
    };
    let content = content();
    if let Some(error) = load_error().filter(|error| !error.is_empty() && content.is_none()) {
        return rsx! {
            div { class: "flex items-center justify-center h-full text-sm text-red-400", "{error}" }
        };
    }
    let body = match content {
        None => app
            .screens
            .centered_spinner(None, Some("changes-file-popout-loading")),
        Some(content) => rsx! {
            ChangesFileDiffPane {
                file_path: of.file_path,
                entry,
                content,
                scroll_key: params.task_id,
                content_scope: of.scope,
                linked_files,
            }
        },
    };
    app.screens
        .panel_error_boundary("File diff", t!("Failed to load the File diff"), body)
}

/// Reads again when the folder changes. A span of history never does.
fn use_diff_watch(scope: &DiffContentScope, reader: &Rc<FileReader>) {
    let of = (
        scope.worktree_path.clone(),
        scope.project_path.clone(),
        scope.commit_oid.clone(),
        scope.range.is_some(),
    );
    let reader = Rc::clone(reader);
    use_effect_on(
        of,
        move |(worktree_path, project_path, commit_oid, is_range)| {
            let worktree_path = worktree_path.as_ref().unwrap_or(project_path).clone();
            if worktree_path.is_empty() || *is_range {
                return None;
            }
            let (app, of_one_commit) = (reader.app.clone(), is_named(commit_oid.as_ref()));
            drop(app.ask(SubscribeDiff {
                worktree_path: worktree_path.clone(),
            }));
            let life = Life::default();
            let window = app.clone();
            life.keep(Subscription::new(move || {
                drop(window.ask(UnsubscribeDiff { worktree_path }));
            }));
            app.hear(&life, move |_: OnDiffChanged| {
                if !of_one_commit {
                    reader.read(None);
                }
            });
            Some(life.end_on_drop())
        },
    );
}

/// The other files of the same change. A link to one opens it in a window like this one.
fn use_linked_files(
    params: &PopOutChangesFileParams,
    listed_files: Signal<Vec<GitDiffFileEntry>>,
) -> LinkedFiles {
    let app = use_pop_out_app();
    // As one text, so that another read with the same paths keeps the list.
    let paths = use_memo(move || {
        let files = listed_files.read();
        let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
        paths.join("\0")
    });
    // Kept from the original: it splits the text again, so with no file it lists the empty path.
    let listed = use_memo(move || -> Ids {
        Shared::new(paths.read().split('\0').map(str::to_owned).collect())
    });
    let params = params.clone();
    let open = use_callback(move |path: String| {
        let files = listed_files.peek();
        let Some(target) = files.iter().find(|file| file.path == path) else {
            return;
        };
        app.screens
            .open_changes_file_window(PopOutChangesFileParams {
                file_path: path,
                status: target.status,
                old_path: target.old_path.clone(),
                binary: target.binary,
                ..params.clone()
            });
    });
    LinkedFiles {
        listed: listed(),
        open,
    }
}
