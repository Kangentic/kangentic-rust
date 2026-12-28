//! `src/shared/retrieval/index-summary.ts`: what the index holds, summed over projects, and what still waits.

use indexmap::IndexMap;
use kangentic_shared_types::{
    KnowledgeGraphIndexCorpus, KnowledgeGraphIndexCorpusSummary, KnowledgeGraphIndexCounts,
    KnowledgeGraphIndexSummary, KnowledgeGraphSourceStatus, KnowledgeGraphSummaryCounts,
    KnowledgeGraphSummaryCountsState, KnowledgeGraphSummaryStatus, Number, SummaryChoice,
    SummaryChoiceCount,
};
use serde::Serialize;

use crate::js;

/// Whether a project with this many indexed conversations counts as indexed.
#[must_use]
pub fn is_indexed_project(conversations: Number) -> bool {
    conversations > 0.0
}

/// What the scheduler of the summaries is doing: the part of the counts that is not in the database.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryActivity {
    pub skipped: Number,
    pub state: KnowledgeGraphSummaryCountsState,
    pub retry_in_ms: Option<Number>,
    pub choice: Option<SummaryChoice>,
}

pub const NO_SUMMARY_ACTIVITY: SummaryActivity = SummaryActivity {
    skipped: Number::ZERO,
    state: KnowledgeGraphSummaryCountsState::Idle,
    retry_in_ms: None,
    choice: None,
};

pub const NO_SUMMARIES: KnowledgeGraphSummaryCounts = KnowledgeGraphSummaryCounts {
    written: Number::ZERO,
    finished_tasks: Number::ZERO,
    awaiting_rewrite: Number::ZERO,
    written_with: Vec::new(),
    skipped: Number::ZERO,
    state: KnowledgeGraphSummaryCountsState::Idle,
    retry_in_ms: None,
    choice: None,
};

pub const NO_SOURCE: KnowledgeGraphSourceStatus = KnowledgeGraphSourceStatus {
    count: Number::ZERO,
    percent: None,
    minutes_left: None,
};

/// Of several projects' states, the highest one shows.
const fn state_rank(state: KnowledgeGraphSummaryCountsState) -> u8 {
    match state {
        KnowledgeGraphSummaryCountsState::Idle => 0,
        KnowledgeGraphSummaryCountsState::Retrying => 1,
        KnowledgeGraphSummaryCountsState::Writing => 2,
    }
}

/// The counts by what wrote them, most first. A missing model or effort is the same as an empty one.
fn merge_written_with<'lists>(
    entries: impl Iterator<Item = &'lists SummaryChoiceCount>,
) -> Vec<SummaryChoiceCount> {
    let mut by_choice: IndexMap<(&str, &str, &str), SummaryChoiceCount> = IndexMap::new();
    for entry in entries {
        let key = (
            entry.agent.as_str(),
            entry.model.as_deref().unwrap_or_default(),
            entry.effort.as_deref().unwrap_or_default(),
        );
        by_choice
            .entry(key)
            .and_modify(|sum| sum.count += entry.count)
            .or_insert_with(|| entry.clone());
    }
    let mut merged: Vec<_> = by_choice.into_values().collect();
    merged.sort_by(|left, right| right.count.get().total_cmp(&left.count.get()));
    merged
}

#[must_use]
pub fn sum_summary_counts(list: &[KnowledgeGraphSummaryCounts]) -> KnowledgeGraphSummaryCounts {
    let mut state = KnowledgeGraphSummaryCountsState::Idle;
    let mut retry_in_ms: Option<Number> = None;
    for entry in list {
        if state_rank(entry.state) > state_rank(state) {
            state = entry.state;
        }
        if let Some(wait) = entry.retry_in_ms
            && entry.state == KnowledgeGraphSummaryCountsState::Retrying
        {
            let soonest =
                retry_in_ms.map_or(wait.get(), |sooner| js::min(sooner.get(), wait.get()));
            retry_in_ms = Some(soonest.into());
        }
    }
    let total = |count: fn(&KnowledgeGraphSummaryCounts) -> Number| list.iter().map(count).sum();
    KnowledgeGraphSummaryCounts {
        written: total(|entry| entry.written),
        finished_tasks: total(|entry| entry.finished_tasks),
        awaiting_rewrite: total(|entry| entry.awaiting_rewrite),
        written_with: merge_written_with(list.iter().flat_map(|entry| &entry.written_with)),
        skipped: total(|entry| entry.skipped),
        state,
        retry_in_ms: retry_in_ms.filter(|_| state == KnowledgeGraphSummaryCountsState::Retrying),
        choice: list.iter().find_map(|entry| entry.choice.clone()),
    }
}

fn sum_corpora<'lists>(
    entries: impl Iterator<Item = &'lists KnowledgeGraphIndexCorpusSummary>,
) -> Vec<KnowledgeGraphIndexCorpusSummary> {
    let mut by_corpus: IndexMap<KnowledgeGraphIndexCorpus, KnowledgeGraphIndexCorpusSummary> =
        IndexMap::new();
    for entry in entries {
        by_corpus
            .entry(entry.corpus)
            .and_modify(|sum| {
                sum.documents += entry.documents;
                sum.chunks += entry.chunks;
                sum.embedded_chunks += entry.embedded_chunks;
                sum.embeds &= entry.embeds;
            })
            .or_insert(*entry);
    }
    by_corpus.into_values().collect()
}

