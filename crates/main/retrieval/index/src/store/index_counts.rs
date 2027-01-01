//! How much of a project is indexed, for the Index panel (`index-counts.ts`).

use std::collections::HashMap;

use kangentic_shared_content::retrieval::index_summary::NO_SUMMARIES;
use kangentic_shared_types::{
    KnowledgeGraphIndexCorpusSummary, KnowledgeGraphIndexCounts, KnowledgeGraphSummaryCounts,
    Number, SummaryChoiceCount,
};

use crate::search::corpora::{INDEX_CORPORA, is_embedded_corpus};
use crate::store::connection::IndexError;
use crate::store::{CorpusTotals, RetrievalStore};

/// The written summaries of tasks (`SummaryStore`), as far as they are counted.
pub trait SummaryCountSource {
    /// The summaries whose task has changed since.
    ///
    /// # Errors
    /// When the database does not answer.
    fn awaiting_rewrite(&self) -> Result<i64, IndexError>;

    /// How many each agent, model and effort wrote.
    ///
    /// # Errors
    /// When the database does not answer.
    fn written_with(&self) -> Result<Vec<SummaryChoiceCount>, IndexError>;
}

#[derive(Debug, Clone, Copy)]
pub struct IndexCountsOptions<'a> {
    pub model_tag: &'a str,
    /// Whether the search by meaning is on.
    pub semantic: bool,
    pub summaries: bool,
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a count of rows fits a JavaScript number"
)]
fn count(value: i64) -> Number {
    Number::new(value as f64)
}

/// What each corpus holds. While vectors are made, the pieces that wait for one are counted anew, because
/// `totals` can be older.
#[must_use]
pub fn corpora_of(
    store: &RetrievalStore<'_>,
    totals: &[CorpusTotals],
    options: IndexCountsOptions<'_>,
) -> Vec<KnowledgeGraphIndexCorpusSummary> {
    let waiting: Option<HashMap<String, i64>> = (options.semantic && store.has_vec())
        .then(|| store.count_chunks_needing_embedding(options.model_tag).ok())
        .flatten()
        .map(|waiting| waiting.into_iter().collect());
    let corpora = INDEX_CORPORA.into_iter().map(|corpus| {
        let row = totals.iter().find(|entry| entry.corpus == corpus.as_str());
        let embeds = is_embedded_corpus(corpus);
        let waiting_here = waiting
            .as_ref()
            .filter(|_| embeds)
            .map(|waiting| waiting.get(corpus.as_str()).copied().unwrap_or(0));
        let chunks = row
            .map_or(0, |row| row.chunks)
            .max(waiting_here.unwrap_or(0));
        let embedded = match waiting_here {
            Some(waiting) => chunks - waiting,
            None => row.map_or(0, |row| row.embedded_chunks),
        };
        KnowledgeGraphIndexCorpusSummary {
            corpus,
            documents: count(row.map_or(0, |row| row.documents)),
            chunks: count(chunks),
            embedded_chunks: count(embedded),
            embeds,
        }
    });
    corpora.collect()
}

/// The summaries of finished tasks. A read that fails counts as none.
#[must_use]
pub fn summary_counts_of(
    store: &RetrievalStore<'_>,
    summaries: &dyn SummaryCountSource,
) -> KnowledgeGraphSummaryCounts {
    let counts = store.summary_counts().unwrap_or_default();
    KnowledgeGraphSummaryCounts {
        written: count(counts.written),
        finished_tasks: count(counts.finished_tasks),
        awaiting_rewrite: count(summaries.awaiting_rewrite().unwrap_or(0)),
        written_with: summaries.written_with().unwrap_or_default(),
        ..NO_SUMMARIES
    }
}

#[must_use]
pub fn read_index_counts(
    store: &RetrievalStore<'_>,
    summaries: &dyn SummaryCountSource,
    totals: &[CorpusTotals],
    options: IndexCountsOptions<'_>,
) -> KnowledgeGraphIndexCounts {
    KnowledgeGraphIndexCounts {
        corpora: corpora_of(store, totals, options),
        summaries: if options.summaries {
            summary_counts_of(store, summaries)
        } else {
            NO_SUMMARIES
        },
    }
}
