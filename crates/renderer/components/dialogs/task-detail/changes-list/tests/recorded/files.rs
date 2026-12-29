//! The file list beside `fixtures/record/files.tsx`: its tree, its rows and its first drawing.

use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexSet;
use kangentic_artifact_viewer::bridge::messages::git::FileHistory;
use kangentic_shared_types::{
    AppConfig, AppConfigDiffFileSort, ChangesFileGroup, GitBranchSummaryResult, GitDiffFileEntry,
    GitDiffStatus, GitFileHistoryResult, GitResolveRefResultOkKind, Number,
};
use kangentic_ui_changes_list::changes_scope::{LiveChangesScope, to_live_scope};
use kangentic_ui_changes_list::file_tree_panel::menus::{
    FileContextMenu, FileHistoryPopover, MenuPlace, reveal_label,
};
use kangentic_ui_changes_list::file_tree_panel::rows::{
    DirectoryRowView, FileRowView, GroupRowView, SectionRowView,
};
use kangentic_ui_changes_list::file_tree_panel::tree::{
    Chosen, Expansion, ExpansionCommand, FileEntry, FlatDirectoryRow, FlatFileRow, FlatGroupRow,
    FlatRow, FlatSectionRow, PickAnchor, RowPress, all_directory_keys, build_directory_tree,
    compare_files, flat_rows, flatten_tree, pick, section_trees, sections_of, sort_directory_tree,
};
use kangentic_ui_changes_list::{FileTreePanel, FileTreeStaging, PickedFiles};
use kangentic_ui_stores::Shared;
use kangentic_ui_task_detail::app::{TaskDetailApp, use_task_detail_app_provider};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::shared::{FakeApp, Queue};
use crate::{Drawn, DrawnProps, cases, drawn, settle};

fn entries(files: Vec<GitDiffFileEntry>) -> Vec<FileEntry> {
    files.into_iter().map(FileEntry::new).collect()
}

fn read<T: serde::de::DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap()
}

