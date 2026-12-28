//! The menu of a file and the list of its commits.

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::git::FileHistory;
use kangentic_artifact_viewer::bridge::messages::shell::{OpenPath, ShowItemInFolder};
use kangentic_i18n::t;
use kangentic_shared_types::{
    ChangesFileGroup, GitDiffStatus, GitFileHistoryCommit, GitFileHistoryInput,
    GitStageFilesInputPaths,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::page::{self, ElementRef, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    APP_WINDOW, COPY, EXTERNAL_LINK, FOLDER_OPEN, HISTORY, IconData, LOADER_CIRCLE, MINUS, PLUS,
    UNDO_2,
};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::screen::{Life, Screens, use_effect_on};
use kangentic_ui_task_detail::app::use_task_detail_app;
use kangentic_ui_task_detail::git::use_staging_actions::DiscardRestoresTo;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use super::FileTreeStaging;
use super::tree::{FileEntry, base_name};

/// Between the menu and the edges of the window.
const MARGIN: f64 = 4.0;
/// What the menu is taken to measure until it is in the page.
const SIZE_BEFORE: (f64, f64) = (220.0, 240.0);
/// Room for the list of commits.
const HISTORY_ROOM: (f64, f64) = (280.0, 320.0);

/// Where a menu opens, from the corner of the window.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuPlace {
    pub file: FileEntry,
    pub group: Option<ChangesFileGroup>,
    pub x: f64,
    pub y: f64,
}

/// Closes for a press outside and for Escape, which nobody else hears then.
fn use_dismiss(element: &ElementRef, on_close: EventHandler<()>) {
    page::use_outside_press(true, [element], move || on_close.call(()));
    page::use_escape(true, move |event| {
        event.prevent_default();
        event.stop_immediate_propagation();
        on_close.call(());
    });
}

/// The words of a computer for "show it in its folder".
#[must_use]
pub fn reveal_label(platform: &str) -> String {
    match platform {
        "win32" => t!("Show in Explorer"),
        "darwin" => t!("Show in Finder"),
        _ => t!("Show in folder"),
    }
}

fn separator() -> Element {
    rsx! {
        div { class: "my-1 h-px bg-edge-subtle", role: "separator" }
    }
}

/// One line of the menu. `ondo` also closes the menu.
fn item(
    icon: IconData,
    label: String,
    test_id: &'static str,
    is_off: bool,
    is_danger: bool,
    ondo: impl FnMut(MouseEvent) + 'static,
) -> Element {
    let class = if is_danger {
        "w-full px-3 py-1.5 text-sm text-left hover:bg-surface-hover/40 disabled:opacity-40 disabled:hover:bg-transparent flex items-center gap-2 text-red-400"
    } else {
        "w-full px-3 py-1.5 text-sm text-left hover:bg-surface-hover/40 disabled:opacity-40 disabled:hover:bg-transparent flex items-center gap-2 text-fg-secondary"
    };
    rsx! {
        button {
            r#type: "button",
            disabled: is_off,
            onclick: ondo,
            class,
            "data-testid": test_id,
            Icon { icon, size: 14.0, class: if is_danger { "" } else { "text-fg-faint" } }
            {label}
        }
    }
}

fn stage_label(is_staged: bool, count: usize) -> String {
    match (count > 1, is_staged) {
        (true, true) => t!(
            "{targetCount, plural, one {Unstage # file} other {Unstage # files}}",
            targetCount = count
        ),
        (true, false) => t!(
            "{targetCount, plural, one {Stage # file} other {Stage # files}}",
            targetCount = count
        ),
        (false, true) => t!("Unstage", context: "git action"),
        (false, false) => t!("Stage", context: "git action"),
    }
}

