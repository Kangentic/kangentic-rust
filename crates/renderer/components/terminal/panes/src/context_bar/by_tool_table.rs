//! What each tool of a session did, in a table that sorts by any column.

use std::cmp::Ordering;

use dioxus::prelude::*;
use kangentic_i18n::{Message, compare_text, msg, t};
use kangentic_shared_domain::js::{round, to_fixed};
use kangentic_shared_types::{Number, PerToolStat};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::layout::data_table::{SortDirection, sort_state_of};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_DOWN, CHEVRON_UP, TRIANGLE_EXCLAMATION_POINT};
use kangentic_ui_utils_board::format::format_session::{format_cost, format_duration};
use kangentic_ui_utils_board::format::format_tokens::format_token_count;

/// Milliseconds and tenths of a second for a short run, because most tools take less than a second.
#[must_use]
pub fn format_tool_duration(milliseconds: f64) -> String {
    if milliseconds < 1000.0 {
        return format!("{}ms", Number::new(round(milliseconds)));
    }
    if milliseconds < 60_000.0 {
        return format!("{}s", to_fixed(milliseconds / 1000.0, 1));
    }
    format_duration(milliseconds)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Tool,
    Calls,
    Time,
    Avg,
    Tokens,
    Cost,
    InputTokens,
    OutputTokens,
}

impl SortKey {
    /// Its name in the page.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tool => "tool",
            Self::Calls => "calls",
            Self::Time => "time",
            Self::Avg => "avg",
            Self::Tokens => "tokens",
            Self::Cost => "cost",
            Self::InputTokens => "inputTokens",
            Self::OutputTokens => "outputTokens",
        }
    }

    /// What the column of a tool holds, and nothing for the names.
    fn value(self, row: &PerToolStat) -> Option<f64> {
        let reported = |number: Option<Number>| number.map(Number::get);
        match self {
            Self::Tool => None,
            Self::Calls => Some(row.call_count.get()),
            Self::Time => run_time_ms(row),
            Self::Avg => average_duration_ms(row),
            Self::Tokens => reported(row.result_tokens),
            Self::Cost => reported(row.cost_usd),
            Self::InputTokens => reported(row.input_tokens),
            Self::OutputTokens => reported(row.output_tokens),
        }
    }

    fn format(self, value: f64) -> String {
        match self {
            Self::Time | Self::Avg => format_tool_duration(value),
            Self::Cost => format_cost(value),
            Self::Tokens | Self::InputTokens | Self::OutputTokens => format_token_count(value),
            Self::Tool | Self::Calls => Number::new(value).to_string(),
        }
    }

    /// Whether any row has something to show in this column.
    #[must_use]
    pub fn is_shown(self, rows: &[PerToolStat]) -> bool {
        match self {
            Self::Tool | Self::Calls => true,
            Self::Time | Self::Avg => rows.iter().any(|row| row.total_duration_ms.get() > 0.0),
            _ => rows.iter().any(|row| self.value(row).is_some()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortState {
    pub key: SortKey,
    pub direction: SortDirection,
}

const DEFAULT_SORT: SortState = SortState {
    key: SortKey::Calls,
    direction: SortDirection::Desc,
};

/// A call that waited for the user counts no time, so it is left out.
fn timed_call_count(row: &PerToolStat) -> f64 {
    row.call_count.get() + row.interrupted_count.get() - row.waited_count.map_or(0.0, Number::get)
}

fn run_time_ms(row: &PerToolStat) -> Option<f64> {
    (timed_call_count(row) > 0.0).then(|| row.total_duration_ms.get())
}

fn average_duration_ms(row: &PerToolStat) -> Option<f64> {
    let timed_calls = timed_call_count(row);
    (timed_calls > 0.0).then(|| round(row.total_duration_ms.get() / timed_calls))
}

/// A tool with no value in the column comes last, whichever way it sorts.
fn compare_rows(left: &PerToolStat, right: &PerToolStat, sort: SortState) -> Ordering {
    let by_name = compare_text(&left.tool_name, &right.tool_name);
    let directed = |order: Ordering| match sort.direction {
        SortDirection::Asc => order,
        SortDirection::Desc => order.reverse(),
    };
    if sort.key == SortKey::Tool {
        return directed(by_name);
    }
    match (sort.key.value(left), sort.key.value(right)) {
        (None, None) => by_name,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(left), Some(right)) => {
            directed(left.partial_cmp(&right).unwrap_or(Ordering::Equal)).then(by_name)
        }
    }
}

#[must_use]
pub fn sorted_rows(rows: &[PerToolStat], sort: SortState) -> Vec<PerToolStat> {
    let mut sorted = rows.to_vec();
    sorted.sort_by(|left, right| compare_rows(left, right, sort));
    sorted
}

const VALUE_COLUMNS: [(SortKey, Message); 6] = [
    (SortKey::Time, msg!("Time")),
    (SortKey::Avg, msg!("Avg")),
    (SortKey::Tokens, msg!("Tokens")),
    (SortKey::Cost, msg!("Cost")),
    (SortKey::InputTokens, msg!("In")),
    (SortKey::OutputTokens, msg!("Out")),
];

fn column_tip(key: SortKey, waited_calls: f64) -> String {
    match key {
        SortKey::Time if waited_calls == 0.0 => t!("How long each tool ran."),
        SortKey::Time => t!(
            "{waitedCalls, plural, one {How long each tool ran. Leaves out the # call that waited for your answer or approval.} other {How long each tool ran. Leaves out the # calls that waited for your answer or approval.}}",
            waitedCalls = waited_calls
        ),
        SortKey::Avg => t!("Average run time of the calls Time counts."),
        SortKey::Tokens => t!(
            "Estimated tokens this tool's output added to the main conversation. Not billed tokens; subagent calls are not counted."
        ),
        _ => String::new(),
    }
}

#[component]
fn SortableHeader(
    label: String,
    sort_key: SortKey,
    sort: SortState,
    onsort: EventHandler<SortKey>,
    #[props(default)] is_left: bool,
    #[props(default)] tip: String,
) -> Element {
    let active = sort.key == sort_key;
    let align = if is_left { "text-left" } else { "text-right" };
    let tone = if active { "text-fg-secondary" } else { "" };
    let arrow = match sort.direction {
        SortDirection::Asc => CHEVRON_UP,
        SortDirection::Desc => CHEVRON_DOWN,
    };
    rsx! {
        th {
            class: "{align} font-normal pt-2 pb-1 pr-3 last:pr-0",
            "aria-sort": sort_state_of(active.then_some(sort.direction)),
            Tooltip {
                label: tip,
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| onsort.call(sort_key),
                        class: "inline-flex items-center gap-0.5 cursor-pointer rounded-sm hover:text-fg-secondary focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-accent {tone}",
                        "data-testid": "by-tool-sort-{sort_key.as_str()}",
                        ..tip,
                        "{label}"
                        if active {
                            Icon { icon: arrow.clone(), size: 11.0 }
                        }
                    }
                },
            }
        }
    }
}

