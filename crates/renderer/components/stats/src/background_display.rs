//! What the Background card and its table of days say of a set of calls.
//!
//! A number the agent did not report is `None`, which shows as a dash. A zero would say the call was free.

use std::cmp::Ordering;

use indexmap::IndexSet;
use kangentic_i18n::{Locale, format_number, t};
use kangentic_shared_content::usage_stats::background_call_jobs::BACKGROUND_CALL_JOBS;
use kangentic_shared_domain::agent::{base_model_label, parse_model_id};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    BackgroundCallTotals, BackgroundDayUsage, BackgroundJobUsage, BackgroundModelCount, Number,
};
use kangentic_ui_stores::usage_dashboard::UsageMetricMode;
use kangentic_ui_utils_board::format::agent_display_name::agent_short_name;
use kangentic_ui_utils_board::format::format_session::{format_cost, format_duration};
use kangentic_ui_utils_board::format::format_tokens::format_token_count;
use serde::Serialize;

use super::use_stats_data::largest_first;

/// A set of calls that knows its sums.
pub trait Calls {
    fn sums(&self) -> BackgroundCallTotals;
}

macro_rules! calls_with_sums {
    ($($set:ty),*) => {$(
        impl Calls for $set {
            fn sums(&self) -> BackgroundCallTotals {
                BackgroundCallTotals {
                    calls: self.calls,
                    failed_calls: self.failed_calls,
                    reported_calls: self.reported_calls,
                    input_tokens: self.input_tokens,
                    cache_creation_input_tokens: self.cache_creation_input_tokens,
                    cache_read_input_tokens: self.cache_read_input_tokens,
                    output_tokens: self.output_tokens,
                    cost_usd: self.cost_usd,
                    duration_ms: self.duration_ms,
                }
            }
        }
    )*};
}

calls_with_sums!(BackgroundCallTotals, BackgroundJobUsage, BackgroundDayUsage);

fn is_zero(count: Number) -> bool {
    count.get() == 0.0
}

/// A count with its separators, which are English in every language.
fn counted(count: Number) -> String {
    format_number(Locale::En, count.get())
}

/// Fresh input and output, as the Tokens tile counts them.
#[must_use]
pub fn background_tokens(totals: &BackgroundCallTotals) -> f64 {
    totals.input_tokens.get() + totals.output_tokens.get()
}

#[must_use]
pub fn background_metric_text(
    totals: &BackgroundCallTotals,
    metric: UsageMetricMode,
) -> Option<String> {
    match metric {
        UsageMetricMode::Cost => totals.cost_usd.map(|cost| format_cost(cost.get())),
        UsageMetricMode::Tokens => {
            (!is_zero(totals.reported_calls)).then(|| format_token_count(background_tokens(totals)))
        }
    }
}

/// The name of the model, the same for one with a larger context window. Without a model it is the agent's own.
#[must_use]
pub fn background_model_label(model: &BackgroundModelCount) -> String {
    if let Some(id) = &model.model_id {
        return base_model_label(None, &parse_model_id(id).base_id);
    }
    t!(
        "{agentName} default",
        agentName = agent_short_name(Some(&model.agent))
    )
}

fn once_each(names: impl Iterator<Item = String>) -> String {
    let names: IndexSet<_> = names.collect();
    names.into_iter().collect::<Vec<_>>().join(", ")
}

/// Every model of the calls once, in the order they came.
#[must_use]
pub fn background_model_line(models: &[BackgroundModelCount]) -> String {
    once_each(models.iter().map(background_model_label))
}

#[must_use]
pub fn format_call_count(calls: Number) -> String {
    t!(
        "{calls, plural, one {{callCount} call} other {{callCount} calls}}",
        calls = calls.get(),
        callCount = counted(calls)
    )
}

/// Tenths of a second below a minute, because a check takes about two seconds.
#[must_use]
pub fn format_average_call_time(duration_ms: f64, calls: f64) -> String {
    if calls == 0.0 {
        return "-".to_owned();
    }
    let average = duration_ms / calls;
    if average < 60_000.0 {
        format!("{}s", js::to_fixed(average / 1000.0, 1))
    } else {
        format_duration(average)
    }
}

