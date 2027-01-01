//! The tables of vectors: making them, writing and reading them, and the move of the conversations' vectors to
//! a table with smaller blocks.

use std::collections::HashMap;

use kangentic_config::databases::table_exists;
use rusqlite::{params, params_from_iter};
use serde::{Deserialize, Serialize};

use super::{RetrievalStore, as_row_count, placeholders, stored_chunk};
use crate::search::corpora::{
    EMBEDDED_CORPORA, INDEX_CORPORA, IndexCorpus, index_corpus, vec_table_name,
};
use crate::store::connection::IndexError;
use crate::store::vec::{
    CONVERSATION_VEC_COPY_KEY, CONVERSATION_VEC_TABLE, LEGACY_CONVERSATION_VEC_BLOCKS,
    LEGACY_CONVERSATION_VEC_TABLE, VecLayout, has_vec_support, legacy_conversation_vec_pending,
    set_vec_layout, vec_layout,
};
use crate::types::StoredChunk;

/// How many vectors `vec0` keeps in one block. A search reads whole blocks, and its own 1024 made a small
/// project's table megabytes large.
const VEC_CHUNK_SIZE: usize = 128;
/// The row of `memory_meta` with the model whose vectors the tables hold.
pub const VEC_MODEL_KEY: &str = "vec_model";
/// The row of `memory_meta` with how many numbers a vector has.
pub const VEC_DIMENSIONS_KEY: &str = "vec_dims";

/// The next conversations to copy. The `+` keeps `SQLite` on the order of the ids.
const CONVERSATION_VEC_COPY_IDS_SQL: &str = "SELECT id FROM memory_chunks WHERE +corpus = 'conversation' AND embedded_model IS NOT NULL AND id > ? ORDER BY id LIMIT ?";

/// A vector for a piece whose text had this hash when it was read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddingWrite {
    pub chunk_id: i64,
    pub vector: Vec<f32>,
    pub content_hash: String,
}

/// The model of the stored vectors, and how many numbers each has.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddingSignature {
    pub dimensions: f64,
    pub model_tag: String,
}

pub(super) fn vec_table_definition(dimensions: usize) -> String {
    format!("USING vec0(embedding float[{dimensions}], chunk_size={VEC_CHUNK_SIZE})")
}

