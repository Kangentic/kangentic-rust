//! What the app sends the search worker, and what it makes of the answer: the cases of
//! `tests/unit/retrieval-queries.test.ts` and `retrieval-queries-command-terminal.test.ts`.
#![expect(
    clippy::unwrap_used,
    reason = "a helper of a test fails it by panicking"
)]

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::Model;
use kangentic_config::outside::Later;
use kangentic_retrieval_index::calls::{CallError, CallTimeout, RetrievalCalls, WorkerFailure};
use kangentic_retrieval_index::memory_search::ProjectRef;
use kangentic_retrieval_index::retrieval_queries::{
    ConversationSearchRequest, RankRelatedWorkRequest, RetrievalQueries,
};
use kangentic_retrieval_index::types::Embedder;
use serde_json::{Value, json};

type Answer = Result<Value, CallError>;

/// Answers every call the same, and notes it.
struct Worker {
    answer: Answer,
    calls: Mutex<Vec<(&'static str, Value)>>,
}

impl RetrievalCalls for Worker {
    fn send(&self, method: &'static str, params: Value, timeout: CallTimeout) -> Later<Answer> {
        assert_eq!(timeout, CallTimeout::Interactive);
        self.calls.lock().unwrap().push((method, params));
        Box::pin(std::future::ready(self.answer.clone()))
    }

    fn notify_running(&self, _method: &'static str, _params: Value) {}

    fn unavailable_reason(&self) -> Option<String> {
        None
    }
}

struct Asked {
    worker: Arc<Worker>,
    queries: RetrievalQueries,
    uses: Arc<AtomicUsize>,
}

impl Asked {
    fn new(answer: Answer) -> Self {
        let worker = Arc::new(Worker {
            answer,
            calls: Mutex::default(),
        });
        let uses = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&uses);
        let calls: Arc<dyn RetrievalCalls> = Arc::clone(&worker) as _;
        let queries = RetrievalQueries::new(
            calls,
            Arc::new(move || {
                counted.fetch_add(1, Ordering::Relaxed);
            }),
        );
        Self {
            worker,
            queries,
            uses,
        }
    }

    fn calls(&self) -> Vec<(&'static str, Value)> {
        self.worker.calls.lock().unwrap().clone()
    }

    fn uses(&self) -> usize {
        self.uses.load(Ordering::Relaxed)
    }
}

fn restarting() -> CallError {
    CallError::Unavailable("restarting".to_owned())
}

fn failed(message: &str) -> CallError {
    CallError::Failed(WorkerFailure {
        message: message.to_owned(),
        name: None,
        code: None,
    })
}

fn projects() -> Vec<ProjectRef> {
    vec![ProjectRef {
        id: "project-1".to_owned(),
        name: "Kangentic".to_owned(),
    }]
}

/// A model with an answer for this many texts, or for none.
fn model(texts: usize) -> Model {
    let answer = if texts == 0 {
        Value::Null
    } else {
        json!(vec![[1.0, 0.0]; texts])
    };
    Model::new("fake@2", 2, 0.5, answer)
}

fn search<'a>(
    query: &'a str,
    projects: &'a [ProjectRef],
    embedder: Option<&'a dyn Embedder>,
) -> ConversationSearchRequest<'a> {
    ConversationSearchRequest {
        query,
        projects,
        embedder,
        limit: None,
        task_id: None,
        embed_wait_ms: None,
    }
}

#[tokio::test]
async fn a_search_sends_the_vector_of_its_trimmed_query() {
    let asked = Asked::new(Ok(json!([])));
    let (projects, embedder) = (projects(), model(1));
    let request = ConversationSearchRequest {
        limit: Some(5),
        ..search("  pty resize  ", &projects, Some(&embedder))
    };
    asked.queries.search_conversations(&request).await;
    let vectors = json!({ "modelTag": "fake@2", "dimensions": 2, "noiseFloor": 0.5, "vectors": [["pty resize", [1.0, 0.0]]] });
    let params =
        json!({ "query": "pty resize", "projects": projects, "k": 5, "queryVectors": vectors });
    assert_eq!(asked.calls(), [("search.conversations", params)]);
    assert_eq!(asked.uses(), 1);
}