#[component]
pub fn FileContextMenu(
    place: MenuPlace,
    worktree_path: Option<String>,
    project_path: Option<String>,
    staging: Option<FileTreeStaging>,
    /// What "Stage" is about.
    stage_targets: Vec<String>,
    /// Whether the file has staged changes too.
    has_staged_edits: bool,
    on_open_in_new_window: Option<EventHandler<()>>,
    on_view_history: Option<EventHandler<()>>,
    on_close: EventHandler<()>,
) -> Element {
    let app = use_task_detail_app();
    let menu = use_element_ref();
    let mut size = use_signal(|| SIZE_BEFORE);
    use_dismiss(&menu, on_close);
    use_effect_on((), {
        let menu = menu.clone();
        move |()| {
            let menu = menu
                .get()
                .and_then(|menu| menu.dyn_into::<HtmlElement>().ok());
            if let Some(menu) = menu {
                size.set((
                    f64::from(menu.offset_width()),
                    f64::from(menu.offset_height()),
                ));
            }
        }
    });

    let MenuPlace { file, group, x, y } = place;
    let base = worktree_path.or(project_path);
    let exists = base.is_some() && file.status != GitDiffStatus::D;
    let absolute_path = match base.filter(|base| !base.is_empty()) {
        Some(base) => format!("{base}/{}", file.path),
        None => file.path.clone(),
    };
    let (window_width, window_height) = page::window_size();
    let (width, height) = size();
    let left = x.min(window_width - width - MARGIN).max(MARGIN);
    let top = y.min(window_height - height - MARGIN).max(MARGIN);

    let is_staged = group == Some(ChangesFileGroup::Staged);
    let staging = staging.filter(|_| group.is_some());
    let has_second_part = staging.is_some() || on_view_history.is_some();
    let stage_item = staging.clone().map(|staging| {
        let label = stage_label(is_staged, stage_targets.len());
        let is_off = staging.disabled_reason.is_some() || staging.busy;
        item(
            if is_staged { MINUS } else { PLUS },
            label,
            if is_staged {
                "context-unstage"
            } else {
                "context-stage"
            },
            is_off,
            false,
            move |_| {
                let paths = GitStageFilesInputPaths::List(stage_targets.clone());
                staging.stage.call((paths, !is_staged));
                on_close.call(());
            },
        )
    });
    let discard_item = staging
        .filter(|_| group == Some(ChangesFileGroup::Changes))
        .map(|staging| {
            let restores_to = match (file.status, has_staged_edits) {
                (GitDiffStatus::U, _) => DiscardRestoresTo::Deleted,
                (_, true) => DiscardRestoresTo::Staged,
                (_, false) => DiscardRestoresTo::Commit,
            };
            let is_off = staging.disabled_reason.is_some() || staging.busy;
            let path = file.path.clone();
            let label = t!("Discard changes...");
            let button = item(UNDO_2, label, "context-discard", is_off, true, move |_| {
                staging.request_discard.call((path.clone(), restores_to));
                on_close.call(());
            });
            rsx! {
                {separator()}
                {button}
            }
        });
    let open_item = {
        let (app, dir_path) = (app.clone(), absolute_path.clone());
        let label = t!("Open in editor");
        item(
            EXTERNAL_LINK,
            label,
            "context-open-file",
            !exists,
            false,
            move |_| {
                drop(app.ask(OpenPath {
                    dir_path: dir_path.clone(),
                }));
                on_close.call(());
            },
        )
    };
    let window_item = on_open_in_new_window.map(|on_open| {
        let label = t!("Open in new window");
        item(
            APP_WINDOW,
            label,
            "context-open-new-window",
            false,
            false,
            move |_| on_open.call(()),
        )
    });
    let history_item = on_view_history.map(|on_view| {
        let label = t!("View history");
        item(
            HISTORY,
            label,
            "context-file-history",
            false,
            false,
            move |_| on_view.call(()),
        )
    });
    let copy_item = {
        let (app, path) = (app.clone(), file.path.clone());
        let label = t!("Copy path");
        item(COPY, label, "context-copy-path", false, false, move |_| {
            app.page.write_clipboard(&path);
            let toast = NewToast::timed(ToastVariant::Info, t!("Path copied"), path.clone());
            app.window.add_toast(toast);
            on_close.call(());
        })
    };
    let reveal_item = {
        let label = reveal_label(&app.computer.platform);
        item(
            FOLDER_OPEN,
            label,
            "context-reveal-file",
            !exists,
            false,
            move |_| {
                drop(app.ask(ShowItemInFolder {
                    full_path: absolute_path.clone(),
                }));
                on_close.call(());
            },
        )
    };
    rsx! {
        div {
            onmounted: move |event| menu.keep(&event),
            class: "fixed z-50 bg-surface-raised border border-edge rounded-lg shadow-xl py-1 min-w-[200px] overlay-popover-in",
            style: "left:{left}px;top:{top}px;transform-origin:top left",
            "data-dismissable-layer": "true",
            "data-testid": "changes-file-context-menu",
            {open_item}
            {window_item}
            if has_second_part {
                {separator()}
            }
            {stage_item}
            {history_item}
            {separator()}
            {copy_item}
            {reveal_item}
            {discard_item}
        }
    }
}

