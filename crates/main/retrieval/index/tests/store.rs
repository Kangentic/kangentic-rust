//! The index store against recordings of the original: the same calls on a database with the same tables.

use crate::common;

use std::cell::Cell;
use std::collections::HashMap;

use common::{RecordedStamps, Shared, no_timer, query};
use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_retrieval_index::search::corpora::IndexCorpus;
use kangentic_retrieval_index::search::task_knowledge::{
    TaskKnowledgeLimits, TaskRecords, TaskSummary, read_task_knowledge,
};
use kangentic_retrieval_index::store::connection::IndexError;
use kangentic_retrieval_index::store::index_builds::{
    build_retrieval_index, missing_retrieval_indexes,
};
use kangentic_retrieval_index::store::index_counts::{
    IndexCountsOptions, SummaryCountSource, read_index_counts,
};
use kangentic_retrieval_index::store::vec::{mark_vec_capable, vec_layout};
use kangentic_retrieval_index::store::{
    DocSumWrite, EmbeddingWrite, RetrievalStore, delete_doc_sums, purge_corpora,
    reconcile_vec_orphans,
};
use kangentic_retrieval_index::types::{ChunkInput, CorpusDocumentRef, IndexStateRow};
use kangentic_shared_types::{Number, SummaryChoiceCount};
use rusqlite::Connection;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// The arguments of one recorded step, and the zone of the computer.
struct Arguments(Vec<Value>, TimeZone);

/// The steps that wait in between. What does the work asks for the connection anew after each wait.
const LONG_STEPS: [&str; 3] = ["purgeCorpora", "deleteDocSums", "reconcileVecOrphans"];

impl Arguments {
    /// An argument that was left out reads as `null`.
    fn get<T: DeserializeOwned>(&self, index: usize) -> T {
        let value = self.0.get(index).cloned().unwrap_or(Value::Null);
        serde_json::from_value(value.clone())
            .unwrap_or_else(|error| panic!("argument {index}, {value}: {error}"))
    }

    fn text(&self, index: usize) -> String {
        self.get(index)
    }

    fn corpora(&self, index: usize) -> Vec<IndexCorpus> {
        self.get(index)
    }
}

fn recorded(value: impl Serialize) -> Result<Value, IndexError> {
    Ok(serde_json::to_value(value).unwrap())
}

/// A map as the recording has it: pairs, in the order of their keys.
fn pairs<K: Serialize, V: Serialize>(
    map: impl IntoIterator<Item = (K, V)>,
) -> Result<Value, IndexError> {
    let mut pairs: Vec<[Value; 2]> = map
        .into_iter()
        .map(|(key, value)| [json!(key), json!(value)])
        .collect();
    pairs.sort_by(
        |[left, _], [right, _]| match (left.as_i64(), right.as_i64()) {
            (Some(left), Some(right)) => left.cmp(&right),
            _ => left.as_str().cmp(&right.as_str()),
        },
    );
    recorded(pairs)
}

struct Summaries {
    fail: bool,
}

impl Summaries {
    fn read<T>(&self, value: T) -> Result<T, IndexError> {
        if self.fail {
            Err(rusqlite::Error::InvalidQuery.into())
        } else {
            Ok(value)
        }
    }
}

impl SummaryCountSource for Summaries {
    fn awaiting_rewrite(&self) -> Result<i64, IndexError> {
        self.read(2)
    }

    fn written_with(&self) -> Result<Vec<SummaryChoiceCount>, IndexError> {
        self.read(vec![SummaryChoiceCount {
            agent: "claude".to_owned(),
            model: None,
            effort: Some("low".to_owned()),
            count: Number::new(3.0),
        }])
    }
}

/// What the recorded database holds of `t1`, where the original's own readers find it.
struct Records;

