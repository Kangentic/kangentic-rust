//! One list out of what was found by words and by meaning (`fusion.ts`).

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::types::{LexicalHit, SemanticHit};

/// Keeps the first few ranks from deciding everything.
pub const RRF_K: f64 = 60.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MatchKind {
    Lexical,
    Semantic,
    Hybrid,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FusedHit {
    pub chunk_id: i64,
    pub score: f64,
    pub match_kind: MatchKind,
    pub bm25: Option<f64>,
    pub distance: Option<f64>,
}

/// Each list gives a piece more the higher it is there, and a piece in both lists gets both.
#[must_use]
pub fn reciprocal_rank_fusion(lexical: &[LexicalHit], semantic: &[SemanticHit]) -> Vec<FusedHit> {
    let by_words = lexical.iter().map(|hit| {
        (
            hit.chunk_id,
            hit.rank,
            MatchKind::Lexical,
            Some(hit.bm25),
            None,
        )
    });
    let by_meaning = semantic.iter().map(|hit| {
        (
            hit.chunk_id,
            hit.rank,
            MatchKind::Semantic,
            None,
            Some(hit.distance),
        )
    });
    let mut by_chunk: IndexMap<i64, FusedHit> = IndexMap::new();
    for (chunk_id, rank, source, bm25, distance) in by_words.chain(by_meaning) {
        #[expect(clippy::cast_precision_loss, reason = "a rank is small")]
        let contribution = 1.0 / (RRF_K + rank as f64);
        by_chunk
            .entry(chunk_id)
            .and_modify(|hit| {
                hit.score += contribution;
                // The original says so for a piece one list names twice, too.
                hit.match_kind = MatchKind::Hybrid;
                hit.bm25 = bm25.or(hit.bm25);
                hit.distance = distance.or(hit.distance);
            })
            .or_insert(FusedHit {
                chunk_id,
                score: contribution,
                match_kind: source,
                bm25,
                distance,
            });
    }
    let mut fused: Vec<FusedHit> = by_chunk.into_values().collect();
    fused.sort_by(|left, right| right.score.total_cmp(&left.score));
    fused
}
