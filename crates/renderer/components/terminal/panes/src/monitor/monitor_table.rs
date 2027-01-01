//! The monitor's sessions as a table.

use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_i18n::{language_changes, t};
use kangentic_shared_domain::js::{parse_date, round};
use kangentic_shared_types::{
    AgentDetectionInfo, MonitorSessionRow, Number, SessionStatus, default_permissions,
    permission_label,
};
use kangentic_ui_board::activity::activity_cell_content::ActivityCellContent;
use kangentic_ui_board::card::automations_disabled_strip::{
    AutomationsDisabledGlyph, automations_paused_text,
};
use kangentic_ui_board::card::task_card_view::TicketNumber;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::layout::data_table::{
    ColumnAlign, DataTable, DataTableColumn, SortDirection, SortValue, TableFn,
};
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_utils_board::format::agent_display_name::agent_display_name;
use kangentic_ui_utils_board::format::format_tokens::model_row_label;

use crate::context_bar::elapsed_time::ElapsedTime;
use crate::monitor::monitor_view_model::{MonitorRow, monitor_activity_sort_value};
use crate::monitor::use_monitor_activity_line::use_monitor_activity_line;
use crate::terminals_page::{TerminalsPage, use_terminals_page};

#[component]
fn MonitorActivityCell(row: MonitorRow) -> Element {
    let (line, time) = use_monitor_activity_line(&row);
    rsx! {
        ActivityCellContent { line, now: time.now, test_id: "monitor-table-activity" }
    }
}

/// The agents this computer has, as the settings know them.
type Agents = Shared<Vec<AgentDetectionInfo>>;

fn agent_info<'a>(agents: &'a Agents, row: &MonitorSessionRow) -> Option<&'a AgentDetectionInfo> {
    let name = row.agent_name.as_deref().filter(|name| !name.is_empty())?;
    // Two of one name: the last one counts, as in a map.
    agents.iter().rfind(|agent| agent.name == name)
}

fn agent_label(agents: &Agents, row: &MonitorSessionRow) -> String {
    agent_info(agents, row).map_or_else(
        || agent_display_name(row.agent_name.as_deref()),
        |agent| agent.display_name.clone(),
    )
}

fn model_label(agents: &Agents, row: &MonitorSessionRow) -> Option<String> {
    let model = row
        .model_display_name
        .as_deref()
        .filter(|name| !name.is_empty())?;
    let none = IndexMap::new();
    let names = agent_info(agents, row)
        .and_then(|agent| agent.capabilities.as_ref()?.model_display_names.as_ref())
        .unwrap_or(&none);
    Some(model_row_label(model, names))
}

fn permission_text(agents: &Agents, row: &MonitorSessionRow) -> Option<String> {
    let mode = row.permission_mode.as_ref()?.as_str();
    if mode.is_empty() {
        return None;
    }
    let label = match agent_info(agents, row) {
        Some(agent) => permission_label(&agent.permissions, mode).to_owned(),
        None => permission_label(&default_permissions(), mode).to_owned(),
    };
    Some(label)
}

/// A Command Terminal has no column, so nothing about its automations.
fn automations_sort_value(row: &MonitorSessionRow) -> Option<SortValue> {
    if row.is_command_terminal {
        return None;
    }
    Some(SortValue::Number(if row.automations_disabled {
        0.0
    } else {
        1.0
    }))
}

#[component]
fn AutomationsPausedChip() -> Element {
    rsx! {
        Tooltip {
            label: automations_paused_text().tip,
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "inline-flex h-[22px] max-w-full min-w-0 items-center gap-1 whitespace-nowrap rounded bg-surface-hover/50 px-2 font-medium text-fg",
                    "data-testid": "monitor-table-automations-disabled",
                    ..tip,
                    AutomationsDisabledGlyph {}
                    span { class: "truncate", {t!("Paused", context: "automations state")} }
                }
            },
        }
    }
}

