//! The list of every finished task, to look for one, put it back on the board or delete it.

use std::collections::HashSet;

use dioxus::prelude::*;
use indexmap::{IndexMap, IndexSet};
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{ConfigPatch, Number, SessionSummary, Task, TaskUnarchiveInput};
use kangentic_ui_board::board_page::use_board_page;
use kangentic_ui_board::open::CompletedTab;
use kangentic_ui_board::task_menus::archived_task_context_menu::ArchivedTaskContextMenu;
use kangentic_ui_common::dialogs::base_dialog::BaseDialog;
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_common::layout::data_table::{DataTable, SortDirection, TableFn};
use kangentic_ui_common::overlays::context_menu_placement::Pointer;
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CLIPBOARD_LIST, LOADER_CIRCLE, SEARCH};
use kangentic_ui_stores_board::screen::{BOARD, Life, use_effect_on, use_shown};
use kangentic_ui_stores_board::{Ids, Rows, Shared, Subscription};
use kangentic_ui_utils_board::format::format_session::format_cost;
use kangentic_ui_utils_board::format::format_tokens::format_token_count;
use kangentic_window_api::messages::sessions::ListSummaries;
use serde_json::{Map, Value};

use crate::bulk_toolbar::BulkToolbar;
use crate::use_completed_columns::{ColumnsInput, TaskRow, use_completed_columns};

type Summaries = Shared<IndexMap<String, Shared<SessionSummary>>>;

/// The menu of a right click on a row.
#[derive(Clone, PartialEq)]
struct RowMenu {
    position: Pointer,
    task: Shared<Task>,
}

/// What the sessions of the rows come to together.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Totals {
    cost: f64,
    tokens: f64,
    files_changed: f64,
    lines_added: f64,
    lines_removed: f64,
}

impl Totals {
    fn of(rows: &[TaskRow]) -> Self {
        let (mut totals, mut input, mut output) = (Self::default(), 0.0, 0.0);
        for summary in rows.iter().filter_map(|row| row.summary.as_ref()) {
            totals.cost += summary.total_cost_usd.get();
            input += summary.total_input_tokens.get();
            output += summary.total_output_tokens.get();
            totals.files_changed += summary.files_changed.get();
            totals.lines_added += summary.lines_added.get();
            totals.lines_removed += summary.lines_removed.get();
        }
        totals.tokens = input + output;
        totals
    }
}

fn rows_of(tasks: &Rows<Task>, search_query: &str, summaries: &Summaries) -> Vec<TaskRow> {
    // Only a search of nothing but spaces is none. Spaces around a word count.
    let query = (!js::trim(search_query).is_empty()).then(|| search_query.to_lowercase());
    let is_shown = |task: &&Shared<Task>| {
        query.as_ref().is_none_or(|query| {
            task.title.to_lowercase().contains(query)
                || task.description.to_lowercase().contains(query)
        })
    };
    let row = |task: &Shared<Task>| TaskRow {
        task: task.clone(),
        summary: summaries.get(&task.id).cloned(),
    };
    tasks.iter().filter(is_shown).map(row).collect()
}

fn skip_delete_confirm() -> ConfigPatch {
    ConfigPatch(Map::from_iter([(
        "skipDeleteConfirm".to_owned(),
        Value::Bool(true),
    )]))
}

fn divider() -> Element {
    rsx! {
        span { class: "text-edge", "|" }
    }
}

