//! What the index store says when the database fails under it. A failure that passes for an answer would
//! leave removed text searchable, or show a count that is wrong.

use crate::common;

use std::future::ready;

use common::{RecordedStamps, Shared};
use kangentic_retrieval_index::search::corpora::IndexCorpus;
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError};
use kangentic_retrieval_index::store::vec::{load_vec_extension, vec_layout};
use kangentic_retrieval_index::store::{
    DocSumWrite, EmbeddingWrite, RetrievalStore, purge_corpora, reconcile_vec_orphans, reset_vec,
};
use kangentic_retrieval_index::types::{ChunkInput, CorpusDocumentRef};
use rusqlite::Connection;

const CORPUS: IndexCorpus = IndexCorpus::Conversation;

fn document(session_id: Option<&str>) -> CorpusDocumentRef {
    CorpusDocumentRef {
        corpus: "conversation".to_owned(),
        doc_id: "a".to_owned(),
        session_id: session_id.map(str::to_owned),
        task_id: None,
        agent_session_id: Some("a".to_owned()),
        meta_json: None,
    }
}

fn chunk(seq: i64, turn: Option<&str>) -> ChunkInput {
    ChunkInput {
        seq,
        text: "words".to_owned(),
        content_hash: format!("h{seq}"),
        token_estimate: 1,
        role: "user".to_owned(),
        ts_start: None,
        ts_end: None,
        turn_uuid_start: turn.map(str::to_owned),
        turn_uuid_end: None,
    }
}

/// A project with one document of one piece, without vectors. Returns the id of the piece.
fn indexed() -> (Shared, i64) {
    let database = Shared::project();
    let id = database.on(|connection| {
        RetrievalStore::new(connection)
            .upsert_document(&document(None), &[chunk(0, None)], 0, &RecordedStamps)
            .unwrap()
            .inserted_ids[0]
    });
    (database, id)
}

fn sums() -> DocSumWrite {
    DocSumWrite {
        doc_id: "none".to_owned(),
        expected_version: None,
        model_tag: "m".to_owned(),
        dimensions: 1,
        chunk_count: 0,
        embedded_count: 0,
        indexed_at: None,
        text_bytes: 0,
        folded_count: 0,
        full_sum: None,
        prefix_through_seq: -1,
        prefix_count: 0,
        prefix_text_bytes: 0,
        prefix_sum: None,
    }
}