fn muted(text: &str) -> Element {
    rsx! {
        span { class: "truncate block text-fg-muted", "{text}" }
    }
}

fn value_or_default(value: Option<&str>) -> Element {
    match value {
        Some(value) => muted(value),
        None => rsx! {
            span { class: "truncate block text-fg-faint", {t!("Default", context: "Default value")} }
        },
    }
}

fn nothing() -> Element {
    rsx! {
        span { class: "text-fg-faint", "-" }
    }
}

fn text(value: impl Into<String>) -> Option<SortValue> {
    Some(SortValue::Text(value.into()))
}

type Column = DataTableColumn<MonitorRow>;

fn column(
    key: &'static str,
    label: String,
    width: &'static str,
    sort_value: impl Fn(&MonitorRow) -> Option<SortValue> + 'static,
    render: impl Fn(&MonitorRow) -> Element + 'static,
) -> Column {
    Column {
        width,
        sort_value: Some(TableFn::new(sort_value)),
        ..Column::new(key, label, render)
    }
}

/// What the columns depend on. The labels are in the language they were made in.
#[derive(Clone, PartialEq)]
struct ColumnsOf {
    hide_project: bool,
    agents: Agents,
    show_task_numbers: bool,
    language_changes: u32,
}

fn columns(of: &ColumnsOf, page: &TerminalsPage) -> Vec<Column> {
    let project = column(
        "project",
        t!("Project"),
        "w-[140px] hidden @[1560px]:table-cell",
        |row| text(&row.project_name),
        |row| muted(&row.project_name),
    );
    let show_task_numbers = of.show_task_numbers;
    let task = column(
        "task",
        t!("Task"),
        "",
        |row| text(&row.task_title),
        move |row| {
            rsx! {
                span { class: "flex items-center gap-1.5 min-w-0",
                    if let Some(display_id) = row.display_id.filter(|_| show_task_numbers) {
                        TicketNumber { display_id, test_id: "monitor-table-display-id", class: "select-text" }
                    }
                    span { class: "truncate text-fg", "{row.task_title}" }
                }
            }
        },
    );
    let board_column = column(
        "column",
        t!("Column"),
        "w-[112px]",
        |row| text(&row.column_name),
        |row| muted(&row.column_name),
    );
    let others = Rc::clone(&page.others);
    let workflow = column(
        "workflow",
        t!("Workflow"),
        "w-[150px] hidden @[1300px]:table-cell",
        |row| text(&row.workflow.as_ref()?.title),
        move |row| {
            let Some(workflow) = &row.workflow else {
                return nothing();
            };
            rsx! {
                span {
                    class: "flex items-center gap-[5px] min-w-0 text-fg-muted",
                    "data-testid": "monitor-table-workflow",
                    {others.workflow_glyph(workflow.color_slot)}
                    span { class: "truncate", "{workflow.title}" }
                }
            }
        },
    );
    let automations = Column {
        header_tip: Some(t!("Whether the column's automations run for the task")),
        ..column(
            "automations",
            t!("Automations"),
            "w-[112px] hidden @[1300px]:table-cell",
            |row| automations_sort_value(row),
            |row| {
                if row.is_command_terminal {
                    return rsx! {
                        span { class: "text-fg-disabled", "-" }
                    };
                }
                if row.automations_disabled {
                    return rsx! {
                        AutomationsPausedChip {}
                    };
                }
                rsx! {
                    span { class: "truncate block text-fg-faint", {t!("On", context: "automations state")} }
                }
            },
        )
    };
    let (sorted, drawn) = (of.agents.clone(), of.agents.clone());
    let agent = column(
        "agent",
        t!("Agent"),
        "w-[116px] hidden @[1560px]:table-cell",
        move |row| text(agent_label(&sorted, row)),
        move |row| muted(&agent_label(&drawn, row)),
    );
    let (sorted, drawn) = (of.agents.clone(), of.agents.clone());
    let model = column(
        "model",
        t!("Model"),
        "w-[104px] hidden @[1040px]:table-cell",
        move |row| model_label(&sorted, row).map(SortValue::Text),
        move |row| value_or_default(model_label(&drawn, row).as_deref()),
    );
    let effort = Column {
        header_tip: Some(t!("Reasoning effort the session is running with")),
        ..column(
            "effort",
            t!("Effort"),
            "w-[80px] hidden @[1560px]:table-cell",
            |row| row.effort.clone().map(SortValue::Text),
            |row| value_or_default(row.effort.as_deref()),
        )
    };
    let (sorted, drawn) = (of.agents.clone(), of.agents.clone());
    let permission = Column {
        header_tip: Some(t!("Permission mode the session was spawned under")),
        ..column(
            "permission",
            t!("Permission"),
            "w-[140px] hidden @[1040px]:table-cell",
            move |row| permission_text(&sorted, row).map(SortValue::Text),
            move |row| value_or_default(permission_text(&drawn, row).as_deref()),
        )
    };
    let runtime = Column {
        align: ColumnAlign::Right,
        ..column(
            "runtime",
            t!("Runtime"),
            "w-[88px]",
            |row| {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "a time of today is far below 2^53"
                )]
                let started = parse_date(&row.started_at, &TimeZone::UTC).unwrap_or(0) as f64;
                Some(SortValue::Number(started))
            },
            |row| {
                if row.status == SessionStatus::Exited {
                    return nothing();
                }
                rsx! {
                    ElapsedTime { started_at: row.started_at.clone(), class: "tabular-nums text-fg-muted" }
                }
            },
        )
    };
    let context = Column {
        align: ColumnAlign::Right,
        ..column(
            "context",
            t!("Context"),
            "w-[80px]",
            |row| {
                Some(SortValue::Number(
                    row.context_percent.map_or(-1.0, Number::get),
                ))
            },
            |row| {
                let Some(percent) = row.context_percent else {
                    return nothing();
                };
                rsx! {
                    span { class: "tabular-nums text-fg-muted",
                        "{Number::new(round(percent.get()))}"
                        "%"
                    }
                }
            },
        )
    };
    let activity = Column {
        initial_sort_direction: Some(SortDirection::Asc),
        header_tip: Some(t!(
            "What the agent is doing, or how long it has waited on you"
        )),
        ..column(
            "activity",
            t!("Activity", context: "activity column"),
            "w-[280px]",
            |row| Some(SortValue::Number(monitor_activity_sort_value(row))),
            |row| {
                rsx! {
                    MonitorActivityCell { row: row.clone() }
                }
            },
        )
    };
    let project = (!of.hide_project).then_some(project);
    let rest = [
        task,
        board_column,
        workflow,
        automations,
        agent,
        model,
        effort,
        permission,
        runtime,
        context,
        activity,
    ];
    project.into_iter().chain(rest).collect()
}

#[component]
pub fn MonitorTable(
    rows: Vec<MonitorRow>,
    onopen: EventHandler<MonitorRow>,
    #[props(default)] hide_project_column: bool,
) -> Element {
    let page = use_terminals_page();
    let (agents, show_task_numbers) = use_store(page.configs.store(), |state| {
        (state.agent_list.clone(), state.config.show_task_numbers)
    });
    let of = ColumnsOf {
        hide_project: hide_project_column,
        agents,
        show_task_numbers,
        language_changes: language_changes(),
    };
    let columns = use_memo_with(of, |of| columns(of, &page));
    let row_key = use_hook(|| TableFn::new(|row: &MonitorRow| row.session_id.clone()));
    rsx! {
        DataTable {
            columns,
            data: rows,
            row_key,
            onrowclick: onopen,
            row_test_id: "monitor-table-row",
            empty_message: t!("No sessions match the current filters."),
            virtualized: true,
        }
    }
}
