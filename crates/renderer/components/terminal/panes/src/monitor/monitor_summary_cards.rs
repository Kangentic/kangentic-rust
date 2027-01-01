//! The four numbers above the monitor's sessions.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::MonitorSessionRow;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::marks::ActivityMarkName;
use kangentic_ui_common::marks::activity_mark::ActivityMark;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::FOLDER_GIT_2;
use kangentic_ui_stores_board::Rows;

use crate::monitor::monitor_view_model::summarize;
use crate::terminals_page::use_terminals_page;

/// The color of a number above 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    Attention,
    Active,
}

#[component]
fn SummaryTile(
    label: String,
    icon: Element,
    value: usize,
    sub: Option<String>,
    tip: String,
    test_id: &'static str,
    tone: Option<Tone>,
) -> Element {
    let page = use_terminals_page();
    // The numbers are of every project, so opening another one changes nothing about what they count.
    let pulse = page
        .terminals()
        .use_value_pulse(Some(value.to_string()), "monitor");
    let lit = tone.filter(|_| value > 0);
    let icon_look = match lit {
        Some(Tone::Attention) => "bg-attention/10 text-attention",
        Some(Tone::Active) => "bg-active/10 text-active",
        None => "bg-surface-hover/60 text-fg-faint",
    };
    let value_look = match lit {
        Some(Tone::Attention) => "text-attention",
        Some(Tone::Active) => "text-active",
        None => "text-fg",
    };
    let sub = sub.unwrap_or_default();
    rsx! {
        Tooltip {
            label: tip,
            draw: move |tip: Vec<Attribute>| {
                let pulse = pulse.clone();
                rsx! {
                    div {
                        class: "w-[224px] flex-shrink-0 bg-surface-raised border border-edge rounded-lg px-4 pt-3 pb-3 flex flex-col",
                        "data-testid": test_id,
                        ..tip,
                        div { class: "flex items-center gap-2 min-w-0",
                            span {
                                class: "flex items-center justify-center w-6 h-6 rounded-md flex-shrink-0 {icon_look}",
                                "aria-hidden": "true",
                                {icon.clone()}
                            }
                            span { class: "text-[11px] uppercase tracking-wider text-fg-muted truncate", "{label}" }
                        }
                        span {
                            onmounted: move |event| pulse.keep(&event),
                            class: "text-3xl font-semibold tabular-nums leading-none mt-2.5 {value_look}",
                            "data-testid": "{test_id}-value",
                            "{value}"
                        }
                        span { class: "text-[11px] text-fg-muted truncate mt-1.5 min-h-[15px]", "{sub}" }
                    }
                }
            },
        }
    }
}

/// `rows` are those of the picked projects, whatever the other filters leave.
#[component]
pub fn MonitorSummaryCards(rows: Rows<MonitorSessionRow>) -> Element {
    let page = use_terminals_page();
    let summary = summarize(&rows);
    let ago = |moment: f64| page.others.local_time().format_relative_time(moment);
    let idle_sub = summary
        .oldest_needs_you_since
        .map(|since| t!("longest since {when}", when = ago(since)));
    let active_sub = if summary.working_project_count > 0 {
        Some(t!(
            "{workingProjectCount, plural, one {across # project} other {across # projects}}",
            workingProjectCount = summary.working_project_count
        ))
    } else {
        summary
            .last_active_at
            .map(|at| t!("last active {when}", when = ago(at)))
    };
    let projects_sub = if summary.finished > 0 {
        t!(
            "{finishedCount, plural, one {# recently finished} other {# recently finished}}",
            finishedCount = summary.finished
        )
    } else {
        t!("with a live session")
    };
    let working_motion = if summary.working > 0 {
        ""
    } else {
        "[&_.kng-march]:[animation:none]! [&_.kng-spin]:[animation:none]!"
    };
    rsx! {
        div { class: "flex flex-wrap gap-2 px-4 pt-3", "data-testid": "monitor-summary",
            SummaryTile {
                label: t!("Idle", context: "Agent status"),
                icon: rsx! {
                    ActivityMark { mark: ActivityMarkName::AgentIdle, size: 15.0 }
                },
                value: summary.needs_you,
                sub: idle_sub,
                tone: Tone::Attention,
                test_id: "monitor-summary-needs-you",
                tip: t!("Agents waiting on a response from you, across every project in view"),
            }
            SummaryTile {
                label: t!("Active", context: "Agent status"),
                icon: rsx! {
                    ActivityMark { mark: ActivityMarkName::AgentWorking, size: 15.0, class: working_motion }
                },
                value: summary.working,
                sub: active_sub,
                tone: Tone::Active,
                test_id: "monitor-summary-working",
                tip: t!("Agents actively running right now, across every project in view"),
            }
            SummaryTile {
                label: t!("Paused", context: "Agent status"),
                icon: rsx! {
                    ActivityMark { mark: ActivityMarkName::AgentPaused, size: 15.0 }
                },
                value: summary.idle,
                sub: (summary.idle > 0).then(|| t!("paused or waiting to start")),
                test_id: "monitor-summary-idle",
                tip: t!("Sessions you paused, plus any queued waiting for a free slot"),
            }
            SummaryTile {
                label: t!("Projects"),
                icon: rsx! {
                    Icon { icon: FOLDER_GIT_2, size: 14.0 }
                },
                value: summary.project_count,
                sub: projects_sub,
                test_id: "monitor-summary-projects",
                tip: t!("Projects in view with at least one live session"),
            }
        }
    }
}
