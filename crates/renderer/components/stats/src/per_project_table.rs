use dioxus::prelude::*;
use kangentic_i18n::{Locale, format_number, language_changes, t};
use kangentic_shared_domain::js;
use kangentic_shared_types::{Number, ProjectUsageSummary};
use kangentic_ui_common::layout::data_table::{
    ColumnAlign, DataTable, DataTableColumn, SortValue, TableFn,
};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_stores::usage_dashboard::UsageMetricMode;
use kangentic_ui_utils_board::format::agent_display_name::agent_short_name;
use kangentic_ui_utils_board::format::format_session::{format_cost, format_duration};
use kangentic_ui_utils_board::format::format_tokens::format_token_count;

use super::charts::number::text;
use super::use_stats_data::resolve_covered_average_ms;

/// A project, compared with the others.
#[derive(Debug, Clone, PartialEq)]
struct ProjectComparisonRow {
    usage: ProjectUsageSummary,
    /// 0 to 1.
    cost_share: f64,
    token_share: f64,
    /// `None` with no session whose activity was measured.
    avg_active_ms: Option<f64>,
    avg_waiting_ms: Option<f64>,
}

type Column = DataTableColumn<ProjectComparisonRow>;

fn tokens_of(project: &ProjectUsageSummary) -> f64 {
    project.input_tokens.get() + project.output_tokens.get()
}

fn compare(projects: &[ProjectUsageSummary]) -> Vec<ProjectComparisonRow> {
    let total_cost: f64 = projects.iter().map(|project| project.cost_usd.get()).sum();
    let total_tokens: f64 = projects.iter().map(tokens_of).sum();
    let share = |value: f64, total: f64| if total > 0.0 { value / total } else { 0.0 };
    let average = |total: Number, project: &ProjectUsageSummary| {
        resolve_covered_average_ms(total.get(), project.active_sessions_covered.get())
    };
    let rows = projects.iter().map(|project| ProjectComparisonRow {
        cost_share: share(project.cost_usd.get(), total_cost),
        token_share: share(tokens_of(project), total_tokens),
        avg_active_ms: average(project.active_ms, project),
        avg_waiting_ms: average(project.waiting_ms, project),
        usage: project.clone(),
    });
    rows.collect()
}

#[component]
fn ShareCell(share: f64) -> Element {
    let percent = text(js::round(share * 100.0));
    rsx! {
        span { class: "flex items-center gap-2 justify-end",
            span { class: "w-14 h-1.5 rounded-full bg-edge/40 overflow-hidden flex-shrink-0", aria_hidden: "true",
                span { class: "block h-full rounded-full bg-accent", style: "width:{percent}%" }
            }
            span { class: "tabular-nums w-10 text-right", "{percent}%" }
        }
    }
}

type SortBy = Option<TableFn<ProjectComparisonRow, Option<SortValue>>>;

fn by_number(value: impl Fn(&ProjectComparisonRow) -> f64 + 'static) -> SortBy {
    Some(TableFn::new(move |row| Some(SortValue::Number(value(row)))))
}

fn by_text(value: impl Fn(&ProjectComparisonRow) -> String + 'static) -> SortBy {
    Some(TableFn::new(move |row| Some(SortValue::Text(value(row)))))
}

/// A column of numbers, written by `write`.
fn number_column(
    key: &'static str,
    label: String,
    header_tip: Option<String>,
    value: fn(&ProjectComparisonRow) -> f64,
    write: fn(f64) -> String,
) -> Column {
    DataTableColumn {
        align: ColumnAlign::Right,
        header_tip,
        sort_value: by_number(value),
        ..DataTableColumn::new(key, label, move |row: &ProjectComparisonRow| {
            rsx! {
                span { class: "tabular-nums", {write(value(row))} }
            }
        })
    }
}

fn share_column(
    label: String,
    header_tip: String,
    share: fn(&ProjectComparisonRow) -> f64,
) -> Column {
    DataTableColumn {
        align: ColumnAlign::Right,
        header_tip: Some(header_tip),
        sort_value: by_number(share),
        ..DataTableColumn::new("metricShare", label, move |row: &ProjectComparisonRow| {
            rsx! {
                ShareCell { share: share(row) }
            }
        })
    }
}

/// A column of an average time, which has a dash where nothing was measured.
fn average_column(
    key: &'static str,
    label: String,
    header_tip: String,
    average: fn(&ProjectComparisonRow) -> Option<f64>,
) -> Column {
    DataTableColumn {
        align: ColumnAlign::Right,
        header_tip: Some(header_tip),
        sort_value: by_number(move |row| average(row).unwrap_or(-1.0)),
        ..DataTableColumn::new(key, label, move |row: &ProjectComparisonRow| {
            rsx! {
                span { class: "tabular-nums", {average(row).map_or_else(|| "-".to_owned(), format_duration)} }
            }
        })
    }
}

fn cost_columns() -> [Column; 2] {
    [
        number_column(
            "metricValue",
            t!("Cost"),
            Some(t!(
                "API-equivalent cost as reported by agents (subscription sessions may report $0)"
            )),
            |row| row.usage.cost_usd.get(),
            format_cost,
        ),
        share_column(
            t!("Cost Share"),
            t!("This project's share of the total cost across all projects in the range"),
            |row| row.cost_share,
        ),
    ]
}

fn token_columns() -> [Column; 2] {
    [
        number_column(
            "metricValue",
            t!("Cache Read"),
            Some(t!(
                "Tokens served from the prompt cache, counted apart from Tokens In"
            )),
            |row| row.usage.cache_read_tokens.map_or(0.0, Number::get),
            format_token_count,
        ),
        share_column(
            t!("Token Share"),
            t!("Share of fresh input plus output across all projects in the range"),
            |row| row.token_share,
        ),
    ]
}

