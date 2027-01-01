//! Long removals, a short transaction at a time, with a turn for others between.

use rusqlite::{params, params_from_iter};

use super::{DELETES_PER_TRANSACTION, RetrievalStore, as_row_count, placeholders};
use crate::search::corpora::{EMBEDDED_CORPORA, INDEX_CORPORA, IndexCorpus, vec_table_name};
use crate::store::connection::{IndexDatabase, IndexError};
use crate::store::vec::{
    CONVERSATION_VEC_COPY_KEY, LEGACY_CONVERSATION_VEC_TABLE, VecLayout, has_vec_support,
    set_vec_layout,
};

/// Sums are large, so fewer of them are deleted at a time.
const DOC_SUMS_DELETED_PER_TRANSACTION: usize = 4;

/// Removes all that these corpora have in the index. False when `should_continue` stopped it before the end.
///
/// # Errors
/// When the database cannot be written, or was closed while `should_continue` still says to go on.
pub async fn purge_corpora<Turn: Future<Output = ()>>(
    database: &impl IndexDatabase,
    corpora: &[IndexCorpus],
    await_turn: impl Fn() -> Turn,
    should_continue: impl Fn() -> bool,
) -> Result<bool, IndexError> {
    if corpora.is_empty() {
        return Ok(true);
    }
    for &corpus in corpora {
        loop {
            if !should_continue() {
                return Ok(false);
            }
            let deleted = database.with(|connection| {
                let store = RetrievalStore::new(connection);
                let ids = store.rows(
                    "SELECT id FROM memory_chunks WHERE corpus = ? ORDER BY id LIMIT ?",
                    params![corpus.as_str(), as_row_count(DELETES_PER_TRANSACTION)],
                    |row| row.get(0),
                )?;
                store.delete_chunks(&ids, corpus.as_str())?;
                Ok(ids.len())
            })?;
            if deleted == 0 {
                break;
            }
            await_turn().await;
        }
    }
    database.with(|connection| {
        let store = RetrievalStore::new(connection);
        store.write(|| {
            let sql = format!(
                "DELETE FROM memory_index_state WHERE corpus IN ({})",
                placeholders(corpora.len())
            );
            connection.execute(
                &sql,
                params_from_iter(corpora.iter().map(|corpus| corpus.as_str())),
            )?;
            for &corpus in corpora {
                if store.has_vec_table(corpus)? {
                    connection.execute(&format!("DELETE FROM {}", store.table_of(corpus)), [])?;
                }
                if let Some(target) = store.copy_target_of(corpus) {
                    connection.execute(&format!("DELETE FROM {target}"), [])?;
                }
            }
            Ok(())
        })
    })?;
    for &corpus in corpora {
        if !clear_doc_sums(database, corpus, &await_turn, &should_continue).await? {
            return Ok(false);
        }
    }
    Ok(true)
}

async fn clear_doc_sums<Turn: Future<Output = ()>>(
    database: &impl IndexDatabase,
    corpus: IndexCorpus,
    await_turn: impl Fn() -> Turn,
    should_continue: impl Fn() -> bool,
) -> Result<bool, IndexError> {
    loop {
        if !should_continue() {
            return Ok(false);
        }
        let cleared = database.with(|connection| {
            let store = RetrievalStore::new(connection);
            store.write(|| {
                Ok(store.run(
                    "DELETE FROM memory_doc_sums WHERE rowid IN
                       (SELECT rowid FROM memory_doc_sums WHERE corpus = ? LIMIT ?)",
                    params![
                        corpus.as_str(),
                        as_row_count(DOC_SUMS_DELETED_PER_TRANSACTION)
                    ],
                )?)
            })
        })?;
        if cleared == 0 {
            return Ok(true);
        }
        await_turn().await;
    }
}

/// Forgets the sums of these documents.
///
/// # Errors
/// When the database cannot be written.
pub async fn delete_doc_sums<Turn: Future<Output = ()>>(
    database: &impl IndexDatabase,
    corpus: IndexCorpus,
    doc_ids: &[String],
    await_turn: impl Fn() -> Turn,
    should_continue: impl Fn() -> bool,
) -> Result<(), IndexError> {
    for (index, batch) in doc_ids.chunks(DOC_SUMS_DELETED_PER_TRANSACTION).enumerate() {
        if index > 0 {
            await_turn().await;
        }
        if !should_continue() {
            return Ok(());
        }
        database.with(|connection| {
            let sql = format!(
                "DELETE FROM memory_doc_sums WHERE corpus = ? AND doc_id IN ({})",
                placeholders(batch.len())
            );
            let values = std::iter::once(corpus.as_str()).chain(batch.iter().map(String::as_str));
            RetrievalStore::new(connection).write(|| {
                connection.execute(&sql, params_from_iter(values))?;
                Ok(())
            })
        })?;
    }
    Ok(())
}

