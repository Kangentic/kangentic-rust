//! The changed files, as a tree or a list: `FileTreePanel.tsx`.

pub mod menus;
pub mod rows;
pub mod tree;

use dioxus::prelude::*;
use indexmap::IndexSet;
use kangentic_i18n::{Message, msg, t};
use kangentic_shared_types::{
    AppConfigDiffFileSort, ChangesFileGroup, ConfigPatch, GitBranchSummaryResult, GitDiffFileEntry,
    GitFileHistoryCommit, GitResolveRefResultOkKind, GitStageFilesInputPaths, Number,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{
    PopoverOptions, PreferRight, use_popover_position,
};
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    ARROW_DOWN_UP, ARROWS_FROM_AXIS_DASHED_HORIZONTAL, ARROWS_TO_AXIS_DASHED_HORIZONTAL, CHECK,
    GIT_BRANCH, LIST, LIST_TREE, SEARCH,
};
use kangentic_ui_stores::Shared;
use kangentic_ui_task_detail::app::{TaskDetailApp, use_task_detail_app};
use kangentic_ui_task_detail::git::use_staging_actions::DiscardRestoresTo;
use kangentic_ui_utils_text::look::tooltip::tip_label;

use crate::base_kind_icon::BaseKindIcon;
use crate::branch_context_parts::{AheadBehindCounts, ProjectFolderChip};
use crate::changes_scope::LiveChangesScope;
use menus::{FileContextMenu, FileHistoryPopover, MenuPlace};
use rows::{RowMenu, VirtualizedFileTree};
pub use tree::PickedFiles;
use tree::{
    Chosen, ExpansionCommand, FileEntry, FlatRow, PickAnchor, RowPress, all_paths, pick,
    sections_of, stage_targets,
};

/// What the rows can do with git's index.
#[derive(Clone, PartialEq)]
pub struct FileTreeStaging {
    pub busy: bool,
    pub disabled_reason: Option<String>,
    /// Stages these files, or takes them out when the second value is false.
    pub stage: Callback<(GitStageFilesInputPaths, bool)>,
    pub request_discard: Callback<(String, DiscardRestoresTo)>,
}

/// A press on a file. Without a group the list has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedPath {
    pub path: String,
    pub group: Option<ChangesFileGroup>,
}

/// A commit of a file's history, picked to be shown.
#[derive(Debug, Clone, PartialEq)]
pub struct SelectedHistoryCommit {
    pub path: String,
    pub commit: GitFileHistoryCommit,
}

const SCOPES: [LiveChangesScope; 2] = [LiveChangesScope::Working, LiveChangesScope::Branch];

const SORTS: [AppConfigDiffFileSort; 4] = [
    AppConfigDiffFileSort::Name,
    AppConfigDiffFileSort::Status,
    AppConfigDiffFileSort::Size,
    AppConfigDiffFileSort::Ext,
];

fn sort_label(sort: AppConfigDiffFileSort) -> Message {
    match sort {
        AppConfigDiffFileSort::Name => msg!("Name", context: "column header"),
        AppConfigDiffFileSort::Status => msg!("Status", context: "column header"),
        AppConfigDiffFileSort::Size => msg!("Size", context: "column header"),
        AppConfigDiffFileSort::Ext => msg!("Extension", context: "column header"),
    }
}

fn sort_tip(sort: AppConfigDiffFileSort) -> String {
    match sort {
        AppConfigDiffFileSort::Name => t!("Sort: by name"),
        AppConfigDiffFileSort::Status => t!("Sort: by status"),
        AppConfigDiffFileSort::Size => t!("Sort: by size"),
        AppConfigDiffFileSort::Ext => t!("Sort: by extension"),
    }
}

const fn true_false(is: bool) -> &'static str {
    if is { "true" } else { "false" }
}

fn save(app: &TaskDetailApp, key: &str, value: serde_json::Value) {
    let patch = ConfigPatch([(key.to_owned(), value)].into_iter().collect());
    drop(app.configs.update_config(patch));
}