/// The checkout and the file whose commits these are.
type HistoryOf = (Option<String>, Option<String>, String);

#[component]
pub fn FileHistoryPopover(
    place: MenuPlace,
    worktree_path: Option<String>,
    project_path: Option<String>,
    on_select_commit: EventHandler<GitFileHistoryCommit>,
    on_close: EventHandler<()>,
) -> Element {
    let app = use_task_detail_app();
    let popover = use_element_ref();
    let mut fetched = use_signal(|| None::<(HistoryOf, Shared<Vec<GitFileHistoryCommit>>)>);
    let MenuPlace { file, x, y, .. } = place;
    let of: HistoryOf = (worktree_path, project_path, file.path.clone());
    use_effect_on(of.clone(), {
        let app = app.clone();
        move |of| {
            let life = Life::default();
            let (worktree_path, project_path, file_path) = of.clone();
            let answer = app.ask(FileHistory {
                input: GitFileHistoryInput {
                    worktree_path,
                    project_path: project_path.unwrap_or_default(),
                    file_path,
                    max_commits: None,
                },
            });
            let (of, still) = (of.clone(), life.clone());
            Screens::here().spawn(async move {
                let commits = answer
                    .await
                    .map(|answer| answer.commits)
                    .unwrap_or_default();
                if !still.is_over() {
                    fetched.set(Some((of, Shared::new(commits))));
                }
            });
            life.end_on_drop()
        }
    });
    use_dismiss(&popover, on_close);

    let (window_width, window_height) = page::window_size();
    let left = x.min(window_width - HISTORY_ROOM.0);
    let top = y.min(window_height - HISTORY_ROOM.1);
    let name = base_name(&file.path).to_owned();
    let commits = fetched()
        .filter(|(fetched, _)| *fetched == of)
        .map(|(_, commits)| commits);
    let list = match commits {
        None => rsx! {
            div { class: "flex items-center justify-center py-4",
                Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin text-fg-faint" }
            }
        },
        Some(commits) if commits.is_empty() => rsx! {
            div { class: "px-3 py-3 text-xs text-fg-disabled text-center", {t!("No history found")} }
        },
        Some(commits) => {
            let time = app.window.local_time();
            let keys = unique_keys(commits.iter().map(|commit| commit.hash.as_str()));
            let rows = commits.iter().cloned().zip(keys).map(|(commit, key)| {
                let when = (!commit.author_timestamp.is_empty()).then(|| {
                    format!(
                        " \u{b7} {}",
                        time.format_relative_time(commit.author_timestamp.as_str())
                    )
                });
                let GitFileHistoryCommit {
                    short_hash,
                    subject,
                    author_name,
                    ..
                } = commit.clone();
                rsx! {
                    button {
                        key: "{key}",
                        r#type: "button",
                        onclick: move |_| on_select_commit.call(commit.clone()),
                        class: "w-full px-3 py-1.5 text-left hover:bg-surface-hover/40 transition-colors",
                        "data-testid": "changes-file-history-row",
                        div { class: "flex items-center gap-2",
                            span { class: "font-mono text-[11px] text-fg-faint flex-shrink-0", {short_hash} }
                            span { class: "truncate text-xs text-fg", {subject} }
                        }
                        div { class: "text-[11px] text-fg-faint truncate",
                            {author_name}
                            {when}
                        }
                    }
                }
            });
            rsx! {
                {rows}
            }
        }
    };
    rsx! {
        div {
            onmounted: move |event| popover.keep(&event),
            class: "fixed z-50 bg-surface-raised border border-edge rounded-lg shadow-xl py-1 w-[280px] max-h-80 overflow-y-auto overlay-popover-in",
            style: "left:{left}px;top:{top}px;transform-origin:top left",
            "data-dismissable-layer": "true",
            "data-testid": "changes-file-history",
            Tooltip {
                label: file.path.clone(),
                draw: move |tip: Vec<Attribute>| rsx! {
                    div { class: "px-3 py-1.5 text-[11px] font-medium text-fg-faint truncate border-b border-edge-subtle", ..tip,
                        {t!("History: {historyFileName}", historyFileName = name.as_str())}
                    }
                },
            }
            {list}
        }
    }
}
