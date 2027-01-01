//! What a finished task cost, run by run: `UsageTab.tsx`.

use std::rc::Rc;

use dioxus::core::CapturedError;
use dioxus::prelude::*;
use kangentic_i18n::{Locale, Message, format_number, msg, t};
use kangentic_shared_content::automations::manifest::automation_manifest;
use kangentic_shared_domain::js::{parse_date, trim_end};
use kangentic_shared_types::{
    AgentDetectionInfo, BackgroundCallJob, Number, OrUnknown, TaskReport,
    TaskReportAgentTokenSource, TaskReportAgentUsage, TaskReportBackgroundCall,
    TaskReportCallOutcome, TaskReportRun, permission_label,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::layout::data_table::{
    ColumnAlign, SortIndicator, SortLevel, SortValue, SortableColumn, TableFn, compute_next_sorts,
    sort_hint, sort_rows, sort_state_of,
};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    ARROW_RIGHT, CIRCLE_X, FILE_TEXT, GIT_COMMIT_HORIZONTAL, IconData, SPARKLES, SQUARE_TERMINAL,
    WORKFLOW,
};
use kangentic_ui_stores::Shared;
use kangentic_ui_utils_board::format::format_session::{
    format_call_duration, format_cost, format_span,
};
use kangentic_ui_utils_board::format::format_tokens::format_token_count;

use super::agent_kind_labels::agent_kind_label;
use super::report_parts::{
    ColumnLabel, LinkButton, ReportCard, SessionPill, ToolCallsPill, ValuePill,
};
use crate::app::use_task_detail_app;

/// So many background calls show before the rest is asked for.
const BACKGROUND_CALLS_SHOWN: usize = 10;
/// The columns that name a row share so much of the width, and the others the rest evenly.
const LABEL_SHARE_PERCENT: f64 = 30.0;

/// The classes of a cell, whole, because the stylesheet is made from the words in this file.
mod cell {
    pub const HEADER_LEFT: &str = "whitespace-nowrap border-b border-edge py-2 text-[11px] font-medium text-fg-muted text-left pl-3";
    pub const HEADER_RIGHT: &str = "whitespace-nowrap border-b border-edge py-2 text-[11px] font-medium text-fg-muted text-right pl-3";
    pub const HEADER_FIRST: &str = "whitespace-nowrap border-b border-edge py-2 text-[11px] font-medium text-fg-muted text-left pl-0";
    pub const LEFT: &str = "h-11 whitespace-nowrap border-b border-edge/50 align-middle text-fg-secondary text-left pl-3";
    pub const RIGHT: &str = "h-11 whitespace-nowrap border-b border-edge/50 align-middle text-fg-secondary text-right pl-3";
    pub const FIRST: &str = "h-11 whitespace-nowrap border-b border-edge/50 align-middle text-fg-secondary text-left pl-0";
    pub const TOTAL: &str = "h-[46px] whitespace-nowrap border-t border-fg-disabled align-middle font-semibold text-fg text-right pl-3";
    pub const TOTAL_FIRST: &str = "h-[46px] whitespace-nowrap border-t border-fg-disabled align-middle font-semibold text-fg text-left pl-0";
}

#[component]
fn ColumnGrid(label_columns: usize, data_columns: u32) -> Element {
    let width = Number::new((100.0 - LABEL_SHARE_PERCENT) / f64::from(data_columns));
    rsx! {
        colgroup {
            for index in 0..label_columns {
                col { key: "label-{index}" }
            }
            for index in 0..data_columns {
                col { key: "data-{index}", style: "width:{width}%" }
            }
        }
    }
}

/// A column of a table here.
struct UsageColumn<Row: 'static> {
    label: Message,
    sorts: SortableColumn<Row>,
}

fn column<Row>(
    key: &'static str,
    label: Message,
    align: ColumnAlign,
    value: impl Fn(&Row) -> Option<SortValue> + 'static,
) -> UsageColumn<Row> {
    UsageColumn {
        label,
        sorts: SortableColumn {
            key,
            align,
            sort_value: Some(TableFn::new(value)),
            initial_sort_direction: None,
        },
    }
}

