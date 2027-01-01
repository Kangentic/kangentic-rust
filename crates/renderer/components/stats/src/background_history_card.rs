use dioxus::prelude::*;
use kangentic_i18n::{DateForm, Locale, format_number, language_changes, t};
use kangentic_shared_content::usage_stats::background_call_jobs::{
    BACKGROUND_CALL_JOBS, background_call_job_label,
};
use kangentic_shared_types::{BackgroundDayUsage, Number};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::layout::data_table::{
    ColumnAlign, DataTable, DataTableColumn, DataTableColumnGroup, SortValue, TableFn,
};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_utils_board::format::format_session::format_cost;
use kangentic_ui_utils_board::format::format_tokens::format_token_count;

use super::background_display::{
    Calls as _, background_calls_title, background_model_line, format_average_call_time,
};
use super::dates;
use super::use_stats_data::largest_first;

type Column = DataTableColumn<BackgroundDayUsage>;

fn by_number(
    value: impl Fn(&BackgroundDayUsage) -> f64 + 'static,
) -> Option<TableFn<BackgroundDayUsage, Option<SortValue>>> {
    Some(TableFn::new(move |row| Some(SortValue::Number(value(row)))))
}

fn has_no_report(row: &BackgroundDayUsage) -> bool {
    row.reported_calls.get() == 0.0
}

/// A column of tokens, which has a dash where the agent reported none.
fn token_column(
    key: &'static str,
    label: String,
    width: &'static str,
    tokens: fn(&BackgroundDayUsage) -> Number,
) -> Column {
    DataTableColumn {
        align: ColumnAlign::Right,
        width,
        sort_value: by_number(move |row| {
            if has_no_report(row) {
                -1.0
            } else {
                tokens(row).get()
            }
        }),
        ..DataTableColumn::new(key, label, move |row: &BackgroundDayUsage| {
            if has_no_report(row) {
                rsx! {
                    span { class: "text-fg-faint", "-" }
                }
            } else {
                rsx! {
                    span { class: "tabular-nums", {format_token_count(tokens(row).get())} }
                }
            }
        })
    }
}

