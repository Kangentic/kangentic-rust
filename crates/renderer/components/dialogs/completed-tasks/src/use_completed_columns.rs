//! The columns of the list of completed tasks.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::{language, t};
use kangentic_shared_types::{SessionSummary, Swimlane, Task};
use kangentic_ui_board::open::BoardOthers;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::layout::data_table::{ColumnAlign, DataTableColumn, SortValue, TableFn};
use kangentic_ui_common::page;
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{ARROW_DOWN, ARROW_UP};
use kangentic_ui_stores_board::{Ids, Rows, Shared};
use kangentic_ui_utils_board::format::format_session::{format_cost, format_span};
use kangentic_ui_utils_board::format::format_tokens::format_token_count;

use crate::row_actions::RowActions;
use crate::stale_task_warning::StaleTaskWarning;
use crate::tooltip::build_tools_tooltip;

/// One finished task, with what its sessions came to. That is missing until it is read, and for a task that never
/// had a session.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskRow {
    pub task: Shared<Task>,
    pub summary: Option<Shared<SessionSummary>>,
}

pub type CompletedColumn = DataTableColumn<TaskRow>;

/// What the cells show and call.
pub struct ColumnsInput {
    /// Has the clock.
    pub others: Rc<dyn BoardOthers>,
    pub selected_ids: Ids,
    pub swimlanes: Rows<Swimlane>,
    pub restore_popover_id: Option<String>,
    pub toggle_select: Callback<String>,
    /// Hears the ids of all rows shown.
    pub toggle_select_all: Callback<Vec<String>>,
    pub toggle_restore_popover: Callback<String>,
    pub close_restore_popover: Callback<()>,
    /// Hears the id of the task and that of the column.
    pub restore: Callback<(String, String)>,
    pub delete: Callback<String>,
    pub view_detail: Callback<String>,
}

fn nothing() -> Element {
    rsx! {
        span { class: "text-fg-disabled", "-" }
    }
}

/// A column of numbers at the right. A row with no summary sorts under every row that has one.
fn number_column(
    key: &'static str,
    label: String,
    width: &'static str,
    value: impl Fn(&SessionSummary) -> f64 + 'static,
    render: impl Fn(&SessionSummary) -> Option<Element> + 'static,
) -> CompletedColumn {
    DataTableColumn {
        align: ColumnAlign::Right,
        width,
        sort_value: Some(TableFn::new(move |row: &TaskRow| {
            let value = row.summary.as_ref().map_or(-1.0, |summary| value(summary));
            Some(SortValue::Number(value))
        })),
        ..DataTableColumn::new(key, label, move |row: &TaskRow| {
            let shown = row.summary.as_ref().and_then(|summary| render(summary));
            shown.unwrap_or_else(nothing)
        })
    }
}

fn number(text: String) -> Element {
    rsx! {
        span { class: "tabular-nums text-fg-secondary", {text} }
    }
}

fn tokens(summary: &SessionSummary) -> Option<Element> {
    let (input, output) = (
        summary.total_input_tokens.get(),
        summary.total_output_tokens.get(),
    );
    (input > 0.0 || output > 0.0).then(|| {
        rsx! {
            span { class: "flex items-center justify-end gap-1.5 tabular-nums text-fg-secondary",
                span { class: "flex items-center gap-0.5",
                    Icon { icon: ARROW_UP, size: 10.0, class: "text-fg-faint" }
                    {format_token_count(input)}
                }
                span { class: "text-fg-disabled", "/" }
                span { class: "flex items-center gap-0.5",
                    Icon { icon: ARROW_DOWN, size: 10.0, class: "text-fg-faint" }
                    {format_token_count(output)}
                }
            }
        }
    })
}

fn tools(summary: &SessionSummary) -> Option<Element> {
    let count = summary.tool_call_count;
    (count.get() != 0.0).then(|| {
        rsx! {
            Tooltip {
                label: build_tools_tooltip(summary),
                draw: move |tip: Vec<Attribute>| rsx! {
                    span { class: "tabular-nums text-fg-secondary", ..tip, "{count}" }
                },
            }
        }
    })
}

fn lines(summary: &SessionSummary) -> Option<Element> {
    let (added, removed) = (summary.lines_added, summary.lines_removed);
    (added.get() > 0.0 || removed.get() > 0.0).then(|| {
        rsx! {
            span { class: "flex items-center justify-end gap-1.5 tabular-nums",
                span { class: "text-green-400/70", "+" "{added}" }
                span { class: "text-red-400/70", "-" "{removed}" }
            }
        }
    })
}

fn title(row: &TaskRow) -> Element {
    let task = &row.task;
    rsx! {
        div { class: "min-w-0",
            div { class: "text-fg font-medium truncate", {task.title.clone()} }
            if !task.description.is_empty() {
                div { class: "text-xs text-fg-faint truncate mt-0.5", {task.description.clone()} }
            }
        }
    }
}

fn completed(row: &TaskRow, others: &dyn BoardOthers) -> Element {
    let archived_at = row
        .task
        .archived_at
        .as_ref()
        .filter(|time| !time.is_empty());
    let Some(archived_at) = archived_at else {
        return nothing();
    };
    let time = others.local_time();
    rsx! {
        span { class: "text-fg-faint text-xs flex items-center justify-end whitespace-nowrap",
            StaleTaskWarning { archived_at: archived_at.clone(), now: time.now }
            {time.format_relative_time(archived_at)}
        }
    }
}