#[test]
fn builds_the_tree_and_its_rows() {
    for case in cases("directory-tree") {
        let mut tree = build_directory_tree(&entries(case.argument(0)));
        sort_directory_tree(&mut tree, case.argument(1));
        case.assert_returns(&tree);
    }
    for case in cases("file-order") {
        let mut files: Vec<GitDiffFileEntry> = case.argument(0);
        let sort: AppConfigDiffFileSort = case.argument(1);
        files.sort_by(|left, right| compare_files(left, right, sort));
        let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
        case.assert_returns(&paths);
    }
    for case in cases("flat-tree") {
        let mut tree = build_directory_tree(&entries(case.argument(0)));
        sort_directory_tree(&mut tree, AppConfigDiffFileSort::Name);
        let expanded: HashSet<String> = case.argument(1);
        let mut rows = Vec::new();
        flatten_tree(&tree, 0, &expanded, &mut rows, case.argument(2));
        case.assert_returns(&rows);
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedStaging {
    busy: bool,
    disabled_reason: Option<String>,
}

/// Called while a component draws, because a callback belongs to one.
fn staging(given: Option<RecordedStaging>) -> Option<FileTreeStaging> {
    given.map(
        |RecordedStaging {
             busy,
             disabled_reason,
         }| FileTreeStaging {
            busy,
            disabled_reason,
            stage: Callback::new(|_| {}),
            request_discard: Callback::new(|_| {}),
        },
    )
}

fn directory_row(row: &Value) -> FlatDirectoryRow {
    FlatDirectoryRow {
        key: read(&row["key"]),
        name: read(&row["name"]),
        full_path: read(&row["fullPath"]),
        expansion_key: read(&row["expansionKey"]),
        depth: read(&row["depth"]),
        has_children: read(&row["hasChildren"]),
    }
}

#[test]
fn draws_each_kind_of_row() {
    for case in cases("group-row") {
        let (status, count, first): (GitDiffStatus, usize, bool) =
            (case.argument(0), case.argument(1), case.argument(2));
        case.assert_returns(&drawn(move || {
            let row = FlatGroupRow {
                key: "group".to_owned(),
                status,
                count,
            };
            rsx! {
                GroupRowView { row, first }
            }
        }));
    }
    for case in cases("section-row") {
        let (group, first): (ChangesFileGroup, bool) = (case.argument(0), case.argument(1));
        let given: Option<RecordedStaging> = case.argument(2);
        case.assert_returns(&drawn(move || {
            let row = FlatSectionRow {
                key: "section".to_owned(),
                group,
                count: 3,
            };
            rsx! {
                SectionRowView { row, first, staging: staging(given.clone()) }
            }
        }));
    }
    for case in cases("directory-row") {
        let (row, expanded): (Value, bool) = (case.argument(0), case.argument(1));
        case.assert_returns(&drawn(move || {
            rsx! {
                DirectoryRowView { row: directory_row(&row), expanded, on_toggle: |_| {} }
            }
        }));
    }
    for case in cases("file-row") {
        let row: Value = case.argument(0);
        let row = FlatFileRow {
            key: read(&row["key"]),
            file: read(&row["file"]),
            depth: read(&row["depth"]),
            group: read(&row["group"]),
        };
        let [is_selected, is_picked, viewed, flat] =
            [1, 2, 3, 4].map(|index| case.argument::<bool>(index));
        case.assert_returns(&drawn(move || {
            rsx! {
                FileRowView {
                    row: row.clone(),
                    is_selected,
                    is_picked,
                    viewed,
                    flat,
                    on_row_click: |_| {},
                    on_toggle_viewed: |_| {},
                    on_context_menu: |_| {},
                }
            }
        }));
    }
}

/// An app with these settings.
fn app_with(settings: &Value) -> TaskDetailApp {
    let fake = FakeApp::new(Rc::new(Queue::default()));
    fake.app.configs.store().set(|state| {
        let mut config = serde_json::to_value(&*state.config).unwrap();
        for (name, value) in settings.as_object().into_iter().flatten() {
            config[name] = value.clone();
        }
        state.config = Shared::new(read::<AppConfig>(&config));
    });
    fake.app
}

/// [`drawn`] in a window that has the app.
fn drawn_with(settings: &Value, draw: impl Fn() -> Element + 'static) -> Vec<String> {
    let app = app_with(settings);
    drawn(move || {
        let app = app.clone();
        use_task_detail_app_provider(move || app);
        draw()
    })
}

#[derive(Clone, Deserialize)]
struct RecordedPick {
    group: ChangesFileGroup,
    paths: Vec<String>,
}

const fn yes() -> bool {
    true
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RecordedPanel {
    #[serde(default)]
    files: Vec<GitDiffFileEntry>,
    staged_files: Option<Vec<GitDiffFileEntry>>,
    selected_file: Option<String>,
    selected_group: Option<ChangesFileGroup>,
    picked_files: Option<RecordedPick>,
    staging: Option<RecordedStaging>,
    #[serde(default)]
    total_insertions: Number,
    #[serde(default)]
    total_deletions: Number,
    branch_summary: Option<GitBranchSummaryResult>,
    #[serde(default = "yes")]
    show_branch_header: bool,
    #[serde(default)]
    shows_project_folder: bool,
    #[serde(default)]
    selection: bool,
    #[serde(default)]
    viewed_files: IndexSet<String>,
    scope: Option<kangentic_shared_types::GitDiffScope>,
    #[serde(default)]
    asks_for_scope: bool,
    base_label: Option<String>,
    #[serde(default)]
    base_label_custom: bool,
    base_label_kind: Option<GitResolveRefResultOkKind>,
    #[serde(default = "yes")]
    loaded: bool,
}

fn panel(given: RecordedPanel) -> Element {
    let selection = given.selection.then(|| {
        rsx! {
            i { "selection" }
        }
    });
    let picked_files = given
        .picked_files
        .map(|RecordedPick { group, paths }| PickedFiles { group, paths });
    let on_scope_change = given
        .asks_for_scope
        .then(|| EventHandler::new(|_: LiveChangesScope| {}));
    rsx! {
        FileTreePanel {
            files: Shared::new(given.files),
            staged_files: given.staged_files.map(Shared::new),
            selected_file: given.selected_file,
            selected_group: given.selected_group.unwrap_or(ChangesFileGroup::Changes),
            on_select: |_| {},
            picked_files,
            on_pick_files: |_| {},
            staging: staging(given.staging),
            total_insertions: given.total_insertions,
            total_deletions: given.total_deletions,
            branch_summary: given.branch_summary,
            show_branch_header: given.show_branch_header,
            shows_project_folder: given.shows_project_folder,
            selection,
            viewed_files: Shared::new(given.viewed_files),
            on_toggle_viewed: |_| {},
            scope: given.scope.map(|scope| to_live_scope(Some(scope))),
            on_scope_change,
            base_label: given.base_label,
            base_label_custom: given.base_label_custom,
            base_label_kind: given.base_label_kind.unwrap_or(GitResolveRefResultOkKind::Branch),
            loaded: given.loaded,
        }
    }
}

#[test]
fn draws_the_panel() {
    for case in cases("file-tree-panel") {
        let given: RecordedPanel = case.argument(0);
        let settings = case.raw_argument(1).cloned().unwrap_or_default();
        case.assert_returns(&drawn_with(&settings, move || panel(given.clone())));
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedMenu {
    group: Option<ChangesFileGroup>,
    status: GitDiffStatus,
    staging: Option<RecordedStaging>,
    targets: usize,
    worktree_path: Option<String>,
    project_path: Option<String>,
    opens_window: bool,
    has_history: bool,
}

fn place(
    path: &str,
    status: GitDiffStatus,
    group: Option<ChangesFileGroup>,
    (x, y): (f64, f64),
) -> MenuPlace {
    let file =
        json!({ "path": path, "status": status, "insertions": 1, "deletions": 0, "binary": false });
    MenuPlace {
        file: read(&file),
        group,
        x,
        y,
    }
}

fn menu(given: RecordedMenu) -> Element {
    let nothing = |has: bool| has.then(|| EventHandler::new(|()| {}));
    rsx! {
        FileContextMenu {
            place: place("src/a.ts", given.status, given.group, (300.0, 200.0)),
            worktree_path: given.worktree_path,
            project_path: given.project_path,
            staging: staging(given.staging),
            stage_targets: (0..given.targets).map(|index| format!("{index}.ts")).collect::<Vec<_>>(),
            has_staged_edits: false,
            on_open_in_new_window: nothing(given.opens_window),
            on_view_history: nothing(given.has_history),
            on_close: |()| {},
        }
    }
}

#[test]
fn draws_the_menu_and_the_history_of_a_file() {
    let settings = json!({});
    for case in cases("file-context-menu") {
        let given: RecordedMenu = case.argument(0);
        case.assert_returns(&drawn_with(&settings, move || menu(given.clone())));
    }
    for case in cases("reveal-label") {
        case.assert_returns(&reveal_label(&case.argument::<String>(0)));
    }
    for case in cases("file-history-popover") {
        let path: String = case.argument(0);
        case.assert_returns(&drawn_with(&settings, move || {
            rsx! {
                FileHistoryPopover {
                    place: place(&path, GitDiffStatus::M, None, (-5.0, -7.0)),
                    project_path: "/mock/project",
                    on_select_commit: |_| {},
                    on_close: |()| {},
                }
            }
        }));
    }
}

/// Git was asked, and knows no commit of the file.
#[test]
fn a_file_with_no_commit_has_an_empty_history() {
    let work = Rc::new(Queue::default());
    let fake = FakeApp::new(work.clone());
    let none = GitFileHistoryResult {
        commits: Vec::new(),
    };
    fake.core.answer(move |_: FileHistory| Ok(none.clone()));
    let app = fake.app.clone();
    let draw = move || {
        let app = app.clone();
        use_task_detail_app_provider(move || app);
        rsx! {
            FileHistoryPopover {
                place: place("src/new.ts", GitDiffStatus::U, None, (10.0, 10.0)),
                project_path: "/mock/project",
                on_select_commit: |_| {},
                on_close: |()| {},
            }
        }
    };
    let props = DrawnProps {
        draw: Rc::new(draw),
    };
    let mut page = VirtualDom::new_with_props(Drawn, props);
    page.rebuild_in_place();
    assert!(dioxus_ssr::render(&page).contains("animate-spin"));
    settle(&mut page);
    work.run();
    settle(&mut page);
    assert_eq!(fake.core.asked().len(), 1);
    let shows = dioxus_ssr::render(&page);
    assert!(shows.contains("No history found"), "{shows}");
    assert!(!shows.contains("animate-spin"), "{shows}");
}

fn file(path: &str, status: GitDiffStatus) -> FileEntry {
    place(path, status, None, (0.0, 0.0)).file
}

/// What the rows say, from the top: `src/` for a folder, `# M 2` for a heading.
fn lines(rows: &[FlatRow]) -> Vec<String> {
    let line = |row: &FlatRow| match row {
        FlatRow::Directory(row) => format!("{}/", row.name),
        FlatRow::File(row) => row.file.path.clone(),
        FlatRow::Group(row) => format!("# {:?} {}", row.status, row.count),
        FlatRow::Section(row) => format!("# {:?} {}", row.group, row.count),
    };
    rows.iter().map(line).collect()
}

/// The cases of `tests/ui/changes-panel-file-list.spec.ts` and `changes-panel-scope.spec.ts` with more rows than a
/// recording can hold.
#[test]
fn heads_the_files_by_status_and_by_group() {
    let files = [
        file("src/modified.ts", GitDiffStatus::M),
        file("src/added.ts", GitDiffStatus::A),
        file("src/deleted.ts", GitDiffStatus::D),
        file("src/again.ts", GitDiffStatus::M),
    ];
    let status = AppConfigDiffFileSort::Status;
    let rows = |staged: Option<&[FileEntry]>, query: &str, is_flat| {
        let trees = section_trees(&sections_of(&files, staged, query), status);
        lines(&flat_rows(
            &trees,
            is_flat,
            status,
            &all_directory_keys(&trees),
        ))
    };
    let by_status = [
        "# A 1",
        "src/added.ts",
        "# M 2",
        "src/again.ts",
        "src/modified.ts",
        "# D 1",
        "src/deleted.ts",
    ];
    assert_eq!(rows(None, "", true), by_status);
    // With stages there are no headings by status, and a group with no file left has none of its own.
    let staged = [file("src/added.ts", GitDiffStatus::A)];
    assert_eq!(
        rows(Some(&staged), "ADDED", true),
        ["# Staged 1", "src/added.ts", "# Changes 1", "src/added.ts"]
    );
    assert_eq!(
        rows(Some(&staged), "deleted", false),
        ["# Changes 1", "src/", "src/deleted.ts"]
    );
    // The query is looked for in the whole path, so a part of a folder finds the file too.
    assert_eq!(rows(None, "SRC/add", true), ["# A 1", "src/added.ts"]);
}

#[test]
fn a_new_list_opens_every_folder_again() {
    let all = |keys: &[&str]| {
        Shared::new(
            keys.iter()
                .map(|key| (*key).to_owned())
                .collect::<HashSet<_>>(),
        )
    };
    let command = |expand, nonce| ExpansionCommand { expand, nonce };
    let first = all(&[":src", ":docs"]);
    let mut expansion = Expansion::new(&first, command(false, 3));
    assert_eq!(
        **expansion.expanded(),
        *first,
        "a command from before does not count"
    );

    expansion.toggle(":src");
    expansion.follow(&first, command(false, 3));
    assert_eq!(**expansion.expanded(), *all(&[":docs"]));
    let again = all(&[":src", ":docs"]);
    expansion.follow(&again, command(false, 3));
    assert_eq!(**expansion.expanded(), *again);

    expansion.follow(&again, command(false, 4));
    assert!(expansion.expanded().is_empty());
    expansion.follow(&again, command(true, 5));
    assert_eq!(**expansion.expanded(), *again);
}

#[test]
fn ctrl_picks_one_more_and_shift_picks_up_to_it() {
    let changes = ChangesFileGroup::Changes;
    let files = ["a.ts", "b.ts", "c.ts", "d.ts"].map(|path| file(path, GitDiffStatus::M));
    let trees = section_trees(
        &sections_of(&files, Some(&files), ""),
        AppConfigDiffFileSort::Name,
    );
    let rows = flat_rows(&trees, true, AppConfigDiffFileSort::Name, &HashSet::new());
    let press = |path: &str, toggle: bool| RowPress {
        row: FlatFileRow {
            key: String::new(),
            file: file(path, GitDiffStatus::M),
            depth: 0,
            group: Some(changes),
        },
        toggle,
        shift: !toggle,
    };
    let picked = |paths: &[&str]| PickedFiles {
        group: changes,
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
    };
    let chosen = |picked, group| Chosen {
        picked,
        file: Some("b.ts"),
        group,
    };
    let mut anchor = None;

    // The file that shows counts as picked, in its own group only.
    let next = pick(
        &press("d.ts", true),
        changes,
        &chosen(None, changes),
        &mut anchor,
        &rows,
    );
    assert_eq!(next, Some(picked(&["b.ts", "d.ts"])));
    let next = pick(
        &press("d.ts", true),
        changes,
        &chosen(None, ChangesFileGroup::Staged),
        &mut anchor,
        &rows,
    );
    assert_eq!(next, Some(picked(&["d.ts"])));

    // From the last file pressed, in either direction and in the order of the list.
    let next = pick(
        &press("b.ts", false),
        changes,
        &chosen(None, changes),
        &mut anchor,
        &rows,
    );
    assert_eq!(next, Some(picked(&["b.ts", "c.ts", "d.ts"])));
    anchor = Some(PickAnchor {
        group: ChangesFileGroup::Staged,
        path: "a.ts".to_owned(),
    });
    let next = pick(
        &press("c.ts", false),
        changes,
        &chosen(None, changes),
        &mut anchor,
        &rows,
    );
    assert_eq!(
        next,
        Some(picked(&["b.ts", "c.ts"])),
        "from the file that shows"
    );

    let only = picked(&["a.ts"]);
    let next = pick(
        &press("a.ts", true),
        changes,
        &chosen(Some(&only), changes),
        &mut anchor,
        &rows,
    );
    assert_eq!(next, None);
}
