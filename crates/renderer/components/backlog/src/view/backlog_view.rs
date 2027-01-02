//! The list of the backlog. What searches and filters it is in the toolbar over it, and writes to the same store.

use crate::view::use_backlog_drag_drop::use_backlog_drag_drop;
use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{BacklogTask, ImportSource};
use kangentic_ui_common::asking::go_on;
use kangentic_ui_common::layout::data_table::{
    DATA_TABLE_GRIP_WIDTH_PX, DataTable, TableFn, column_cell_props,
};
use kangentic_ui_common::page;
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::collision::closest_center;
use kangentic_ui_kit::drag::{
    AutoScroll, Direction, DragArea, DragEvent, DragId, DragOverlay, Point, SortableList,
};
use kangentic_ui_kit::icon::{GRIP_VERTICAL, INBOX, PLUS};
use kangentic_ui_stores::backlog::{Backlog, BacklogState};
use kangentic_ui_stores::projects::ProjectsState;
use kangentic_ui_stores::toasts::{Callback as ToastCallback, NewToast};
use kangentic_ui_stores_board::board::{
    arrived_on_board_message, is_move_destination, move_targets_of,
};
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_stores_board::window::ToastVariant;
use kangentic_ui_stores_board::{Rows, Shared};
use kangentic_ui_utils_board::input::dnd_accessibility::DRAG_START_DISTANCE_PX;
use web_sys::{
    Element as WebElement, ScrollBehavior, ScrollIntoViewOptions, ScrollLogicalPosition,
};

use crate::import::import_popover::ImportPopover;
use crate::stores::{BacklogStores, use_backlog_stores};
use crate::view::backlog_bulk_toolbar::BacklogBulkToolbar;
use crate::view::backlog_context_menu::{BacklogContextMenu, MENU_TRIGGER_GAP_PX, MenuAlign};
use crate::view::use_backlog_columns::{
    BacklogColumn, ColumnsInput, backlog_min_table_width, use_backlog_columns,
};

/// More rows than this and a drag at the edge scrolls the list.
const SCROLLS_PAST_ROWS: usize = 15;

/// The menu of a row.
#[derive(Clone, PartialEq)]
struct RowMenu {
    position: (f64, f64),
    item: Shared<BacklogTask>,
    /// The row's button, when that opened it. The menu then acts on this row alone, whatever is selected.
    button: Option<WebElement>,
}

fn matches_query(item: &BacklogTask, query: &str) -> bool {
    let has = |text: &str| text.to_lowercase().contains(query);
    has(&item.title) || has(&item.description) || item.labels.iter().any(|label| has(label))
}

/// The tasks the search and both filters leave.
#[must_use]
pub fn filtered_items(state: &BacklogState) -> Rows<BacklogTask> {
    let query = js::trim(&state.search_query).to_lowercase();
    let (priorities, labels) = (&state.priority_filters, &state.label_filters);
    if query.is_empty() && priorities.is_empty() && labels.is_empty() {
        return state.items.clone();
    }
    let is_shown = |item: &&Shared<BacklogTask>| {
        let has_priority = || {
            let priority = item.priority.as_i64();
            priority.is_some_and(|priority| priorities.contains(&priority))
        };
        (query.is_empty() || matches_query(item, &query))
            && (priorities.is_empty() || has_priority())
            && (labels.is_empty() || item.labels.iter().any(|label| labels.contains(label)))
    };
    Shared::new(state.items.iter().filter(is_shown).cloned().collect())
}

/// Shows the task the search over everything found: its row in view, and its window open. A search that hides it
/// ends.
fn use_scroll_to_item(backlog: &Backlog) {
    let of = use_store(backlog.store(), |state| {
        let query = state.search_query.clone();
        (
            state.scroll_to_backlog_id.clone(),
            state.hydrated,
            state.items.clone(),
            query,
        )
    });
    let backlog = backlog.clone();
    use_effect_on(of, move |(id, hydrated, items, _)| {
        let Some(id) = id.clone().filter(|id| *hydrated && !id.is_empty()) else {
            return;
        };
        let matched = items.iter().find(|item| item.id == id).cloned();
        backlog.set(|state| {
            state.scroll_to_backlog_id = None;
            if let Some(matched) = matched {
                state.search_query.clear();
                state.editing_item = Some(matched);
            }
        });
        page::next_frame(move || {
            let row = page::document().and_then(|document| {
                document
                    .query_selector(&format!("[data-row-id=\"{id}\"]"))
                    .ok()?
            });
            if let Some(row) = row {
                let options = ScrollIntoViewOptions::new();
                options.set_block(ScrollLogicalPosition::Center);
                options.set_behavior(ScrollBehavior::Smooth);
                row.scroll_into_view_with_scroll_into_view_options(&options);
            }
        });
    });
}