#[component]
fn Footer(totals: Totals, filtered_count: usize, total_count: Number) -> Element {
    let is_filtered = Number::from(filtered_count) != total_count;
    let (added, removed) = (
        Number::new(totals.lines_added),
        Number::new(totals.lines_removed),
    );
    rsx! {
        div { class: "flex items-center gap-4 text-xs text-fg-muted tabular-nums bg-surface-inset/40 -mx-4 -my-3 px-4 py-3",
            span {
                if is_filtered {
                    {t!(
                        "{filteredCount} of {archivedTotalCount, plural, one {# task} other {# tasks}}",
                        filteredCount = filtered_count,
                        archivedTotalCount = total_count.get()
                    )}
                } else {
                    {t!(
                        "{filteredCount, plural, one {# task} other {# tasks}}",
                        filteredCount = filtered_count
                    )}
                }
            }
            {divider()}
            span { {t!("{totalCostText} total cost", totalCostText = format_cost(totals.cost))} }
            {divider()}
            span { {t!("{tokenCountText} tokens", tokenCountText = format_token_count(totals.tokens))} }
            {divider()}
            span {
                {t!(
                    "{totalFilesChanged, plural, one {# file changed} other {# files changed}}",
                    totalFilesChanged = totals.files_changed
                )}
            }
            {divider()}
            span {
                span { class: "text-green-400/70", "+" "{added}" }
                " "
                span { class: "text-red-400/70", "-" "{removed}" }
            }
        }
    }
}

/// How far a deletion of several tasks is.
#[component]
fn DeleteProgress(completed: Number, total: Number, failures: usize) -> Element {
    rsx! {
        div {
            class: "absolute bottom-4 left-1/2 -translate-x-1/2 z-30 bg-surface-raised border border-edge rounded-lg shadow-xl px-4 py-2.5 flex items-center gap-3 min-w-[280px]",
            "data-testid": "bulk-delete-progress",
            role: "status",
            "aria-live": "polite",
            div { class: "w-4 h-4 border-2 border-edge border-t-accent rounded-full animate-spin" }
            span { class: "text-sm text-fg-muted font-medium tabular-nums",
                {t!(
                    "Deleting {deleteCompleted} of {deleteTotal}",
                    deleteCompleted = completed.get(),
                    deleteTotal = total.get()
                )}
                if failures > 0 {
                    span { class: "text-red-400 ml-2",
                        {t!("({deleteFailureCount} failed)", deleteFailureCount = failures)}
                    }
                }
            }
        }
    }
}

