//! What changed in a checkout, or in a finished task: `ChangesPanel.tsx`. The files and the commits stand in a rail
//! beside the diff of one of them. What it reads of git, and what it opens, is in [`reader`].

mod reader;

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use kangentic_i18n::t;
use kangentic_shared_domain::git::task_git_base;
use kangentic_shared_types::{
    ChangesCommentInput, ChangesCommentResultOutcome, ChangesCommentView, ChangesFileGroup,
    GitActionTarget, GitBranchSummaryResult, GitCommitGraphCommit, GitDiffScope, GitDiffStatus,
    GitFileHistoryCommit, GitResolveRefResultOkKind, GitStageFilesInputPaths, GitTaskChangesResult,
    PopOutDescriptor, PopOutKind, PopOutTaskParams, PrChecksSendResultOutcome, Task,
};
use kangentic_ui_app::hooks::use_pr_checks::{pr_fix_count, use_pr_checks};
use kangentic_ui_board::browser_page::{BrowserElement, BrowserPage};
use kangentic_ui_changes_list::changes_scope::{LiveChangesScope, staging_paths, to_live_scope};
use kangentic_ui_changes_list::commit_graph_panel::{LoadedCommits, StaticCommitHistory};
use kangentic_ui_changes_list::outside::use_outside;
use kangentic_ui_changes_list::{
    AheadBehindCounts, BaseKindIcon, ChangesHistorySection, ChangesNextStep,
    ChangesNextStepStaging, ChangesPullRequestSection, ChangesStageTarget, CommitGraphPanel,
    CommitSelectionBar, CountScope, FileTreePanel, FileTreeStaging, PickedFiles, ProjectFolderChip,
    RAIL_SECTION_HEADER_PX, SelectedHistoryCommit, SelectedPath,
};
use kangentic_ui_common::overlays::tooltip::Tooltip;
use kangentic_ui_common::page::{self, ElementRef, Listener, Timeout, use_element_ref};
use kangentic_ui_hooks::git::use_base_ref_kind::{short_ref_label, use_base_ref_kind};
use kangentic_ui_hooks::input::panel_drag::{PanelCursor, PanelDrag, start_panel_drag};
use kangentic_ui_hooks::input::use_keybinding::{
    KeybindingOptions, use_formatted_combo, use_keybinding,
};
use kangentic_ui_hooks::ipc_error::{describe_ipc_error, ipc_failure_toast_fields};
use kangentic_ui_hooks::reactive::{Live, use_live, use_memo_with, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    CHECK, CHEVRONS_LEFT_RIGHT, CHEVRONS_RIGHT_LEFT, GIT_BRANCH, GIT_COMMIT_HORIZONTAL, IconData,
    MOUSE_POINTER_CLICK,
};
use kangentic_ui_pop_out::app::LinkedFiles;
use kangentic_ui_pop_out::detachable_surface_header::DetachableSurfaceHeader;
use kangentic_ui_pop_out::use_pop_out_prewarm::use_pop_out_prewarm;
use kangentic_ui_stores::Subscription;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::screen::{Life, Screens, use_effect_on};
use kangentic_ui_stores_board::sessions::PaneViewMode;
use kangentic_ui_stores_board::{Ids, Shared};
use kangentic_ui_task_detail::app::use_task_detail_app;
use kangentic_ui_task_detail::git::use_git_actions::{GitCheckout, use_git_actions};
use kangentic_ui_task_detail::git::use_staging_actions::use_staging_actions;
use kangentic_ui_utils_board::input::escape_ownership;
use kangentic_window_api::messages::{analytics, git, tasks};
use wasm_bindgen::JsCast;

use self::reader::{Completed, Drawn, Files, Listed, Reader, Restore, has_file};
use crate::app::{ChangesApp, use_changes_app};
use crate::diff_content::empty_diff_content;
use crate::diff_error_boundary::DiffErrorBoundary;
use crate::diff_view_options_menu::{DiffViewOptionsMenu, save_setting};
use crate::diff_viewer::{ChangeDirection, DiffViewer};
use crate::use_line_comments::{PickedLines, SendComment};

/// The rail takes a quarter of the row, and gives way first when the row is narrow. The skeleton in the body of a
/// task's window has the same width.
const RAIL_DEFAULT_WIDTH: &str = "clamp(160px, clamp(220px, 25%, 420px), calc(100% - 244px))";
/// Where a drag starts that cannot measure the rail.
const FILE_TREE_DEFAULT_WIDTH: f64 = 220.0;
const FILE_TREE_MIN_WIDTH: f64 = 160.0;
const DIFF_PANE_MIN_WIDTH: f64 = 240.0;

const HISTORY_DEFAULT_HEIGHT: f64 = 200.0;
/// About two and a half commits.
const HISTORY_MIN_HEIGHT: f64 = 120.0;
/// What stays for the files above.
const TREE_REGION_MIN_HEIGHT: f64 = 160.0;

/// How long the bar of a commit takes to appear, in milliseconds.
const COMMIT_BAR_FADE_MS: i32 = 140;

/// The checkout of a host with no task, such as a Command Terminal.
#[derive(Debug, Clone, PartialEq)]
pub struct ChangesGitTarget {
    pub target: GitActionTarget,
    pub project_id: Option<String>,
    pub session_id: Option<String>,
}

/// How the panel of one host stands, as the sessions' store has it.
#[derive(Clone, PartialEq)]
struct Kept {
    selected_file: Option<String>,
    selected_group: ChangesFileGroup,
    commit: Option<String>,
    /// `None` until one was chosen here.
    scope: Option<Option<GitDiffScope>>,
    viewed: Option<Ids>,
    file_tree_width: Option<f64>,
    history_height: Option<f64>,
    task_session_id: Option<String>,
}

fn filled(text: &Option<String>) -> Option<&str> {
    text.as_deref().filter(|text| !text.is_empty())
}

const fn true_false(is: bool) -> &'static str {
    if is { "true" } else { "false" }
}

/// Whether an Escape is for something else that is open.
fn is_escape_owned_elsewhere(event: &web_sys::Event) -> bool {
    let target = event.target().and_then(|target| target.dyn_into().ok());
    let target = target.map(BrowserElement);
    escape_ownership::escape_owned_elsewhere(
        &BrowserPage,
        event.default_prevented(),
        target.as_ref(),
    )
}

/// The drag of one edge of the rail.
struct EdgeDrag {
    cursor: PanelCursor,
    /// The size while it is dragged. After that the store has it.
    live: Live<Option<f64>>,
    /// The size a drag starts with and ends on.
    latest: Rc<Cell<f64>>,
    /// The size for a place of the pointer, or nothing while there is no room to measure.
    size_at: Box<dyn Fn(kangentic_ui_kit::drag::Point) -> Option<f64>>,
    keep: Box<dyn FnOnce(f64)>,
}