#[component]
fn BranchHeader(
    branch_summary: Option<GitBranchSummaryResult>,
    base_label: Option<String>,
    base_label_custom: bool,
    base_label_kind: GitResolveRefResultOkKind,
    shows_project_folder: bool,
) -> Element {
    let Some(summary) = branch_summary else {
        return rsx! {};
    };
    let branch = summary.current_branch.clone();
    // Git's own words, which stay English.
    let shown_branch = branch.clone().unwrap_or_else(|| "Detached HEAD".to_owned());
    let base_label = base_label.filter(|label| !label.is_empty()).map(|base_label| {
        let label = if base_label_custom {
            t!("Based on {baseLabel}, not the project default", baseLabel = base_label.as_str())
        } else {
            t!("Based on {baseLabel}, the project default", baseLabel = base_label.as_str())
        };
        let class = if base_label_custom {
            "inline-flex shrink-0 items-center gap-0.5 rounded border px-1 py-px text-[11px] font-medium leading-none truncate border-accent/50 text-accent-fg"
        } else {
            "inline-flex shrink-0 items-center gap-0.5 rounded border px-1 py-px text-[11px] font-medium leading-none truncate border-edge-subtle text-fg-faint"
        };
        rsx! {
            Tooltip {
                label,
                draw: move |tip: Vec<Attribute>| rsx! {
                    span {
                        class,
                        "data-testid": "changes-base-label",
                        "data-base-kind": base_label_kind.as_str(),
                        ..tip,
                        BaseKindIcon { kind: base_label_kind }
                        {base_label.clone()}
                    }
                },
            }
        }
    });
    rsx! {
        div { class: "border-b border-edge flex-shrink-0",
            div { class: "flex items-center gap-1.5 px-3 py-2 text-xs",
                if shows_project_folder {
                    ProjectFolderChip {}
                }
                Icon { icon: GIT_BRANCH, size: 12.0, class: "text-fg-muted flex-shrink-0" }
                Tooltip {
                    label: branch.unwrap_or_default(),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span { class: "text-fg-secondary font-medium truncate", "data-testid": "changes-branch-name", ..tip,
                            {shown_branch.clone()}
                        }
                    },
                }
                {base_label}
                AheadBehindCounts {
                    summary,
                    class: "flex items-center gap-1.5 text-fg-muted flex-shrink-0",
                }
            }
        }
    }
}

/// The choice between the files that changed since the last commit and those of the whole branch.
fn scope_choice(scope: LiveChangesScope, on_change: EventHandler<LiveChangesScope>) -> Element {
    let options = SCOPES.into_iter().map(|option| {
        let is_active = scope == option;
        let (key, label, test_id) = match option {
            LiveChangesScope::Working => ("working", t!("Working", context: "git area"), "changes-scope-working"),
            LiveChangesScope::Branch => ("branch", t!("Branch", context: "git area"), "changes-scope-branch"),
        };
        let class = if is_active {
            "flex-1 whitespace-nowrap rounded px-0.5 py-1 text-[11px] transition-colors @[200px]/file-tree:px-2 @[200px]/file-tree:text-xs bg-accent-emphasis text-accent-on font-medium"
        } else {
            "flex-1 whitespace-nowrap rounded px-0.5 py-1 text-[11px] transition-colors @[200px]/file-tree:px-2 @[200px]/file-tree:text-xs text-fg-muted hover:text-fg hover:bg-surface-raised/60"
        };
        rsx! {
            button {
                key: "{key}",
                r#type: "button",
                role: "radio",
                "aria-checked": true_false(is_active),
                onclick: move |_| on_change.call(option),
                "data-testid": test_id,
                class,
                {label}
            }
        }
    });
    rsx! {
        div {
            role: "radiogroup",
            "aria-label": t!("Diff scope"),
            "data-testid": "changes-scope-select",
            class: "flex gap-0.5 rounded border border-edge-input bg-surface-hover p-0.5",
            {options}
        }
    }
}