/// Moves items to a column. The open board shows what arrives there. Another one is out of sight, so a toast says
/// where the tasks went.
fn promote_to(stores: &BacklogStores, ids: Vec<String>, swimlane_id: String) {
    let (board, projects) = (stores.board.get(), stores.projects.get());
    let boards = projects.open_project_boards();
    let project_id = projects.current_id().map(str::to_owned);
    let promoted = stores.backlog.promote_items(ids, &swimlane_id);
    let (toasts, open_task) = (stores.toasts.clone(), stores.open_task.clone());
    drop(go_on(async move {
        // The store has told of a failure.
        let Ok(created) = promoted.await else {
            return;
        };
        let titles: Vec<&str> = created.iter().map(|task| task.title.as_str()).collect();
        let (from, lanes) = (board.open_board(), &board.swimlanes);
        let Some(message) = arrived_on_board_message(&titles, from, &swimlane_id, lanes, &boards)
        else {
            return;
        };
        let (title, only_task) = match created.as_slice() {
            [task] => (t!("Task moved"), Some(task.id.clone())),
            _ => (t!("Tasks moved"), None),
        };
        let mut toast = NewToast::timed(ToastVariant::Success, title, message);
        toast.on_open = project_id.zip(only_task).map(|(project_id, task_id)| {
            ToastCallback::new(move || open_task(&project_id, &task_id))
        });
        toasts.add_toast(toast);
    }));
}

/// The row that follows the pointer.
fn dragged_row(columns: &[BacklogColumn], item: &Shared<BacklogTask>) -> Element {
    let cells = columns.iter().map(|column| {
        let props = column_cell_props(column);
        let content = column.render.call(item);
        rsx! {
            td { class: props.class, style: props.style, {content} }
        }
    });
    rsx! {
        table { class: "w-full table-fixed text-sm bg-surface-raised border border-edge rounded shadow-lg opacity-90",
            tbody {
                tr {
                    td { class: "px-1 py-2.5", width: "{DATA_TABLE_GRIP_WIDTH_PX}px",
                        div { class: "flex items-center justify-center text-fg-disabled",
                            Icon { icon: GRIP_VERTICAL, size: 14.0 }
                        }
                    }
                    {cells}
                }
            }
        }
    }
}

/// What stands in place of a list with nothing in it.
#[component]
fn EmptyBacklog(onnew: EventHandler<()>, onimport: EventHandler<ImportSource>) -> Element {
    rsx! {
        div { class: "flex flex-col items-center justify-center h-full text-fg-faint gap-4",
            Icon { icon: INBOX, size: 48.0, stroke_width: 1.0 }
            div { class: "text-center",
                div { class: "text-lg font-medium text-fg-muted", {t!("Backlog is empty")} }
                div { class: "text-sm mt-1",
                    {t!("Create or import items to stage work before promoting to the board")}
                }
            }
            div { class: "flex items-center gap-3 mt-2",
                button {
                    r#type: "button",
                    onclick: move |_| onnew.call(()),
                    class: "flex items-center gap-1.5 px-4 py-1.5 text-sm font-medium bg-accent-emphasis hover:bg-accent text-accent-on rounded transition-colors",
                    Icon { icon: PLUS, size: 14.0 }
                    {t!("Create your first task")}
                }
                ImportPopover { open_import_dialog: move |source| onimport.call(source) }
            }
        }
    }
}