#[tokio::test]
async fn a_search_by_words_alone_counts_as_no_use_of_the_model() {
    let asked = Asked::new(Ok(json!([])));
    let (projects, too_slow) = (projects(), model(0));
    asked
        .queries
        .search_conversations(&search("pty", &projects, None))
        .await;
    asked
        .queries
        .search_conversations(&search("pty", &projects, Some(&too_slow)))
        .await;
    let calls = asked.calls();
    assert_eq!(calls[0].1["queryVectors"], Value::Null);
    assert_eq!(calls[1].1["queryVectors"]["vectors"], json!([]));
    assert_eq!(asked.uses(), 0);
    // Nothing to look for, or nowhere to look, asks nobody.
    asked
        .queries
        .search_conversations(&search("  ", &projects, None))
        .await;
    asked
        .queries
        .search_conversations(&search("pty", &[], None))
        .await;
    asked.queries.search_commits(&[], "pty", None).await;
    assert_eq!(asked.calls().len(), 2);
}

#[tokio::test]
async fn a_search_that_fails_finds_nothing_and_says_when_the_worker_is_down() {
    let projects = projects();
    for (error, unavailable) in [
        (restarting(), true),
        (failed("no such table: memory_chunks"), false),
    ] {
        let asked = Asked::new(Err(error));
        let found = asked
            .queries
            .search_conversations(&search("pty", &projects, None))
            .await;
        assert_eq!((found.hits.len(), found.unavailable), (0, unavailable));
        let found = asked
            .queries
            .search_commits(&projects, "resize", None)
            .await;
        assert_eq!((found.hits.len(), found.unavailable), (0, unavailable));
        let params = json!({ "projects": projects, "query": "resize" });
        assert_eq!(asked.calls()[1], ("search.commits", params));
        let found = asked
            .queries
            .search_command_terminal_conversations("project-1", "pty")
            .await;
        assert!(found.is_empty());
    }
}

#[tokio::test]
async fn a_command_terminal_search_returns_the_hits_of_the_worker() {
    let hit =
        json!({ "agentSessionId": "c1", "snippet": "the pty", "matchStart": 4, "matchEnd": 7 });
    let asked = Asked::new(Ok(json!([hit])));
    let found = asked
        .queries
        .search_command_terminal_conversations("project-1", "pty")
        .await;
    assert_eq!(json!(found), json!([hit]));
    let params = json!({ "projectId": "project-1", "query": "pty" });
    assert_eq!(
        asked.calls(),
        [("search.commandTerminalConversations", params)]
    );
}

fn ranking<'a>(
    texts: &'a [String],
    embedder: Option<&'a dyn Embedder>,
) -> RankRelatedWorkRequest<'a> {
    RankRelatedWorkRequest {
        project_id: "project-1",
        question: "Fix the sphere framing",
        keyword_text: None,
        exclude_task_id: None,
        embedder,
        vector_texts: texts,
        embed_wait_ms: None,
        rows: None,
        with_extras: false,
    }
}

#[tokio::test]
async fn a_ranking_sends_its_vectors_in_the_order_given() {
    let related = json!({ "ranked": [], "handed": [], "passages": {}, "code": [], "semantic": true, "elapsedMs": 1 });
    let answer = json!({ "related": related, "sessionIdByDocKey": {}, "factsByTaskId": {}, "summaryByTaskId": {} });
    let asked = Asked::new(Ok(answer));
    let texts = [
        "How many adapters did we add?".to_owned(),
        "adapters add".to_owned(),
    ];
    let embedder = model(2);
    let request = RankRelatedWorkRequest {
        keyword_text: Some("Fix the sphere framing"),
        exclude_task_id: Some("task-1"),
        ..ranking(&texts, Some(&embedder))
    };
    let ranked = asked
        .queries
        .rank_related_work(&request)
        .await
        .unwrap()
        .unwrap();
    assert!(ranked.related.semantic);
    let (method, params) = asked.calls().remove(0);
    assert_eq!(method, "related.rank");
    assert_eq!(params["excludeTaskId"], "task-1");
    assert_eq!(params["keywordText"], "Fix the sphere framing");
    assert_eq!(params["withExtras"], false);
    let vectors = params["queryVectors"]["vectors"].as_array().unwrap();
    let sent: Vec<&Value> = vectors.iter().map(|vector| &vector[0]).collect();
    assert_eq!(sent, [&json!(texts[0]), &json!(texts[1])]);
}

#[tokio::test]
async fn a_ranking_is_none_only_while_the_worker_is_down() {
    let asked = Asked::new(Err(restarting()));
    assert_eq!(
        asked.queries.rank_related_work(&ranking(&[], None)).await,
        Ok(None)
    );
    let error = failed("no such table: memory_chunks");
    let asked = Asked::new(Err(error.clone()));
    assert_eq!(
        asked.queries.rank_related_work(&ranking(&[], None)).await,
        Err(error)
    );
}
