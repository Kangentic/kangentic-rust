//! The sum of each document's vectors, so that the map of the project need not read them all again.

use rusqlite::{Row, params};
use serde::{Deserialize, Serialize};

use super::{RetrievalStore, as_row_count};
use crate::search::corpora::IndexCorpus;
use crate::store::connection::IndexError;

/// The most bytes of sums one transaction writes.
const SUM_BYTES_PER_TRANSACTION: usize = 64 * 1024;

/// Whether a piece has a vector, and how long its text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChunkState {
    pub id: i64,
    pub seq: i64,
    pub embedded: bool,
    pub text_bytes: i64,
}

/// The sum over a document's first pieces, up to and with `prefix_through_seq`. -1 for none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredDocSumPrefix {
    pub version: i64,
    pub model_tag: String,
    pub dimensions: i64,
    pub prefix_through_seq: i64,
    pub prefix_count: i64,
    pub prefix_text_bytes: i64,
    pub prefix_sum: Option<Vec<f64>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocSumRow {
    pub doc_id: String,
    pub version: i64,
    pub model_tag: String,
    pub dimensions: i64,
    pub chunk_count: i64,
    pub embedded_count: i64,
    pub indexed_at: Option<String>,
    pub text_bytes: i64,
    pub folded_count: i64,
    pub full_sum: Option<Vec<f64>>,
    pub prefix_through_seq: i64,
}

/// A document's sums, and what they were made from. They are stored only while that is still so.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocSumWrite {
    pub doc_id: String,
    /// The version that was read. None when there was no row.
    pub expected_version: Option<i64>,
    pub model_tag: String,
    pub dimensions: i64,
    pub chunk_count: i64,
    pub embedded_count: i64,
    pub indexed_at: Option<String>,
    pub text_bytes: i64,
    pub folded_count: i64,
    pub full_sum: Option<Vec<f64>>,
    pub prefix_through_seq: i64,
    pub prefix_count: i64,
    pub prefix_text_bytes: i64,
    pub prefix_sum: Option<Vec<f64>>,
}

impl DocSumWrite {
    fn sum_bytes(&self) -> usize {
        let numbers = |sum: &Option<Vec<f64>>| sum.as_ref().map_or(0, Vec::len);
        (numbers(&self.full_sum) + numbers(&self.prefix_sum)) * size_of::<f64>()
    }
}