type Call = fn(&RetrievalStore<'_>) -> Result<(), IndexError>;

#[test]
fn a_database_that_fails_is_never_taken_for_an_answer() {
    let refuse = |event: &str, table: &str| {
        format!(
            "CREATE TRIGGER refuse BEFORE {event} ON {table} BEGIN SELECT RAISE(ABORT, 'no'); END"
        )
    };
    let drop_table = |table: &str| format!("DROP TABLE {table}");
    let rename = |table: &str, column: &str| {
        format!("ALTER TABLE {table} RENAME COLUMN {column} TO renamed")
    };
    let cases: Vec<(&str, String, Call)> = vec![
        (
            "a piece that moved to another turn",
            refuse("UPDATE", "memory_chunks"),
            |store| {
                store
                    .upsert_document(&document(None), &[chunk(0, Some("u"))], 0, &RecordedStamps)
                    .map(drop)
            },
        ),
        (
            "a document that changed its session",
            refuse("UPDATE", "memory_chunks"),
            |store| {
                store
                    .upsert_document(&document(Some("s")), &[chunk(0, None)], 0, &RecordedStamps)
                    .map(drop)
            },
        ),
        (
            "new pieces",
            rename("memory_chunks", "meta_json"),
            |store| {
                store
                    .upsert_document(&document(None), &[chunk(1, None)], 1, &RecordedStamps)
                    .map(drop)
            },
        ),
        ("a note of the index", drop_table("memory_meta"), |store| {
            store.set_meta("key", "value")
        }),
        ("where documents came from", drop_table("memory_index_state"), |store| {
            store.index_signatures(CORPUS).map(drop)
        }),
        ("when documents were indexed", drop_table("memory_index_state"), |store| {
            store.document_index_times(CORPUS).map(drop)
        }),
        ("coverage, the pieces", drop_table("memory_chunks"), |store| {
            store.coverage_fingerprint().map(drop)
        }),
        ("coverage, the vectors", rename("memory_chunks", "embedded_model"), |store| {
            store.coverage_fingerprint().map(drop)
        }),
        ("coverage, the states", drop_table("memory_index_state"), |store| {
            store.coverage_fingerprint().map(drop)
        }),
        ("coverage, the sessions", rename("sessions", "agent_session_id"), |store| {
            store.coverage_fingerprint().map(drop)
        }),
        ("the summary of the index", drop_table("memory_index_state"), |store| {
            store.project_index_summary().map(drop)
        }),
        ("the totals", drop_table("memory_chunks"), |store| {
            store.corpus_totals().map(drop)
        }),
        ("progress, the documents", drop_table("memory_index_state"), |store| {
            store.corpus_progress(CORPUS, "m").map(drop)
        }),
        ("progress, the pieces", drop_table("memory_chunks"), |store| {
            store.corpus_progress(CORPUS, "m").map(drop)
        }),
        ("progress, the vectors", rename("memory_chunks", "embedded_model"), |store| {
            store.corpus_progress(CORPUS, "m").map(drop)
        }),
        ("what changed", rename("memory_chunks", "embedded_model"), |store| {
            store.corpus_fingerprint().map(drop)
        }),
        ("the summaries written", drop_table("memory_task_summaries"), |store| {
            store.summary_counts().map(drop)
        }),
        (
            "the finished tasks",
            "INSERT INTO swimlanes (id, name, role, position, created_at)
               VALUES ('done-lane', 'Done', 'done', 99, '');
             INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at)
               VALUES ('t', 'T', 'done-lane', 0, '', ''), ('u', 'U', 'done-lane', 1, '', '');
             INSERT INTO memory_task_summaries (task_id, summary, input_hash, agent, created_at)
               VALUES ('t', 's', 'h', 'a', '');
             ALTER TABLE tasks RENAME TO real_tasks;
             CREATE VIEW tasks AS SELECT * FROM real_tasks
               WHERE id = 't' OR abs(length(title) - length(title) - 9223372036854775807 - 1) > 0;
             -- So that the summaries are read first, and only the count of the tasks meets the second one.
             ANALYZE;
             DELETE FROM sqlite_stat1;
             INSERT INTO sqlite_stat1 VALUES ('real_tasks', NULL, '1000000'),
               ('memory_task_summaries', NULL, '1');
             ANALYZE sqlite_master"
                .to_owned(),
            |store| store.summary_counts().map(drop),
        ),
        ("the pieces of a task", drop_table("memory_chunks"), |store| {
            store.chunk_ids_for_task("t").map(drop)
        }),
        ("new sums", refuse("INSERT", "memory_doc_sums"), |store| {
            store.write_doc_sums(CORPUS, &[sums()]).map(drop)
        }),
        ("the version of the sums", drop_table("memory_doc_sums"), |store| {
            store.write_doc_sums(CORPUS, &[sums()]).map(drop)
        }),
        ("the pieces under the sums", drop_table("memory_chunks"), |store| {
            store.write_doc_sums(CORPUS, &[sums()]).map(drop)
        }),
        ("the state under the sums", drop_table("memory_index_state"), |store| {
            store.write_doc_sums(CORPUS, &[sums()]).map(drop)
        }),
    ];
    for (what, broken, call) in cases {
        let (database, _) = indexed();
        database.on(|connection| {
            connection.execute_batch(&broken).unwrap();
            assert!(call(&RetrievalStore::new(connection)).is_err(), "{what}");
        });
    }
}

/// A connection with the real vectors, and one piece.
fn with_vectors() -> (Shared, i64) {
    let (database, id) = indexed();
    database.on(|connection| {
        load_vec_extension(connection).unwrap();
        RetrievalStore::new(connection).ensure_vec_table(4);
    });
    (database, id)
}

