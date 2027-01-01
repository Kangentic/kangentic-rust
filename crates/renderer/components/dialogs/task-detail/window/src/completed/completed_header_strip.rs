//! The numbers of a finished task in one row: `CompletedHeaderStrip.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{GitTaskChangesResultTotals, OrUnknown, Task, TaskReport};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::issue_links::issue_chip::{IssueChip, IssueChipVariant};
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::page;
use kangentic_ui_hooks::git::pr_state::pr_state_presentation;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CIRCLE_CHECK, CIRCLE_X, GIT_PULL_REQUEST};
use kangentic_ui_stores::Shared;
use kangentic_ui_utils_board::format::format_session::{
    format_cost, format_span, format_span_compact,
};
use kangentic_ui_utils_board::format::format_tokens::format_token_count;

use super::agent_kind_labels::agent_kind_label;
use super::report_parts::elapsed_ms_of;
use crate::app::use_task_detail_app;

/// How narrow the row can be for a number to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shows {
    Always,
    /// Only in a wide row.
    Wide,
    /// It opens something, and goes in a narrow row.
    Link,
}

struct Metric {
    key: &'static str,
    label: String,
    value: Element,
    tip: String,
    shows: Shows,
}

impl Metric {
    fn new(key: &'static str, label: String, value: Element) -> Self {
        Self {
            key,
            label,
            value,
            tip: String::new(),
            shows: Shows::Always,
        }
    }

    const fn visibility_class(&self) -> &'static str {
        match self.shows {
            Shows::Always => "flex",
            Shows::Wide => "hidden @[770px]:flex",
            Shows::Link => "hidden @[630px]:flex",
        }
    }
}

/// The line between a number and the next one. It goes with what it stands before.
fn separator_class(after: &[Metric]) -> &'static str {
    if after.is_empty() {
        ""
    } else if after.iter().all(|metric| metric.shows == Shows::Link) {
        "border-edge @[630px]:mr-3 @[630px]:border-r @[630px]:pr-3 @[1035px]:mr-4 @[1035px]:pr-4"
    } else {
        "mr-3 border-r border-edge pr-3 @[1035px]:mr-4 @[1035px]:pr-4"
    }
}

fn plain(text: String) -> Element {
    rsx! {
        {text}
    }
}

#[component]
pub fn CompletedHeaderStrip(
    task: Shared<Task>,
    report: Shared<TaskReport>,
    /// What git counted. It wins over what the sessions counted.
    git_totals: Option<GitTaskChangesResultTotals>,
) -> Element {
    let metrics = use_metrics(&task, &report, git_totals);
    let exit_code = report
        .summary
        .as_ref()
        .and_then(|summary| summary.exit_code)
        .filter(|exit_code| exit_code.get() != 0.0);
    let status = exit_code.map_or_else(
        || t!("Completed", context: "task status"),
        |exit_code| t!("Exited ({exitCode})", exitCode = exit_code.get()),
    );
    let (icon, status_class) = if exit_code.is_some() {
        (
            CIRCLE_X,
            "ml-auto flex flex-shrink-0 items-center gap-[5px] whitespace-nowrap pl-4 text-xs text-red-400",
        )
    } else {
        (
            CIRCLE_CHECK,
            "ml-auto flex flex-shrink-0 items-center gap-[5px] whitespace-nowrap pl-4 text-xs text-green-400",
        )
    };
    let cells = metrics.iter().enumerate().map(|(index, metric)| {
        let separator = separator_class(&metrics[index + 1..]);
        let (key, visibility) = (metric.key, metric.visibility_class());
        let (label, value) = (metric.label.clone(), metric.value.clone());
        rsx! {
            Tooltip {
                key: "{key}",
                label: metric.tip.clone(),
                draw: move |tip: Vec<Attribute>| rsx! {
                    div {
                        class: "{visibility} min-w-0 flex-shrink-0 flex-col gap-[3px] {separator}",
                        "data-testid": "completed-metric-{key}",
                        ..tip,
                        span { class: "text-[11px] text-fg-muted", {label.clone()} }
                        span { class: "flex items-center gap-1.5 whitespace-nowrap text-[15px] font-semibold tabular-nums text-fg",
                            {value.clone()}
                        }
                    }
                },
            }
        }
    });
    rsx! {
        div {
            class: "@container flex-shrink-0 border-b border-edge",
            "data-testid": "completed-header-strip",
            div { class: "flex items-center overflow-hidden px-4 py-[11px]",
                {cells}
                Tooltip {
                    label: status.clone(),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span {
                            class: status_class,
                            "aria-label": status.clone(),
                            "data-testid": "completed-status",
                            ..tip,
                            Icon { icon: icon.clone(), size: 14.0 }
                            span { class: "hidden @[835px]:inline", "aria-hidden": "true", {status.clone()} }
                        }
                    },
                }
            }
        }
    }
}