fn leading_columns() -> [Column; 3] {
    [
        DataTableColumn {
            header_tip: Some(t!(
                "Registered project - click a row to view that project in the dashboard"
            )),
            sort_value: by_text(|row| row.usage.project_name.to_lowercase()),
            ..DataTableColumn::new("project", t!("Project"), |row: &ProjectComparisonRow| {
                rsx! {
                    span { class: "text-fg-secondary", {row.usage.project_name.clone()} }
                }
            })
        },
        number_column(
            "tokensIn",
            t!("Tokens In"),
            Some(t!(
                "Fresh input tokens across the turns in this range (cache reads counted separately)"
            )),
            |row| row.usage.input_tokens.get(),
            format_token_count,
        ),
        number_column(
            "tokensOut",
            t!("Tokens Out"),
            None,
            |row| row.usage.output_tokens.get(),
            format_token_count,
        ),
    ]
}

fn trailing_columns() -> [Column; 8] {
    let short_name = |row: &ProjectComparisonRow| {
        row.usage
            .top_agent
            .as_ref()
            .map(|agent| agent_short_name(Some(agent)))
    };
    [
        DataTableColumn {
            align: ColumnAlign::Right,
            header_tip: Some(t!(
                "Lines added / removed by agent sessions (git diff vs the base branch)"
            )),
            sort_value: by_number(|row| {
                row.usage.lines_added.get() + row.usage.lines_removed.get()
            }),
            ..DataTableColumn::new("lines", t!("Lines"), |row: &ProjectComparisonRow| {
                let added = format_token_count(row.usage.lines_added.get());
                let removed = format_token_count(row.usage.lines_removed.get());
                rsx! {
                    span { class: "tabular-nums",
                        span { class: "text-green-400/70", "+{added}" }
                        " / "
                        span { class: "text-red-400/70", "-{removed}" }
                    }
                }
            })
        },
        number_column(
            "files",
            t!("Files"),
            Some(t!(
                "Files changed by agent sessions (git diff vs the base branch)"
            )),
            |row| row.usage.files_changed.get(),
            format_token_count,
        ),
        number_column(
            "toolCalls",
            t!("Tool Calls"),
            None,
            |row| row.usage.tool_call_count.get(),
            format_token_count,
        ),
        average_column(
            "avgActive",
            t!("Avg Active"),
            t!(
                "Average time the agent was working per session, excluding idle. Covers only sessions with activity tracking, which is fewer than the Sessions column counts."
            ),
            |row| row.avg_active_ms,
        ),
        average_column(
            "avgWaiting",
            t!("Avg Waiting"),
            t!(
                "Average time the agent waited on you per session. Covers only sessions with activity tracking."
            ),
            |row| row.avg_waiting_ms,
        ),
        DataTableColumn {
            align: ColumnAlign::Right,
            header_tip: Some(t!(
                "Agent with the most tokens in this project over the range"
            )),
            sort_value: by_text(move |row| short_name(row).unwrap_or_default()),
            ..DataTableColumn::new(
                "topAgent",
                t!("Top Agent"),
                move |row: &ProjectComparisonRow| {
                    rsx! {
                        span { class: "text-fg-secondary", {short_name(row).unwrap_or_else(|| "-".to_owned())} }
                    }
                },
            )
        },
        DataTableColumn {
            align: ColumnAlign::Right,
            header_tip: Some(t!("Most recent session start in the range")),
            sort_value: by_number(|row| row.usage.last_active_ms.map_or(0.0, Number::get)),
            ..DataTableColumn::new(
                "lastActive",
                t!("Last Active"),
                |row: &ProjectComparisonRow| {
                    let last_active = row.usage.last_active_ms;
                    let last_active = last_active
                        .map(|moment| LocalTime::now().format_relative_time(moment.get()));
                    rsx! {
                        span { class: "text-fg-muted", {last_active.unwrap_or_else(|| "-".to_owned())} }
                    }
                },
            )
        },
        number_column(
            "sessions",
            t!("Sessions"),
            Some(t!("Finalized sessions in the range")),
            |row| row.usage.session_count.get(),
            |count| format_number(Locale::En, count),
        ),
    ]
}

fn build_columns(metric: UsageMetricMode) -> Vec<Column> {
    let of_metric = match metric {
        UsageMetricMode::Cost => cost_columns(),
        UsageMetricMode::Tokens => token_columns(),
    };
    Vec::from_iter(
        leading_columns()
            .into_iter()
            .chain(of_metric)
            .chain(trailing_columns()),
    )
}

/// Every project beside the others. A click on a row shows that project.
#[component]
pub fn PerProjectTable(
    projects: Vec<ProjectUsageSummary>,
    metric: UsageMetricMode,
    /// Gets the id of the project.
    onprojectclick: Option<EventHandler<String>>,
) -> Element {
    let columns = use_memo_with((metric, language_changes()), |(metric, _)| {
        build_columns(*metric)
    });
    let rows = use_memo_with(projects, |projects| compare(projects));
    let row_key =
        use_hook(|| TableFn::new(|row: &ProjectComparisonRow| row.usage.project_id.clone()));
    let click = use_callback(move |row: ProjectComparisonRow| {
        if let Some(onprojectclick) = onprojectclick {
            onprojectclick.call(row.usage.project_id);
        }
    });
    rsx! {
        div {
            class: "bg-surface-raised border border-edge rounded-lg p-2",
            "data-testid": "per-project-table",
            DataTable {
                columns,
                data: rows,
                row_key,
                onrowclick: onprojectclick.map(|_| click),
                default_sort_key: "metricShare",
                empty_message: t!("No project usage recorded yet"),
                row_test_id: "per-project-row",
            }
        }
    }
}