fn embedding_of(connection: &Connection, id: i64, numbers: usize) -> Result<(), IndexError> {
    let row = EmbeddingWrite {
        chunk_id: id,
        vector: vec![1.0; numbers],
        content_hash: "h0".to_owned(),
    };
    RetrievalStore::new(connection).write_embeddings(&[row], "m")
}

fn waiting(connection: &Connection) -> i64 {
    connection
        .query_row(
            "SELECT count(*) FROM memory_chunks WHERE embedded_model IS NULL",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

/// A piece that counted as embedded without its vector would never be found by meaning.
#[test]
fn a_vector_that_could_not_be_stored_is_still_owed() {
    // The vector has the wrong length.
    let (database, id) = with_vectors();
    database.on(|connection| {
        assert!(embedding_of(connection, id, 3).is_err());
        assert_eq!(waiting(connection), 1);
    });
    let (database, id) = with_vectors();
    database.on(|connection| {
        connection
            .execute_batch(
                "CREATE TRIGGER refuse BEFORE UPDATE ON memory_chunks
                 BEGIN SELECT RAISE(ABORT, 'no'); END",
            )
            .unwrap();
        assert!(embedding_of(connection, id, 4).is_err());
        let vectors: i64 = connection
            .query_row("SELECT count(*) FROM memory_vec_conversation", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!((vectors, waiting(connection)), (0, 1));
    });
    let (database, id) = with_vectors();
    database.on(|connection| {
        connection
            .execute_batch("DROP TABLE memory_chunks")
            .unwrap();
        assert!(embedding_of(connection, id, 4).is_err());
    });
}

#[test]
fn a_search_for_work_that_cannot_read_says_so() {
    // Without vectors on this connection there is nothing to do, whatever the pieces say.
    let (database, _) = indexed();
    database.on(|connection| {
        let store = RetrievalStore::new(connection);
        assert!(store.chunks_needing_embedding("m", 10).unwrap().is_empty());
        assert!(
            store
                .count_chunks_needing_embedding("m")
                .unwrap()
                .is_empty()
        );
    });
    let (database, _) = with_vectors();
    database.on(|connection| {
        connection
            .execute_batch("DROP TABLE memory_chunks")
            .unwrap();
        let store = RetrievalStore::new(connection);
        assert!(store.chunks_needing_embedding("m", 10).is_err());
        assert!(store.count_chunks_needing_embedding("m").is_err());
        assert!(store.has_embeddings_from_other_model("m").is_err());
    });
    // The piece that waits reads well, and the one of another model does not: the view asks for a number that
    // is too large as soon as a row has a model.
    let (database, id) = with_vectors();
    database.on(|connection| {
        let store = RetrievalStore::new(connection);
        store
            .upsert_document(&document(None), &[chunk(1, None)], 1, &RecordedStamps)
            .unwrap();
        connection
            .execute_batch(&format!(
                "UPDATE memory_chunks SET embedded_model = 'old' WHERE id = {id};
                 CREATE TEMP VIEW memory_chunks AS
                   SELECT *, abs(-9223372036854775807 - (embedded_model IS NOT NULL)) AS too_large
                   FROM main.memory_chunks"
            ))
            .unwrap();
        assert_eq!(store.chunks_needing_embedding("m", 1).unwrap().len(), 1);
        assert!(store.chunks_needing_embedding("m", 10).is_err());
    });
}

/// A project from before the smaller blocks, with one vector.
fn legacy(column: &str) -> Shared {
    let (database, id) = indexed();
    database.on(|connection| {
        load_vec_extension(connection).unwrap();
        connection
            .execute_batch(&format!(
                "CREATE VIRTUAL TABLE memory_chunks_vec USING vec0({column} float[4]);
                 INSERT INTO memory_meta (key, value) VALUES ('vec_dims', '4');
                 UPDATE memory_chunks SET embedded_model = 'm' WHERE id = {id};
                 INSERT INTO memory_chunks_vec (rowid, {column}) VALUES ({id}, '[1,2,3,4]')"
            ))
            .unwrap();
    });
    database
}

fn copied(connection: &Connection) -> i64 {
    connection
        .query_row("SELECT count(*) FROM memory_vec_conversation", [], |row| {
            row.get(0)
        })
        .unwrap()
}

/// A copy that half happened must be done again, not count as done.
#[test]
fn a_move_of_the_vectors_that_fails_changes_nothing() {
    legacy("other").on(|connection| {
        let store = RetrievalStore::new(connection);
        assert!(store.begin_conversation_vec_copy().is_err());
    });
    legacy("embedding").on(|connection| {
        connection
            .execute_batch(
                "CREATE TRIGGER refuse BEFORE INSERT ON memory_meta
                 BEGIN SELECT RAISE(ABORT, 'no'); END",
            )
            .unwrap();
        let store = RetrievalStore::new(connection);
        assert!(store.begin_conversation_vec_copy().is_err());
        assert_eq!(vec_layout(connection).copy_target, None);
        let made: i64 = connection
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'memory_vec_conversation'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(made, 0);
    });
    legacy("embedding").on(|connection| {
        let store = RetrievalStore::new(connection);
        assert!(store.begin_conversation_vec_copy().unwrap());
        connection
            .execute_batch(
                "CREATE TRIGGER refuse BEFORE UPDATE ON memory_meta
                 BEGIN SELECT RAISE(ABORT, 'no'); END",
            )
            .unwrap();
        assert!(store.copy_conversation_vec_batch(10).is_err());
        assert_eq!(copied(connection), 0);
        connection
            .execute_batch("DROP TABLE memory_chunks")
            .unwrap();
        assert!(store.copy_conversation_vec_batch(10).is_err());
    });
}

/// A removal that fails must not report that it ran to its end.
#[tokio::test]
async fn a_long_removal_that_fails_says_so() {
    // The sums are the last to go, so that case has no piece whose removal would fail first.
    let projects = [
        (indexed().0, "memory_chunks"),
        (Shared::project(), "memory_doc_sums"),
    ];
    for (database, table) in projects {
        database.on(|connection| {
            connection
                .execute_batch(&format!("DROP TABLE {table}"))
                .unwrap();
        });
        let purged = purge_corpora(&database, &[CORPUS], || ready(()), || true).await;
        assert!(purged.is_err(), "{table}");
    }
    let (database, _) = with_vectors();
    database.on(|connection| {
        connection
            .execute_batch("DROP TABLE memory_chunks")
            .unwrap()
    });
    assert!(reset_vec(&database, 4, || ready(())).await.is_err());
}

/// The sweep reads the vectors without a piece first and removes them later. A piece that got its vector in
/// between must keep it.
#[tokio::test]
async fn a_piece_that_got_its_vector_during_the_sweep_keeps_it() {
    let (database, _) = with_vectors();
    // One more than one page takes, so that the last one has a page of its own.
    database.on(|connection| {
        connection
            .execute_batch(
                "WITH RECURSIVE ids(id) AS
                   (SELECT 1000 UNION ALL SELECT id + 1 FROM ids WHERE id < 1064)
                 INSERT INTO memory_vec_conversation (rowid, embedding)
                 SELECT id, '[1,2,3,4]' FROM ids",
            )
            .unwrap();
    });
    let turn = || {
        let _ = database.with(|connection| {
            connection.execute(
                "INSERT OR IGNORE INTO memory_chunks
                   (id, corpus, doc_id, seq, role, text, content_hash, token_estimate, embedded_model,
                    created_at)
                 VALUES (1064, 'conversation', 'new', 0, 'user', 'words', 'h', 1, 'm', '')",
                [],
            )?;
            Ok(())
        });
        ready(())
    };
    reconcile_vec_orphans(&database, turn, || true)
        .await
        .unwrap();
    database.on(|connection| {
        let ids: Vec<i64> = connection
            .prepare("SELECT rowid FROM memory_vec_conversation")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(ids, [1064]);
    });
}
