use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::usage_stats::background_call_jobs::background_call_job_label;
use kangentic_shared_types::{BackgroundCallJob, BackgroundCallTotals, BackgroundUsage, OrUnknown};
use kangentic_ui_common::page::SizeWatch;
use kangentic_ui_common::{Tooltip, page};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{BOT, INFO};
use kangentic_ui_stores::usage_dashboard::UsageMetricMode;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_utils_board::format::format_session::format_cost;
use kangentic_ui_utils_board::format::format_tokens::format_token_count;
use wasm_bindgen::JsCast as _;

use super::background_display::{
    Calls as _, LegendColumnStep, background_calls_title, background_job_title,
    background_metric_text, background_tokens, format_call_count, legend_columns,
    rank_background_jobs,
};
use super::charts::number::text;

/// The room between two columns of the legend, as `gap-x-5` makes it.
const LEGEND_COLUMN_GAP_PX: f64 = 20.0;

const fn job_color_class(job: BackgroundCallJob) -> &'static str {
    match job {
        BackgroundCallJob::ConditionCheck => "bg-chart-1",
        BackgroundCallJob::WorkflowStep => "bg-chart-2",
        BackgroundCallJob::TaskSummary => "bg-chart-3",
        BackgroundCallJob::TaskTitle => "bg-chart-4",
        BackgroundCallJob::TerminalName => "bg-chart-5",
        BackgroundCallJob::GitDraft => "bg-chart-6",
    }
}

/// The sum of the metric that the charts do not show, if it is known.
fn other_metric_line(totals: &BackgroundCallTotals, metric: UsageMetricMode) -> Option<String> {
    match metric {
        UsageMetricMode::Cost => (totals.reported_calls.get() != 0.0).then(|| {
            let token_count = format_token_count(background_tokens(totals));
            t!("{tokenCount} tokens", tokenCount = token_count)
        }),
        UsageMetricMode::Tokens => totals.cost_usd.map(|cost| format_cost(cost.get())),
    }
}

/// A job as the lane and the legend draw it.
#[derive(Debug, Clone, PartialEq)]
struct DrawnJob {
    job: OrUnknown<BackgroundCallJob>,
    value: f64,
    name: String,
    title: String,
    /// `None` when the agent reported nothing.
    value_text: Option<String>,
    has_band: bool,
}

impl DrawnJob {
    fn color_class(&self) -> &'static str {
        self.job.known().map(job_color_class).unwrap_or_default()
    }
}

fn drawn_jobs(background: &BackgroundUsage, metric: UsageMetricMode) -> Vec<DrawnJob> {
    let ranked = rank_background_jobs(&background.by_job, metric).into_iter();
    ranked
        .map(|ranked| {
            let usage = ranked.usage;
            let label = usage.job.known().map(background_call_job_label);
            let name = label.map(|label| label.show()).unwrap_or_default();
            let sums = usage.sums();
            DrawnJob {
                title: background_job_title(&name, &sums, &usage.models),
                value_text: background_metric_text(&sums, metric),
                value: ranked.value.unwrap_or(0.0),
                has_band: ranked.value.is_some_and(|value| value > 0.0),
                name,
                job: usage.job,
            }
        })
        .collect()
}

#[component]
fn BackgroundLane(jobs: Vec<DrawnJob>) -> Element {
    let banded: Vec<_> = jobs.into_iter().filter(|job| job.has_band).collect();
    let sum: f64 = banded.iter().map(|job| job.value).sum();
    let is_empty = banded.is_empty();
    let bands = banded.into_iter().map(|job| {
        let (color, id) = (job.color_class(), job.job.as_str().to_owned());
        let share = text(job.value / sum);
        rsx! {
            Tooltip {
                key: "{id}",
                label: job.title,
                draw: move |tip: Vec<Attribute>| rsx! {
                    div {
                        class: "min-w-[3px] basis-0 rounded-[2px] {color}",
                        flex_grow: "{share}",
                        "data-testid": "background-band-{id}",
                        ..tip,
                    }
                },
            }
        }
    });
    rsx! {
        div { class: "flex h-3.5 gap-0.5", "data-testid": "background-lane",
            if is_empty {
                div { class: "flex-1 rounded-[2px] bg-surface-hover" }
            } else {
                {bands}
            }
        }
    }
}