fn build_columns() -> Vec<Column> {
    vec![
        DataTableColumn {
            width: "w-[110px]",
            sort_value: by_number(|row| row.day_start_ms.get()),
            ..DataTableColumn::new("day", t!("Day"), |row: &BackgroundDayUsage| {
                let day = dates::write(
                    row.day_start_ms.get(),
                    DateForm::WeekdayMonthDay,
                    &LocalTime::now(),
                );
                rsx! {
                    span { class: "text-fg-muted", {day} }
                }
            })
        },
        DataTableColumn {
            width: "w-[150px]",
            sort_value: by_number(|row| {
                let job = row.job.known();
                let place = BACKGROUND_CALL_JOBS
                    .iter()
                    .position(|known| Some(*known) == job);
                place.unwrap_or(0) as f64
            }),
            ..DataTableColumn::new("job", t!("Job"), |row: &BackgroundDayUsage| {
                let label = row.job.known().map(background_call_job_label);
                rsx! {
                    span { class: "text-fg-secondary", {label.map(|label| label.show())} }
                }
            })
        },
        DataTableColumn {
            width: "w-[130px]",
            header_tip: Some(t!(
                "What the CLI reported answering with; with no report, the model Kangentic asked for, or the agent default"
            )),
            sort_value: Some(TableFn::new(|row: &BackgroundDayUsage| {
                Some(SortValue::Text(
                    background_model_line(&row.models).to_lowercase(),
                ))
            })),
            ..DataTableColumn::new("model", t!("Model"), |row: &BackgroundDayUsage| {
                let line = background_model_line(&row.models);
                rsx! {
                    Tooltip {
                        label: line.clone(),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            span { class: "text-fg-secondary truncate block", ..tip, "{line}" }
                        },
                    }
                }
            })
        },
        DataTableColumn {
            align: ColumnAlign::Right,
            width: "w-[70px]",
            sort_value: by_number(|row| row.calls.get()),
            ..DataTableColumn::new("calls", t!("Calls"), |row: &BackgroundDayUsage| {
                let calls = format_number(Locale::En, row.calls.get());
                rsx! {
                    Tooltip {
                        label: background_calls_title(&row.sums(), &row.models),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            span { class: "tabular-nums", ..tip, "{calls}" }
                        },
                    }
                }
            })
        },
        DataTableColumn {
            align: ColumnAlign::Right,
            width: "w-[70px]",
            header_tip: Some(t!(
                "Calls that errored or timed out. They still cost what the agent reported."
            )),
            sort_value: by_number(|row| row.failed_calls.get()),
            ..DataTableColumn::new("failed", t!("Failed"), |row: &BackgroundDayUsage| {
                let has_failed = row.failed_calls.get() > 0.0;
                rsx! {
                    span { class: if has_failed { "tabular-nums text-attention" } else { "tabular-nums text-fg-faint" },
                        {format_number(Locale::En, row.failed_calls.get())}
                    }
                }
            })
        },
        token_column("freshInput", t!("Fresh in"), "w-[90px]", |row| {
            row.input_tokens
        }),
        token_column("cacheWrite", t!("Cache write"), "w-[100px]", |row| {
            row.cache_creation_input_tokens
        }),
        token_column("cacheRead", t!("Cache read"), "w-[100px]", |row| {
            row.cache_read_input_tokens
        }),
        token_column(
            "output",
            t!("Output", context: "Usage statistics"),
            "w-[80px]",
            |row| row.output_tokens,
        ),
        DataTableColumn {
            align: ColumnAlign::Right,
            width: "w-[80px]",
            header_tip: Some(t!("Average wall time per call")),
            sort_value: by_number(|row| {
                let calls = row.calls.get();
                if calls > 0.0 {
                    row.duration_ms.get() / calls
                } else {
                    0.0
                }
            }),
            ..DataTableColumn::new("averageTime", t!("Avg time"), |row: &BackgroundDayUsage| {
                rsx! {
                    span { class: "tabular-nums text-fg-muted",
                        {format_average_call_time(row.duration_ms.get(), row.calls.get())}
                    }
                }
            })
        },
        DataTableColumn {
            align: ColumnAlign::Right,
            width: "w-[80px]",
            header_tip: Some(t!("API-equivalent cost as each agent reported it")),
            sort_value: by_number(cost_or_less),
            ..DataTableColumn::new("cost", t!("Cost"), |row: &BackgroundDayUsage| {
                match row.cost_usd {
                    None => rsx! {
                        span { class: "text-fg-faint", "-" }
                    },
                    Some(cost) => rsx! {
                        span { class: "tabular-nums", {format_cost(cost.get())} }
                    },
                }
            })
        },
    ]
}

/// The cost of a row. An unknown one comes after every other.
fn cost_or_less(row: &BackgroundDayUsage) -> f64 {
    row.cost_usd.map_or(-1.0, Number::get)
}

fn build_column_groups() -> Vec<DataTableColumnGroup> {
    let group = |label, span| DataTableColumnGroup {
        label,
        span,
        icon: None,
    };
    vec![
        group(String::new(), 5),
        group(t!("Tokens"), 4),
        group(String::new(), 2),
    ]
}

/// A row for each job of each day.
#[component]
pub fn BackgroundHistoryCard(days: Vec<BackgroundDayUsage>) -> Element {
    let columns = use_memo_with(language_changes(), |_| build_columns());
    let row_key = use_hook(|| {
        TableFn::new(|row: &BackgroundDayUsage| {
            format!("{}:{}", row.day_start_ms, row.job.as_str())
        })
    });
    let rows = use_memo_with(days, |days| {
        let mut rows = days.clone();
        rows.sort_by(|first, second| {
            largest_first(first.day_start_ms.get(), second.day_start_ms.get())
                .then_with(|| largest_first(cost_or_less(first), cost_or_less(second)))
        });
        rows
    });
    rsx! {
        section {
            aria_label: t!("Background calls by day"),
            class: "bg-surface-raised border border-edge rounded-lg p-4",
            "data-testid": "background-history",
            div { class: "mb-2",
                div { class: "text-xs font-medium text-fg-muted", {t!("Background calls by day")} }
                div { class: "text-[11px] text-fg-faint mt-0.5", {t!("Tokens and cost as each agent reported them")} }
            }
            div { class: "flex flex-col max-h-96 overflow-x-auto",
                div { class: "min-w-[1060px] flex flex-col min-h-0 flex-1",
                    DataTable {
                        columns,
                        column_groups: build_column_groups(),
                        data: rows,
                        row_key,
                        default_sort_key: "day",
                        empty_message: t!("No background calls in this range"),
                        row_test_id: "background-history-row",
                        virtualized: true,
                    }
                }
            }
        }
    }
}