/// The tooltip of a set of calls. It names the agents that reported nothing.
#[must_use]
pub fn background_calls_title(
    totals: &BackgroundCallTotals,
    models: &[BackgroundModelCount],
) -> String {
    if is_zero(totals.calls) {
        return t!("No calls in this range");
    }
    let (calls, call_count) = (totals.calls.get(), counted(totals.calls));
    let mut parts = vec![if totals.failed_calls.get() > 0.0 {
        t!(
            "{calls, plural, one {{callCount} call, {failedCount} failed or timed out (still paid for).} other {{callCount} calls, {failedCount} failed or timed out (still paid for).}}",
            calls = calls,
            callCount = call_count,
            failedCount = counted(totals.failed_calls)
        )
    } else {
        t!(
            "{calls, plural, one {{callCount} call.} other {{callCount} calls.}}",
            calls = calls,
            callCount = call_count
        )
    }];
    if is_zero(totals.reported_calls) {
        let agents = once_each(
            models
                .iter()
                .map(|model| agent_short_name(Some(&model.agent))),
        );
        parts.push(if agents.is_empty() {
            t!("The agent reported no usage for these calls, so their tokens and cost are not known.")
        } else {
            t!(
                "{agents} reported no usage for these calls, so their tokens and cost are not known.",
                agents = agents
            )
        });
    } else {
        if totals.reported_calls.get() < calls {
            parts.push(t!(
                "Usage reported for {reportedCount} of them.",
                reportedCount = counted(totals.reported_calls)
            ));
        }
        parts.push(t!(
            "{freshInput} fresh input, {output} output, {cacheWrite} cache write, {cacheRead} cache read.",
            freshInput = format_token_count(totals.input_tokens.get()),
            output = format_token_count(totals.output_tokens.get()),
            cacheWrite = format_token_count(totals.cache_creation_input_tokens.get()),
            cacheRead = format_token_count(totals.cache_read_input_tokens.get())
        ));
    }
    parts.push(t!(
        "Average {averageTime} per call.",
        averageTime = format_average_call_time(totals.duration_ms.get(), calls)
    ));
    parts.join(" ")
}

/// The tooltip of a job. The card shows only its value, so its models and its calls stand here.
#[must_use]
pub fn background_job_title(
    job_name: &str,
    totals: &BackgroundCallTotals,
    models: &[BackgroundModelCount],
) -> String {
    let model_line = background_model_line(models);
    let head = if model_line.is_empty() {
        t!("{jobName}.", jobName = job_name)
    } else {
        t!(
            "{jobName}, {modelLine}.",
            jobName = job_name,
            modelLine = model_line
        )
    };
    format!("{head} {}", background_calls_title(totals, models))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RankedBackgroundJob {
    pub usage: BackgroundJobUsage,
    /// Its cost or its tokens, or `None` when the agent reported none.
    pub value: Option<f64>,
}

fn place_of(usage: &BackgroundJobUsage) -> Option<usize> {
    // `None`, for a job this version does not know, comes first. In the original it is -1.
    let job = usage.job.known()?;
    BACKGROUND_CALL_JOBS.iter().position(|known| *known == job)
}

/// The jobs that ran, the largest first and one with nothing reported last.
#[must_use]
pub fn rank_background_jobs(
    by_job: &[BackgroundJobUsage],
    metric: UsageMetricMode,
) -> Vec<RankedBackgroundJob> {
    let ran = by_job.iter().filter(|usage| usage.calls.get() > 0.0);
    let valued = ran.map(|usage| RankedBackgroundJob {
        usage: usage.clone(),
        value: match metric {
            UsageMetricMode::Cost => usage.cost_usd.map(Number::get),
            UsageMetricMode::Tokens => {
                (!is_zero(usage.reported_calls)).then(|| background_tokens(&usage.sums()))
            }
        },
    });
    let mut ranked: Vec<_> = valued.collect();
    ranked.sort_by(|first, second| {
        let by_value = match (first.value, second.value) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(first), Some(second)) => largest_first(first, second),
        };
        by_value
            .then_with(|| largest_first(first.usage.calls.get(), second.usage.calls.get()))
            .then_with(|| place_of(&first.usage).cmp(&place_of(&second.usage)))
    });
    ranked
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LegendColumnStep {
    pub columns: usize,
    pub rows: usize,
}

/// The columns of a legend that does not fit on one line, or `None` when it does.
///
/// As many columns as the widest entry allows, then as few rows as they need, then as few columns as those rows
/// need. Six entries stand three and three, where a wrapped line would leave one alone.
#[must_use]
pub fn legend_columns(
    item_widths: &[f64],
    available_width: f64,
    column_gap: f64,
) -> Option<LegendColumnStep> {
    let count = item_widths.len();
    let gaps = count.checked_sub(1)?;
    let one_line =
        item_widths.iter().fold(0.0, |sum, width| sum + width) + column_gap * gaps as f64;
    if one_line <= available_width {
        return None;
    }
    let widest = item_widths
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    let fitting = ((available_width + column_gap) / (widest + column_gap)).floor();
    let rows = count.div_ceil((fitting.max(1.0) as usize).min(count));
    Some(LegendColumnStep {
        columns: count.div_ceil(rows),
        rows,
    })
}