#[must_use]
pub fn sum_index_counts(list: &[KnowledgeGraphIndexCounts]) -> KnowledgeGraphIndexCounts {
    let summaries: Vec<_> = list.iter().map(|counts| counts.summaries.clone()).collect();
    KnowledgeGraphIndexCounts {
        corpora: sum_corpora(list.iter().flat_map(|counts| &counts.corpora)),
        summaries: sum_summary_counts(&summaries),
    }
}

#[must_use]
pub fn sum_index(list: &[KnowledgeGraphIndexSummary]) -> KnowledgeGraphIndexSummary {
    let summaries: Vec<_> = list
        .iter()
        .map(|summary| summary.summaries.clone())
        .collect();
    KnowledgeGraphIndexSummary {
        corpora: sum_corpora(list.iter().flat_map(|summary| &summary.corpora)),
        summaries: sum_summary_counts(&summaries),
        storage_bytes: list.iter().map(|summary| summary.storage_bytes).sum(),
    }
}

fn waiting_chunks_of(entry: &KnowledgeGraphIndexCorpusSummary) -> Number {
    if entry.embeds {
        js::max(0.0, (entry.chunks - entry.embedded_chunks).get()).into()
    } else {
        Number::ZERO
    }
}

/// The corpora with passages that have no vector yet.
#[must_use]
pub fn waiting_corpora_of(
    corpora: &[KnowledgeGraphIndexCorpusSummary],
) -> Vec<KnowledgeGraphIndexCorpus> {
    corpora
        .iter()
        .filter(|entry| waiting_chunks_of(entry) > 0.0)
        .map(|entry| entry.corpus)
        .collect()
}

/// The time `remaining` takes at a measured rate, or `None` without one.
fn minutes_for(remaining: Number, per_minute: Option<Number>) -> Option<Number> {
    per_minute
        .filter(|rate| *rate > 0.0)
        .map(|rate| remaining / rate)
}

#[must_use]
pub fn summary_status_of(
    summaries: &KnowledgeGraphSummaryCounts,
    written_per_minute: Option<Number>,
) -> KnowledgeGraphSummaryStatus {
    let unwritten = summaries.finished_tasks - summaries.written - summaries.skipped;
    let remaining = Number::new(js::max(0.0, unwritten.get())) + summaries.awaiting_rewrite;
    let KnowledgeGraphSummaryCounts {
        written,
        finished_tasks,
        awaiting_rewrite,
        written_with,
        skipped,
        state,
        retry_in_ms,
        choice,
    } = summaries.clone();
    KnowledgeGraphSummaryStatus {
        written,
        finished_tasks,
        awaiting_rewrite,
        written_with,
        skipped,
        state,
        retry_in_ms,
        choice,
        minutes_left: minutes_for(remaining, written_per_minute).filter(|_| remaining > 0.0),
    }
}

/// How far one corpus is. `None` when the index does not know it.
#[must_use]
pub fn source_status_of(
    index: &KnowledgeGraphIndexCounts,
    corpus: KnowledgeGraphIndexCorpus,
    semantic_available: bool,
    chunks_per_minute: Option<Number>,
) -> Option<KnowledgeGraphSourceStatus> {
    let entry = index.corpora.iter().find(|entry| entry.corpus == corpus)?;
    let waiting = if semantic_available {
        waiting_chunks_of(entry)
    } else {
        Number::ZERO
    };
    if waiting == 0.0 || entry.chunks == 0.0 {
        return Some(KnowledgeGraphSourceStatus {
            count: entry.documents,
            ..NO_SOURCE
        });
    }
    let share = (entry.chunks - waiting) / entry.chunks;
    Some(KnowledgeGraphSourceStatus {
        count: entry.documents,
        percent: Some((share.get() * 100.0).floor().into()),
        minutes_left: minutes_for(waiting, chunks_per_minute),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn starts_empty() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "empty-index") {
            case.assert_returns(&(
                NO_SUMMARY_ACTIVITY,
                NO_SUMMARIES,
                NO_SOURCE,
                [Number::ZERO, Number::new(1.0)].map(is_indexed_project),
            ));
        }
    }

    #[test]
    fn sums_the_summaries() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "sum-summary-counts") {
            let list: Vec<KnowledgeGraphSummaryCounts> = case.argument(0);
            case.assert_returns(&sum_summary_counts(&list));
        }
    }

    #[test]
    fn sums_the_index() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "sum-index") {
            let list: Vec<KnowledgeGraphIndexSummary> = case.argument(0);
            let counts: Vec<KnowledgeGraphIndexCounts> = case.argument(0);
            let sum = sum_index(&list);
            let waiting = waiting_corpora_of(&sum.corpora);
            case.assert_returns(&(sum, sum_index_counts(&counts), waiting));
        }
    }

    #[test]
    fn tells_how_far_the_summaries_are() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "summary-status") {
            let counts: KnowledgeGraphSummaryCounts = case.argument(0);
            case.assert_returns(&summary_status_of(&counts, case.argument(1)));
        }
    }

    #[test]
    fn tells_how_far_a_corpus_is() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "source-status") {
            let index: KnowledgeGraphIndexCounts = case.argument(0);
            let status =
                source_status_of(&index, case.argument(1), case.argument(2), case.argument(3));
            case.assert_returns(&status);
        }
    }
}
