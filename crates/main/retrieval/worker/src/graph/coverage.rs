//! What of the conversations the index holds (`coverage-aggregate.ts`).

use std::collections::HashSet;

use indexmap::IndexMap;
use kangentic_retrieval_index::store::{DocumentChunkTotals, IndexStateStatus};
use kangentic_shared_types::{
    KnowledgeGraphCoverageBucket as Bucket, KnowledgeGraphCoverageBucketTone as Tone,
    KnowledgeGraphCoverageSummary, Number,
};

fn bucket(documents: usize, chunks: i64, tone: Tone) -> Bucket {
    Bucket {
        documents: documents.into(),
        chunks: chunks.into(),
        tone,
    }
}

/// A bucket that is only named when something is in it. An empty one is fine, whatever it is for.
fn bucket_unless_empty(documents: usize, chunks: i64, tone: Tone) -> Bucket {
    if documents == 0 {
        bucket(0, 0, Tone::Ok)
    } else {
        bucket(documents, chunks, tone)
    }
}

/// Sorts every document into one bucket: by its state, by its pieces when it has no state, and as not yet indexed
/// when only `known_document_ids` has it.
#[must_use]
pub fn aggregate_coverage(
    index_state: &[IndexStateStatus],
    chunk_totals: &[DocumentChunkTotals],
    known_document_ids: &[String],
) -> KnowledgeGraphCoverageSummary {
    let mut totals_by_document: IndexMap<(&str, &str), &DocumentChunkTotals> = IndexMap::new();
    for row in chunk_totals {
        totals_by_document.insert((&row.corpus, &row.doc_id), row);
    }

    let (mut indexed, mut indexed_chunks) = (0, 0);
    let (mut without_source, mut without_source_chunks) = (0, 0);
    let (mut failed, mut failed_chunks) = (0, 0);
    let mut empty = 0;
    let mut seen: HashSet<&str> = HashSet::new();
    for state in index_state {
        seen.insert(&state.doc_id);
        let chunks = totals_by_document
            .get(&(state.corpus.as_str(), state.doc_id.as_str()))
            .map_or(0, |totals| totals.chunk_count);
        if state.status == "unsupported" || state.status == "error" {
            failed += 1;
            failed_chunks += chunks;
        } else if chunks == 0 {
            empty += 1;
        } else if state.status == "missing-source" {
            without_source += 1;
            without_source_chunks += chunks;
        } else {
            indexed += 1;
            indexed_chunks += chunks;
        }
    }
    for ((_, doc_id), totals) in &totals_by_document {
        if seen.insert(doc_id) {
            without_source += 1;
            without_source_chunks += totals.chunk_count;
        }
    }

    let is_known = |doc_id: &&String| seen.contains(doc_id.as_str());
    let known = known_document_ids.iter().filter(is_known).count();

    let with_chunks = || {
        totals_by_document
            .values()
            .filter(|totals| totals.chunk_count > 0)
    };
    let total_chunks: i64 = with_chunks().map(|totals| totals.chunk_count).sum();
    let total_embedded_chunks: i64 = with_chunks().map(|totals| totals.embedded_count).sum();
    KnowledgeGraphCoverageSummary {
        indexed: bucket(indexed, indexed_chunks, Tone::Ok),
        source_missing_but_searchable: bucket(without_source, without_source_chunks, Tone::Neutral),
        empty: bucket_unless_empty(empty, 0, Tone::Neutral),
        failed: bucket_unless_empty(failed, failed_chunks, Tone::Problem),
        not_yet_indexed: bucket_unless_empty(known_document_ids.len() - known, 0, Tone::Neutral),
        total_documents_with_chunks: with_chunks().count().into(),
        total_chunks: total_chunks.into(),
        total_embedded_chunks: total_embedded_chunks.into(),
        embedded_fraction: if total_chunks == 0 {
            Number::ZERO
        } else {
            Number::from(total_embedded_chunks) / Number::from(total_chunks)
        },
        known_document_ids_matched: known.into(),
    }
}