/// The names of the jobs. When they do not fit on one line they stand in even columns.
#[component]
fn BackgroundLegend(jobs: Vec<DrawnJob>) -> Element {
    let legend = page::use_element_ref();
    let mut step = use_signal(|| None::<LegendColumnStep>);
    let written: Vec<_> = jobs
        .iter()
        .map(|job| (job.name.clone(), job.value_text.clone()))
        .collect();
    use_effect_on(written, {
        let legend = legend.clone();
        move |_| {
            let element = legend.get()?;
            let measured = element.clone();
            let mut measure = move || {
                let mut widths = Vec::new();
                let mut entry = measured.first_element_child();
                while let Some(element) = entry {
                    entry = element.next_element_sibling();
                    if let Ok(element) = element.dyn_into::<web_sys::HtmlElement>() {
                        widths.push(f64::from(element.offset_width()));
                    }
                }
                let next = legend_columns(
                    &widths,
                    f64::from(measured.client_width()),
                    LEGEND_COLUMN_GAP_PX,
                );
                if *step.peek() != next {
                    step.set(next);
                }
            };
            measure();
            let watch = SizeWatch::new(measure)?;
            watch.watch(&element);
            Some(watch)
        }
    });
    let columns = step().map_or(jobs.len(), |step| step.columns);
    let entries = jobs.into_iter().map(|job| {
        let id = job.job.as_str().to_owned();
        let (swatch, value_class) = (
            if job.has_band {
                job.color_class()
            } else {
                "border border-fg-faint"
            },
            if job.value_text.is_none() {
                "text-fg-faint"
            } else {
                "text-fg-secondary"
            },
        );
        let (name, value) = (job.name, job.value_text.unwrap_or_else(|| "-".to_owned()));
        rsx! {
            Tooltip {
                key: "{id}",
                label: job.title,
                draw: move |tip: Vec<Attribute>| rsx! {
                    span {
                        class: "inline-flex items-center gap-1.5 text-xs whitespace-nowrap",
                        "data-testid": "background-job-{id}",
                        ..tip,
                        span {
                            class: "w-2.5 h-2.5 rounded-[2px] flex-shrink-0 {swatch}",
                            "data-testid": "background-job-{id}-swatch",
                            aria_hidden: "true",
                        }
                        span { class: "text-fg-muted", "{name}" }
                        span {
                            class: "tabular-nums {value_class}",
                            "data-testid": "background-job-{id}-value",
                            "{value}"
                        }
                    }
                },
            }
        }
    });
    rsx! {
        div {
            onmounted: move |event| legend.keep(&event),
            class: if step().is_some() {
                "grid grid-flow-col justify-start justify-items-start gap-x-5 gap-y-1.5"
            } else {
                "flex flex-wrap gap-x-5 gap-y-1.5"
            },
            grid_template_rows: step().map(|step| format!("repeat({}, auto)", step.rows)),
            "data-testid": "background-legend",
            "data-legend-columns": "{columns}",
            {entries}
        }
    }
}

/// What the app's own calls to an agent used, by what they were for.
#[component]
pub fn BackgroundCard(
    #[props(!optional)] background: Option<BackgroundUsage>,
    metric: UsageMetricMode,
    #[props(default)] loading: bool,
) -> Element {
    let shown = background.filter(|background| !loading && background.totals.calls.get() > 0.0);
    rsx! {
        section {
            aria_label: t!("Background calls"),
            class: "@container bg-surface-raised border border-edge rounded-lg px-4 py-3",
            "data-testid": "background-card",
            div { class: "flex items-center gap-2 min-w-0",
                Icon { icon: BOT, size: 14.0, class: "text-fg-muted flex-shrink-0" }
                span { class: "text-[11px] uppercase tracking-wider text-fg-muted flex-shrink-0", {t!("Background")} }
                Tooltip {
                    label: t!("Headless agent calls Kangentic makes for you, kept out of the totals above"),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            aria_label: t!("About background calls"),
                            class: "flex items-center text-fg-faint hover:text-fg-muted cursor-help",
                            "data-testid": "background-card-about",
                            ..tip,
                            Icon { icon: INFO, size: 12.0 }
                        }
                    },
                }
            }
            if loading {
                div {
                    class: "pt-3.5 pb-1",
                    aria_busy: "true",
                    "data-testid": "background-card-loading",
                    div { class: "h-5 w-56 max-w-full rounded bg-surface-hover animate-pulse" }
                }
            } else if let Some(background) = shown {
                BackgroundTotals { background, metric }
            } else {
                div { class: "text-sm text-fg-faint pt-3.5 pb-1", "data-testid": "background-card-empty",
                    {t!("No background calls in this range")}
                }
            }
        }
    }
}

/// The part of the card there is with calls.
#[component]
fn BackgroundTotals(background: BackgroundUsage, metric: UsageMetricMode) -> Element {
    let totals = &background.totals;
    let models: Vec<_> = background
        .by_job
        .iter()
        .flat_map(|job| job.models.clone())
        .collect();
    let jobs = drawn_jobs(&background, metric);
    let total_value = background_metric_text(totals, metric);
    let other_line = other_metric_line(totals, metric);
    let call_count = format_call_count(totals.calls);
    let value_class = if total_value.is_none() {
        "text-fg-faint"
    } else {
        "text-fg"
    };
    let total_value = total_value.unwrap_or_else(|| "-".to_owned());
    rsx! {
        div { class: "flex flex-col mt-2.5 @[640px]:flex-row",
            Tooltip {
                label: background_calls_title(totals, &models),
                draw: move |tip: Vec<Attribute>| rsx! {
                    div {
                        class: "flex flex-wrap items-baseline gap-x-3 gap-y-0.5 min-w-0 pb-2.5 mb-3 border-b border-edge @[640px]:flex-col @[640px]:flex-nowrap @[640px]:items-start @[640px]:w-[168px] @[640px]:flex-shrink-0 @[640px]:pb-0 @[640px]:mb-0 @[640px]:pr-4 @[640px]:mr-4 @[640px]:border-b-0 @[640px]:border-r",
                        "data-testid": "background-total",
                        ..tip,
                        span { class: "text-[11px] uppercase tracking-wider text-fg-muted", {t!("Total")} }
                        span {
                            class: "text-2xl font-semibold tabular-nums leading-8 {value_class}",
                            "data-testid": "background-total-value",
                            "{total_value}"
                        }
                        span { class: "text-[11px] text-fg-muted tabular-nums", "{call_count}" }
                        if let Some(other_line) = &other_line {
                            span { class: "text-[11px] text-fg-faint tabular-nums", "{other_line}" }
                        }
                    }
                },
            }
            div { class: "flex-1 min-w-0 flex flex-col justify-center gap-2.5",
                BackgroundLane { jobs: jobs.clone() }
                BackgroundLegend { jobs }
            }
        }
    }
}