impl EdgeDrag {
    fn start(self, press: &MouseEvent) {
        let Self {
            cursor,
            live,
            latest,
            size_at,
            keep,
        } = self;
        live.set(|live| live.0 = Some(latest.get()));
        let (moves, moved) = (live.clone(), Rc::clone(&latest));
        let drag = PanelDrag {
            cursor: Some(cursor),
            on_move: Box::new(move |at| {
                if let Some(size) = size_at(at) {
                    moves.set(|live| live.0 = Some(size));
                    moved.set(size);
                }
            }),
            on_release: Box::new(move || {
                live.set(|live| live.0 = None);
                keep(latest.get());
            }),
        };
        start_panel_drag(press, drag);
    }
}

/// The edge itself: a thin line that takes the pointer some pixels around it too.
#[derive(Clone, PartialEq)]
struct Edge {
    class: &'static str,
    around_class: &'static str,
    orientation: &'static str,
    label: String,
    test_id: &'static str,
    is_dragged: bool,
    onstart: Callback<MouseEvent>,
    onreset: Callback<()>,
}

fn edge(edge: Edge) -> Element {
    rsx! {
        Tooltip {
            label: t!("Drag to resize"),
            detail: t!("Double-click to reset"),
            draw: move |tip: Vec<Attribute>| rsx! {
                div {
                    onmousedown: move |event| edge.onstart.call(event),
                    ondoubleclick: move |_| edge.onreset.call(()),
                    class: edge.class,
                    role: "separator",
                    "aria-orientation": edge.orientation,
                    "aria-label": edge.label.clone(),
                    "data-testid": edge.test_id,
                    // Tells a test when the drag has begun to listen.
                    "data-resizing": true_false(edge.is_dragged),
                    ..tip,
                    span { class: edge.around_class }
                }
            },
        }
    }
}

fn panel_mode_button(
    label: String,
    icon: IconData,
    test_id: &'static str,
    onclick: Callback<()>,
) -> Element {
    rsx! {
        Tooltip {
            label: label.clone(),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    onclick: move |_| onclick.call(()),
                    "aria-label": label.clone(),
                    class: "p-1.5 rounded text-fg-muted hover:text-fg hover:bg-surface-hover transition-colors",
                    "data-testid": test_id,
                    ..tip,
                    Icon { icon: icon.clone(), size: 16.0 }
                }
            },
        }
    }
}

/// How many files are marked as viewed, in the header. The rail counts them too, but that can be scrolled away.
fn viewed_count(viewed: usize, files: usize) -> Element {
    let is_all = viewed == files;
    rsx! {
        Tooltip {
            label: t!(
                "{viewedCount} of {fileCount, plural, one {# file marked viewed} other {# files marked viewed}}",
                viewedCount = viewed,
                fileCount = files
            ),
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "flex items-center gap-1 text-[11px] text-fg-muted tabular-nums flex-shrink-0",
                    "data-testid": "changes-header-viewed",
                    ..tip,
                    Icon { icon: CHECK, size: 12.0, class: if is_all { "text-green-400" } else { "text-fg-faint" } }
                    "{viewed}"
                    "/"
                    "{files}"
                }
            },
        }
    }
}

/// What the header names: the branch, and the base it is compared with.
struct HeaderBranch {
    summary: Option<GitBranchSummaryResult>,
    shows_project_folder: bool,
    base_label: String,
    base_kind: GitResolveRefResultOkKind,
    is_custom_base: bool,
}

fn header_branch(branch: HeaderBranch) -> Element {
    let HeaderBranch {
        summary,
        shows_project_folder,
        base_label,
        base_kind,
        is_custom_base,
    } = branch;
    let name = summary
        .as_ref()
        .and_then(|summary| summary.current_branch.clone());
    let shown_name = name
        .clone()
        .unwrap_or_else(|| t!("Changes", context: "tab"));
    let base = (!base_label.is_empty()).then(|| {
        let label = if is_custom_base {
            t!("Based on {baseLabel}, not the project default", baseLabel = base_label.as_str())
        } else {
            t!("Based on {baseLabel}, the project default", baseLabel = base_label.as_str())
        };
        let class = if is_custom_base {
            "inline-flex shrink-0 items-center gap-0.5 rounded border px-1 py-px text-[11px] font-medium leading-none border-accent/50 text-accent-fg"
        } else {
            "inline-flex shrink-0 items-center gap-0.5 rounded border px-1 py-px text-[11px] font-medium leading-none border-edge-subtle text-fg-faint"
        };
        rsx! {
            Tooltip {
                label,
                draw: move |tip: Vec<Attribute>| rsx! {
                    span {
                        class,
                        "data-testid": "changes-base-label",
                        "data-base-kind": base_kind.as_str(),
                        ..tip,
                        BaseKindIcon { kind: base_kind }
                        {base_label.clone()}
                    }
                },
            }
        }
    });
    rsx! {
        if shows_project_folder {
            ProjectFolderChip {}
        }
        Icon { icon: GIT_BRANCH, size: 14.0, class: "text-fg-muted flex-shrink-0", "aria-hidden": "true" }
        Tooltip {
            label: name.unwrap_or_default(),
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "text-xs font-medium text-fg-secondary truncate flex-shrink-0 max-w-[45%]",
                    "data-testid": "changes-branch-name",
                    ..tip,
                    {shown_name.clone()}
                }
            },
        }
        {base}
        AheadBehindCounts {
            summary,
            class: "flex items-center gap-1.5 text-fg-muted flex-shrink-0 text-[11px]",
        }
    }
}

fn held_toast(message: String) -> NewToast {
    NewToast::timed(ToastVariant::Info, t!("Held for the next agent"), message)
}

fn failure_toast(
    title: String,
    error: &kangentic_error_reporting::handled_error_copy::CaughtError,
) -> NewToast {
    let fields = ipc_failure_toast_fields(error);
    NewToast {
        reported: fields.reported,
        ..NewToast::timed(ToastVariant::Error, title, fields.message)
    }
}

/// Stops watching the folder, and then listening.
fn watch_folder(app: &ChangesApp, folder: String, listening: Subscription) -> [Subscription; 2] {
    let app = app.clone();
    let unwatch = Subscription::new(move || {
        drop(app.ask(git::UnsubscribeDiff {
            worktree_path: folder.clone(),
        }));
    });
    [unwatch, listening]
}

/// The files that a link in a document can open.
#[derive(Clone, PartialEq)]
struct Linkable {
    listed: Ids,
    /// Those that are only among the staged ones, and open there.
    staged_only: Shared<HashSet<String>>,
}