/// A sum as it is stored. None for one that is empty or cut short.
fn sum_of(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<Vec<f64>>> {
    let blob: Option<Vec<u8>> = row.get(column)?;
    Ok(blob.and_then(|bytes| {
        let (values, rest) = bytes.as_chunks::<8>();
        let whole = !values.is_empty() && rest.is_empty();
        whole.then(|| {
            values
                .iter()
                .map(|value| f64::from_le_bytes(*value))
                .collect()
        })
    }))
}

fn sum_bytes(sum: Option<&Vec<f64>>) -> Option<Vec<u8>> {
    sum.map(|values| {
        values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect()
    })
}

impl RetrievalStore<'_> {
    /// # Errors
    /// When the database does not answer.
    pub fn chunk_states_after(
        &self,
        corpus: IndexCorpus,
        doc_id: &str,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<ChunkState>, IndexError> {
        self.rows(
            "SELECT id, seq, embedded_model IS NOT NULL AS embedded, octet_length(text) AS textBytes
             FROM memory_chunks WHERE corpus = ? AND doc_id = ? AND seq > ? ORDER BY seq LIMIT ?",
            params![corpus.as_str(), doc_id, after_seq, as_row_count(limit)],
            |row| {
                Ok(ChunkState {
                    id: row.get("id")?,
                    seq: row.get("seq")?,
                    embedded: row.get("embedded")?,
                    text_bytes: row.get::<_, Option<i64>>("textBytes")?.unwrap_or(0),
                })
            },
        )
    }

    /// # Errors
    /// When the database does not answer.
    pub fn doc_sums_page(
        &self,
        corpus: IndexCorpus,
        after_doc_id: &str,
        limit: usize,
    ) -> Result<Vec<DocSumRow>, IndexError> {
        self.rows(
            "SELECT doc_id, version, model_tag, dimensions, chunk_count, embedded_count, indexed_at, text_bytes,
                    folded_count, full_sum, prefix_through_seq
             FROM memory_doc_sums WHERE corpus = ? AND doc_id > ? ORDER BY doc_id LIMIT ?",
            params![corpus.as_str(), after_doc_id, as_row_count(limit)],
            |row| {
                Ok(DocSumRow {
                    doc_id: row.get("doc_id")?,
                    version: row.get("version")?,
                    model_tag: row.get("model_tag")?,
                    dimensions: row.get("dimensions")?,
                    chunk_count: row.get("chunk_count")?,
                    embedded_count: row.get("embedded_count")?,
                    indexed_at: row.get("indexed_at")?,
                    text_bytes: row.get("text_bytes")?,
                    folded_count: row.get("folded_count")?,
                    full_sum: sum_of(row, "full_sum")?,
                    prefix_through_seq: row.get("prefix_through_seq")?,
                })
            },
        )
    }

    /// # Errors
    /// When the database does not answer.
    pub fn doc_sum_prefix(
        &self,
        corpus: IndexCorpus,
        doc_id: &str,
    ) -> Result<Option<StoredDocSumPrefix>, IndexError> {
        self.row(
            "SELECT version, model_tag, dimensions, prefix_through_seq, prefix_count, prefix_text_bytes, prefix_sum
             FROM memory_doc_sums WHERE corpus = ? AND doc_id = ?",
            [corpus.as_str(), doc_id],
            |row| {
                Ok(StoredDocSumPrefix {
                    version: row.get("version")?,
                    model_tag: row.get("model_tag")?,
                    dimensions: row.get("dimensions")?,
                    prefix_through_seq: row.get("prefix_through_seq")?,
                    prefix_count: row.get("prefix_count")?,
                    prefix_text_bytes: row.get("prefix_text_bytes")?,
                    prefix_sum: sum_of(row, "prefix_sum")?,
                })
            },
        )
    }

    /// Stores the sums, and returns how many documents still were as they were read.
    ///
    /// # Errors
    /// When the database cannot be written.
    pub fn write_doc_sums(
        &self,
        corpus: IndexCorpus,
        writes: &[DocSumWrite],
    ) -> Result<usize, IndexError> {
        let mut written = 0;
        let mut rest = writes;
        while let Some(first) = rest.first() {
            let mut bytes = first.sum_bytes();
            let more = rest[1..].iter().take_while(|write| {
                bytes += write.sum_bytes();
                bytes <= SUM_BYTES_PER_TRANSACTION
            });
            let (batch, later) = rest.split_at(1 + more.count());
            written += self.write_doc_sums_batch(corpus.as_str(), batch)?;
            rest = later;
        }
        Ok(written)
    }

    fn write_doc_sums_batch(
        &self,
        corpus: &str,
        writes: &[DocSumWrite],
    ) -> Result<usize, IndexError> {
        self.write(|| {
            let mut written = 0;
            for write in writes {
                if !self.sums_still_fit(corpus, write)? {
                    continue;
                }
                self.run(
                    "INSERT INTO memory_doc_sums
                       (corpus, doc_id, version, model_tag, dimensions, chunk_count, embedded_count, indexed_at, text_bytes,
                        folded_count, full_sum, prefix_through_seq, prefix_count, prefix_text_bytes, prefix_sum)
                     VALUES (?, ?, 0, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                     ON CONFLICT(corpus, doc_id) DO UPDATE SET
                       version = memory_doc_sums.version + 1,
                       model_tag = excluded.model_tag, dimensions = excluded.dimensions,
                       chunk_count = excluded.chunk_count, embedded_count = excluded.embedded_count,
                       indexed_at = excluded.indexed_at, text_bytes = excluded.text_bytes,
                       folded_count = excluded.folded_count, full_sum = excluded.full_sum,
                       prefix_through_seq = excluded.prefix_through_seq, prefix_count = excluded.prefix_count,
                       prefix_text_bytes = excluded.prefix_text_bytes, prefix_sum = excluded.prefix_sum",
                    params![
                        corpus,
                        write.doc_id,
                        write.model_tag,
                        write.dimensions,
                        write.chunk_count,
                        write.embedded_count,
                        write.indexed_at,
                        write.text_bytes,
                        write.folded_count,
                        sum_bytes(write.full_sum.as_ref()),
                        write.prefix_through_seq,
                        write.prefix_count,
                        write.prefix_text_bytes,
                        sum_bytes(write.prefix_sum.as_ref()),
                    ],
                )?;
                written += 1;
            }
            Ok(written)
        })
    }

    /// Whether nobody changed the document or its sums since they were read.
    fn sums_still_fit(&self, corpus: &str, write: &DocSumWrite) -> Result<bool, IndexError> {
        let key = [corpus, write.doc_id.as_str()];
        let version: Option<i64> = self.row(
            "SELECT version FROM memory_doc_sums WHERE corpus = ? AND doc_id = ?",
            key,
            |row| row.get(0),
        )?;
        if version != write.expected_version {
            return Ok(false);
        }
        let counts: Option<(i64, i64)> = self.row(
            "SELECT COUNT(*), COUNT(embedded_model) FROM memory_chunks WHERE corpus = ? AND doc_id = ?",
            key,
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        if counts != Some((write.chunk_count, write.embedded_count)) {
            return Ok(false);
        }
        let indexed_at: Option<String> = self.row(
            "SELECT indexed_at FROM memory_index_state WHERE corpus = ? AND doc_id = ?",
            key,
            |row| row.get(0),
        )?;
        Ok(indexed_at.is_none() || indexed_at == write.indexed_at)
    }
}
