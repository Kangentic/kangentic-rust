//! Vectors in the real `sqlite-vec`, which the recorder cannot load: the cases of
//! `tests/unit/vec-layout-migration.test.ts`, `retrieval-store-vec-reconcile-stop.test.ts` and those of
//! `retrieval-store-sql.test.ts` that use it.
#![expect(
    clippy::unwrap_used,
    reason = "a helper of a test fails it by panicking"
)]

mod common;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::future::ready;

use common::{RecordedStamps, Shared};
use kangentic_retrieval_index::connection::IndexError;
use kangentic_retrieval_index::corpora::CONVERSATION_CORPUS;
use kangentic_retrieval_index::store::{
    EmbeddingWrite, RetrievalStore, UpsertedDocument, reconcile_vec_orphans, reset_vec,
};
use kangentic_retrieval_index::types::{ChunkInput, CorpusDocumentRef};
use kangentic_retrieval_index::vec::{VecLayout, load_vec_extension, vec_layout};
use rusqlite::{Connection, params};

const DIMENSIONS: usize = 4;
const MODEL: &str = "model@4";

fn vector(seed: f32) -> Vec<f32> {
    vec![seed, seed + 0.5, -seed, 1.0]
}

fn project() -> Shared {
    let database = Shared::project();
    database.on(|connection| load_vec_extension(connection).unwrap());
    database
}

/// Writes a document whose pieces have these hashes.
fn upsert(connection: &Connection, doc_id: &str, hashes: &[String]) -> UpsertedDocument {
    let document = CorpusDocumentRef {
        corpus: "conversation".to_owned(),
        doc_id: doc_id.to_owned(),
        session_id: None,
        task_id: None,
        agent_session_id: Some(doc_id.to_owned()),
        meta_json: None,
    };
    let chunks: Vec<ChunkInput> = (0..)
        .zip(hashes)
        .map(|(seq, hash)| ChunkInput {
            seq,
            text: format!("text of {hash}"),
            content_hash: hash.clone(),
            token_estimate: 10,
            role: "user".to_owned(),
            ts_start: None,
            ts_end: None,
            turn_uuid_start: None,
            turn_uuid_end: None,
        })
        .collect();
    RetrievalStore::new(connection)
        .upsert_document(&document, &chunks, 0, &RecordedStamps)
        .unwrap()
}

fn hashes(count: usize) -> Vec<String> {
    (0..count).map(|index| format!("hash-{index}")).collect()
}

fn embed(connection: &Connection, rows: &[(i64, f32, &str)], model: &str) {
    let rows: Vec<EmbeddingWrite> = rows
        .iter()
        .map(|(chunk_id, seed, hash)| EmbeddingWrite {
            chunk_id: *chunk_id,
            vector: vector(*seed),
            content_hash: (*hash).to_owned(),
        })
        .collect();
    RetrievalStore::new(connection)
        .write_embeddings(&rows, model)
        .unwrap();
}

/// The ids nearest to the vector of this seed.
fn nearest(connection: &Connection, seed: f32, limit: usize, model: &str) -> Vec<i64> {
    let store = RetrievalStore::new(connection);
    let hits = store
        .search_semantic(&vector(seed), limit, CONVERSATION_CORPUS, model)
        .unwrap();
    hits.iter().map(|hit| hit.chunk_id).collect()
}

fn vectors_in(connection: &Connection, table: &str) -> BTreeMap<i64, Vec<u8>> {
    let mut statement = connection
        .prepare(&format!("SELECT rowid, embedding FROM {table}"))
        .unwrap();
    let rows = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap();
    rows.map(Result::unwrap).collect()
}

fn table_exists(connection: &Connection, name: &str) -> bool {
    let sql = "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?";
    connection.prepare(sql).unwrap().exists([name]).unwrap()
}