/// The list, with what can be done to its rows.
#[component]
pub fn BacklogView() -> Element {
    let stores = use_backlog_stores();
    let backlog = stores.backlog.clone();
    let hydrated = use_store(backlog.store(), |state| state.hydrated);
    let items = use_store(backlog.store(), |state| state.items.clone());
    let selected_ids = use_store(backlog.store(), |state| state.selected_ids.clone());
    let is_filtered = use_store(backlog.store(), |state| {
        !state.search_query.is_empty()
            || !state.priority_filters.is_empty()
            || !state.label_filters.is_empty()
    });
    let filters = use_store(backlog.store(), |state| {
        (
            state.search_query.clone(),
            state.priority_filters.clone(),
            state.label_filters.clone(),
        )
    });
    let shown_items = use_memo_with((items.clone(), filters), |_| filtered_items(&backlog.get()));
    // The backlog is the project's, so an item can go to any of its boards.
    let lanes = use_store(stores.board.store(), |state| {
        (
            state.swimlanes.clone(),
            state.open_board().map(str::to_owned),
        )
    });
    let boards = use_store(&stores.projects, ProjectsState::open_project_boards);
    let targets = use_memo_with((lanes, boards), |((lanes, board_id), boards)| {
        move_targets_of(lanes, boards, board_id.as_deref(), is_move_destination)
    });
    let configs = stores.configs.store();
    let label_colors = use_store(configs, |state| state.config.backlog.label_colors.clone());
    let priority_level_count = use_store(configs, |state| state.config.backlog.priorities.len());

    let mut row_menu = use_signal(|| None::<RowMenu>);
    // A list sorted by a column has no order to drag a row to.
    let mut is_column_sorted = use_signal(|| false);
    use_scroll_to_item(&backlog);

    let move_to_board = use_callback({
        let stores = stores.clone();
        move |(ids, swimlane_id): (Vec<String>, String)| {
            if !ids.is_empty() {
                promote_to(&stores, ids, swimlane_id);
            }
        }
    });
    let edit = use_callback({
        let backlog = backlog.clone();
        move |id: String| {
            let item = backlog
                .get()
                .items
                .iter()
                .find(|item| item.id == id)
                .cloned();
            if let Some(item) = item {
                backlog.set(|state| state.editing_item = Some(item));
            }
        }
    });
    let delete = use_callback({
        let stores = stores.clone();
        move |id: String| {
            if stores.configs.get().config.skip_delete_confirm {
                drop(stores.backlog.delete_item(&id));
            } else {
                stores
                    .backlog
                    .set(|state| state.pending_delete_id = Some(id));
            }
        }
    });
    let delete_selected = use_callback({
        let stores = stores.clone();
        move |()| {
            if stores.configs.get().config.skip_delete_confirm {
                let ids = stores.backlog.get().selected_ids.iter().cloned().collect();
                drop(stores.backlog.bulk_delete(ids));
            } else {
                stores.backlog.set(|state| state.pending_bulk_delete = true);
            }
        }
    });
    let toggle_selected = use_callback({
        let backlog = backlog.clone();
        move |id: String| {
            backlog.set(|state| state.toggle_selected(&id));
        }
    });
    let select_all = use_callback({
        let backlog = backlog.clone();
        move |ids: Vec<String>| {
            backlog.set(|state| state.select_all(&ids));
        }
    });
    let open_context_menu = use_callback({
        let backlog = backlog.clone();
        move |(item, event): (Shared<BacklogTask>, MouseEvent)| {
            // A right-click on a row that is not selected selects that row alone.
            if !backlog.get().selected_ids.contains(&item.id) {
                backlog.set(|state| {
                    state.clear_selection();
                    state.toggle_selected(&item.id);
                });
            }
            let at = event.client_coordinates();
            row_menu.set(Some(RowMenu {
                position: (at.x, at.y),
                item,
                button: None,
            }));
        }
    });
    let open_row_menu = use_callback({
        let backlog = backlog.clone();
        move |(id, button): (String, WebElement)| {
            let Some(item) = backlog
                .get()
                .items
                .iter()
                .find(|item| item.id == id)
                .cloned()
            else {
                return;
            };
            let anchor = button.get_bounding_client_rect();
            let is_open = row_menu
                .peek()
                .as_ref()
                .is_some_and(|menu| menu.button.is_some() && menu.item.id == id);
            row_menu.set((!is_open).then(|| RowMenu {
                position: (anchor.right(), anchor.bottom() + MENU_TRIGGER_GAP_PX),
                item,
                button: Some(button),
            }));
        }
    });

    let menu = row_menu();
    let menu_item_id = menu
        .as_ref()
        .filter(|menu| menu.button.is_some())
        .map(|menu| menu.item.id.clone());
    let columns = use_backlog_columns(ColumnsInput {
        selected_ids: selected_ids.clone(),
        label_colors,
        priority_level_count,
        menu_item_id,
        toggle_selected,
        select_all,
        open_row_menu,
    });
    let row_key = use_hook(|| TableFn::new(|item: &Shared<BacklogTask>| item.id.clone()));
    let drag = use_backlog_drag_drop(&backlog);
    let mut held = use_hook(|| CopyValue::new(None::<(Shared<BacklogTask>, Vec<BacklogColumn>)>));

    if !hydrated {
        return VNode::empty();
    }

    let can_drag = !is_column_sorted();
    let content = if items.is_empty() {
        let (opens, imports) = (backlog.clone(), backlog.clone());
        rsx! {
            EmptyBacklog {
                onnew: move |()| {
                    opens.set(|state| state.show_new_dialog = true);
                },
                onimport: move |source: ImportSource| {
                    imports.set(|state| state.import_source = Some(source.into()));
                },
            }
        }
    } else {
        let ids: Vec<DragId> = shown_items
            .iter()
            .map(|item| item.id.as_str().into())
            .collect();
        let (starts, ends, cancels, shows) = (drag.clone(), drag.clone(), drag.clone(), drag);
        let (dropped_items, dragged_items) = (shown_items.clone(), shown_items.clone());
        let dragged_columns = columns.clone();
        let min_table_width = backlog_min_table_width(&columns, can_drag);
        let selected = selected_ids.clone();
        rsx! {
            DragArea {
                collision: |input| closest_center(&input),
                press_distance: DRAG_START_DISTANCE_PX,
                auto_scroll: AutoScroll {
                    enabled: shown_items.len() > SCROLLS_PAST_ROWS,
                    edge: Point::new(0.0, 0.15),
                    acceleration: 10.0,
                },
                on_start: move |event: DragEvent| starts.start(&event),
                on_end: move |event: DragEvent| ends.end(&event, &dropped_items, &items),
                on_cancel: move |_| cancels.cancel(),
                SortableList { items: ids, direction: Direction::Vertical,
                    DataTable {
                        columns,
                        data: shown_items.to_vec(),
                        row_key,
                        onrowclick: move |item: Shared<BacklogTask>| toggle_selected.call(item.id.clone()),
                        onrowdoubleclick: move |item: Shared<BacklogTask>| edit.call(item.id.clone()),
                        onrowcontextmenu: move |pressed| open_context_menu.call(pressed),
                        empty_message: is_filtered.then(|| t!("No items match your filters")),
                        row_test_id: "backlog-task-row",
                        virtualized: true,
                        sortable_enabled: can_drag,
                        onsortchange: move |key: Option<&'static str>| is_column_sorted.set(key.is_some()),
                        min_table_width,
                    }
                }
                DragOverlay {
                    content: move |id: DragId| {
                        // After the drop the copy slides home as it last was, before the row said "now".
                        let item = shows.active_item(&dragged_items);
                        if let Some(item) = item.filter(|item| *item.id == *id) {
                            held.set(Some((item, dragged_columns.clone())));
                        }
                        let held = held.read();
                        let last = held.as_ref().filter(|(item, _)| *item.id == *id);
                        last.map_or_else(VNode::empty, |(item, columns)| dragged_row(columns, item))
                    },
                    pointer_events: "none",
                }
            }
            if !selected_ids.is_empty() {
                BacklogBulkToolbar {
                    selected_count: selected_ids.len(),
                    targets: targets.clone(),
                    onmovetoboard: move |swimlane_id| {
                        move_to_board.call((selected.iter().cloned().collect(), swimlane_id));
                    },
                    ondelete: move |()| delete_selected.call(()),
                }
            }
        }
    };

    let menu = menu.map(
        |RowMenu {
             position,
             item,
             button,
         }| {
            // A right-click on one of several selected rows acts on all of them.
            let is_multi_select =
                button.is_none() && selected_ids.len() > 1 && selected_ids.contains(&item.id);
            let (moved, edited, deleted) = (item.id.clone(), item.id.clone(), item.id.clone());
            let selected = selected_ids.clone();
            rsx! {
                BacklogContextMenu {
                    position,
                    align: if button.is_some() { MenuAlign::End } else { MenuAlign::Start },
                    trigger: button,
                    targets,
                    selected_count: if is_multi_select { selected.len() } else { 1 },
                    onmovetoboard: move |swimlane_id| {
                        let ids = if is_multi_select {
                            selected.iter().cloned().collect()
                        } else {
                            vec![moved.clone()]
                        };
                        move_to_board.call((ids, swimlane_id));
                    },
                    onedit: move |()| edit.call(edited.clone()),
                    ondelete: move |()| {
                        if is_multi_select {
                            delete_selected.call(());
                        } else {
                            delete.call(deleted.clone());
                        }
                    },
                    onclose: move |()| row_menu.set(None),
                }
            }
        },
    );

    rsx! {
        div { class: "h-full flex flex-col", "data-testid": "backlog-view",
            div { class: "flex-1 min-h-0 relative flex flex-col", {content} }
            {menu}
        }
    }
}
