//! A long document, written a few pieces at a time, with a turn for others between.

use std::cell::RefCell;

use kangentic_database::Stamps;

use super::{CHUNKS_PER_TRANSACTION, RetrievalStore, UpsertedDocument};
use crate::store::connection::{IndexDatabase, IndexError};
use crate::types::{ChunkInput, CorpusDocumentRef};

/// [`RetrievalStore::upsert_document`], with a turn for others after each transaction. The caller holds the
/// [`document_turn`], because the document is half written in between.
///
/// What replaces the pieces it removes is there before the first turn, so a search finds no less than it did.
///
/// # Errors
/// When the database cannot be written, or was closed in between.
///
/// [`document_turn`]: crate::store::connection::document_turn
pub async fn upsert_document_in_turns<Turn: Future<Output = ()>>(
    database: &impl IndexDatabase,
    document: &CorpusDocumentRef,
    chunks: &[ChunkInput],
    from_seq: i64,
    stamps: &dyn Stamps,
    yield_turn: impl Fn() -> Turn,
) -> Result<UpsertedDocument, IndexError> {
    let now = stamps.now();
    let (mut written, later) = database.with(|connection| {
        let store = RetrievalStore::new(connection);
        let (deleted_ids, mut tail) = store.keep_the_same(document, chunks, from_seq)?;
        let at_once = deleted_ids
            .len()
            .max(1)
            .next_multiple_of(CHUNKS_PER_TRANSACTION);
        let later = tail.split_off(at_once.min(tail.len()));
        let written = UpsertedDocument {
            inserted_ids: store.insert_chunks(document, &tail, &now)?,
            deleted_ids,
        };
        Ok((written, later))
    })?;
    for batch in later.chunks(CHUNKS_PER_TRANSACTION) {
        yield_turn().await;
        let inserted = database.with(|connection| {
            // An insert touches no vector, so nobody looks for their tables again.
            let store = RetrievalStore {
                connection,
                vec_tables: RefCell::default(),
            };
            store.insert_chunks(document, batch, &now)
        })?;
        written.inserted_ids.extend(inserted);
    }
    Ok(written)
}