/// The button beside the filter that opens the orders.
#[component]
fn SortMenu() -> Element {
    let app = use_task_detail_app();
    let sort = use_store(app.configs.store(), |state| {
        state.config.diff_file_sort.known()
    });
    let mut open = use_signal(|| false);
    let button = use_element_ref();
    let menu = use_element_ref();
    let options = PopoverOptions {
        prefer_right: PreferRight::No,
        ..PopoverOptions::FIXED
    };
    let placement = use_popover_position(&button, &menu, open(), options);
    page::use_document_capture(open(), "pointerdown", {
        let (button, menu) = (button.clone(), menu.clone());
        move |event| {
            let target = page::target_node(&event);
            if button.get().is_some()
                && !button.contains(target.as_ref())
                && !menu.contains(target.as_ref())
            {
                open.set(false);
            }
        }
    });
    page::use_escape(open(), move |event| {
        event.prevent_default();
        event.stop_immediate_propagation();
        open.set(false);
    });
    let is_open = open();
    // An order nobody knows shows as the one by name.
    let tip_text = sort_tip(sort.unwrap_or(AppConfigDiffFileSort::Name));
    let button_class = if is_open {
        "p-1 rounded transition-colors bg-surface-hover text-fg"
    } else {
        "p-1 rounded transition-colors text-fg-muted hover:text-fg hover:bg-surface-hover"
    };
    let options = SORTS.into_iter().map(|option| {
        let app = app.clone();
        let is_checked = sort == Some(option);
        rsx! {
            button {
                key: "{option.as_str()}",
                r#type: "button",
                role: "menuitemradio",
                "aria-checked": true_false(is_checked),
                onclick: move |_| {
                    save(&app, "diffFileSort", option.as_str().into());
                    open.set(false);
                },
                "data-testid": "changes-sort-option-{option.as_str()}",
                class: "flex w-full items-center gap-2 px-3 py-1.5 text-left text-xs text-fg-secondary hover:bg-surface-hover hover:text-fg transition-colors",
                span { class: "flex w-3.5 items-center justify-center",
                    if is_checked {
                        Icon { icon: CHECK, size: 12.0, class: "text-accent" }
                    }
                }
                {sort_label(option).show()}
            }
        }
    });
    rsx! {
        div { onmounted: move |event| button.keep(&event), class: "flex-shrink-0 -mr-1",
            Tooltip {
                label: tip_text.clone(),
                enabled: !is_open,
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| open.toggle(),
                        "aria-label": tip_text.clone(),
                        "aria-expanded": true_false(is_open),
                        "data-testid": "changes-sort",
                        class: button_class,
                        ..tip,
                        Icon { icon: ARROW_DOWN_UP, size: 14.0 }
                    }
                },
            }
            OverlayPopover {
                open: is_open,
                popover: menu,
                portal: true,
                transform_origin: placement.center_origin(),
                class: "fixed z-[2147483646] min-w-[160px] rounded-md border border-edge bg-surface-raised py-1 shadow-lg",
                role: "menu",
                "data-testid": "changes-sort-menu",
                {options}
            }
        }
    }
}