/// Drops every vector and makes the tables anew for vectors of this many numbers. Every piece then waits for
/// a vector again.
///
/// # Errors
/// When the database cannot be written, or was closed in between.
pub async fn reset_vec<Turn: Future<Output = ()>>(
    database: &impl IndexDatabase,
    dimensions: usize,
    await_turn: impl Fn() -> Turn,
) -> Result<(), IndexError> {
    if !database.with(|connection| Ok(has_vec_support(connection)))? {
        return Ok(());
    }
    for corpus in INDEX_CORPORA {
        while database.with(|connection| forget_vectors(connection, corpus))? {
            await_turn().await;
        }
    }
    database.with(|connection| {
        let store = RetrievalStore::new(connection);
        store.write(|| {
            connection.execute_batch(&format!(
                "DROP TABLE IF EXISTS {LEGACY_CONVERSATION_VEC_TABLE}"
            ))?;
            store.delete_meta(CONVERSATION_VEC_COPY_KEY)?;
            store.delete_meta(super::VEC_MODEL_KEY)?;
            for corpus in INDEX_CORPORA {
                connection
                    .execute_batch(&format!("DROP TABLE IF EXISTS {}", vec_table_name(corpus)))?;
            }
            for &corpus in EMBEDDED_CORPORA {
                connection.execute_batch(&format!(
                    "CREATE VIRTUAL TABLE {} {}",
                    vec_table_name(corpus),
                    super::vec_table_definition(dimensions)
                ))?;
            }
            Ok(())
        })?;
        set_vec_layout(connection, VecLayout::CURRENT);
        Ok(())
    })?;
    for corpus in INDEX_CORPORA {
        clear_doc_sums(database, corpus, &await_turn, || true).await?;
    }
    Ok(())
}

/// Takes the vectors of one page of pieces. False when there was none left.
fn forget_vectors(
    connection: &rusqlite::Connection,
    corpus: IndexCorpus,
) -> Result<bool, IndexError> {
    let store = RetrievalStore::new(connection);
    let ids: Vec<i64> = store.rows(
        "SELECT id FROM memory_chunks WHERE embedded_model IS NOT NULL AND corpus = ? LIMIT ?",
        params![corpus.as_str(), as_row_count(DELETES_PER_TRANSACTION)],
        |row| row.get(0),
    )?;
    if ids.is_empty() {
        return Ok(false);
    }
    store.write(|| {
        store.delete_vec_rows(&ids, corpus.as_str())?;
        let sql = format!(
            "UPDATE memory_chunks SET embedded_model = NULL WHERE id IN ({})",
            placeholders(ids.len())
        );
        connection.execute(&sql, params_from_iter(&ids))?;
        Ok(())
    })?;
    Ok(true)
}

/// Removes the vectors that belong to no piece. A connection without the extension cannot delete a vector
/// with its piece, and a new piece can then get the old one's id.
///
/// # Errors
/// When the database cannot be written, or was closed while `should_continue` still says to go on.
pub async fn reconcile_vec_orphans<Turn: Future<Output = ()>>(
    database: &impl IndexDatabase,
    await_turn: impl Fn() -> Turn,
    should_continue: impl Fn() -> bool,
) -> Result<(), IndexError> {
    if !should_continue() {
        return Ok(());
    }
    let corpora =
        database.with(|connection| Ok(RetrievalStore::new(connection).vec_tables.take()))?;
    for corpus in corpora {
        if !should_continue() {
            return Ok(());
        }
        let orphans: Vec<i64> = database.with(|connection| {
            let store = RetrievalStore::new(connection);
            let sql = format!(
                "SELECT rowid AS id FROM {}
                 WHERE rowid NOT IN
                   (SELECT id FROM memory_chunks WHERE corpus = ? AND embedded_model IS NOT NULL)",
                store.table_of(corpus)
            );
            store.uncached_rows(&sql, [corpus.as_str()], |row| row.get(0))
        })?;
        for batch in orphans.chunks(DELETES_PER_TRANSACTION) {
            if !should_continue() {
                return Ok(());
            }
            database.with(|connection| remove_orphans(connection, corpus, batch))?;
            await_turn().await;
        }
    }
    Ok(())
}

fn remove_orphans(
    connection: &rusqlite::Connection,
    corpus: IndexCorpus,
    batch: &[i64],
) -> Result<(), IndexError> {
    let store = RetrievalStore::new(connection);
    store.write(|| {
        // A piece may have got its vector since, so this is read again.
        let sql = format!(
            "SELECT id FROM memory_chunks
             WHERE corpus = '{corpus}' AND embedded_model IS NOT NULL AND id IN ({})",
            placeholders(batch.len())
        );
        let embedded: Vec<i64> =
            store.uncached_rows(&sql, params_from_iter(batch), |row| row.get(0))?;
        let gone: Vec<i64> = batch
            .iter()
            .copied()
            .filter(|id| !embedded.contains(id))
            .collect();
        store.delete_vec_rows(&gone, corpus.as_str())
    })
}
