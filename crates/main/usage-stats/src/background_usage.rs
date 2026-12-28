//! The headless calls the app made for the user, by job and by day.

use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_shared_types::{
    BackgroundCallJob, BackgroundCallTotals, BackgroundDayUsage, BackgroundJobUsage,
    BackgroundModelCount, BackgroundUsage, Number,
};

use super::bucketing::{ChartBucketKind, base_id, bucket_start_for, most_first};
use super::project_usage_reader::BackgroundCallGroupRow;

const fn empty_totals() -> BackgroundCallTotals {
    BackgroundCallTotals {
        calls: Number::ZERO,
        failed_calls: Number::ZERO,
        reported_calls: Number::ZERO,
        input_tokens: Number::ZERO,
        cache_creation_input_tokens: Number::ZERO,
        cache_read_input_tokens: Number::ZERO,
        output_tokens: Number::ZERO,
        cost_usd: None,
        duration_ms: Number::ZERO,
    }
}

fn add_group(totals: &mut BackgroundCallTotals, group: &BackgroundCallGroupRow) {
    totals.calls += group.calls;
    totals.failed_calls += group.failed_calls;
    totals.reported_calls += group.reported_calls;
    totals.input_tokens += group.input_tokens;
    totals.cache_creation_input_tokens += group.cache_creation_input_tokens;
    totals.cache_read_input_tokens += group.cache_read_input_tokens;
    totals.output_tokens += group.output_tokens;
    if let Some(cost_usd) = group.cost_usd {
        totals.cost_usd = Some(totals.cost_usd.unwrap_or(Number::ZERO) + cost_usd);
    }
    totals.duration_ms += group.duration_ms;
}

/// The calls of one job, in all or on one day.
struct JobCalls {
    totals: BackgroundCallTotals,
    /// By agent and model. A missing model and an empty one are the same.
    models: IndexMap<(String, String), BackgroundModelCount>,
}

impl Default for JobCalls {
    fn default() -> Self {
        Self {
            totals: empty_totals(),
            models: IndexMap::new(),
        }
    }
}

impl JobCalls {
    fn add(&mut self, group: &BackgroundCallGroupRow) {
        add_group(&mut self.totals, group);
        let model_id = base_id(group.model_id.as_deref());
        let key = (group.agent.clone(), model_id.clone().unwrap_or_default());
        self.models
            .entry(key)
            .or_insert_with(|| BackgroundModelCount {
                agent: group.agent.clone(),
                model_id,
                calls: Number::ZERO,
            })
            .calls += group.calls;
    }

    /// The totals, and the models with the most calls first.
    fn finish(self) -> (BackgroundCallTotals, Vec<BackgroundModelCount>) {
        let mut models: Vec<BackgroundModelCount> = self.models.into_values().collect();
        models.sort_by(|first, second| most_first(first.calls, second.calls));
        (self.totals, models)
    }
}

/// Adds up the groups. One of a job this version does not know is left out everywhere.
#[must_use]
pub fn fold_background_usage(
    groups: &[BackgroundCallGroupRow],
    zone: &TimeZone,
) -> BackgroundUsage {
    let mut totals = empty_totals();
    let mut by_job: IndexMap<BackgroundCallJob, JobCalls> = BackgroundCallJob::ALL
        .iter()
        .map(|job| (*job, JobCalls::default()))
        .collect();
    let mut by_day: IndexMap<(u64, BackgroundCallJob), (f64, JobCalls)> = IndexMap::new();
    for group in groups {
        let Ok(job) = group.job.parse::<BackgroundCallJob>() else {
            continue;
        };
        add_group(&mut totals, group);
        by_job.entry(job).or_default().add(group);
        let day_start_ms =
            bucket_start_for(group.bucket_start_ms.get(), ChartBucketKind::Day, zone);
        let (_, day) = by_day
            .entry((day_start_ms.to_bits(), job))
            .or_insert_with(|| (day_start_ms, JobCalls::default()));
        day.add(group);
    }
    let job_order = |job: BackgroundCallJob| {
        BackgroundCallJob::ALL
            .iter()
            .position(|other| *other == job)
    };
    by_day.sort_by(
        |(_, first_job), (first_start, _), (_, second_job), (second_start, _)| {
            second_start
                .total_cmp(first_start)
                .then_with(|| job_order(*first_job).cmp(&job_order(*second_job)))
        },
    );
    BackgroundUsage {
        totals,
        by_job: by_job
            .into_iter()
            .map(|(job, calls)| job_usage(job, calls))
            .collect(),
        by_day: by_day
            .into_iter()
            .map(|((_, job), (day_start_ms, calls))| day_usage(day_start_ms, job, calls))
            .collect(),
    }
}

fn job_usage(job: BackgroundCallJob, calls: JobCalls) -> BackgroundJobUsage {
    let (totals, models) = calls.finish();
    BackgroundJobUsage {
        job: job.into(),
        calls: totals.calls,
        failed_calls: totals.failed_calls,
        reported_calls: totals.reported_calls,
        input_tokens: totals.input_tokens,
        cache_creation_input_tokens: totals.cache_creation_input_tokens,
        cache_read_input_tokens: totals.cache_read_input_tokens,
        output_tokens: totals.output_tokens,
        cost_usd: totals.cost_usd,
        duration_ms: totals.duration_ms,
        models,
    }
}

fn day_usage(day_start_ms: f64, job: BackgroundCallJob, calls: JobCalls) -> BackgroundDayUsage {
    let (totals, models) = calls.finish();
    BackgroundDayUsage {
        day_start_ms: day_start_ms.into(),
        job: job.into(),
        calls: totals.calls,
        failed_calls: totals.failed_calls,
        reported_calls: totals.reported_calls,
        input_tokens: totals.input_tokens,
        cache_creation_input_tokens: totals.cache_creation_input_tokens,
        cache_read_input_tokens: totals.cache_read_input_tokens,
        output_tokens: totals.output_tokens,
        cost_usd: totals.cost_usd,
        duration_ms: totals.duration_ms,
        models,
    }
}