const VALUE_CELL_CLASS: &str = "py-1 pr-3 last:pr-0 text-right text-fg-secondary";

#[component]
pub fn ByToolTable(rows: Vec<PerToolStat>) -> Element {
    let mut requested_sort = use_signal(|| DEFAULT_SORT);
    let any_interrupted = rows.iter().any(|row| row.interrupted_count.get() > 0.0);
    let waited_calls = rows.iter().fold(0.0, |sum, row| {
        sum + row.waited_count.map_or(0.0, Number::get)
    });
    let requested = requested_sort();
    let sort = if requested.key.is_shown(&rows) {
        requested
    } else {
        DEFAULT_SORT
    };
    let onsort = move |key: SortKey| {
        let direction = if sort.key == key {
            sort.direction.reversed()
        } else if key == SortKey::Tool {
            SortDirection::Asc
        } else {
            SortDirection::Desc
        };
        requested_sort.set(SortState { key, direction });
    };
    let columns: Vec<(SortKey, Message)> = VALUE_COLUMNS
        .into_iter()
        .filter(|(key, _)| key.is_shown(&rows))
        .collect();
    let cells: Vec<SortKey> = columns.iter().map(|(key, _)| *key).collect();
    rsx! {
        div {
            "data-testid": "session-summary-by-tool",
            class: "px-4 pb-3 overflow-x-auto border-t border-edge/40",
            table { class: "w-full text-xs tabular-nums",
                thead {
                    tr { class: "text-fg-faint",
                        SortableHeader { label: t!("Tool"), sort_key: SortKey::Tool, sort, onsort, is_left: true }
                        SortableHeader { label: t!("Calls"), sort_key: SortKey::Calls, sort, onsort }
                        for (key, label) in columns {
                            SortableHeader {
                                key: "{key.as_str()}",
                                label: label.show(),
                                sort_key: key,
                                sort,
                                onsort,
                                tip: column_tip(key, waited_calls),
                            }
                        }
                        if any_interrupted {
                            th { class: "text-right font-normal pt-2 pb-1", {t!("Failed")} }
                        }
                    }
                }
                tbody {
                    for row in sorted_rows(&rows, sort) {
                        ToolRow { key: "{row.tool_name}", row, cells: cells.clone(), any_interrupted }
                    }
                }
            }
        }
    }
}

#[component]
fn ToolRow(row: PerToolStat, cells: Vec<SortKey>, any_interrupted: bool) -> Element {
    let name = row.tool_name.clone();
    rsx! {
        tr { class: "border-t border-edge/40",
            td { class: "py-1 pr-3 last:pr-0 text-fg-secondary font-mono max-w-[180px] truncate",
                Tooltip {
                    label: name.clone(),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span { ..tip, "{name}" }
                    },
                }
            }
            td { class: VALUE_CELL_CLASS, "{row.call_count}" }
            for key in cells {
                td { key: "{key.as_str()}", class: VALUE_CELL_CLASS,
                    if let Some(value) = key.value(&row) {
                        {key.format(value)}
                    } else {
                        span { class: "text-fg-disabled", "-" }
                    }
                }
            }
            if any_interrupted {
                td { class: "py-1 text-right",
                    if row.interrupted_count.get() > 0.0 {
                        span { class: "inline-flex items-center gap-0.5 text-amber-400/80",
                            Icon { icon: TRIANGLE_EXCLAMATION_POINT, size: 10.0 }
                            "{row.interrupted_count}"
                        }
                    } else {
                        span { class: "text-fg-disabled", "-" }
                    }
                }
            }
        }
    }
}