/// The counts of the list and its two switches.
#[component]
fn ListHeader(
    file_count: usize,
    viewed_count: usize,
    total_insertions: Number,
    total_deletions: Number,
    /// What "Collapse all" and "Expand all" did last.
    expansion: ExpansionCommand,
    on_toggle_all: EventHandler<()>,
) -> Element {
    let app = use_task_detail_app();
    let flat = use_store(app.configs.store(), |state| state.config.diff_flat_list);
    #[expect(clippy::cast_precision_loss, reason = "a count of files")]
    let share = viewed_count as f64 / file_count.max(1) as f64;
    let check_class = if viewed_count == 0 {
        "text-fg-disabled"
    } else if viewed_count == file_count {
        "text-green-400"
    } else {
        "text-accent"
    };
    let (view_label, view_detail) = if flat {
        (t!("Flat list"), t!("Switch to tree"))
    } else {
        (t!("Tree view"), t!("Switch to flat list"))
    };
    let all_label = if expansion.expand {
        t!("Collapse all")
    } else {
        t!("Expand all")
    };
    let only_tree = t!("Tree view only");
    rsx! {
        div {
            class: "relative flex items-center gap-2 overflow-hidden px-2 py-1.5 border-b border-edge text-xs text-fg-muted flex-shrink-0",
            "data-testid": "changes-list-header",
            span { class: "whitespace-nowrap",
                {t!("{fileCount, plural, one {# file} other {# files}}", fileCount = file_count)}
            }
            if total_insertions > 0.0 || total_deletions > 0.0 {
                span { class: "flex items-center gap-1 whitespace-nowrap tabular-nums",
                    if total_insertions > 0.0 {
                        span { class: "text-green-400",
                            "+"
                            "{total_insertions}"
                        }
                    }
                    if total_deletions > 0.0 {
                        span { class: "text-red-400",
                            "-"
                            "{total_deletions}"
                        }
                    }
                }
            }
            if viewed_count > 0 {
                span {
                    "aria-hidden": "true",
                    "data-testid": "changes-viewed-progress",
                    class: "absolute left-0 bottom-0 h-[2px] w-full origin-left bg-accent/60 transition-transform duration-300 motion-reduce:transition-none [.no-motion_&]:transition-none",
                    style: "transform:scaleX({share})",
                }
            }
            div { class: "ml-auto flex items-center gap-1.5",
                if file_count > 0 {
                    Tooltip {
                        label: t!(
                            "{viewedCount} of {fileCount, plural, one {# file viewed} other {# files viewed}}",
                            viewedCount = viewed_count,
                            fileCount = file_count
                        ),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            span {
                                class: "flex items-center gap-1 whitespace-nowrap text-fg-faint tabular-nums",
                                "data-testid": "changes-viewed-count",
                                ..tip,
                                Icon { icon: CHECK, size: 11.0, class: check_class }
                                "{viewed_count}"
                                "/"
                                "{file_count}"
                            }
                        },
                    }
                }
                div { class: "flex items-center gap-0.5",
                    Tooltip {
                        label: view_label.clone(),
                        detail: view_detail,
                        draw: move |tip: Vec<Attribute>| {
                            let app = app.clone();
                            rsx! {
                                button {
                                    r#type: "button",
                                    onclick: move |_| save(&app, "diffFlatList", (!flat).into()),
                                    "aria-label": view_label.clone(),
                                    "data-testid": "changes-tree-flat",
                                    "data-flat": true_false(flat),
                                    class: "flex-shrink-0 p-1 rounded text-fg-muted hover:text-fg hover:bg-surface-hover transition-colors",
                                    ..tip,
                                    Icon { icon: if flat { LIST } else { LIST_TREE }, size: 14.0 }
                                }
                            }
                        },
                    }
                    Tooltip {
                        label: tip_label(flat, Some(&only_tree), Some(&all_label)),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            button {
                                r#type: "button",
                                onclick: move |_| on_toggle_all.call(()),
                                disabled: flat,
                                "aria-label": all_label.clone(),
                                "data-testid": "changes-collapse-all",
                                class: "flex-shrink-0 p-1 rounded text-fg-muted hover:text-fg hover:bg-surface-hover transition-colors disabled:opacity-30 disabled:cursor-default disabled:hover:bg-transparent disabled:hover:text-fg-muted",
                                ..tip,
                                Icon {
                                    icon: if expansion.expand {
                                        ARROWS_TO_AXIS_DASHED_HORIZONTAL
                                    } else {
                                        ARROWS_FROM_AXIS_DASHED_HORIZONTAL
                                    },
                                    size: 14.0,
                                }
                            }
                        },
                    }
                }
            }
        }
    }
}

fn entries(files: &Shared<Vec<GitDiffFileEntry>>) -> Shared<Vec<FileEntry>> {
    Shared::new(files.iter().cloned().map(FileEntry::new).collect())
}