fn select_column(
    selected_ids: Ids,
    toggle_select: Callback<String>,
    toggle_select_all: Callback<Vec<String>>,
) -> CompletedColumn {
    let all_selected = selected_ids.clone();
    DataTableColumn {
        width: "w-[40px]",
        header_render: Some(TableFn::new(move |rows: &[TaskRow]| {
            let is_empty = rows.is_empty();
            let ids: Vec<String> = rows.iter().map(|row| row.task.id.clone()).collect();
            let checked = !is_empty && ids.iter().all(|id| all_selected.contains(id));
            rsx! {
                label { class: "flex items-center justify-center p-1 cursor-pointer",
                    input {
                        r#type: "checkbox",
                        checked,
                        // With no row there is nothing to check. React takes the check away again, and here the
                        // browser is told not to set it.
                        onclick: move |event| {
                            if is_empty {
                                event.prevent_default();
                                toggle_select_all.call(Vec::new());
                            }
                        },
                        onchange: move |_| toggle_select_all.call(ids.clone()),
                        class: "w-3 h-3 accent-accent-fg cursor-pointer",
                        "data-testid": "select-all-checkbox",
                    }
                }
            }
        })),
        ..DataTableColumn::new("select", "", move |row: &TaskRow| {
            let checked = selected_ids.contains(&row.task.id);
            let id = row.task.id.clone();
            rsx! {
                label {
                    class: "flex items-center justify-center p-1 cursor-pointer",
                    onclick: move |event| page::stop(&event),
                    input {
                        r#type: "checkbox",
                        checked,
                        onchange: move |_| toggle_select.call(id.clone()),
                        class: "w-3 h-3 accent-accent-fg cursor-pointer",
                        "data-testid": "completed-task-checkbox",
                    }
                }
            }
        })
    }
}

/// The columns, the same ones for as long as nothing they show has changed.
pub fn use_completed_columns(input: ColumnsInput) -> Vec<CompletedColumn> {
    let ColumnsInput {
        others,
        selected_ids,
        swimlanes,
        restore_popover_id,
        toggle_select,
        toggle_select_all,
        toggle_restore_popover,
        close_restore_popover,
        restore,
        delete,
        view_detail,
    } = input;
    let of = (selected_ids, swimlanes, restore_popover_id, language());
    use_memo_with(
        of,
        move |(selected_ids, swimlanes, restore_popover_id, _)| {
            let (swimlanes, restore_popover_id) = (swimlanes.clone(), restore_popover_id.clone());
            vec![
                select_column(selected_ids.clone(), toggle_select, toggle_select_all),
                DataTableColumn {
                    sort_value: Some(TableFn::new(|row: &TaskRow| {
                        Some(SortValue::Text(row.task.title.to_lowercase()))
                    })),
                    ..DataTableColumn::new("title", t!("Title", context: "column header"), title)
                },
                number_column(
                    "cost",
                    t!("Cost", context: "column header"),
                    "w-[80px]",
                    |summary| summary.total_cost_usd.get(),
                    |summary| {
                        let cost = summary.total_cost_usd.get();
                        (cost > 0.0).then(|| number(format_cost(cost)))
                    },
                ),
                number_column(
                    "duration",
                    t!("Agent runtime", context: "column header"),
                    "w-[90px]",
                    |summary| summary.duration_ms.get(),
                    |summary| {
                        let duration = summary.duration_ms.get();
                        (duration > 0.0).then(|| number(format_span(duration)))
                    },
                ),
                number_column(
                    "tokens",
                    t!("Tokens", context: "column header"),
                    "w-[120px]",
                    |summary| summary.total_input_tokens.get() + summary.total_output_tokens.get(),
                    tokens,
                ),
                number_column(
                    "tools",
                    t!("Tools", context: "column header"),
                    "w-[70px]",
                    |summary| summary.tool_call_count.get(),
                    tools,
                ),
                number_column(
                    "files",
                    t!("Files", context: "column header"),
                    "w-[60px]",
                    |summary| summary.files_changed.get(),
                    |summary| {
                        let files = summary.files_changed;
                        (files.get() > 0.0).then(|| number(files.to_string()))
                    },
                ),
                number_column(
                    "lines",
                    t!("Lines", context: "column header"),
                    "w-[100px]",
                    |summary| summary.lines_added.get() + summary.lines_removed.get(),
                    lines,
                ),
                DataTableColumn {
                    align: ColumnAlign::Right,
                    width: "w-[140px]",
                    sort_value: Some(TableFn::new(|row: &TaskRow| {
                        let time = row
                            .task
                            .archived_at
                            .as_ref()
                            .unwrap_or(&row.task.updated_at);
                        Some(SortValue::Text(time.clone()))
                    })),
                    ..DataTableColumn::new(
                        "completed",
                        t!("Completed", context: "column header"),
                        move |row: &TaskRow| completed(row, &*others),
                    )
                },
                DataTableColumn {
                    width: "w-[120px]",
                    ..DataTableColumn::new("actions", "", move |row: &TaskRow| {
                        rsx! {
                            RowActions {
                                task_id: row.task.id.clone(),
                                swimlanes: swimlanes.clone(),
                                restore_popover_id: restore_popover_id.clone(),
                                ontogglerestore: toggle_restore_popover,
                                oncloserestore: close_restore_popover,
                                onrestore: restore,
                                ondelete: delete,
                                onviewdetail: view_detail,
                            }
                        }
                    })
                },
            ]
        },
    )
}