/// Every place that shows changes has this one: a task's window, the dialog, the Changes window and a Command Terminal.
#[component]
pub fn ChangesPanel(
    /// Whose choices these are in the store: the file, the scope, the widths.
    #[props(into)]
    entity_id: String,
    /// For a host with no task. A task's actions are made of the task.
    git_target: Option<ChangesGitTarget>,
    /// Whether it is on screen. A window that is kept but not shown watches no git.
    #[props(default = true)]
    showing: bool,
    /// Whether it takes the keys.
    #[props(default)]
    is_focused: bool,
    /// Under what the places in the diffs are kept, where two hosts of a task share them. The entity's id without it.
    scroll_key: Option<String>,
    #[props(into)] project_path: String,
    worktree_path: Option<String>,
    #[props(into)] base_branch: String,
    /// Takes the place of everything when nothing changed.
    empty_message: Option<String>,
    /// How it stands beside the terminal in a task's window. With the function for the other way there is a button.
    panel_mode: Option<PaneViewMode>,
    on_expand: Option<Callback<()>>,
    on_collapse: Option<Callback<()>>,
    /// Another number once the host has finished moving the panel's edge.
    #[props(default)]
    pane_settle_count: u32,
    /// With a task there is a history.
    task: Option<Shared<Task>>,
    /// What a finished task changed. Then only commits are read, and nothing of a folder.
    completed_changes: Option<Shared<GitTaskChangesResult>>,
    /// With this there is a header, with a button that takes the panel to a window of its own.
    pop_out_params: Option<PopOutTaskParams>,
    /// With this a file can open in a window of its own.
    file_pop_out_params: Option<PopOutTaskParams>,
) -> Element {
    let app = use_changes_app();
    let sessions = use_task_detail_app().sessions.clone();
    let outside = use_outside();
    let next_file_combo = use_formatted_combo("changes.nextFile");

    let kept = {
        let (id, task_id) = (entity_id.clone(), task.as_ref().map(|task| task.id.clone()));
        use_store(sessions.store(), move |state| Kept {
            selected_file: state
                .changes_selected_file
                .get(&id)
                .filter(|file| !file.is_empty())
                .cloned(),
            selected_group: state
                .changes_selected_group
                .get(&id)
                .copied()
                .unwrap_or(ChangesFileGroup::Changes),
            commit: state
                .changes_selected_commit
                .get(&id)
                .cloned()
                .flatten()
                .filter(|commit| !commit.is_empty()),
            scope: state.changes_scope.get(&id).map(|scope| scope.known()),
            viewed: state.changes_viewed_files.get(&id).cloned(),
            file_tree_width: state
                .changes_file_tree_width
                .get(&id)
                .map(|width| width.get()),
            history_height: state
                .changes_history_height
                .get(&id)
                .map(|height| height.get()),
            task_session_id: task_id.as_ref().and_then(|task_id| {
                let session = state.session_by_task_id.get(task_id);
                session.map(|session| session.id.clone())
            }),
        })
    };
    let (view_mode, default_scope, default_base, is_history_open, is_pull_request_kept_open) =
        use_store(app.configs.store(), |state| {
            let config = &state.config;
            (
                config.diff_view_mode.clone(),
                config.diff_default_scope.known(),
                config.git.default_base_branch.clone(),
                config.changes_history_open,
                config.changes_checks_open,
            )
        });

    let commit = kept.commit.clone();
    let selected_file = kept.selected_file.clone();
    let scope = to_live_scope(kept.scope.unwrap_or(default_scope));
    let completed = use_memo_with(completed_changes, |changes| {
        changes.clone().map(Completed::new)
    });
    let is_completed = completed.is_some();
    let live_scope = (!is_completed).then_some(scope);
    // Its commits have no diff that is all of them, so it asks for one.
    let asks_for_commit = commit.is_none()
        && completed
            .as_ref()
            .is_some_and(|completed| completed.changes.range.is_none());
    let shows_groups = live_scope == Some(LiveChangesScope::Working) && commit.is_none();
    let selected_group = if shows_groups {
        kept.selected_group
    } else {
        ChangesFileGroup::Changes
    };
    let no_viewed = use_hook(Ids::default);
    let viewed_files = kept.viewed.clone().unwrap_or(no_viewed);

    let mut drawn = Drawn {
        entity_id: entity_id.clone(),
        worktree_path: worktree_path.clone(),
        project_path: project_path.clone(),
        base_branch: base_branch.clone(),
        task: task.clone(),
        file_pop_out: file_pop_out_params.clone(),
        completed: completed.clone(),
        commit: commit.clone(),
        live_scope,
        shows_groups,
        selected_file: selected_file.clone(),
        selected_group,
        files: Files::default(),
    };
    let reader = use_hook(|| Rc::new(Reader::new(app.clone(), sessions.clone(), drawn.clone())));
    let listed: Listed = (reader.listed)();
    drawn.files = listed.of(selected_group).clone();
    let content_scope = drawn.content_scope();
    let file_scope = content_scope.scope;
    reader.draw(drawn);
    let Listed {
        files,
        staged: staged_files,
        insertions,
        deletions,
        loaded,
    } = listed.clone();

    // The order of these is the original's.
    let of = Rc::clone(&reader);
    use_effect_on((), move |()| of.life.clone().end_on_drop());
    let asks = app.clone();
    use_effect_on((), move |()| {
        drop(asks.ask(analytics::TrackFeatureUsed {
            feature: "changes_panel".to_owned(),
        }));
    });
    let checkout_of = (
        worktree_path.clone(),
        project_path.clone(),
        base_branch.clone(),
    );
    let of = Rc::clone(&reader);
    use_effect_on(
        (
            checkout_of.clone(),
            scope,
            commit.clone(),
            completed
                .as_ref()
                .map(|completed| completed.changes.clone()),
        ),
        move |_| {
            of.fetch_files();
            of.fetch_summary();
        },
    );
    let of = Rc::clone(&reader);
    use_effect_on((checkout_of, is_completed), move |(_, is_completed)| {
        (!is_completed).then(|| {
            let life = Life::default();
            of.refresh_summary(life.clone());
            life.end_on_drop()
        })
    });
    let of = Rc::clone(&reader);
    let restore = Restore {
        listed: listed.clone(),
        selected_file: selected_file.clone(),
        selected_group,
        shows_groups,
        entity_id: entity_id.clone(),
        asks_for_commit,
    };
    use_effect_on(restore, move |restore| of.restore(restore));
    let of = Rc::clone(&reader);
    let last_group = use_hook(|| Rc::new(Cell::new(selected_group)));
    use_effect_on(selected_group, move |&group| {
        if last_group.replace(group) != group {
            of.fetch_open_content();
        }
    });
    let of = Rc::clone(&reader);
    let last_scope = use_hook(|| Rc::new(Cell::new(scope)));
    use_effect_on(scope, move |&scope| {
        if last_scope.replace(scope) != scope {
            of.start_over();
        }
    });
    let of = Rc::clone(&reader);
    let last_commit = use_hook(|| CopyValue::new(commit.clone()));
    use_effect_on(commit.clone(), move |commit| {
        let mut last_commit = last_commit;
        if *last_commit.peek() != *commit {
            last_commit.set(commit.clone());
            of.start_over();
        }
    });
    let (of, watches) = (Rc::clone(&reader), app.clone());
    use_effect_on(
        (worktree_path.clone(), project_path.clone(), is_completed),
        move |(worktree_path, project_path, is_completed)| {
            let folder = worktree_path
                .clone()
                .unwrap_or_else(|| project_path.clone());
            if *is_completed || folder.is_empty() {
                return None;
            }
            drop(watches.ask(git::SubscribeDiff {
                worktree_path: folder.clone(),
            }));
            let screens = Screens::here();
            let listening = outside.on_diff_changed(Box::new(move || {
                let _screens = screens.enter();
                of.hear_change();
            }));
            Some(watch_folder(&watches, folder, listening))
        },
    );
    let of = Rc::clone(&reader);
    use_effect_on(
        (commit.is_some() && is_focused, entity_id.clone()),
        move |(is_active, _)| {
            let document = page::document().filter(|_| *is_active)?;
            Some(Listener::capture(&document, "keydown", move |event| {
                if page::is_key(&event, "Escape") && !is_escape_owned_elsewhere(&event) {
                    event.prevent_default();
                    event.stop_immediate_propagation();
                    of.clear_commit();
                }
            }))
        },
    );

    let opens_files = file_pop_out_params.is_some() && task.is_some() && !asks_for_commit;
    use_pop_out_prewarm(PopOutKind::ChangesFile, showing && opens_files);

    let select_file = {
        let reader = Rc::clone(&reader);
        use_callback(move |selected: SelectedPath| reader.open_file(&selected.path, selected.group))
    };
    let linkable = use_memo_with(
        (files.clone(), shows_groups.then(|| staged_files.clone())),
        |(files, staged)| {
            let paths = |files: &Files| -> Vec<String> {
                files.iter().map(|file| file.path.clone()).collect()
            };
            (paths(files), staged.as_ref().map(paths).unwrap_or_default())
        },
    );
    let linkable = use_memo_with(linkable, |(files, staged)| {
        let only = staged.iter().filter(|path| !files.contains(path));
        Linkable {
            listed: Shared::new(files.iter().chain(staged).cloned().collect()),
            staged_only: Shared::new(only.cloned().collect()),
        }
    });
    let open_link = {
        let (reader, staged_only) = (Rc::clone(&reader), linkable.staged_only.clone());
        use_callback(move |path: String| {
            let group = staged_only
                .contains(&path)
                .then_some(ChangesFileGroup::Staged);
            reader.open_file(&path, group);
        })
    };
    let open_file_window = {
        let reader = Rc::clone(&reader);
        use_callback(move |path: String| reader.open_file_window(&path))
    };
    let cross_file = {
        let reader = Rc::clone(&reader);
        use_callback(move |direction| reader.cross_file(direction))
    };
    let navigates = KeybindingOptions {
        capture: true,
        enabled: is_focused,
        ..KeybindingOptions::default()
    };
    let screens = use_hook(Screens::here);
    let to = |direction| {
        let (reader, screens) = (Rc::clone(&reader), screens.clone());
        move |_: &dyn kangentic_ui_hooks::input::InputEvent| {
            let _screens = screens.enter();
            reader.navigate_file(direction);
        }
    };
    use_keybinding(
        "changes.nextFile",
        to(ChangeDirection::Next),
        navigates.clone(),
    );
    use_keybinding("changes.prevFile", to(ChangeDirection::Previous), navigates);

    // The width of the rail
    let (panel_row, rail): (ElementRef, ElementRef) = (use_element_ref(), use_element_ref());
    let live_width = use_hook(Live::<Option<f64>>::default);
    let dragged_width = use_live(&live_width);
    let latest_width = use_hook(|| {
        Rc::new(Cell::new(
            kept.file_tree_width.unwrap_or(FILE_TREE_DEFAULT_WIDTH),
        ))
    });
    let latest = Rc::clone(&latest_width);
    use_effect_on(kept.file_tree_width, move |width| {
        if let Some(width) = width {
            latest.set(*width);
        }
    });
    let start_width = {
        let (row, rail, live) = (panel_row.clone(), rail.clone(), live_width);
        let (latest, sessions, id) = (
            Rc::clone(&latest_width),
            sessions.clone(),
            entity_id.clone(),
        );
        use_callback(move |press: MouseEvent| {
            press.prevent_default();
            let Some(row) = row.get() else {
                return;
            };
            // From where the rail is now, which only the browser knows for the width it starts with.
            let width = rail
                .get()
                .map(|rail| rail.get_bounding_client_rect().width());
            if let Some(width) = width.filter(|width| *width > 0.0) {
                latest.set(width);
            }
            let (sessions, id) = (sessions.clone(), id.clone());
            EdgeDrag {
                cursor: PanelCursor::Column,
                live: live.clone(),
                latest: Rc::clone(&latest),
                size_at: Box::new(move |at| {
                    let rect = row.get_bounding_client_rect();
                    let most = rect.width() - DIFF_PANE_MIN_WIDTH;
                    let is_measured = rect.width() != 0.0;
                    is_measured.then(|| most.min(at.x - rect.left()).max(FILE_TREE_MIN_WIDTH))
                }),
                keep: Box::new(move |width| {
                    sessions.set_changes_file_tree_width(&id, Some(width.into()))
                }),
            }
            .start(&press);
        })
    };
    let reset_width = {
        let (sessions, id) = (sessions.clone(), entity_id.clone());
        use_callback(move |()| {
            sessions.set_changes_file_tree_width(&id, None);
            latest_width.set(FILE_TREE_DEFAULT_WIDTH);
        })
    };
    let rail_width = match (dragged_width, kept.file_tree_width) {
        (Some(width), _) => format!("{width}px"),
        (None, Some(width)) => format!(
            "clamp({FILE_TREE_MIN_WIDTH}px, {width}px, calc(100% - {}px))",
            DIFF_PANE_MIN_WIDTH + 4.0
        ),
        (None, None) => RAIL_DEFAULT_WIDTH.to_owned(),
    };

    // The base
    let default_base = if default_base.is_empty() {
        "main"
    } else {
        default_base.as_str()
    };
    let is_custom_base = task
        .as_ref()
        .and_then(|task| filled(&task.base_branch))
        .is_some_and(|base| base != default_base);
    let base_ref = use_base_ref_kind(
        if is_custom_base { &base_branch } else { "" },
        file_pop_out_params
            .as_ref()
            .map(|params| params.project_id.as_str()),
        is_custom_base,
    );
    let base_ref_kind = base_ref.map(|base| base.kind);
    let base_kind = base_ref_kind.unwrap_or(GitResolveRefResultOkKind::Branch);
    let base_label = short_ref_label(&base_branch, base_ref_kind).to_owned();
    let summary = match &completed {
        None => (reader.summary)(),
        // There is no checkout to be ahead or behind.
        Some(completed) => {
            filled(&completed.changes.branch_name).map(|branch| GitBranchSummaryResult {
                current_branch: Some(branch.to_owned()),
                ahead: 0.into(),
                behind: 0.into(),
                adds_nothing: false,
                last_commit: None,
            })
        }
    };

    // The selected commit
    let mut history = use_signal(|| None::<LoadedCommits>);
    let picked_commit = (reader.picked_commit)();
    let commit_info: Option<GitCommitGraphCommit> = commit.as_ref().and_then(|commit| {
        let picked = picked_commit.filter(|picked| picked.hash == *commit);
        picked.or_else(|| {
            let history = history.read();
            let commits = &history.as_ref()?.commits;
            commits.iter().find(|known| known.hash == *commit).cloned()
        })
    });
    let mut fades_in = use_signal(|| false);
    let last_pin = use_hook(|| CopyValue::new(commit.clone()));
    use_effect_on(commit.clone(), move |commit| {
        let mut last_pin = last_pin;
        if *last_pin.peek() == *commit {
            return None;
        }
        last_pin.set(commit.clone());
        fades_in.set(true);
        Timeout::new(COMMIT_BAR_FADE_MS, move || fades_in.set(false))
    });

    // The sections under the files
    let toggle_history = {
        let app = app.clone();
        use_callback(move |()| {
            let is_open = app.configs.store().get().config.changes_history_open;
            save_setting(&app, "changesHistoryOpen", !is_open);
        })
    };
    let pop_out_project = pop_out_params.as_ref().or(file_pop_out_params.as_ref());
    let project_id = pop_out_project.map(|params| params.project_id.clone());
    let live_task = task.as_ref().filter(|_| !is_completed);
    let pr_checks = use_pr_checks(live_task.map(|task| &**task), project_id.as_deref());
    let has_pr_fixes = pr_fix_count(live_task.map(|task| &**task), pr_checks.checks.as_deref()) > 0;
    // With something to fix it is open unasked. Closing it then is not the choice that is kept.
    let mut is_closed_with_fixes = use_signal(|| false);
    if !has_pr_fixes && *is_closed_with_fixes.peek() {
        is_closed_with_fixes.set(false);
    }
    let is_pull_request_open = if has_pr_fixes {
        !is_closed_with_fixes()
    } else {
        is_pull_request_kept_open
    };
    let toggle_pull_request = {
        let app = app.clone();
        use_callback(move |()| {
            if has_pr_fixes {
                is_closed_with_fixes.toggle();
                return;
            }
            let is_open = app.configs.store().get().config.changes_checks_open;
            save_setting(&app, "changesChecksOpen", !is_open);
        })
    };
    let mut is_sending = use_signal(|| false);
    let send_checks = {
        let (app, task, project_id) = (app.clone(), task.clone(), project_id.clone());
        let (life, refresh) = (reader.life.clone(), pr_checks.refresh);
        use_callback(move |()| {
            let Some(task) = &task else {
                return;
            };
            is_sending.set(true);
            let asked = app.ask(tasks::SendPrChecks {
                task_id: task.id.clone(),
                project_id: project_id.clone(),
            });
            let (window, life) = (Rc::clone(&app.window), life.clone());
            drop(app.start(async move {
                match asked.await {
                    // What was sent shows in the agent's terminal.
                    Ok(result) => {
                        if result.outcome == PrChecksSendResultOutcome::Held {
                            window.add_toast(held_toast(t!(
                                "The next agent on this task gets the failed checks in its first message."
                            )));
                        }
                    }
                    Err(error) => {
                        window.add_toast(failure_toast(t!("Couldn't send the failed checks"), &error));
                    }
                }
                if !life.is_over() {
                    is_sending.set(false);
                    refresh.call(());
                }
            }));
        })
    };
    let send_comment: SendComment = {
        let view = match (&commit, file_scope) {
            (Some(_), _) => ChangesCommentView::Commit,
            (None, Some(GitDiffScope::Branch)) => ChangesCommentView::Branch,
            (None, Some(GitDiffScope::Staged)) => ChangesCommentView::Staged,
            (None, _) => ChangesCommentView::Working,
        };
        let (app, task_id) = (app.clone(), task.as_ref().map(|task| task.id.clone()));
        let (file, commit) = (selected_file.clone(), commit.clone());
        let project_id = project_id.clone();
        use_callback(move |(picked, comment): (PickedLines, String)| {
            let asked = app.ask(tasks::SendChangesComment {
                task_id: task_id.clone().unwrap_or_default(),
                input: ChangesCommentInput {
                    file: file.clone().unwrap_or_default(),
                    lines: picked.lines,
                    view,
                    commit: Some(commit.clone()),
                    diff: picked.diff,
                    comment,
                },
                project_id: project_id.clone(),
            });
            let window = Rc::clone(&app.window);
            // The toast comes whether or not the field is still there.
            app.start(async move {
                match asked.await {
                    Ok(result) => {
                        if result.outcome == ChangesCommentResultOutcome::Held {
                            window.add_toast(held_toast(t!(
                                "This task's next agent gets your comment first."
                            )));
                        }
                        true
                    }
                    Err(error) => {
                        window.add_toast(failure_toast(t!("Couldn't send the comment"), &error));
                        false
                    }
                }
            })
            .boxed_local()
        })
    };
    let line_comments =
        (task.is_some() && !is_completed && selected_file.is_some()).then_some(send_comment);
    let static_history = use_memo_with(
        completed
            .as_ref()
            .map(|completed| completed.changes.clone()),
        |changes| {
            changes.as_ref().map(|changes| StaticCommitHistory {
                commits: Shared::new(changes.commits.clone()),
                truncated: changes.truncated,
                web_provider_name: changes.web_provider_name.clone(),
            })
        },
    );

    // The height of the history
    let live_height = use_hook(Live::<Option<f64>>::default);
    let dragged_height = use_live(&live_height);
    let latest_height = use_hook(|| {
        Rc::new(Cell::new(
            kept.history_height.unwrap_or(HISTORY_DEFAULT_HEIGHT),
        ))
    });
    let latest = Rc::clone(&latest_height);
    use_effect_on(kept.history_height, move |height| {
        if let Some(height) = height {
            latest.set(*height);
        }
    });
    let start_height = {
        let (rail, live) = (rail.clone(), live_height);
        let (latest, sessions, id) = (
            Rc::clone(&latest_height),
            sessions.clone(),
            entity_id.clone(),
        );
        use_callback(move |press: MouseEvent| {
            press.prevent_default();
            let Some(rail) = rail.get() else {
                return;
            };
            let (sessions, id) = (sessions.clone(), id.clone());
            EdgeDrag {
                cursor: PanelCursor::Row,
                live: live.clone(),
                latest: Rc::clone(&latest),
                // The section stands at the bottom, so it grows when the pointer goes up.
                size_at: Box::new(move |at| {
                    let rect = rail.get_bounding_client_rect();
                    let most = rect.height() - TREE_REGION_MIN_HEIGHT;
                    let height = rect.bottom() - at.y - RAIL_SECTION_HEADER_PX;
                    (rect.height() != 0.0).then(|| most.min(height).max(HISTORY_MIN_HEIGHT))
                }),
                keep: Box::new(move |height| {
                    sessions.set_changes_history_height(&id, Some(height.into()))
                }),
            }
            .start(&press);
        })
    };
    let reset_height = {
        let (sessions, id) = (sessions.clone(), entity_id.clone());
        use_callback(move |()| {
            sessions.set_changes_history_height(&id, None);
            latest_height.set(HISTORY_DEFAULT_HEIGHT);
        })
    };
    let history_height = dragged_height
        .or(kept.history_height)
        .unwrap_or(HISTORY_DEFAULT_HEIGHT);

    // The header
    let shows_project_folder = task.is_some() && filled(&worktree_path).is_none() && !is_completed;
    let viewed_here = use_memo_with((files.clone(), viewed_files.clone()), |(files, viewed)| {
        files
            .iter()
            .filter(|file| viewed.contains(&file.path))
            .count()
    });
    let expand = use_callback(move |()| {
        if let Some(expand) = on_expand {
            expand.call(());
        }
    });
    let collapse = use_callback(move |()| {
        if let Some(collapse) = on_collapse {
            collapse.call(());
        }
    });
    let mode_button = match panel_mode {
        Some(PaneViewMode::Split) if on_expand.is_some() => Some(panel_mode_button(
            t!("Expand changes"),
            CHEVRONS_LEFT_RIGHT,
            "changes-expand",
            expand,
        )),
        Some(PaneViewMode::Expanded) if on_collapse.is_some() => Some(panel_mode_button(
            t!("Collapse to split view"),
            CHEVRONS_RIGHT_LEFT,
            "changes-collapse",
            collapse,
        )),
        _ => None,
    };
    let has_header = pop_out_params.is_some();
    let header = pop_out_params.map(|params| {
        let viewed = (viewed_here > 0).then(|| viewed_count(viewed_here, files.len()));
        let branch = header_branch(HeaderBranch {
            summary: summary.clone(),
            shows_project_folder,
            base_label: base_label.clone(),
            base_kind,
            is_custom_base,
        });
        rsx! {
            DetachableSurfaceHeader {
                descriptor: PopOutDescriptor::Changes(params),
                actions: rsx! {
                    {viewed}
                    {mode_button}
                },
                {branch}
            }
        }
    });

    // What git can do here
    let checkout = if is_completed || project_path.is_empty() {
        None
    } else if let Some(task) = &task {
        Some(GitCheckout {
            target: GitActionTarget::Task {
                task_id: task.id.clone(),
            },
            project_id: project_id.clone(),
            project_path: project_path.clone(),
            worktree_path: worktree_path.clone(),
            base_branch: task_git_base(task, &base_branch).to_owned(),
            task: Some(task.clone()),
            session_id: kept.task_session_id.clone(),
        })
    } else {
        git_target.map(|target| GitCheckout {
            target: target.target,
            project_id: target.project_id,
            project_path: project_path.clone(),
            worktree_path: worktree_path.clone(),
            base_branch: base_branch.clone(),
            task: None,
            session_id: target.session_id,
        })
    };
    let git_actions = use_git_actions(checkout.clone(), showing);
    let hear_staging = {
        let reader = Rc::clone(&reader);
        use_callback(move |()| reader.hear_staging())
    };
    let staging_actions = use_staging_actions(
        checkout.filter(|_| shows_groups),
        git_actions.busy.is_some(),
        hear_staging,
    );
    let stage_rows = {
        let (stage, files, staged_files) =
            (staging_actions.stage, files.clone(), staged_files.clone());
        use_callback(move |(paths, is_staged): (GitStageFilesInputPaths, bool)| {
            let paths = match paths {
                // A row of the staged files knows its old path, and what is taken out of the index needs both.
                GitStageFilesInputPaths::List(paths) => {
                    let rows = if is_staged { &files } else { &staged_files };
                    GitStageFilesInputPaths::List(staging_paths(&paths, rows))
                }
                all @ GitStageFilesInputPaths::All(_) => all,
            };
            stage.call((paths, is_staged));
        })
    };
    let staging = staging_actions.available.then(|| FileTreeStaging {
        busy: staging_actions.busy,
        disabled_reason: staging_actions.disabled_reason.clone(),
        stage: stage_rows,
        request_discard: staging_actions.request_discard,
    });
    // A refresh can take a picked file away, or put it in the other group.
    let mut picked_files = use_signal(|| None::<PickedFiles>);
    let stage_target = use_callback(move |target: ChangesStageTarget| {
        let paths = GitStageFilesInputPaths::List(target.paths);
        stage_rows.call((paths, !target.staged));
        picked_files.set(None);
    });
    let pick_files = use_callback(move |picked: Option<PickedFiles>| picked_files.set(picked));
    let live_picked = picked_files().filter(|_| shows_groups).and_then(|picked| {
        let listed = listed.of(picked.group);
        let paths: Vec<String> = picked
            .paths
            .into_iter()
            .filter(|path| has_file(listed, path))
            .collect();
        (!paths.is_empty()).then_some(PickedFiles {
            group: picked.group,
            paths,
        })
    });
    let open_entry = selected_file.as_ref().and_then(|selected| {
        let files = listed.of(selected_group);
        files.iter().find(|file| file.path == *selected).cloned()
    });
    let next_step_staging = staging.clone().map(|staging| {
        let target = match &live_picked {
            Some(picked) => Some(ChangesStageTarget {
                paths: picked.paths.clone(),
                staged: picked.group == ChangesFileGroup::Staged,
            }),
            None => open_entry.as_ref().map(|entry| ChangesStageTarget {
                paths: vec![entry.path.clone()],
                staged: selected_group == ChangesFileGroup::Staged,
            }),
        };
        let changed: HashSet<&str> = files
            .iter()
            .chain(staged_files.iter())
            .map(|file| file.path.as_str())
            .collect();
        ChangesNextStepStaging {
            target,
            staged_count: if shows_groups { staged_files.len() } else { 0 },
            changed_count: changed.len(),
            busy: staging.busy,
            disabled_reason: staging.disabled_reason,
            on_stage: stage_target,
        }
    });

    // What stands in the place of the scope while a commit is selected
    let clear_commit = {
        let reader = Rc::clone(&reader);
        use_callback(move |()| reader.clear_commit())
    };
    let selection_bar = commit.as_ref().map(|commit| {
        let short_hash = match &commit_info {
            Some(info) => info.short_hash.clone(),
            None => commit.chars().take(7).collect(),
        };
        let subject = commit_info.as_ref().map(|info| info.subject.clone());
        let back_label = match (is_completed, scope) {
            (true, _) => t!("Back to all changes"),
            (false, LiveChangesScope::Working) => t!("Back to Working"),
            (false, LiveChangesScope::Branch) => t!("Back to Branch"),
        };
        rsx! {
            div { class: fades_in().then_some("rail-slot-in"),
                CommitSelectionBar {
                    short_hash,
                    subject,
                    back_label,
                    on_close: clear_commit,
                }
            }
        }
    });
    let standalone_bar = |bar: Option<Element>| {
        bar.map(|bar| {
            rsx! {
                div { class: "flex-shrink-0 border-b border-edge px-2 py-1.5", {bar} }
            }
        })
    };

    let select_commit = {
        let reader = Rc::clone(&reader);
        use_callback(move |commit: GitCommitGraphCommit| reader.select_commit(commit))
    };
    let select_history_commit = {
        let reader = Rc::clone(&reader);
        use_callback(move |selected: SelectedHistoryCommit| {
            let SelectedHistoryCommit { path, commit } = selected;
            let GitFileHistoryCommit {
                hash,
                short_hash,
                author_name,
                author_timestamp,
                subject,
            } = commit;
            let commit = GitCommitGraphCommit {
                hash,
                short_hash,
                parents: Vec::new(),
                author_name,
                author_timestamp,
                subject,
                web_url: None,
            };
            reader.select_history_commit(&path, commit);
        })
    };
    let toggle_viewed = {
        let (sessions, id) = (sessions.clone(), entity_id.clone());
        use_callback(move |path: String| sessions.toggle_changes_file_viewed(&id, &path))
    };
    let change_scope = {
        let (sessions, id) = (sessions, entity_id.clone());
        use_callback(move |scope: LiveChangesScope| {
            sessions.set_changes_scope(&id, scope.into());
            picked_files.set(None);
        })
    };
    let change_view_mode = {
        let app = app.clone();
        use_callback(move |mode: kangentic_shared_types::AppConfigDiffViewMode| {
            save_setting(&app, "diffViewMode", mode.as_str());
        })
    };
    let retry = Rc::clone(&reader);
    let shown_content = (reader.content)();
    let nothing = use_hook(|| Shared::new(empty_diff_content()));
    let mut change_focus = reader.change_focus;

    let error = (reader.error)();
    let empty_message = empty_message.filter(|message| !message.is_empty());
    let body = if let Some(error) = error {
        let message = describe_ipc_error(&error, Some(&t!("Failed to load diff")));
        rsx! {
            div { class: "flex flex-col h-full",
                {standalone_bar(selection_bar)}
                div { class: "flex flex-col items-center justify-center flex-1 gap-2 p-4",
                    span { class: "text-xs text-red-400", {message} }
                    button {
                        onclick: move |_| retry.fetch_files(),
                        class: "text-xs px-3 py-1 rounded bg-surface-raised hover:bg-surface-raised/80 text-fg-secondary transition-colors",
                        {t!("Retry")}
                    }
                }
            }
        }
    } else if let Some(message) = empty_message.filter(|_| loaded && listed.is_empty()) {
        rsx! {
            div { class: "flex flex-col h-full",
                {standalone_bar(selection_bar)}
                div { class: "flex items-center justify-center flex-1 text-sm text-fg-disabled", {message} }
            }
        }
    } else {
        let pull_request = live_task
            .filter(|task| filled(&task.pr_url).is_some())
            .map(|task| {
                rsx! {
                    ChangesPullRequestSection {
                        task: (**task).clone(),
                        checks: pr_checks.checks.as_deref().cloned(),
                        open: is_pull_request_open,
                        on_toggle: toggle_pull_request,
                        sending: is_sending(),
                        on_send: send_checks,
                    }
                }
            });
        let history_edge = (task.is_some() && is_history_open).then(|| {
            let is_dragged = dragged_height.is_some();
            edge(Edge {
                class: if is_dragged {
                    "relative h-1 flex-shrink-0 cursor-row-resize transition-colors bg-accent"
                } else {
                    "relative h-1 flex-shrink-0 cursor-row-resize transition-colors bg-edge hover:bg-accent/50"
                },
                around_class: "absolute inset-x-0 -inset-y-1",
                orientation: "horizontal",
                label: t!("Resize history"),
                test_id: "changes-history-resize",
                is_dragged,
                onstart: start_height,
                onreset: reset_height,
            })
        });
        let history_section = task.as_ref().map(|task| {
            let known = history
                .read()
                .as_ref()
                .map(|known| (known.commits.len(), known.truncated));
            rsx! {
                ChangesHistorySection {
                    open: is_history_open,
                    on_toggle: toggle_history,
                    body_height: history_height,
                    commit_count: known.map(|(count, _)| count),
                    truncated: known.is_some_and(|(_, truncated)| truncated),
                    count_scope: if is_completed { CountScope::Task } else { CountScope::Branch },
                    animate_height: dragged_height.is_none(),
                    CommitGraphPanel {
                        project_path: project_path.clone(),
                        worktree_path: worktree_path.clone(),
                        base_branch: base_branch.clone(),
                        task: task.clone(),
                        on_select_commit: select_commit,
                        selected_commit: commit.clone(),
                        compact: true,
                        static_history,
                        on_loaded: move |loaded| history.set(Some(loaded)),
                    }
                }
            }
        });
        let is_width_dragged = dragged_width.is_some();
        let width_edge = edge(Edge {
            class: if is_width_dragged {
                "relative w-1 flex-shrink-0 cursor-col-resize transition-colors bg-accent"
            } else {
                "relative w-1 flex-shrink-0 cursor-col-resize transition-colors bg-edge hover:bg-accent/50"
            },
            around_class: "absolute inset-y-0 -inset-x-1",
            orientation: "vertical",
            label: t!("Resize file list"),
            test_id: "changes-tree-resize",
            is_dragged: is_width_dragged,
            onstart: start_width,
            onreset: reset_width,
        });
        let on_pick_files = (shows_groups && staging.is_some()).then_some(pick_files);
        let diff = match selected_file.clone().filter(|_| !asks_for_commit) {
            Some(file_path) => {
                let review = match (&commit, file_scope) {
                    (Some(commit), _) => commit.as_str(),
                    (None, Some(scope)) => scope.as_str(),
                    (None, None) => "range",
                };
                let content = shown_content.as_ref().map(|shown| shown.content.clone());
                rsx! {
                    DiffErrorBoundary {
                        DiffViewer {
                            content: content.unwrap_or(nothing),
                            file_path,
                            content_file_path: shown_content.map(|shown| shown.file_path),
                            // Another commit has other text at the same height.
                            scroll_key: format!("{}:{review}", scroll_key.as_ref().unwrap_or(&entity_id)),
                            status: open_entry.as_ref().map_or(GitDiffStatus::M, |entry| entry.status),
                            view_mode,
                            on_view_mode_change: change_view_mode,
                            binary: open_entry.as_ref().is_some_and(|entry| entry.binary),
                            is_focused,
                            on_cross_file: cross_file,
                            pending_change_focus: change_focus(),
                            on_pending_change_focus_consumed: move |()| change_focus.set(None),
                            // It reads the file in the folder.
                            blame_eligible: commit.is_none() && !is_completed && file_scope != Some(GitDiffScope::Staged),
                            content_scope,
                            linked_files: LinkedFiles {
                                listed: linkable.listed,
                                open: open_link,
                            },
                            pane_settle_count,
                            line_comments,
                        }
                    }
                }
            }
            None => {
                let message = if asks_for_commit {
                    rsx! {
                        div {
                            class: "flex flex-col items-center justify-center flex-1 gap-2 p-4 text-center",
                            "data-testid": "diff-select-commit",
                            Icon { icon: GIT_COMMIT_HORIZONTAL, size: 22.0, class: "text-fg-disabled" }
                            span { class: "text-sm text-fg-muted", {t!("Select a commit to see its changes")} }
                        }
                    }
                } else if !listed.is_empty() {
                    rsx! {
                        div { class: "flex flex-col items-center justify-center flex-1 gap-2 p-4 text-center",
                            Icon { icon: MOUSE_POINTER_CLICK, size: 22.0, class: "text-fg-disabled" }
                            span { class: "text-sm text-fg-muted", {t!("Select a file to view changes")} }
                            if !next_file_combo.is_empty() {
                                span { class: "text-xs text-fg-faint",
                                    {t!("{nextFileCombo} - next changed file", nextFileCombo = next_file_combo)}
                                }
                            }
                        }
                    }
                } else if loaded {
                    // It says where it looked, because the changes may be in the other scope.
                    let message = match (&commit, is_completed, scope) {
                        (Some(_), _, _) => t!("This commit changed no files"),
                        (None, true, _) => t!("No files changed"),
                        (None, false, LiveChangesScope::Branch) => {
                            t!("No changes vs {baseLabel}", baseLabel = base_label.as_str())
                        }
                        (None, false, LiveChangesScope::Working) => t!("No uncommitted changes"),
                    };
                    rsx! {
                        div {
                            class: "flex flex-col items-center justify-center flex-1 gap-2 p-4 text-center",
                            "data-testid": "diff-no-changes",
                            Icon { icon: CHECK, size: 22.0, class: "text-fg-disabled" }
                            span { class: "text-sm text-fg-muted", {message} }
                        }
                    }
                } else {
                    rsx! {
                        div { class: "flex-1" }
                    }
                };
                rsx! {
                    div { class: "flex flex-col h-full",
                        div {
                            class: "flex items-center gap-2 px-3 py-1.5 border-b border-edge flex-shrink-0",
                            "data-testid": "diff-toolbar-no-file",
                            div { class: "ml-auto flex items-center gap-1", DiffViewOptionsMenu {} }
                        }
                        {message}
                    }
                }
            }
        };
        let (keeps_row, keeps_rail) = (panel_row, rail);
        rsx! {
            div { class: "flex flex-col h-full",
                div {
                    class: "flex-1 min-h-0 flex",
                    onmounted: move |event| keeps_row.keep(&event),
                    div {
                        class: "flex-shrink-0 overflow-hidden flex flex-col",
                        style: "width: {rail_width}",
                        onmounted: move |event| keeps_rail.keep(&event),
                        div { class: "flex-1 min-h-0",
                            FileTreePanel {
                                files,
                                staged_files: shows_groups.then_some(staged_files),
                                selected_file,
                                selected_group,
                                on_select: select_file,
                                picked_files: live_picked,
                                on_pick_files,
                                staging,
                                total_insertions: insertions,
                                total_deletions: deletions,
                                branch_summary: summary,
                                show_branch_header: !has_header,
                                shows_project_folder,
                                viewed_files,
                                on_toggle_viewed: toggle_viewed,
                                scope: live_scope.filter(|_| commit.is_none()),
                                on_scope_change: (commit.is_none() && !is_completed).then_some(change_scope),
                                selection: selection_bar,
                                base_label,
                                base_label_custom: is_custom_base,
                                base_label_kind: base_kind,
                                loaded,
                                // The files of a finished task may be in no folder.
                                worktree_path: worktree_path.filter(|_| !is_completed),
                                project_path: (!is_completed).then_some(project_path),
                                on_select_history_commit: (!is_completed).then_some(select_history_commit),
                                on_open_in_new_window: opens_files.then_some(open_file_window),
                            }
                        }
                        {pull_request}
                        {history_edge}
                        {history_section}
                    }
                    {width_edge}
                    div { class: "flex-1 min-h-0 min-w-0", {diff} }
                }
            }
        }
    };

    rsx! {
        div { class: "flex flex-col h-full min-h-0",
            {header}
            ChangesNextStep { git: git_actions.clone(), staging: next_step_staging }
            {git_actions.dialogs}
            {staging_actions.dialogs}
            div { class: "flex-1 min-h-0", {body} }
        }
    }
}