/// The changed files, with what stands over them: the branch, what is compared, the counts and the filter.
///
/// `staged_files` splits the list in "Staged Changes" and "Changes". Without them there is one list, and no staging.
#[component]
pub fn FileTreePanel(
    files: Shared<Vec<GitDiffFileEntry>>,
    staged_files: Option<Shared<Vec<GitDiffFileEntry>>>,
    selected_file: Option<String>,
    #[props(default = ChangesFileGroup::Changes)] selected_group: ChangesFileGroup,
    on_select: EventHandler<SelectedPath>,
    picked_files: Option<PickedFiles>,
    /// Without one, Ctrl and Shift do nothing.
    on_pick_files: Option<EventHandler<Option<PickedFiles>>>,
    staging: Option<FileTreeStaging>,
    #[props(into)] total_insertions: Number,
    #[props(into)] total_deletions: Number,
    branch_summary: Option<GitBranchSummaryResult>,
    #[props(default = true)] show_branch_header: bool,
    #[props(default)] shows_project_folder: bool,
    /// Stands in the place of the choice of what is compared, such as the commit that shows.
    selection: Option<Element>,
    viewed_files: Shared<IndexSet<String>>,
    on_toggle_viewed: EventHandler<String>,
    scope: Option<LiveChangesScope>,
    on_scope_change: Option<EventHandler<LiveChangesScope>>,
    base_label: Option<String>,
    /// Whether the base is another one than the project's.
    #[props(default)]
    base_label_custom: bool,
    #[props(default = GitResolveRefResultOkKind::Branch)]
    base_label_kind: GitResolveRefResultOkKind,
    #[props(default = true)] loaded: bool,
    worktree_path: Option<String>,
    project_path: Option<String>,
    /// Without one, the menu of a file has no history.
    on_select_history_commit: Option<EventHandler<SelectedHistoryCommit>>,
    on_open_in_new_window: Option<EventHandler<String>>,
) -> Element {
    let app = use_task_detail_app();
    let (sort, flat) = use_store(app.configs.store(), |state| {
        (
            state.config.diff_file_sort.known(),
            state.config.diff_flat_list,
        )
    });
    let mut query = use_signal(String::new);
    let mut context_menu = use_signal(|| None::<MenuPlace>);
    let mut history = use_signal(|| None::<MenuPlace>);
    let mut expansion = use_signal(|| ExpansionCommand {
        expand: true,
        nonce: 0,
    });
    let mut anchor = use_hook(|| CopyValue::new(None::<PickAnchor>));

    let entries = use_memo_with((files, staged_files), |(files, staged)| {
        (entries(files), staged.as_ref().map(entries))
    });
    let paths = use_memo_with(entries.clone(), |(files, staged)| {
        Shared::new(all_paths(
            files,
            staged.as_ref().map(|staged| staged.as_slice()),
        ))
    });
    let sections = use_memo_with((entries.clone(), query()), |((files, staged), query)| {
        Shared::new(sections_of(
            files,
            staged.as_ref().map(|staged| staged.as_slice()),
            query,
        ))
    });
    let has_stages = entries.1.is_some();
    let staging = staging.filter(|_| has_stages);
    let viewed_count = paths
        .iter()
        .filter(|path| viewed_files.contains(*path))
        .count();

    let press_row = {
        let (picked, selected) = (picked_files.clone(), selected_file.clone());
        move |(press, ordered): (RowPress, Shared<Vec<FlatRow>>)| {
            let RowPress { row, toggle, shift } = &press;
            let picks = row.group.zip(on_pick_files).filter(|_| *toggle || *shift);
            if let Some((group, on_pick)) = picks {
                let chosen = Chosen {
                    picked: picked.as_ref(),
                    file: selected.as_deref(),
                    group: selected_group,
                };
                let mut from = anchor.peek().clone();
                let next = pick(&press, group, &chosen, &mut from, &ordered);
                anchor.set(from);
                on_pick.call(next);
                return;
            }
            let path = row.file.path.clone();
            anchor.set(row.group.map(|group| PickAnchor {
                group,
                path: path.clone(),
            }));
            if let Some(on_pick) = on_pick_files {
                on_pick.call(None);
            }
            on_select.call(SelectedPath {
                path,
                group: row.group,
            });
        }
    };
    let ask_for_menu = move |RowMenu { row, x, y }: RowMenu| {
        context_menu.set(Some(MenuPlace {
            file: row.file,
            group: row.group,
            x,
            y,
        }));
    };

    let view_history = use_callback(move |()| {
        let place = context_menu.take();
        history.set(place);
    });
    let open_window = use_callback(move |()| {
        let place = context_menu.take();
        if let Some((on_open, place)) = on_open_in_new_window.zip(place) {
            on_open.call(place.file.path.clone());
        }
    });
    let menu = context_menu().map(|place| {
        let path = place.file.path.clone();
        let staged = entries.1.as_ref();
        let has_staged_edits =
            staged.is_some_and(|staged| staged.iter().any(|file| file.path == path));
        let targets = stage_targets(&path, place.group, picked_files.as_ref());
        rsx! {
            FileContextMenu {
                place,
                worktree_path: worktree_path.clone(),
                project_path: project_path.clone(),
                staging: staging.clone(),
                stage_targets: targets,
                has_staged_edits,
                on_open_in_new_window: on_open_in_new_window.map(|_| open_window),
                on_view_history: on_select_history_commit.map(|_| view_history),
                on_close: move |()| context_menu.set(None),
            }
        }
    });
    let history_list = history()
        .zip(on_select_history_commit)
        .map(|(place, on_select_commit)| {
            let path = place.file.path.clone();
            rsx! {
                FileHistoryPopover {
                    place,
                    worktree_path: worktree_path.clone(),
                    project_path: project_path.clone(),
                    on_select_commit: move |commit| {
                        on_select_commit.call(SelectedHistoryCommit { path: path.clone(), commit });
                        history.set(None);
                    },
                    on_close: move |()| history.set(None),
                }
            }
        });

    let choice = selection.or_else(|| {
        let (scope, on_change) = scope.zip(on_scope_change)?;
        Some(scope_choice(scope, on_change))
    });
    let list = if !loaded && paths.is_empty() {
        rsx! {
            div { class: "flex-1 p-2 space-y-1.5", "data-testid": "changes-file-tree-skeleton",
                for index in 0..4 {
                    div {
                        key: "{index}",
                        class: "h-4 rounded bg-surface-hover animate-pulse",
                        style: "opacity:{1.0 - f64::from(index) * 0.15}",
                    }
                }
            }
        }
    } else if sections.iter().all(|section| section.files.is_empty()) {
        if paths.is_empty() {
            rsx! {
                div { class: "flex-1" }
            }
        } else {
            rsx! {
                div { class: "flex-1 flex flex-col items-center justify-center gap-2 p-4 text-center",
                    Icon { icon: SEARCH, size: 22.0, class: "text-fg-disabled" }
                    span { class: "text-sm text-fg-muted", {t!("No matching files")} }
                }
            }
        }
    } else {
        rsx! {
            VirtualizedFileTree {
                sections,
                selected_file,
                selected_group,
                picked_files,
                viewed_files,
                sort: sort.unwrap_or(AppConfigDiffFileSort::Name),
                flat,
                expansion_command: expansion(),
                on_row_click: press_row,
                on_toggle_viewed,
                on_context_menu: ask_for_menu,
                on_open_in_new_window,
                staging,
            }
        }
    };
    rsx! {
        div { class: "flex flex-col h-full", "data-testid": "changes-file-tree",
            if show_branch_header {
                BranchHeader {
                    branch_summary,
                    base_label,
                    base_label_custom,
                    base_label_kind,
                    shows_project_folder,
                }
            }
            if let Some(choice) = choice {
                div { class: "@container/file-tree flex-shrink-0",
                    div { class: "px-1 @[200px]/file-tree:px-2 py-1.5 border-b border-edge", {choice} }
                }
            }
            ListHeader {
                file_count: paths.len(),
                viewed_count,
                total_insertions,
                total_deletions,
                expansion: expansion(),
                on_toggle_all: move |()| {
                    let ExpansionCommand { expand, nonce } = *expansion.peek();
                    expansion.set(ExpansionCommand { expand: !expand, nonce: nonce + 1 });
                },
            }
            div { class: "px-2 py-1.5 border-b border-edge flex-shrink-0",
                div { class: "flex items-center gap-1.5 px-2 py-1 rounded bg-surface text-xs",
                    Icon { icon: SEARCH, size: 12.0, class: "text-fg-muted flex-shrink-0" }
                    input {
                        r#type: "text",
                        value: "{query}",
                        oninput: move |event| query.set(event.value()),
                        placeholder: t!("Filter files..."),
                        class: "bg-transparent outline-none flex-1 min-w-0 text-fg placeholder:text-fg-disabled",
                    }
                    SortMenu {}
                }
            }
            {list}
            {menu}
            {history_list}
        }
    }
}