#[component]
pub fn CompletedTasksDialog(onclose: EventHandler<()>) -> Element {
    let page = use_board_page();
    let archived_tasks = use_shown(&BOARD, (), |state, ()| state.open_archived_tasks());
    let archived_total_count = use_shown(&BOARD, (), |state, ()| state.open_archived_count());
    let archived_fully_loaded = use_shown(&BOARD, (), |state, ()| state.archived_fully_loaded);
    let swimlanes = use_shown(&BOARD, (), |state, ()| state.open_lanes());
    let progress = use_shown(&BOARD, (), |state, ()| state.bulk_delete_progress.clone());
    let current_project_id = use_store(page.projects.store(), |state| {
        state.current_id().map(str::to_owned)
    });

    let mut summaries = use_signal(|| Shared::new(IndexMap::new()));
    // For which project the archive could not be read. Its spinner stops too.
    let mut archive_load_failed_for = use_signal(|| None::<String>);
    let is_loading = !archived_fully_loaded && archive_load_failed_for() != current_project_id;
    let mut search_query = use_signal(String::new);
    // In the order they were picked, which is the order they are sent in. As in the original, a task that a search
    // hides stays selected, so "Delete" takes it too.
    let mut selected_ids = use_signal(|| Ids::new(IndexSet::new()));
    let mut restore_popover_id = use_signal(|| None::<String>);
    let mut pending_delete_id = use_signal(|| None::<String>);
    let mut is_bulk_delete_pending = use_signal(|| false);
    let mut row_menu = use_signal(|| None::<RowMenu>);

    // The board otherwise has only the newest finished tasks. It keeps all of them for as long as somebody looks.
    use_effect_on((), {
        let board = page.board.clone();
        move |()| {
            board.set(|state| state.acquire_archive_view());
            Subscription::new(move || {
                board.set(|state| state.release_archive_view());
            })
        }
    });
    use_effect_on(current_project_id.clone(), {
        let page = page.clone();
        move |project_id| {
            let life = Life::default();
            if !page.board.get().archived_fully_loaded {
                let (loaded, life, project_id) = (
                    page.board.load_archived_tasks(),
                    life.clone(),
                    project_id.clone(),
                );
                drop(page.start(async move {
                    // The rows that are there stay.
                    if loaded.await.is_err() && !life.is_over() {
                        archive_load_failed_for.set(project_id);
                    }
                }));
            }
            life.end_on_drop()
        }
    });
    use_effect_on(archived_tasks.len(), {
        let page = page.clone();
        move |_| {
            let life = Life::default();
            let (asked, lives) = (page.ask(ListSummaries {}), life.clone());
            drop(page.start(async move {
                // Without an answer the rows show no numbers.
                if let Ok(result) = asked.await
                    && !lives.is_over()
                {
                    let result = result.into_iter();
                    let result = result.map(|(task_id, summary)| (task_id, Shared::new(summary)));
                    summaries.set(Shared::new(result.collect()));
                }
            }));
            life.end_on_drop()
        }
    });

    let mut unselect = move |task_id: &str| {
        let next = selected_ids.peek().with(|ids| {
            ids.shift_remove(task_id);
        });
        selected_ids.set(next);
    };
    let toggle_select = use_callback(move |task_id: String| {
        let next = selected_ids.peek().with(|ids| {
            if !ids.shift_remove(&task_id) {
                ids.insert(task_id);
            }
        });
        selected_ids.set(next);
    });
    let toggle_select_all = use_callback(move |shown_ids: Vec<String>| {
        let is_all = {
            let selected = selected_ids.peek();
            shown_ids.iter().all(|id| selected.contains(id))
        };
        let next = if is_all { Vec::new() } else { shown_ids };
        selected_ids.set(Ids::new(next.into_iter().collect()));
    });

    let restore = use_callback({
        let board = page.board.clone();
        move |(id, target_swimlane_id): (String, String)| {
            restore_popover_id.set(None);
            unselect(&id);
            drop(board.unarchive_task(TaskUnarchiveInput {
                id,
                target_swimlane_id,
                position: None,
            }));
        }
    });
    let delete = use_callback({
        let page = page.clone();
        move |task_id: String| {
            if page.configs.get().config.skip_delete_confirm {
                drop(page.board.delete_archived_task(&task_id));
                unselect(&task_id);
            } else {
                pending_delete_id.set(Some(task_id));
            }
        }
    });
    let confirm_delete = use_callback({
        let page = page.clone();
        move |dont_ask_again: bool| {
            let pending = pending_delete_id.peek().clone();
            if let Some(task_id) = pending {
                drop(page.board.delete_archived_task(&task_id));
                unselect(&task_id);
                if dont_ask_again {
                    drop(page.configs.update_config(skip_delete_confirm()));
                }
            }
            pending_delete_id.set(None);
        }
    });
    let bulk_restore = use_callback({
        let board = page.board.clone();
        move |swimlane_id: String| {
            // A selected task can have left the archive, or this board, by itself.
            let ids: Vec<String> = {
                let (state, selected) = (board.get(), selected_ids.peek());
                let listed = state.open_archived_tasks();
                let archived = listed.iter().map(|task| task.id.as_str());
                let archived: HashSet<&str> = archived.collect();
                let is_archived = |id: &&String| archived.contains(id.as_str());
                selected.iter().filter(is_archived).cloned().collect()
            };
            if ids.is_empty() {
                return;
            }
            selected_ids.set(Ids::new(IndexSet::new()));
            drop(board.bulk_unarchive_tasks(ids, &swimlane_id));
        }
    });
    let mut delete_selected = {
        let board = page.board.clone();
        move || {
            // Unlike a restore, the original sends a task here that has left the archive by itself.
            let ids = selected_ids.peek().iter().cloned().collect();
            selected_ids.set(Ids::new(IndexSet::new()));
            drop(board.bulk_delete_archived_tasks(ids));
        }
    };
    let bulk_delete = use_callback({
        let (page, mut delete_selected) = (page.clone(), delete_selected.clone());
        move |()| {
            if page.configs.get().config.skip_delete_confirm {
                delete_selected();
            } else {
                is_bulk_delete_pending.set(true);
            }
        }
    });
    let confirm_bulk_delete = use_callback({
        let page = page.clone();
        move |dont_ask_again: bool| {
            delete_selected();
            if dont_ask_again {
                drop(page.configs.update_config(skip_delete_confirm()));
            }
            is_bulk_delete_pending.set(false);
        }
    });
    let toggle_restore_popover = use_callback(move |task_id: String| {
        let is_open = restore_popover_id.peek().as_ref() == Some(&task_id);
        restore_popover_id.set((!is_open).then_some(task_id));
    });
    let close_restore_popover = use_callback(move |()| restore_popover_id.set(None));
    // The task's window opens under this dialog, so the dialog closes.
    let view_detail = use_callback({
        let page = page.clone();
        move |task_id: String| {
            if page
                .board
                .get()
                .archived_tasks
                .iter()
                .any(|task| task.id == task_id)
            {
                page.open_detail(&task_id, false);
                onclose.call(());
            }
        }
    });
    let open_completed = use_callback({
        let page = page.clone();
        move |(task_id, tab): (String, CompletedTab)| {
            page.others.open_completed_task(&task_id, tab);
            onclose.call(());
        }
    });

    let columns = use_completed_columns(ColumnsInput {
        others: page.others.clone(),
        selected_ids: selected_ids(),
        swimlanes: swimlanes.clone(),
        restore_popover_id: restore_popover_id(),
        toggle_select,
        toggle_select_all,
        toggle_restore_popover,
        close_restore_popover,
        restore,
        delete,
        view_detail,
    });
    let row_key = use_hook(|| TableFn::new(|row: &TaskRow| row.task.id.clone()));
    let (rows, totals) = use_memo_with(
        (archived_tasks, search_query(), summaries()),
        |(tasks, search_query, summaries)| {
            let rows = rows_of(tasks, search_query, summaries);
            let totals = Totals::of(&rows);
            (rows, totals)
        },
    );
    let filtered_count = rows.len();
    let selected_count = selected_ids.read().len();
    let query = search_query();
    let empty_message = if query.is_empty() {
        t!("No completed tasks yet")
    } else {
        t!(
            "No tasks match \"{searchQuery}\"",
            searchQuery = query.clone()
        )
    };

    let header = rsx! {
        div { class: "flex items-center gap-3 px-4 py-3",
            Icon { icon: CLIPBOARD_LIST, size: 18.0, class: "text-fg-muted" }
            h3 { class: "text-base font-semibold text-fg flex items-center gap-2",
                {t!("Completed Tasks ({archivedTotalCount})", archivedTotalCount = archived_total_count.get())}
                if is_loading {
                    Icon {
                        icon: LOADER_CIRCLE,
                        size: 14.0,
                        class: "animate-spin text-fg-disabled",
                        "data-testid": "archive-loading",
                    }
                }
            }
            div { class: "flex-1" }
            div { class: "relative",
                Icon {
                    icon: SEARCH,
                    size: 14.0,
                    class: "absolute left-2.5 top-1/2 -translate-y-1/2 text-fg-disabled",
                }
                input {
                    r#type: "text",
                    value: query,
                    oninput: move |event| search_query.set(event.value()),
                    placeholder: t!("Search tasks..."),
                    class: "w-64 bg-surface/50 border border-edge/50 rounded-md text-sm text-fg placeholder-fg-muted pl-8 pr-3 py-1.5 outline-none focus:border-edge-input",
                    "data-testid": "completed-tasks-search",
                }
            }
        }
    };
    let menu = row_menu().map(|RowMenu { position, task }| {
        let id = task.id.clone();
        let (opened, talked, changed, restored) = (id.clone(), id.clone(), id.clone(), id.clone());
        rsx! {
            ArchivedTaskContextMenu {
                position,
                task,
                swimlanes: swimlanes.clone(),
                onopen: move |()| view_detail.call(opened.clone()),
                onviewconversation: move |()| {
                    open_completed.call((talked.clone(), CompletedTab::Conversation));
                },
                onshowchanges: move |()| open_completed.call((changed.clone(), CompletedTab::Changes)),
                onrestoreto: move |swimlane_id| restore.call((restored.clone(), swimlane_id)),
                ondelete: move |()| delete.call(id.clone()),
                onclose: move |()| row_menu.set(None),
            }
        }
    });

    rsx! {
        BaseDialog {
            onclose,
            class: "w-[90vw] max-w-[1400px] h-[85vh]",
            raw_body: true,
            test_id: "completed-tasks-dialog",
            header,
            footer: rsx! {
                Footer { totals, filtered_count, total_count: archived_total_count }
            },
            div { class: "relative flex-1 min-h-0 flex flex-col",
                DataTable {
                    columns,
                    data: rows,
                    row_key,
                    onrowclick: move |row: TaskRow| toggle_select.call(row.task.id.clone()),
                    onrowcontextmenu: move |(row, event): (TaskRow, MouseEvent)| {
                        let at = event.client_coordinates();
                        row_menu.set(Some(RowMenu {
                            position: Pointer { x: at.x, y: at.y },
                            task: row.task,
                        }));
                    },
                    default_sort_key: "completed",
                    default_sort_direction: SortDirection::Desc,
                    empty_message,
                    row_test_id: "completed-task-row",
                    virtualized: true,
                }
                if selected_count > 0 && progress.is_none() {
                    BulkToolbar {
                        selected_count,
                        swimlanes,
                        onrestore: bulk_restore,
                        ondelete: bulk_delete,
                    }
                }
                if let Some(progress) = progress {
                    DeleteProgress {
                        completed: progress.completed,
                        total: progress.total,
                        failures: progress.failures.len(),
                    }
                }
            }
        }
        {menu}
        if pending_delete_id.read().is_some() {
            ConfirmDialog {
                title: t!("Delete completed task"),
                message: rsx! {
                    p {
                        {t!("This will permanently delete the task, its session history, and any associated worktree.")}
                    }
                    p { class: "text-red-400 font-medium", {t!("This action cannot be undone.")} }
                },
                confirm_label: t!("Delete"),
                variant: ConfirmVariant::Danger,
                show_dont_ask_again: true,
                onconfirm: confirm_delete,
                oncancel: move |()| pending_delete_id.set(None),
            }
        }
        if is_bulk_delete_pending() {
            ConfirmDialog {
                title: t!(
                    "{selectedCount, plural, one {Delete # completed task} other {Delete # completed tasks}}",
                    selectedCount = selected_count
                ),
                message: rsx! {
                    p {
                        {t!(
                            "{selectedCount, plural, one {This will permanently delete # task, its session history, and any associated worktrees.} other {This will permanently delete # tasks, their session history, and any associated worktrees.}}",
                            selectedCount = selected_count
                        )}
                    }
                    p { class: "text-red-400 font-medium", {t!("This action cannot be undone.")} }
                },
                confirm_label: t!(
                    "{selectedCount, plural, one {Delete # task} other {Delete # tasks}}",
                    selectedCount = selected_count
                ),
                variant: ConfirmVariant::Danger,
                show_dont_ask_again: true,
                onconfirm: confirm_bulk_delete,
                oncancel: move |()| is_bulk_delete_pending.set(false),
            }
        }
    }
}