pub(super) fn vector_bytes(vector: &[f32]) -> Vec<u8> {
    vector
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn vector_of(bytes: &[u8]) -> Vec<f32> {
    let (values, _) = bytes.as_chunks::<4>();
    values
        .iter()
        .map(|value| f32::from_le_bytes(*value))
        .collect()
}

impl RetrievalStore<'_> {
    pub(super) fn table_of(&self, corpus: IndexCorpus) -> String {
        if corpus == IndexCorpus::Conversation {
            vec_layout(self.connection).conversation_table.to_owned()
        } else {
            vec_table_name(corpus)
        }
    }

    /// The table the vectors of this corpus are being copied to.
    pub(super) fn copy_target_of(&self, corpus: IndexCorpus) -> Option<&'static str> {
        (corpus == IndexCorpus::Conversation)
            .then(|| vec_layout(self.connection).copy_target)
            .flatten()
    }

    /// Whether there is a table of vectors, also one another connection made since.
    pub(super) fn has_vec_table(&self, corpus: IndexCorpus) -> Result<bool, IndexError> {
        if self.vec_tables.borrow().contains(&corpus) {
            return Ok(true);
        }
        if !EMBEDDED_CORPORA.contains(&corpus) || !has_vec_support(self.connection) {
            return Ok(false);
        }
        let exists = table_exists(self.connection, &self.table_of(corpus))?;
        if exists {
            self.add_vec_table(corpus);
        }
        Ok(exists)
    }

    fn add_vec_table(&self, corpus: IndexCorpus) {
        let mut tables = self.vec_tables.borrow_mut();
        if !tables.contains(&corpus) {
            tables.push(corpus);
        }
    }

    fn remove_vec_table(&self, corpus: IndexCorpus) {
        self.vec_tables
            .borrow_mut()
            .retain(|known| *known != corpus);
    }

    /// Whether conversations can be searched by their meaning.
    #[must_use]
    pub fn has_vec(&self) -> bool {
        self.vec_tables
            .borrow()
            .contains(&IndexCorpus::Conversation)
    }

    /// Makes the tables of vectors that are missing. A corpus whose table cannot be made is searched by its
    /// words only.
    pub fn ensure_vec_table(&self, dimensions: usize) {
        if !has_vec_support(self.connection) {
            return;
        }
        for &corpus in EMBEDDED_CORPORA {
            let made = self.connection.execute_batch(&format!(
                "CREATE VIRTUAL TABLE IF NOT EXISTS {} {}",
                self.table_of(corpus),
                vec_table_definition(dimensions)
            ));
            match made {
                Ok(()) => self.add_vec_table(corpus),
                Err(error) => {
                    tracing::warn!(
                        "[retrieval] vec table create failed for {corpus}, lexical-only: {error}"
                    );
                    self.remove_vec_table(corpus);
                }
            }
        }
    }

    pub(super) fn delete_vec_rows(&self, ids: &[i64], corpus: &str) -> Result<(), IndexError> {
        if ids.is_empty() {
            return Ok(());
        }
        let corpora =
            index_corpus(corpus).map_or_else(|| INDEX_CORPORA.to_vec(), |known| vec![known]);
        for corpus in corpora {
            if !self.has_vec_table(corpus)? {
                continue;
            }
            let tables = std::iter::once(self.table_of(corpus))
                .chain(self.copy_target_of(corpus).map(str::to_owned));
            for table in tables {
                let sql = format!(
                    "DELETE FROM {table} WHERE rowid IN ({})",
                    placeholders(ids.len())
                );
                self.connection.execute(&sql, params_from_iter(ids))?;
            }
        }
        Ok(())
    }

    /// Stores the vectors. One for a piece that is gone, or whose text has changed since, is left out.
    ///
    /// # Errors
    /// When the database cannot be written, and then none is stored.
    pub fn write_embeddings(
        &self,
        rows: &[EmbeddingWrite],
        model_tag: &str,
    ) -> Result<(), IndexError> {
        if self.vec_tables.borrow().is_empty() || rows.is_empty() {
            return Ok(());
        }
        self.write(|| {
            for EmbeddingWrite {
                chunk_id,
                vector,
                content_hash,
            } in rows
            {
                let current: Option<(String, String)> = self.row(
                    "SELECT content_hash, corpus FROM memory_chunks WHERE id = ?",
                    [chunk_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
                let corpus = current
                    .filter(|(hash, _)| hash == content_hash)
                    .and_then(|(_, corpus)| index_corpus(&corpus))
                    .filter(|corpus| self.vec_tables.borrow().contains(corpus));
                let Some(corpus) = corpus else {
                    continue;
                };
                let tables = std::iter::once(self.table_of(corpus))
                    .chain(self.copy_target_of(corpus).map(str::to_owned));
                for table in tables {
                    self.replace_vector(&table, *chunk_id, &vector_bytes(vector))?;
                }
                self.run(
                    "UPDATE memory_chunks SET embedded_model = ? WHERE id = ?",
                    params![model_tag, chunk_id],
                )?;
            }
            Ok(())
        })
    }

    /// `vec0` knows no `ON CONFLICT`.
    fn replace_vector(&self, table: &str, id: i64, vector: &[u8]) -> Result<(), IndexError> {
        self.run(&format!("DELETE FROM {table} WHERE rowid = ?"), [id])?;
        self.run(
            &format!("INSERT INTO {table}(rowid, embedding) VALUES (?, ?)"),
            params![id, vector],
        )?;
        Ok(())
    }

    /// Whether the stored vectors are this model's, or there are none.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn vec_holds_model(&self, model_tag: &str) -> Result<bool, IndexError> {
        match self.meta(VEC_MODEL_KEY)? {
            Some(stored) => Ok(stored == model_tag),
            // An index from before the model was noted. Its pieces say which it was.
            None => Ok(!self.has_embeddings_from_other_model(model_tag)?),
        }
    }

    /// # Errors
    /// When the database does not answer.
    pub fn has_embeddings_from_other_model(&self, model_tag: &str) -> Result<bool, IndexError> {
        let other = self.row(
            "SELECT 1 FROM memory_chunks WHERE embedded_model < ? OR embedded_model > ? LIMIT 1",
            [model_tag, model_tag],
            |_| Ok(()),
        )?;
        Ok(other.is_some())
    }

    /// The next pieces to embed: those without a vector, corpus after corpus, and then those with one of
    /// another model.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn chunks_needing_embedding(
        &self,
        model_tag: &str,
        limit: usize,
    ) -> Result<Vec<StoredChunk>, IndexError> {
        let tables = self.vec_tables.borrow();
        let mut waiting: Vec<StoredChunk> = Vec::new();
        if tables.is_empty() {
            return Ok(waiting);
        }
        for corpus in EMBEDDED_CORPORA
            .iter()
            .filter(|corpus| tables.contains(corpus))
        {
            if waiting.len() >= limit {
                break;
            }
            waiting.extend(self.rows(
                "SELECT * FROM memory_chunks WHERE embedded_model IS NULL AND corpus = ? ORDER BY id ASC LIMIT ?",
                params![corpus.as_str(), as_row_count(limit - waiting.len())],
                stored_chunk,
            )?);
        }
        if waiting.len() < limit {
            let stale = self.rows(
                "SELECT * FROM memory_chunks WHERE embedded_model < ? OR embedded_model > ? LIMIT ?",
                params![model_tag, model_tag, as_row_count(limit - waiting.len())],
                stored_chunk,
            )?;
            waiting.extend(stale.into_iter().filter(|chunk| {
                index_corpus(&chunk.corpus).is_some_and(|corpus| tables.contains(&corpus))
            }));
        }
        Ok(waiting)
    }

    /// How many pieces of each corpus wait for a vector of this model. It counts the corpora that never get
    /// one, too.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn count_chunks_needing_embedding(
        &self,
        model_tag: &str,
    ) -> Result<HashMap<String, i64>, IndexError> {
        if self.vec_tables.borrow().is_empty() {
            return Ok(HashMap::new());
        }
        let rows = self.rows(
            "SELECT corpus, COUNT(*) AS count FROM memory_chunks
             WHERE embedded_model IS NULL OR embedded_model < ? OR embedded_model > ?
             GROUP BY +corpus",
            [model_tag, model_tag],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok(rows.into_iter().collect())
    }

    /// # Errors
    /// When the database does not answer.
    pub fn read_vectors(
        &self,
        chunk_ids: &[i64],
        corpus: IndexCorpus,
    ) -> Result<HashMap<i64, Vec<f32>>, IndexError> {
        if chunk_ids.is_empty() || !self.vec_tables.borrow().contains(&corpus) {
            return Ok(HashMap::new());
        }
        let rows = self.stored_vectors(&self.table_of(corpus), chunk_ids)?;
        Ok(rows
            .into_iter()
            .map(|(id, bytes)| (id, vector_of(&bytes)))
            .collect())
    }

    fn stored_vectors(&self, table: &str, ids: &[i64]) -> Result<Vec<(i64, Vec<u8>)>, IndexError> {
        let sql = format!(
            "SELECT rowid AS id, embedding FROM {table} WHERE rowid IN ({})",
            placeholders(ids.len())
        );
        self.uncached_rows(&sql, params_from_iter(ids), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
    }

    /// The model most of the stored vectors are of.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn stored_embedding_signature(&self) -> Result<Option<EmbeddingSignature>, IndexError> {
        let dimensions = self.meta_number(VEC_DIMENSIONS_KEY)?.unwrap_or(0.0);
        if !dimensions.is_finite() || dimensions <= 0.0 {
            return Ok(None);
        }
        self.row(
            "SELECT embedded_model AS modelTag, COUNT(*) AS count
             FROM memory_chunks
             WHERE embedded_model IS NOT NULL
             GROUP BY embedded_model
             ORDER BY count DESC
             LIMIT 1",
            [],
            |row| {
                Ok(EmbeddingSignature {
                    dimensions,
                    model_tag: row.get(0)?,
                })
            },
        )
    }

    /// A number the app stored as text.
    fn meta_number(&self, key: &str) -> Result<Option<f64>, IndexError> {
        Ok(self.meta(key)?.map(|text| text.parse().unwrap_or(f64::NAN)))
    }

    /// Starts the copy of the conversations' vectors to the new table. False when there is nothing to copy.
    ///
    /// # Errors
    /// When the database cannot be written.
    pub fn begin_conversation_vec_copy(&self) -> Result<bool, IndexError> {
        let layout = vec_layout(self.connection);
        let on_legacy = layout.conversation_table == LEGACY_CONVERSATION_VEC_TABLE;
        if !has_vec_support(self.connection) || !on_legacy || layout.copy_target.is_some() {
            return Ok(false);
        }
        let sample: Option<Vec<u8>> = self.row(
            &format!("SELECT embedding FROM {LEGACY_CONVERSATION_VEC_TABLE} LIMIT 1"),
            [],
            |row| row.get(0),
        )?;
        let create = |dimensions: usize| {
            self.connection.execute_batch(&format!(
                "CREATE VIRTUAL TABLE IF NOT EXISTS {CONVERSATION_VEC_TABLE} {}",
                vec_table_definition(dimensions)
            ))
        };
        let Some(sample) = sample else {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "how many numbers a vector has, and what is no number becomes 0"
            )]
            let dimensions = self.meta_number(VEC_DIMENSIONS_KEY)?.unwrap_or(0.0) as usize;
            self.write(|| {
                self.connection
                    .execute_batch(&format!("DROP TABLE {LEGACY_CONVERSATION_VEC_TABLE}"))?;
                if dimensions > 0 {
                    create(dimensions)?;
                }
                Ok(())
            })?;
            set_vec_layout(self.connection, VecLayout::CURRENT);
            if dimensions > 0 {
                self.add_vec_table(IndexCorpus::Conversation);
            } else {
                self.remove_vec_table(IndexCorpus::Conversation);
            }
            return Ok(false);
        };
        self.write(|| {
            create(sample.len() / 4)?;
            self.run(
                "INSERT INTO memory_meta (key, value) VALUES (?, ?) ON CONFLICT(key) DO NOTHING",
                [CONVERSATION_VEC_COPY_KEY, "0"],
            )?;
            Ok(())
        })?;
        let copying = VecLayout {
            conversation_table: LEGACY_CONVERSATION_VEC_TABLE,
            copy_target: Some(CONVERSATION_VEC_TABLE),
        };
        set_vec_layout(self.connection, copying);
        Ok(true)
    }

    /// Copies the next vectors, and returns how many pieces it looked at. 0 at the end, or with no copy
    /// started.
    ///
    /// # Errors
    /// When the database cannot be written.
    pub fn copy_conversation_vec_batch(&self, limit: usize) -> Result<usize, IndexError> {
        let Some(target) = vec_layout(self.connection).copy_target else {
            return Ok(0);
        };
        let through = self.meta_number(CONVERSATION_VEC_COPY_KEY)?;
        let Some(through) = through.filter(|through| through.is_finite()) else {
            return Ok(0);
        };
        let ids: Vec<i64> = self.rows(
            CONVERSATION_VEC_COPY_IDS_SQL,
            params![through, as_row_count(limit)],
            |row| row.get(0),
        )?;
        let Some(last) = ids.last() else {
            return Ok(0);
        };
        let vectors = self.stored_vectors(LEGACY_CONVERSATION_VEC_TABLE, &ids)?;
        self.write(|| {
            for (id, vector) in &vectors {
                self.replace_vector(target, *id, vector)?;
            }
            self.run(
                "UPDATE memory_meta SET value = ? WHERE key = ?",
                [last.to_string().as_str(), CONVERSATION_VEC_COPY_KEY],
            )?;
            Ok(())
        })?;
        Ok(ids.len())
    }

    /// Switches to the new table. Nothing happens when no copy was started.
    ///
    /// # Errors
    /// When the database cannot be written.
    pub fn finish_conversation_vec_copy(&self) -> Result<(), IndexError> {
        if vec_layout(self.connection).copy_target.is_none() {
            return Ok(());
        }
        self.write(|| Ok(self.delete_meta(CONVERSATION_VEC_COPY_KEY)?))?;
        set_vec_layout(self.connection, VecLayout::CURRENT);
        self.add_vec_table(IndexCorpus::Conversation);
        Ok(())
    }

    /// Frees one block of the table that is no longer used, and drops the table when it has none left. True
    /// while there is more to do, because dropping it at once would hold the write lock for long.
    ///
    /// # Errors
    /// When the database cannot be written.
    pub fn free_legacy_conversation_vec_step(&self) -> Result<bool, IndexError> {
        if !legacy_conversation_vec_pending(self.connection)? {
            return Ok(false);
        }
        let block: Option<i64> = if table_exists(self.connection, LEGACY_CONVERSATION_VEC_BLOCKS)? {
            let sql = format!("SELECT rowid AS id FROM {LEGACY_CONVERSATION_VEC_BLOCKS} LIMIT 1");
            self.row(&sql, [], |row| row.get(0))?
        } else {
            None
        };
        if let Some(block) = block {
            let sql = format!("DELETE FROM {LEGACY_CONVERSATION_VEC_BLOCKS} WHERE rowid = ?");
            self.write(|| Ok(self.run(&sql, [block])?))?;
            return Ok(true);
        }
        if has_vec_support(self.connection) {
            self.write(|| {
                let drop = format!("DROP TABLE IF EXISTS {LEGACY_CONVERSATION_VEC_TABLE}");
                Ok(self.connection.execute_batch(&drop)?)
            })?;
        }
        Ok(false)
    }
}