fn number(value: Option<Number>) -> Option<SortValue> {
    value.map(|value| SortValue::Number(value.get()))
}

fn text(value: Option<&String>) -> Option<SortValue> {
    value.map(|value| SortValue::Text(value.clone()))
}

/// `Date.parse`. A text that is no date is not a number, and has a place among the others.
fn moment(value: &str) -> Option<SortValue> {
    let time = parse_date(value, &jiff::tz::TimeZone::system());
    #[expect(clippy::cast_precision_loss, reason = "a date fits a float exactly")]
    Some(SortValue::Number(time.map_or(f64::NAN, |time| time as f64)))
}

fn sorted<Row: Clone>(rows: &[Row], sorts: &[SortLevel], columns: &[UsageColumn<Row>]) -> Vec<Row> {
    let sortable: Vec<_> = columns
        .iter()
        .map(|column| SortableColumn {
            key: column.sorts.key,
            align: column.sorts.align,
            sort_value: column.sorts.sort_value.clone(),
            initial_sort_direction: None,
        })
        .collect();
    sort_rows(rows, sorts, &sortable)
}

/// The heads of a table. A click sorts by one.
fn heads<Row>(
    columns: Vec<UsageColumn<Row>>,
    mut sorts: Signal<Vec<SortLevel>>,
    test_id_prefix: &'static str,
) -> Element {
    let columns = Rc::new(columns);
    let levels = sorts();
    let heads = columns.iter().enumerate().map(|(index, column)| {
        let of_columns = Rc::clone(&columns);
        rsx! {
            SortHeader {
                key: "{column.sorts.key}",
                column_key: column.sorts.key,
                label: column.label.show(),
                align: column.sorts.align,
                sorts: levels.clone(),
                first: index == 0,
                test_id: "{test_id_prefix}-sort-{column.sorts.key}",
                onsort: move |shift_key| {
                    let next = of_columns
                        .get(index)
                        .map(|column| compute_next_sorts(&sorts.peek(), &column.sorts, shift_key));
                    if let Some(next) = next {
                        sorts.set(next);
                    }
                },
            }
        }
    });
    rsx! {
        thead {
            tr { {heads} }
        }
    }
}

#[component]
fn SortHeader(
    column_key: &'static str,
    label: String,
    align: ColumnAlign,
    sorts: Vec<SortLevel>,
    first: bool,
    test_id: String,
    /// Whether Shift was held.
    onsort: EventHandler<bool>,
) -> Element {
    let sort_index = sorts.iter().position(|level| level.key == column_key);
    let primary = sorts.first().filter(|_| sort_index == Some(0));
    let sort_state = sort_state_of(primary.map(|level| level.direction));
    let cell = match (align, first) {
        (_, true) => cell::HEADER_FIRST,
        (ColumnAlign::Left, false) => cell::HEADER_LEFT,
        (ColumnAlign::Right, false) => cell::HEADER_RIGHT,
    };
    let look = match (align, sort_index.is_some()) {
        (ColumnAlign::Left, false) => "",
        (ColumnAlign::Left, true) => "text-fg-secondary",
        (ColumnAlign::Right, false) => "flex-row-reverse",
        (ColumnAlign::Right, true) => "flex-row-reverse text-fg-secondary",
    };
    rsx! {
        th { class: cell, "aria-sort": sort_state,
            Tooltip {
                label: sort_hint(),
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: move |event| onsort.call(event.modifiers().shift()),
                        class: "inline-flex items-center gap-1 rounded-sm transition-colors hover:text-fg-secondary focus:outline-none focus-visible:ring-1 focus-visible:ring-accent {look}",
                        "data-testid": test_id.clone(),
                        ..tip,
                        {label.clone()}
                        SortIndicator { sorts: sorts.clone(), sort_index }
                    }
                },
            }
        }
    }
}

#[component]
pub fn UsageTab(report: Shared<TaskReport>) -> Element {
    rsx! {
        div { class: "flex flex-col gap-5",
            if report.totals.runs.run_count.get() > 0.0 {
                RunsCard { report: report.clone() }
            } else {
                div {
                    class: "py-8 text-center text-sm text-fg-disabled",
                    "data-testid": "completed-no-runs",
                    {t!("No agent runs on record")}
                }
            }
            AgentsCard { report: report.clone() }
            if !report.background_calls.is_empty() {
                BackgroundCallsCard { report: report.clone() }
            }
        }
    }
}