impl TaskRecords for Records {
    fn summaries(
        &self,
        connection: &Connection,
        _: &[String],
    ) -> Result<HashMap<String, TaskSummary>, IndexError> {
        let mut statement =
            connection.prepare("SELECT task_id, summary, created_at FROM memory_task_summaries")?;
        let rows = statement.query_map([], |row| {
            let summary = TaskSummary {
                text: row.get(1)?,
                written_at: row.get(2)?,
            };
            Ok((row.get(0)?, summary))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    fn changed_files(&self, _: &Connection, task_id: &str) -> Result<Vec<String>, IndexError> {
        let files: &[&str] = if task_id == "t1" {
            &["src/a.ts", "src/b.ts"]
        } else {
            &[]
        };
        Ok(files.iter().map(|file| (*file).to_owned()).collect())
    }

    fn commit_subject(&self, record: &str) -> String {
        let subject = record.lines().next().unwrap_or_default().trim();
        subject.replace("(#12)", "(PR 12)")
    }
}

async fn long_step(
    database: &Shared,
    name: &str,
    arguments: &Arguments,
) -> Result<Value, IndexError> {
    let turns = Cell::new(0_u64);
    let stop_at = |index: usize| arguments.get::<Option<u64>>(index).unwrap_or(u64::MAX);
    let turn = || {
        turns.set(turns.get() + 1);
        std::future::ready(())
    };
    let answer = match name {
        "purgeCorpora" => {
            let stop_at = stop_at(1);
            let going = || turns.get() < stop_at;
            purge_corpora(database, &arguments.corpora(0), turn, going)
                .await
                .map(|done| json!(done))
        }
        "deleteDocSums" => {
            let (stop_at, ids) = (stop_at(2), arguments.get::<Vec<String>>(1));
            let going = || turns.get() < stop_at;
            delete_doc_sums(database, arguments.get(0), &ids, turn, going)
                .await
                .map(|()| Value::Null)
        }
        _ => {
            let stop_at = stop_at(0);
            let going = || turns.get() < stop_at;
            reconcile_vec_orphans(database, turn, going)
                .await
                .map(|()| Value::Null)
        }
    };
    answer.map(|answer| json!([answer, turns.get()]))
}

/// The steps that are no method of the store. None for any other.
fn other_step(
    connection: &Connection,
    store: &RetrievalStore<'_>,
    name: &str,
    arguments: &Arguments,
) -> Option<Result<Value, IndexError>> {
    let nothing = Ok(Value::Null);
    Some(match name {
        "sql" => {
            connection.execute_batch(&arguments.text(0)).unwrap();
            nothing
        }
        "query" => query(connection, &arguments.text(0)).map_err(Into::into),
        "open" => nothing,
        "vectors" => {
            mark_vec_capable(connection);
            for table in &arguments.0 {
                let table = table.as_str().unwrap();
                connection
                    .execute_batch(&format!(
                        "CREATE TABLE {table} (rowid INTEGER PRIMARY KEY, embedding BLOB)"
                    ))
                    .unwrap();
            }
            layout(connection)
        }
        "layout" => layout(connection),
        "hasVec" => recorded(store.has_vec()),
        "indexCounts" => {
            let options: Value = arguments.get(0);
            let options = IndexCountsOptions {
                model_tag: options["modelTag"].as_str().unwrap(),
                semantic: options["semantic"].as_bool().unwrap(),
                summaries: options["summaries"].as_bool().unwrap(),
            };
            let summaries = Summaries {
                fail: arguments.get(1),
            };
            recorded(read_index_counts(
                store,
                &summaries,
                &store.corpus_totals().unwrap(),
                options,
            ))
        }
        "missingIndexes" => {
            let missing = missing_retrieval_indexes(connection).unwrap();
            recorded(missing.iter().map(|index| index.name).collect::<Vec<_>>())
        }
        "buildIndexes" => {
            for index in missing_retrieval_indexes(connection).unwrap() {
                build_retrieval_index(connection, index, &no_timer()).unwrap();
            }
            nothing
        }
        "taskKnowledge" => {
            let limits = arguments.get::<Option<HashMap<String, Option<usize>>>>(1);
            let limits =
                limits.map_or_else(TaskKnowledgeLimits::default, |limits| TaskKnowledgeLimits {
                    commits: limits["commits"],
                    files: limits["files"],
                });
            let ids: Vec<String> = arguments.get(0);
            read_task_knowledge(connection, &ids, limits, &Records).and_then(pairs)
        }
        _ => return None,
    })
}

fn layout(connection: &Connection) -> Result<Value, IndexError> {
    let layout = vec_layout(connection);
    Ok(json!({ "conversationTable": layout.conversation_table, "copyTarget": layout.copy_target }))
}

fn upsert(store: &RetrievalStore<'_>, arguments: &Arguments) -> Result<Value, IndexError> {
    let document: CorpusDocumentRef = arguments.get(0);
    let chunks: Vec<ChunkInput> = arguments.get(1);
    let from_seq = arguments.get::<Option<i64>>(2).unwrap_or(0);
    recorded(store.upsert_document(&document, &chunks, from_seq, &RecordedStamps)?)
}

/// A method of the store that writes. None for any other.
fn write_step(
    store: &RetrievalStore<'_>,
    name: &str,
    arguments: &Arguments,
) -> Option<Result<Value, IndexError>> {
    let (first, second) = (|| arguments.text(0), || arguments.text(1));
    Some(match name {
        "upsertDocument" => upsert(store, arguments),
        "deleteDocument" => store
            .delete_document(&first(), &second())
            .and_then(recorded),
        "resetIndexState" => store.reset_index_state().and_then(recorded),
        "setIndexState" => store
            .set_index_state(&arguments.get::<IndexStateRow>(0))
            .and_then(recorded),
        "setMeta" => store.set_meta(&first(), &second()).and_then(recorded),
        "setDocumentTask" => {
            let task: Option<String> = arguments.get(2);
            store
                .set_document_task(arguments.get(0), &second(), task.as_deref())
                .and_then(recorded)
        }
        "writeEmbeddings" => {
            let rows: Vec<EmbeddingWrite> = arguments.get(0);
            store.write_embeddings(&rows, &second()).and_then(recorded)
        }
        "writeDocSums" => {
            let writes: Vec<DocSumWrite> = arguments.get(1);
            store
                .write_doc_sums(arguments.get(0), &writes)
                .and_then(recorded)
        }
        "beginConversationVecCopy" => store.begin_conversation_vec_copy().and_then(recorded),
        "copyConversationVecBatch" => store
            .copy_conversation_vec_batch(arguments.get(0))
            .and_then(recorded),
        "finishConversationVecCopy" => store.finish_conversation_vec_copy().and_then(recorded),
        "freeLegacyConversationVecStep" => {
            store.free_legacy_conversation_vec_step().and_then(recorded)
        }
        _ => return None,
    })
}

/// A method of the store that looks for pieces. None for any other.
fn search_step(
    store: &RetrievalStore<'_>,
    name: &str,
    arguments: &Arguments,
) -> Option<Result<Value, IndexError>> {
    Some(match name {
        "searchLexical" => {
            let task: Option<String> = arguments.get(3);
            store
                .search_lexical(
                    &arguments.text(0),
                    arguments.get(1),
                    &arguments.corpora(2),
                    task.as_deref(),
                )
                .and_then(recorded)
        }
        "searchLexicalPerCorpus" => {
            let limits: IndexMap<IndexCorpus, usize> = arguments
                .get::<Vec<(IndexCorpus, usize)>>(1)
                .into_iter()
                .collect();
            store
                .search_lexical_per_corpus(&arguments.text(0), &limits)
                .and_then(pairs)
        }
        "firstTaskMentioning" => store
            .first_task_mentioning(&arguments.text(0), arguments.get(1))
            .and_then(recorded),
        "chunksNeedingEmbedding" => store
            .chunks_needing_embedding(&arguments.text(0), arguments.get(1))
            .and_then(recorded),
        "countChunksNeedingEmbedding" => store
            .count_chunks_needing_embedding(&arguments.text(0))
            .and_then(pairs),
        "readVectors" => store
            .read_vectors(&arguments.get::<Vec<i64>>(0), arguments.get(1))
            .and_then(pairs),
        "vecHoldsModel" => store.vec_holds_model(&arguments.text(0)).and_then(recorded),
        "hasEmbeddingsFromOtherModel" => store
            .has_embeddings_from_other_model(&arguments.text(0))
            .and_then(recorded),
        "storedEmbeddingSignature" => store.stored_embedding_signature().and_then(recorded),
        "getChunkIdsForTask" => store
            .chunk_ids_for_task(&arguments.text(0))
            .and_then(|ids| {
                let mut ids: Vec<i64> = ids.into_iter().collect();
                ids.sort_unstable();
                recorded(ids)
            }),
        "getChunkPlacements" => store
            .chunk_placements(&arguments.get::<Vec<i64>>(0))
            .and_then(recorded),
        "getChunks" => store
            .chunks(&arguments.get::<Vec<i64>>(0))
            .and_then(recorded),
        "getChunksForDoc" => store
            .chunks_for_doc(&arguments.text(0), &arguments.text(1))
            .and_then(recorded),
        "chunkTextPage" => store
            .chunk_text_page(
                &arguments.text(0),
                &arguments.text(1),
                arguments.get(2),
                arguments.get(3),
            )
            .and_then(recorded),
        "chunkStatesAfter" => store
            .chunk_states_after(
                arguments.get(0),
                &arguments.text(1),
                arguments.get(2),
                arguments.get(3),
            )
            .and_then(recorded),
        _ => return None,
    })
}

/// Any other method of the store.
fn read_step(
    store: &RetrievalStore<'_>,
    name: &str,
    arguments: &Arguments,
) -> Result<Value, IndexError> {
    let (first, second) = (|| arguments.text(0), || arguments.text(1));
    let corpus = || arguments.get::<IndexCorpus>(0);
    match name {
        "getIndexState" => recorded(store.index_state(&first(), &second())?),
        "listIndexState" => recorded(store.list_index_state(corpus())?),
        "indexSignatures" => pairs(store.index_signatures(corpus())?),
        "documentIndexTimes" => pairs(store.document_index_times(corpus())?),
        "documentIds" => recorded(store.document_ids(corpus())?),
        "documentChunkCount" => recorded(store.document_chunk_count(&first(), &second())?),
        "documentChunkCountBelow" => {
            recorded(store.document_chunk_count_below(&first(), &second(), arguments.get(2))?)
        }
        "documentChunkTotals" => recorded(store.document_chunk_totals(&arguments.corpora(0))?),
        "documentMetadata" => {
            let after = arguments.get::<Option<String>>(0).unwrap_or_default();
            let limit = arguments.get::<Option<i64>>(1);
            recorded(
                store.document_metadata(
                    &after,
                    limit.and_then(|limit| usize::try_from(limit).ok()),
                )?,
            )
        }
        "deletedSessionDocuments" => recorded(store.deleted_session_documents(arguments.get(0))?),
        "deletedSessionChunkDocuments" => {
            recorded(store.deleted_session_chunk_documents(arguments.get(0))?)
        }
        "orphanedCommandTerminalDocuments" => {
            recorded(store.orphaned_command_terminal_documents(arguments.get(0))?)
        }
        "knownConversationDocIds" => recorded(store.known_conversation_doc_ids()?),
        "getMeta" => recorded(store.meta(&first())?),
        "commitsForTask" => recorded(store.commits_for_task(&first())?),
        "commitsByShaPrefix" => recorded(store.commits_by_sha_prefix(&first(), arguments.get(1))?),
        "commitsOfDeletedTasks" => recorded(store.commits_of_deleted_tasks()?),
        "maxChunkId" => recorded(store.max_chunk_id(corpus())?),
        "corpusTotals" => recorded(store.corpus_totals()?),
        "corpusFingerprint" => recorded(store.corpus_fingerprint()?),
        "coverageFingerprint" => recorded(store.coverage_fingerprint()?),
        "corpusProgress" => recorded(store.corpus_progress(corpus(), &second())?),
        "corpusTextBytes" => recorded(store.corpus_text_bytes(&arguments.corpora(0))?),
        "projectIndexSummary" => recorded(store.project_index_summary()?),
        "conversationOwners" => recorded(store.conversation_owners()?),
        "boardTaskTitles" => recorded(store.board_task_titles()?),
        "boardTaskFacts" => recorded(store.board_task_facts(&arguments.1)?),
        "summaryCounts" => recorded(store.summary_counts()?),
        "docSumPrefix" => recorded(store.doc_sum_prefix(corpus(), &second())?),
        "docSumsPage" => recorded(store.doc_sums_page(corpus(), &second(), arguments.get(2))?),
        _ => panic!("no step {name}"),
    }
}

fn short_step(
    connection: &Connection,
    store: &RetrievalStore<'_>,
    name: &str,
    arguments: &Arguments,
) -> Result<Value, IndexError> {
    other_step(connection, store, name, arguments)
        .or_else(|| write_step(store, name, arguments))
        .or_else(|| search_step(store, name, arguments))
        .unwrap_or_else(|| read_step(store, name, arguments))
}

/// The answers of all steps. One store does them until a step opens another, as in the original.
async fn run(database: &Shared, steps: Vec<(String, Arguments)>) -> Vec<Value> {
    let is_long = |name: &str| LONG_STEPS.contains(&name);
    let mut answers = Vec::new();
    let mut steps = steps.into_iter().peekable();
    while steps.peek().is_some() {
        if let Some((name, arguments)) = steps.next_if(|(name, _)| is_long(name)) {
            answers.push(long_step(database, &name, &arguments).await);
        }
        database.on(|connection| {
            let mut store = RetrievalStore::new(connection);
            while let Some((name, arguments)) = steps.next_if(|(name, _)| !is_long(name)) {
                answers.push(short_step(connection, &store, &name, &arguments));
                if name == "open" || name == "vectors" {
                    store = RetrievalStore::new(connection);
                }
            }
        });
    }
    let plain = |answer: Result<Value, IndexError>| {
        answer.unwrap_or_else(|error| json!({ "error": error.to_string() }))
    };
    answers.into_iter().map(plain).collect()
}

/// Puts the recorded score in the place of one that is off by no more than one part in 10^12. The arithmetic of a Mac
/// ends on another last digit than that of Windows, where the original was recorded. All else stays as it is.
fn forgive_last_digits(recorded: &Value, actual: &mut Value) {
    match (recorded, actual) {
        (Value::Array(recorded), Value::Array(actual)) => {
            for (recorded, actual) in recorded.iter().zip(actual) {
                forgive_last_digits(recorded, actual);
            }
        }
        (Value::Object(recorded), Value::Object(actual)) => {
            for (key, actual) in actual {
                let Some(recorded) = recorded.get(key) else {
                    continue;
                };
                match (recorded.as_f64(), actual.as_f64()) {
                    (Some(wanted), Some(found)) if key == "bm25" => {
                        if (wanted - found).abs() <= wanted.abs() * 1e-12 {
                            *actual = recorded.clone();
                        }
                    }
                    _ => forgive_last_digits(recorded, actual),
                }
            }
        }
        _ => {}
    }
}

#[test]
fn forgives_the_last_digits_of_a_score_and_of_nothing_else() {
    let recorded = json!([[{ "chunkId": 1, "bm25": -9.447852760736198e-7, "tsStart": 1.5 }]]);
    let after = |mut actual: Value| {
        forgive_last_digits(&recorded, &mut actual);
        actual
    };
    let near = json!([[{ "chunkId": 1, "bm25": -9.447852760736195e-7, "tsStart": 1.5 }]]);
    assert_eq!(after(near), recorded);
    for other in [
        json!([[{ "chunkId": 1, "bm25": -9.4478527608e-7, "tsStart": 1.5 }]]),
        json!([[{ "chunkId": 1, "bm25": -9.447852760736198e-7, "tsStart": 1.500_000_000_000_000_2 }]]),
        json!([[{ "chunkId": 2, "bm25": -9.447852760736198e-7, "tsStart": 1.5 }]]),
    ] {
        assert_eq!(after(other.clone()), other);
        assert_ne!(other, recorded);
    }
}

#[tokio::test]
async fn does_what_the_original_does() {
    for (recording, zone) in [("store", "UTC"), ("store-new-york", "America/New_York")] {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), recording) {
            let zone = TimeZone::get(zone).unwrap();
            let steps = case
                .argument::<Vec<Vec<Value>>>(0)
                .into_iter()
                .map(|mut step| {
                    let name = step.remove(0).as_str().unwrap().to_owned();
                    (name, Arguments(step, zone.clone()))
                });
            let mut answers = Value::Array(run(&Shared::project(), steps.collect()).await);
            if cfg!(target_os = "macos")
                && let Some(recorded) = case.returned()
            {
                forgive_last_digits(&recorded, &mut answers);
            }
            case.assert_returns(&answers);
        }
    }
}

/// A removal that could not run must not pass as done, because the text would stay searchable.
#[test]
fn says_that_a_document_could_not_be_removed() {
    for table in ["memory_index_state", "memory_chunks"] {
        let database = Shared::project();
        database.on(|connection| {
            let store = RetrievalStore::new(connection);
            assert!(store.delete_document("conversation", "a").is_ok());
            connection
                .execute_batch(&format!("DROP TABLE {table}"))
                .unwrap();
            assert!(
                store.delete_document("conversation", "a").is_err(),
                "{table}"
            );
        });
    }
}

/// The pieces go first, and the row that says the document is indexed goes last, in a write of its own. So when
/// the pieces cannot go, that row stays too.
#[test]
fn keeps_the_index_state_of_a_document_whose_pieces_could_not_be_removed() {
    let database = Shared::project();
    database.on(|connection| {
        let store = RetrievalStore::new(connection);
        let document: CorpusDocumentRef =
            serde_json::from_value(json!({ "corpus": "conversation", "docId": "a" })).unwrap();
        let chunk: ChunkInput = serde_json::from_value(json!({
            "seq": 0, "text": "words", "contentHash": "h", "tokenEstimate": 1, "role": "user",
        }))
        .unwrap();
        store
            .upsert_document(&document, &[chunk], 0, &RecordedStamps)
            .unwrap();
        let state: IndexStateRow = serde_json::from_value(json!({
            "corpus": "conversation", "docId": "a", "entryCount": 1, "chunkCount": 1,
            "status": "ok", "indexedAt": "2026-11-17T12:00:00.000Z",
        }))
        .unwrap();
        store.set_index_state(&state).unwrap();
        connection
            .execute_batch(
                "CREATE TRIGGER keep BEFORE DELETE ON memory_chunks
                 BEGIN SELECT RAISE(ABORT, 'kept'); END",
            )
            .unwrap();
        assert!(store.delete_document("conversation", "a").is_err());
        let pieces: i64 = connection
            .query_row("SELECT count(*) FROM memory_chunks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(pieces, 1);
        assert!(store.index_state("conversation", "a").unwrap().is_some());
    });
}