fn use_metrics(
    task: &Shared<Task>,
    report: &TaskReport,
    git_totals: Option<GitTaskChangesResultTotals>,
) -> Vec<Metric> {
    let app = use_task_detail_app();
    let opener = use_outside().use_link_opener(Some(&task.id));
    let time = app.window.local_time();
    let summary = report.summary.as_ref();
    let started_at = report
        .started_at
        .as_ref()
        .filter(|moment| !moment.is_empty());
    let ended_at = report.ended_at.as_ref().filter(|moment| !moment.is_empty());
    let mut metrics = Vec::new();

    let moments = [
        (
            "started",
            t!("Started", context: "completed task metric"),
            started_at,
        ),
        (
            "ended",
            t!("Ended", context: "completed task metric"),
            ended_at,
        ),
    ];
    for (key, label, moment) in moments {
        if let Some(moment) = moment {
            let value = rsx! {
                MomentValue { value: moment.clone() }
            };
            metrics.push(Metric {
                shows: Shows::Wide,
                ..Metric::new(key, label, value)
            });
        }
    }
    if let (Some(elapsed_ms), Some(started_at), Some(ended_at)) =
        (elapsed_ms_of(report, &time.zone), started_at, ended_at)
    {
        let tip = t!(
            "{elapsedText}, {startedText} to {endedText}",
            elapsedText = format_span(elapsed_ms),
            startedText = time.format_date_time(started_at),
            endedText = time.format_date_time(ended_at)
        );
        let value = rsx! {
            SpanValue { milliseconds: elapsed_ms }
        };
        metrics.push(Metric {
            tip,
            ..Metric::new(
                "elapsed",
                t!("Elapsed", context: "completed task metric"),
                value,
            )
        });
    }
    if let Some(activity) = &report.activity {
        let (active_ms, waiting_ms) = (activity.active_ms.get(), activity.waiting_ms.get());
        let tip = t!(
            "{activeText} working, out of {runningText} with an agent running",
            activeText = format_span(active_ms),
            runningText = format_span(active_ms + waiting_ms)
        );
        let value = rsx! {
            SpanValue { milliseconds: active_ms }
        };
        metrics.push(Metric {
            tip,
            ..Metric::new(
                "active",
                t!("Active", context: "completed task metric"),
                value,
            )
        });
        let waiting = format_span(waiting_ms);
        let tip = if activity.approval_ms.get() > 0.0 {
            t!(
                "{waitingText} waiting on you, {approvalText} of it on an approval",
                waitingText = waiting,
                approvalText = format_span(activity.approval_ms.get())
            )
        } else {
            t!("{waitingText} waiting on you", waitingText = waiting)
        };
        let value = rsx! {
            SpanValue { milliseconds: waiting_ms }
        };
        metrics.push(Metric {
            tip,
            ..Metric::new(
                "waiting",
                t!("Waiting", context: "completed task metric"),
                value,
            )
        });
    } else if let Some(summary) = summary.filter(|summary| summary.duration_ms.get() > 0.0) {
        metrics.push(Metric::new(
            "agent-runtime",
            t!("Agent runtime", context: "completed task metric"),
            plain(format_span(summary.duration_ms.get())),
        ));
    }
    let changes = git_totals
        .map(|totals| [totals.insertions, totals.deletions, totals.files_changed])
        .or_else(|| {
            summary.map(|summary| {
                [
                    summary.lines_added,
                    summary.lines_removed,
                    summary.files_changed,
                ]
            })
        })
        .map(|changes| changes.map(|count| count.get()));
    if let Some([added, removed, files]) =
        changes.filter(|counts| counts.iter().any(|count| *count > 0.0))
    {
        let value = rsx! {
            Tooltip {
                label: t!("{linesAdded, plural, one {# line added} other {# lines added}}", linesAdded = added),
                draw: move |tip: Vec<Attribute>| rsx! {
                    span { class: "text-green-400/80", ..tip, "+" {format_token_count(added)} }
                },
            }
            Tooltip {
                label: t!("{linesRemoved, plural, one {# line removed} other {# lines removed}}", linesRemoved = removed),
                draw: move |tip: Vec<Attribute>| rsx! {
                    span { class: "text-red-400/80", ..tip, "-" {format_token_count(removed)} }
                },
            }
            if files > 0.0 {
                span { class: "hidden text-[13px] font-normal text-fg-muted @[1035px]:inline",
                    {t!("{filesChanged, plural, one {# file} other {# files}}", filesChanged = files)}
                }
            }
        };
        let tip = if files > 0.0 {
            t!(
                "{filesChanged, plural, one {# file changed} other {# files changed}}",
                filesChanged = files
            )
        } else {
            String::new()
        };
        metrics.push(Metric {
            tip,
            ..Metric::new(
                "changes",
                t!("Changes", context: "completed task metric"),
                value,
            )
        });
    }
    if let Some(number) = task.pr_number {
        let known_state = task.pr_state.as_ref().and_then(OrUnknown::known);
        let state = pr_state_presentation(known_state, None)
            .label
            .map(|label| label.show());
        let state = state.filter(|state| !state.is_empty());
        let named = |state: &String| {
            t!(
                "PR #{prNumber} ({prLabel})",
                prNumber = number.get(),
                prLabel = state
            )
        };
        let value = if let Some(url) = task.pr_url.clone().filter(|url| !url.is_empty()) {
            let label = state
                .as_ref()
                .map_or_else(|| t!("PR #{prNumber}", prNumber = number.get()), named);
            let open = opener.open;
            rsx! {
                Tooltip {
                    label,
                    rows: opener.rows.clone(),
                    draw: move |tip: Vec<Attribute>| {
                        let url = url.clone();
                        rsx! {
                            button {
                                r#type: "button",
                                onclick: move |event| open.call((url.clone(), page::click_modifiers(&event))),
                                class: "inline-flex items-center gap-[5px] rounded text-purple-400 hover:underline focus:outline-none focus-visible:ring-1 focus-visible:ring-accent",
                                ..tip,
                                Icon { icon: GIT_PULL_REQUEST, size: 14.0 }
                                "#"
                                "{number}"
                            }
                        }
                    },
                }
            }
        } else {
            rsx! {
                Tooltip {
                    label: state.as_ref().map_or_else(String::new, named),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span { class: "inline-flex items-center gap-[5px] text-purple-400", ..tip,
                            Icon { icon: GIT_PULL_REQUEST, size: 14.0 }
                            "#"
                            "{number}"
                        }
                    },
                }
            }
        };
        let value = rsx! {
            {value}
            if let Some(state) = state {
                span { class: "hidden text-[13px] font-normal capitalize text-fg-muted @[1035px]:inline", {state} }
            }
        };
        metrics.push(Metric::new(
            "pull-request",
            t!("Pull request", context: "completed task metric"),
            value,
        ));
    }
    if !task.issue_links.is_empty() {
        let value = rsx! {
            IssueChip {
                task_id: task.id.clone(),
                issue_links: task.issue_links.clone(),
                variant: IssueChipVariant::Metric,
                test_id: "completed-issues",
            }
        };
        metrics.push(Metric {
            shows: Shows::Link,
            ..Metric::new(
                "issues",
                t!("Issues", context: "completed task metric"),
                value,
            )
        });
    }
    if app.elsewhere.task_artifact_count(task) > 0 {
        let value = app.elsewhere.artifacts_chip(task, "completed-artifacts");
        metrics.push(Metric {
            shows: Shows::Link,
            ..Metric::new(
                "artifacts",
                t!("Artifacts", context: "completed task metric"),
                value,
            )
        });
    }
    if let Some(summary) = summary.filter(|summary| summary.total_cost_usd.get() > 0.0) {
        let by_agent = report.agents.iter().filter_map(|agent| {
            let cost = agent.cost_usd.filter(|cost| cost.get() > 0.0)?;
            Some(t!(
                "{agentName} {agentCost}",
                context: "completed task cost by agent",
                agentName = agent_kind_label(agent.kind).show(),
                agentCost = format_cost(cost.get())
            ))
        });
        let by_agent: Vec<String> = by_agent.collect();
        let tip = if by_agent.len() >= 2 {
            by_agent.join("\n")
        } else {
            String::new()
        };
        metrics.push(Metric {
            tip,
            ..Metric::new(
                "cost",
                t!("Cost", context: "completed task metric"),
                plain(format_cost(summary.total_cost_usd.get())),
            )
        });
    }
    metrics
}

#[component]
fn MomentValue(value: String) -> Element {
    let time = use_task_detail_app().window.local_time();
    let (wide, narrow) = (
        time.format_month_day_time(&value),
        time.format_month_day(&value),
    );
    rsx! {
        Tooltip {
            label: time.format_date_time(&value),
            draw: move |tip: Vec<Attribute>| rsx! {
                span { ..tip,
                    span { class: "hidden @[1170px]:inline", {wide.clone()} }
                    span { class: "@[1170px]:hidden", {narrow.clone()} }
                }
            },
        }
    }
}

#[component]
fn SpanValue(milliseconds: f64) -> Element {
    rsx! {
        span {
            span { class: "hidden @[630px]:inline", {format_span(milliseconds)} }
            span { class: "@[630px]:hidden", {format_span_compact(milliseconds)} }
        }
    }
}