fn bytes(vector: &[f32]) -> Vec<u8> {
    vector
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

/// A project from before the smaller blocks, with every piece embedded.
fn legacy_project(count: u16) -> (Shared, Vec<i64>) {
    let database = project();
    let ids = database.on(|connection| {
        connection
            .execute_batch(
                "CREATE VIRTUAL TABLE memory_chunks_vec USING vec0(embedding float[4]);
                 INSERT INTO memory_meta (key, value) VALUES ('vec_dims', '4')",
            )
            .unwrap();
        let hashes = hashes(count.into());
        let ids = upsert(connection, "doc-1", &hashes).inserted_ids;
        let rows: Vec<(i64, f32, &str)> = (0..count)
            .zip(&ids)
            .map(|(index, id)| (*id, f32::from(index), hashes[usize::from(index)].as_str()))
            .collect();
        embed(connection, &rows, MODEL);
        ids
    });
    (database, ids)
}

#[test]
fn conversations_move_to_smaller_blocks_and_writes_made_meanwhile_are_kept() {
    let (database, ids) = legacy_project(300);
    database.on(|connection| {
        assert_eq!(
            vec_layout(connection).conversation_table,
            "memory_chunks_vec"
        );
        assert_eq!(nearest(connection, 7.0, 1, MODEL), [ids[7]]);

        let store = RetrievalStore::new(connection);
        assert!(store.begin_conversation_vec_copy().unwrap());
        assert!(!store.begin_conversation_vec_copy().unwrap());
        let sql: String = connection
            .query_row(
                "SELECT sql FROM sqlite_master WHERE name = 'memory_vec_conversation'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(sql.contains("chunk_size=128"), "{sql}");
        assert_eq!(store.copy_conversation_vec_batch(100).unwrap(), 100);

        // One of each side of what is copied, and a piece that is gone.
        embed(
            connection,
            &[(ids[10], 1000.0, "hash-10"), (ids[250], 2500.0, "hash-250")],
            MODEL,
        );
        upsert(connection, "doc-1", &hashes(299));
        assert_eq!(nearest(connection, 1000.0, 1, MODEL), [ids[10]]);
        while store.copy_conversation_vec_batch(100).unwrap() > 0 {}
        store.finish_conversation_vec_copy().unwrap();
        assert_eq!(vec_layout(connection), VecLayout::CURRENT);

        let copied = vectors_in(connection, "memory_vec_conversation");
        assert_eq!(copied, vectors_in(connection, "memory_chunks_vec"));
        assert_eq!(copied.len(), 299);
        assert_eq!(copied[&ids[10]], bytes(&vector(1000.0)));
        assert!(!copied.contains_key(&ids[299]));
        assert_eq!(nearest(connection, 2500.0, 1, MODEL), [ids[250]]);

        let mut steps = 0;
        while store.free_legacy_conversation_vec_step().unwrap() {
            steps += 1;
        }
        assert!(steps > 0);
        assert!(!table_exists(connection, "memory_chunks_vec"));
        assert!(!table_exists(connection, "memory_chunks_vec_rowids"));
        assert_eq!(nearest(connection, 3.0, 1, MODEL), [ids[3]]);
    });
}

#[test]
fn an_old_table_without_vectors_is_made_anew() {
    let (database, _) = legacy_project(0);
    database.on(|connection| {
        let store = RetrievalStore::new(connection);
        assert!(!store.begin_conversation_vec_copy().unwrap());
        assert_eq!(vec_layout(connection), VecLayout::CURRENT);
        assert!(store.has_vec());
        assert!(!table_exists(connection, "memory_chunks_vec"));
        assert!(table_exists(connection, "memory_vec_conversation"));
    });
}

#[tokio::test]
async fn a_reset_during_the_copy_drops_both_tables() {
    let (database, _) = legacy_project(50);
    database.on(|connection| {
        let store = RetrievalStore::new(connection);
        store.begin_conversation_vec_copy().unwrap();
        store.copy_conversation_vec_batch(20).unwrap();
    });
    let turns = Cell::new(0);
    let turn = || {
        turns.set(turns.get() + 1);
        ready(())
    };
    reset_vec(&database, DIMENSIONS, turn).await.unwrap();
    assert!(turns.get() > 0);
    database.on(|connection| {
        assert!(!table_exists(connection, "memory_chunks_vec"));
        assert_eq!(vec_layout(connection), VecLayout::CURRENT);
        let store = RetrievalStore::new(connection);
        assert_eq!(store.copy_conversation_vec_batch(20).unwrap(), 0);
        assert!(vectors_in(connection, "memory_vec_conversation").is_empty());
        assert_eq!(
            store.chunks_needing_embedding(MODEL, 100).unwrap().len(),
            50
        );
    });
}

#[tokio::test]
async fn vectors_that_belong_to_no_piece_are_removed() {
    let database = project();
    let kept = database.on(|connection| {
        RetrievalStore::new(connection).ensure_vec_table(DIMENSIONS);
        let kept = upsert(connection, "doc-kept", &["a".to_owned()]).inserted_ids;
        let gone = upsert(connection, "doc-gone", &["b".to_owned(), "c".to_owned()]).inserted_ids;
        let rows = [
            (kept[0], 1.0, "a"),
            (gone[0], 2.0, "b"),
            (gone[1], 3.0, "c"),
        ];
        embed(connection, &rows, MODEL);
        // As a connection without the extension deletes it. The next piece gets the id.
        connection
            .execute("DELETE FROM memory_chunks WHERE doc_id = 'doc-gone'", [])
            .unwrap();
        assert_eq!(
            upsert(connection, "doc-new", &["d".to_owned()]).inserted_ids,
            [gone[0]]
        );
        connection
            .execute(
                "INSERT INTO memory_vec_conversation (rowid, embedding) VALUES (900, ?)",
                params![bytes(&vector(9.0))],
            )
            .unwrap();
        let ids: Vec<i64> = vectors_in(connection, "memory_vec_conversation")
            .into_keys()
            .collect();
        assert_eq!(ids, [kept[0], gone[0], gone[1], 900]);
        kept[0]
    });
    reconcile_vec_orphans(&database, || ready(()), || true)
        .await
        .unwrap();
    database.on(|connection| {
        let ids: Vec<i64> = vectors_in(connection, "memory_vec_conversation")
            .into_keys()
            .collect();
        assert_eq!(ids, [kept]);
        assert_eq!(nearest(connection, 1.0, 5, MODEL), [kept]);
    });
}

#[tokio::test]
async fn work_that_is_told_to_stop_never_touches_a_closed_database() {
    let orphaned = || {
        let database = project();
        database.on(|connection| {
            RetrievalStore::new(connection).ensure_vec_table(DIMENSIONS);
            connection
                .execute(
                    "INSERT INTO memory_vec_conversation (rowid, embedding) VALUES (900, ?)",
                    params![bytes(&vector(9.0))],
                )
                .unwrap();
        });
        database
    };
    let (database, open) = (orphaned(), Cell::new(true));
    let close = || {
        open.set(false);
        database.close();
        ready(())
    };
    reconcile_vec_orphans(&database, close, || open.get())
        .await
        .unwrap();
    assert!(!open.get());
    // And one that was told before it began.
    reconcile_vec_orphans(&database, || ready(()), || false)
        .await
        .unwrap();

    // Nobody told this one.
    let database = orphaned();
    let close = || {
        database.close();
        ready(())
    };
    let stopped = reconcile_vec_orphans(&database, close, || true).await;
    assert!(matches!(stopped, Err(IndexError::Closed(_))));
}

#[tokio::test]
async fn vectors_of_another_model_are_never_searched() {
    let database = project();
    let ids = database.on(|connection| {
        let store = RetrievalStore::new(connection);
        store.ensure_vec_table(DIMENSIONS);
        let ids = upsert(connection, "doc-1", &hashes(2)).inserted_ids;
        embed(
            connection,
            &[(ids[0], 1.0, "hash-0"), (ids[1], 2.0, "hash-1")],
            "a@4",
        );
        // Before the model was noted, its pieces say which it was.
        for noted in [false, true] {
            if noted {
                store.set_meta("vec_model", "a@4").unwrap();
            }
            assert_eq!(nearest(connection, 1.0, 2, "a@4"), ids);
            assert_eq!(nearest(connection, 1.0, 1, "a@4"), ids[..1]);
            assert!(nearest(connection, 1.0, 2, "b@4").is_empty());
        }
        ids
    });
    reset_vec(&database, DIMENSIONS, || ready(()))
        .await
        .unwrap();
    database.on(|connection| {
        let store = RetrievalStore::new(connection);
        assert_eq!(store.meta("vec_model").unwrap(), None);
        assert!(store.vec_holds_model("b@4").unwrap());
        embed(
            connection,
            &[(ids[0], 1.0, "hash-0"), (ids[1], 2.0, "hash-1")],
            "b@4",
        );
        assert_eq!(nearest(connection, 1.0, 1, "b@4"), ids[..1]);
        assert_eq!(
            store.read_vectors(&ids, CONVERSATION_CORPUS[0]).unwrap()[&ids[1]],
            vector(2.0)
        );
    });
}

#[test]
fn the_hits_of_several_corpora_are_ranked_by_their_distance() {
    use kangentic_retrieval_index::corpora::IndexCorpus::{Conversation, Task};
    let database = project();
    database.on(|connection| {
        let store = RetrievalStore::new(connection);
        store.ensure_vec_table(DIMENSIONS);
        for (table, id, seed) in [
            ("memory_vec_conversation", 1, 1.1),
            ("memory_vec_conversation", 2, 1.6),
            ("memory_vec_task", 50, 1.3),
        ] {
            let sql = format!("INSERT INTO {table} (rowid, embedding) VALUES (?, ?)");
            connection
                .execute(&sql, params![id, bytes(&vector(seed))])
                .unwrap();
        }
        let hits = store
            .search_semantic(&vector(1.0), 2, &[Conversation, Task], MODEL)
            .unwrap();
        let ranked: Vec<(i64, usize)> = hits.iter().map(|hit| (hit.chunk_id, hit.rank)).collect();
        assert_eq!(ranked, [(1, 1), (50, 2)]);
        // Three of the four numbers differ, each by the same.
        assert!((hits[0].distance - 0.1 * 3.0_f64.sqrt()).abs() < 1e-6);
    });
}