#[component]
fn Dash() -> Element {
    rsx! {
        span { class: "text-fg-faint", "-" }
    }
}

/// The value as `show` writes it, or a dash.
fn or_dash(value: Option<Number>, show: fn(f64) -> String) -> Element {
    match value {
        Some(value) => rsx! {
            {show(value.get())}
        },
        None => rsx! {
            Dash {}
        },
    }
}

/// The value in a pill, or a dash. A text with nothing in it is a dash too.
fn pill_or_dash(value: Option<String>) -> Element {
    match value.filter(|value| !value.is_empty()) {
        Some(value) => rsx! {
            ValuePill { {value} }
        },
        None => rsx! {
            Dash {}
        },
    }
}

/// What the agent calls its permission mode, without what stands in brackets after it.
fn permission_name(agents: &[AgentDetectionInfo], run: &TaskReportRun) -> Option<String> {
    let mode = run
        .permission_mode
        .as_deref()
        .filter(|mode| !mode.is_empty())?;
    let agent = agents.iter().find(|agent| agent.name == run.agent);
    let label = permission_label(agent.map_or(&[], |agent| &agent.permissions), mode);
    let without_end = trim_end(label);
    let name = match without_end.find('(') {
        Some(bracket) if without_end.ends_with(')') => trim_end(&without_end[..bracket]),
        _ => label,
    };
    Some(name.to_owned())
}

#[derive(Clone, PartialEq)]
struct RunsRow {
    run: TaskReportRun,
    conversation_id: String,
    isolated: bool,
}

/// How long the agent worked. A run with no recorded activity gives its whole time, and the second part says so.
fn run_active_time(run: &TaskReportRun) -> (Option<Number>, bool) {
    match run.active_ms {
        Some(active_ms) => (Some(active_ms), false),
        None => (run.runtime_ms, run.runtime_ms.is_some()),
    }
}

/// Which columns the table of runs has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RunsShape {
    show_column: bool,
    show_compactions: bool,
    show_activity: bool,
}

fn runs_columns(shape: RunsShape) -> Vec<UsageColumn<RunsRow>> {
    use ColumnAlign::{Left, Right};
    let mut columns = Vec::new();
    if shape.show_column {
        columns.push(column(
            "column",
            msg!("Column", context: "column header"),
            Left,
            |row: &RunsRow| text(row.run.columns.first().map(|column| &column.name)),
        ));
    }
    columns.extend([
        column(
            "session",
            msg!("Session", context: "column header"),
            Left,
            |row: &RunsRow| text(Some(&row.conversation_id)),
        ),
        column(
            "started",
            msg!("Started", context: "column header"),
            Left,
            |row: &RunsRow| moment(&row.run.started_at),
        ),
        column(
            "model",
            msg!("Model", context: "column header"),
            Left,
            |row: &RunsRow| text(row.run.model.as_ref()),
        ),
        column(
            "effort",
            msg!("Effort", context: "column header"),
            Left,
            |row: &RunsRow| text(row.run.effort.as_ref()),
        ),
        column(
            "permissions",
            msg!("Permissions", context: "column header"),
            Left,
            |row: &RunsRow| text(row.run.permission_mode.as_ref()),
        ),
    ]);
    if shape.show_compactions {
        columns.push(column(
            "compactions",
            msg!("Compactions", context: "column header"),
            Right,
            |row: &RunsRow| number(Some(row.run.compaction_count)),
        ));
    }
    if shape.show_activity {
        columns.push(column(
            "active",
            msg!("Active", context: "column header"),
            Right,
            |row: &RunsRow| number(run_active_time(&row.run).0),
        ));
        columns.push(column(
            "waiting",
            msg!("Waiting", context: "column header"),
            Right,
            |row: &RunsRow| number(row.run.waiting_ms),
        ));
    } else {
        columns.push(column(
            "runtime",
            msg!("Runtime", context: "column header"),
            Right,
            |row: &RunsRow| number(row.run.runtime_ms),
        ));
    }
    columns.push(column(
        "cost",
        msg!("Cost", context: "column header"),
        Right,
        |row: &RunsRow| number(row.run.cost_usd),
    ));
    columns.push(column(
        "toolCalls",
        msg!("Tool calls", context: "column header"),
        Right,
        |row: &RunsRow| number(Some(row.run.tool_call_count)),
    ));
    columns
}

/// Every run of the task, the first one first.
fn runs_rows(report: &TaskReport) -> Vec<RunsRow> {
    let mut rows: Vec<RunsRow> = report
        .conversations
        .iter()
        .flat_map(|conversation| {
            conversation.runs.iter().map(|run| RunsRow {
                run: run.clone(),
                conversation_id: conversation.conversation_id.clone(),
                isolated: conversation.isolated_column.is_some(),
            })
        })
        .collect();
    let zone = jiff::tz::TimeZone::system();
    rows.sort_by_cached_key(|row| parse_date(&row.run.started_at, &zone));
    rows
}

#[component]
fn RunsCard(report: Shared<TaskReport>) -> Element {
    let app = use_task_detail_app();
    let agents = use_store(app.configs.store(), |state| state.agent_list.clone());
    let sorts = use_signal(Vec::<SortLevel>::new);
    let rows = runs_rows(&report);
    let shape = RunsShape {
        show_column: rows.iter().any(|row| !row.run.columns.is_empty()),
        show_compactions: rows.iter().any(|row| row.run.compaction_count.get() > 0.0),
        show_activity: report.activity.is_some(),
    };
    let columns = runs_columns(shape);
    let rows = sorted(&rows, &sorts.read(), &columns);
    let label_columns = if shape.show_column { 2 } else { 1 };
    let data_columns = u32::try_from(columns.len() - label_columns).unwrap_or(1);
    let total = &report.totals.runs;
    let breakdown = report
        .summary
        .as_ref()
        .map(|summary| summary.tool_breakdown.clone())
        .unwrap_or_default();
    rsx! {
        ReportCard { title: t!("Runs", context: "completed task card"), test_id: "completed-runs",
            div { class: "@container overflow-x-auto",
                table { class: "w-full border-collapse text-[13px] tabular-nums",
                    ColumnGrid { label_columns, data_columns }
                    {heads(columns, sorts, "completed-runs")}
                    tbody {
                        for row in rows {
                            RunRow {
                                key: "{row.run.record_id}",
                                permission: permission_name(&agents, &row.run),
                                row,
                                shape,
                            }
                        }
                        tr { "data-testid": "completed-runs-total",
                            td { colspan: "{label_columns + 4}", class: cell::TOTAL_FIRST,
                                {t!("Total", context: "table total row")}
                            }
                            if shape.show_compactions {
                                td { class: cell::TOTAL, "{total.compaction_count}" }
                            }
                            if shape.show_activity {
                                td { class: cell::TOTAL, "data-testid": "completed-runs-total-active",
                                    {or_dash(total.active_ms, format_span)}
                                }
                                td { class: cell::TOTAL, "data-testid": "completed-runs-total-waiting",
                                    {or_dash(total.waiting_ms, format_span)}
                                }
                            } else {
                                td { class: cell::TOTAL, {or_dash(total.runtime_ms, format_span)} }
                            }
                            td { class: cell::TOTAL, {or_dash(total.cost_usd, format_cost)} }
                            td { class: cell::TOTAL,
                                ToolCallsPill {
                                    count: total.tool_call_count,
                                    rows: breakdown,
                                    test_id: "completed-total-tool-calls",
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A moment, and all of it in its tip.
#[component]
fn Started(started_at: String, exit_code: Option<Number>) -> Element {
    let time = use_task_detail_app().window.local_time();
    let shown = time.format_month_day_time(&started_at);
    let failed = exit_code.filter(|exit_code| exit_code.get() != 0.0);
    rsx! {
        Tooltip {
            label: time.format_date_time(&started_at),
            draw: move |tip: Vec<Attribute>| rsx! {
                span { class: "inline-flex items-center gap-1.5", ..tip,
                    {shown.clone()}
                    if let Some(exit_code) = failed {
                        Tooltip {
                            label: t!("Exited ({exitCode})", exitCode = exit_code.get()),
                            draw: move |tip: Vec<Attribute>| rsx! {
                                span {
                                    role: "img",
                                    "aria-label": t!("Exited ({exitCode})", exitCode = exit_code.get()),
                                    class: "inline-flex text-red-400",
                                    "data-testid": "completed-run-exited",
                                    ..tip,
                                    Icon { icon: CIRCLE_X, size: 13.0 }
                                }
                            },
                        }
                    }
                }
            },
        }
    }
}

#[component]
fn RunRow(row: RunsRow, shape: RunsShape, permission: Option<String>) -> Element {
    let RunsRow {
        run,
        conversation_id,
        isolated,
    } = row;
    let (active_ms, is_runtime) = run_active_time(&run);
    let route = run.columns.iter().enumerate().map(|(index, column)| {
        rsx! {
            Fragment { key: "{index}-{column.swimlane_id}",
                if index > 0 {
                    Icon { icon: ARROW_RIGHT, size: 12.0, class: "flex-shrink-0 text-fg-faint" }
                }
                ColumnLabel { column: column.clone() }
            }
        }
    });
    rsx! {
        tr { "data-testid": "completed-run-row",
            if shape.show_column {
                td { class: "{cell::FIRST} overflow-hidden",
                    span { class: "inline-flex max-w-full items-center gap-2", {route} }
                }
            }
            td { class: if shape.show_column { cell::LEFT } else { cell::FIRST },
                SessionPill { conversation_id, isolated }
            }
            td { class: cell::LEFT,
                Started { started_at: run.started_at.clone(), exit_code: run.exit_code }
            }
            td { class: cell::LEFT, {pill_or_dash(run.model.clone())} }
            td { class: cell::LEFT, {pill_or_dash(run.effort.clone())} }
            td { class: cell::LEFT, {pill_or_dash(permission)} }
            if shape.show_compactions {
                td { class: cell::RIGHT, "{run.compaction_count}" }
            }
            if shape.show_activity {
                td { class: cell::RIGHT, "data-testid": "completed-run-active",
                    if let Some(runtime_ms) = active_ms.filter(|_| is_runtime) {
                        Tooltip {
                            label: t!("Runtime: no activity was recorded for this run"),
                            draw: move |tip: Vec<Attribute>| rsx! {
                                span { ..tip, {format_span(runtime_ms.get())} }
                            },
                        }
                    } else {
                        {or_dash(active_ms, format_span)}
                    }
                }
                td { class: cell::RIGHT, "data-testid": "completed-run-waiting",
                    {or_dash(run.waiting_ms, format_span)}
                }
            } else {
                td { class: cell::RIGHT, {or_dash(run.runtime_ms, format_span)} }
            }
            td { class: cell::RIGHT, {or_dash(run.cost_usd, format_cost)} }
            td { class: cell::RIGHT,
                ToolCallsPill {
                    count: run.tool_call_count,
                    rows: run.tool_breakdown,
                    test_id: "completed-run-tool-calls",
                }
            }
        }
    }
}

fn agents_columns(source: TaskReportAgentTokenSource) -> Vec<UsageColumn<TaskReportAgentUsage>> {
    use ColumnAlign::{Left, Right};
    type Row = TaskReportAgentUsage;
    let input = match source {
        TaskReportAgentTokenSource::Ledger => msg!("Input", context: "column header"),
        TaskReportAgentTokenSource::Sessions => msg!("Input with cache", context: "column header"),
    };
    vec![
        column(
            "agent",
            msg!("Agent", context: "column header"),
            Left,
            |row: &Row| Some(SortValue::Text(agent_kind_label(row.kind).show())),
        ),
        column(
            "model",
            msg!("Model", context: "column header"),
            Left,
            |row: &Row| text(row.model.as_ref()),
        ),
        column(
            "effort",
            msg!("Effort", context: "column header"),
            Left,
            |row: &Row| text(row.effort.as_ref()),
        ),
        column("input", input, Right, |row: &Row| number(row.input_tokens)),
        column(
            "output",
            msg!("Output", context: "column header"),
            Right,
            |row: &Row| number(row.output_tokens),
        ),
        column(
            "cacheRead",
            msg!("Cache read", context: "column header"),
            Right,
            |row: &Row| number(row.cache_read_tokens),
        ),
        column(
            "toolCalls",
            msg!("Tool calls", context: "column header"),
            Right,
            |row: &Row| number(Some(row.tool_call_count)),
        ),
        column(
            "cost",
            msg!("Cost", context: "column header"),
            Right,
            |row: &Row| number(row.cost_usd),
        ),
    ]
}

/// `toLocaleString()`: the original leaves the language to the system, which is English in its tests.
fn whole_number(value: Number) -> String {
    format_number(Locale::En, value.get())
}

#[component]
fn AgentsCard(report: Shared<TaskReport>) -> Element {
    let sorts = use_signal(Vec::<SortLevel>::new);
    if report.agents.is_empty() {
        return VNode::empty();
    }
    let columns = agents_columns(report.agent_token_source);
    let rows = sorted(&report.agents, &sorts.read(), &columns);
    let total = report.totals.agents;
    let is_from_sessions = report.agent_token_source == TaskReportAgentTokenSource::Sessions;
    rsx! {
        ReportCard {
            title: t!("Agents", context: "completed task card"),
            aside: is_from_sessions.then(|| t!("From session totals")),
            test_id: "completed-agents",
            div { class: "@container overflow-x-auto",
                table { class: "w-full border-collapse text-[13px] tabular-nums",
                    ColumnGrid { label_columns: 1, data_columns: 7 }
                    {heads(columns, sorts, "completed-agents")}
                    tbody {
                        for row in rows {
                            tr {
                                key: "{row.kind.as_str()}",
                                "data-testid": "completed-agent-row",
                                "data-agent-kind": row.kind.as_str(),
                                td { class: "{cell::FIRST} font-medium text-fg", {agent_kind_label(row.kind).show()} }
                                td { class: cell::LEFT, {pill_or_dash(row.model)} }
                                td { class: cell::LEFT, {pill_or_dash(row.effort)} }
                                TokenCell { value: row.input_tokens, class: cell::RIGHT }
                                TokenCell { value: row.output_tokens, class: cell::RIGHT }
                                TokenCell { value: row.cache_read_tokens, class: cell::RIGHT }
                                td { class: cell::RIGHT, {whole_number(row.tool_call_count)} }
                                td { class: cell::RIGHT, "data-testid": "completed-agent-cost",
                                    {or_dash(row.cost_usd, format_cost)}
                                }
                            }
                        }
                        if report.agents.len() >= 2 {
                            tr { "data-testid": "completed-agents-total",
                                td { colspan: "3", class: cell::TOTAL_FIRST,
                                    {t!("Total", context: "table total row")}
                                }
                                TokenCell { value: total.input_tokens, class: cell::TOTAL }
                                TokenCell { value: total.output_tokens, class: cell::TOTAL }
                                TokenCell { value: total.cache_read_tokens, class: cell::TOTAL }
                                td { class: cell::TOTAL, {whole_number(total.tool_call_count)} }
                                td { class: cell::TOTAL, {or_dash(total.cost_usd, format_cost)} }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn TokenCell(value: Option<Number>, class: &'static str) -> Element {
    rsx! {
        td { class,
            if let Some(value) = value {
                Tooltip {
                    label: whole_number(value),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span { ..tip, {format_token_count(value.get())} }
                    },
                }
            } else {
                Dash {}
            }
        }
    }
}

const fn job_call(job: BackgroundCallJob) -> (Message, IconData) {
    match job {
        BackgroundCallJob::TaskTitle => (msg!("Generate title"), SPARKLES),
        BackgroundCallJob::TaskSummary => (msg!("Write summary"), FILE_TEXT),
        BackgroundCallJob::TerminalName => (msg!("Name terminal"), SQUARE_TERMINAL),
        BackgroundCallJob::GitDraft => (msg!("Draft commit or PR text"), GIT_COMMIT_HORIZONTAL),
        BackgroundCallJob::WorkflowStep => (msg!("Workflow step"), WORKFLOW),
        BackgroundCallJob::ConditionCheck => (msg!("Condition check"), SPARKLES),
    }
}

fn calls_columns() -> Vec<UsageColumn<TaskReportBackgroundCall>> {
    use ColumnAlign::{Left, Right};
    type Call = TaskReportBackgroundCall;
    vec![
        column(
            "column",
            msg!("Column", context: "column header"),
            Left,
            |call: &Call| text(call.column.as_ref().map(|column| &column.name)),
        ),
        column(
            "call",
            msg!("Call", context: "column header"),
            Left,
            |call: &Call| {
                let job = || Some(job_call(call.job.known()?).0.show());
                call.automation_name
                    .clone()
                    .or_else(job)
                    .map(SortValue::Text)
            },
        ),
        column(
            "started",
            msg!("Started", context: "column header"),
            Left,
            |call: &Call| moment(&call.started_at),
        ),
        column(
            "model",
            msg!("Model", context: "column header"),
            Left,
            |call: &Call| text(call.model.as_ref()),
        ),
        column(
            "effort",
            msg!("Effort", context: "column header"),
            Left,
            |call: &Call| text(call.effort.as_ref()),
        ),
        column(
            "outcome",
            msg!("Outcome", context: "column header"),
            Left,
            |call: &Call| {
                call.outcome
                    .map(|outcome| SortValue::Text(outcome.as_str().to_owned()))
            },
        ),
        column(
            "runtime",
            msg!("Runtime", context: "column header"),
            Right,
            |call: &Call| number(call.duration_ms),
        ),
        column(
            "cost",
            msg!("Cost", context: "column header"),
            Right,
            |call: &Call| number(call.cost_usd),
        ),
        column(
            "tokens",
            msg!("Tokens", context: "column header"),
            Right,
            |call: &Call| number(call.tokens),
        ),
    ]
}

#[component]
fn BackgroundCallsCard(report: Shared<TaskReport>) -> Element {
    let calls = &report.background_calls;
    let sorts = use_signal(Vec::<SortLevel>::new);
    let mut show_all = use_signal(|| false);
    let is_all = show_all();
    let columns = calls_columns();
    let mut rows = sorted(calls, &sorts.read(), &columns);
    if !is_all {
        rows.truncate(BACKGROUND_CALLS_SHOWN);
    }
    let call_count = calls.len();
    let total = report.totals.background_calls;
    let toggle = (call_count > BACKGROUND_CALLS_SHOWN).then(|| {
        let label = if is_all {
            t!("Show less")
        } else {
            t!("Show all {callCount}", callCount = call_count)
        };
        rsx! {
            LinkButton {
                onclick: move |()| show_all.toggle(),
                test_id: "completed-background-calls-toggle",
                {label}
            }
        }
    });
    let key_of = |index: usize, call: &TaskReportBackgroundCall| {
        let name = call.automation_name.as_deref().unwrap_or(call.job.as_str());
        format!(
            "{}-{name}-{index}",
            call.call_id.as_deref().unwrap_or("call")
        )
    };
    rsx! {
        ReportCard { title: t!("Background calls"), action: toggle, test_id: "completed-background-calls",
            div { class: "@container overflow-x-auto",
                table { class: "w-full border-collapse text-[13px] tabular-nums",
                    ColumnGrid { label_columns: 2, data_columns: 7 }
                    {heads(columns, sorts, "completed-background-calls")}
                    tbody {
                        for (index, call) in rows.into_iter().enumerate() {
                            tr { key: "{key_of(index, &call)}", "data-testid": "completed-background-call-row",
                                td { class: "{cell::FIRST} overflow-hidden",
                                    if let Some(column) = call.column.clone() {
                                        ColumnLabel { column }
                                    } else {
                                        Dash {}
                                    }
                                }
                                td { class: "{cell::LEFT} overflow-hidden",
                                    CallLabel { call: call.clone() }
                                }
                                td { class: cell::LEFT,
                                    CallStarted { started_at: call.started_at.clone() }
                                }
                                td { class: cell::LEFT, {pill_or_dash(call.model.clone())} }
                                td { class: cell::LEFT, {pill_or_dash(call.effort.clone())} }
                                td { class: cell::LEFT,
                                    OutcomePill { outcome: call.outcome, reason: call.reason.clone() }
                                }
                                td { class: cell::RIGHT, {or_dash(call.duration_ms, format_call_duration)} }
                                td { class: cell::RIGHT, {or_dash(call.cost_usd, format_cost)} }
                                td { class: cell::RIGHT, {or_dash(call.tokens, format_token_count)} }
                            }
                        }
                        tr { "data-testid": "completed-background-calls-total",
                            td { colspan: "6", class: cell::TOTAL_FIRST,
                                {t!("Total", context: "table total row")}
                            }
                            td { class: cell::TOTAL, {or_dash(total.duration_ms, format_call_duration)} }
                            td { class: cell::TOTAL, {or_dash(total.cost_usd, format_cost)} }
                            td { class: cell::TOTAL, {or_dash(total.tokens, format_token_count)} }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn CallStarted(started_at: String) -> Element {
    let time = use_task_detail_app().window.local_time();
    let shown = time.format_month_day_time(&started_at);
    rsx! {
        Tooltip {
            label: time.format_date_time(&started_at),
            draw: move |tip: Vec<Attribute>| rsx! {
                span { ..tip, {shown.clone()} }
            },
        }
    }
}

#[component]
fn OutcomePill(outcome: Option<TaskReportCallOutcome>, reason: Option<String>) -> Element {
    let Some(outcome) = outcome else {
        return rsx! {
            Dash {}
        };
    };
    let (label, look) = match outcome {
        TaskReportCallOutcome::Ran => (
            t!("Ran", context: "call outcome"),
            "border-green-400/30 bg-green-400/10 text-green-400",
        ),
        TaskReportCallOutcome::Skipped => (
            t!("Skipped", context: "call outcome"),
            "border-edge bg-surface-raised text-fg-muted",
        ),
        TaskReportCallOutcome::Error => (
            t!("Error", context: "call outcome"),
            "border-red-400/40 bg-red-400/10 text-red-400",
        ),
    };
    let tip = match reason.filter(|reason| !reason.is_empty()) {
        Some(reason) => t!(
            "{pillLabel}: {reason}",
            pillLabel = label.as_str(),
            reason = reason
        ),
        None => label.clone(),
    };
    rsx! {
        Tooltip {
            label: tip,
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "inline-flex h-[22px] items-center rounded border px-2 text-xs font-medium {look}",
                    "data-testid": "completed-call-outcome",
                    "data-outcome": outcome.as_str(),
                    ..tip,
                    {label.clone()}
                }
            },
        }
    }
}

#[component]
fn CallLabel(call: TaskReportBackgroundCall) -> Element {
    const ICON_CLASS: &str = "flex-shrink-0 text-fg-muted";
    let app = use_task_detail_app();
    let (icon, label) = if let Some(name) = &call.automation_name {
        let kind = call.automation_type.as_ref().and_then(OrUnknown::known);
        let icon = kind.map_or("", |kind| automation_manifest(kind).icon);
        (
            app.elsewhere.automation_icon(icon, 14.0, ICON_CLASS),
            name.clone(),
        )
    } else {
        // The original has no entry for such a job either, and the boundary around the window shows the error.
        let Some(job) = call.job.known() else {
            let job = call.job.as_str();
            return Err(CapturedError::from_display(format!("no call is known as {job}")).into());
        };
        let (label, icon) = job_call(job);
        let icon = rsx! {
            Icon { icon, size: 14.0, class: ICON_CLASS }
        };
        (icon, label.show())
    };
    let condition = call.condition.filter(|condition| !condition.is_empty());
    let tip = condition.map_or_else(String::new, |condition| {
        t!("Condition: {condition}", condition = condition)
    });
    rsx! {
        Tooltip {
            label: tip,
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "inline-flex max-w-full items-center gap-1.5 text-fg-secondary",
                    "data-testid": "completed-call-label",
                    ..tip,
                    {icon.clone()}
                    span { class: "truncate", {label.clone()} }
                }
            },
        }
    }
}
