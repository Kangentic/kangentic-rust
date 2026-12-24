//! What turns a question into a search, against recordings of the original.
#![expect(clippy::unwrap_used, reason = "a helper of a test fails it by panicking")]

use std::sync::{Arc, Mutex};

use kangentic_app_config::outside::Later;
use kangentic_port_fixtures::{Case, load};
use kangentic_search_index::corpora::{INDEX_CORPORA, index_corpus, is_embedded_corpus, vec_table_name};
use kangentic_search_index::fusion::reciprocal_rank_fusion;
use kangentic_search_index::query_text::{
    content_words, defuse_prompt_tags, escape_fts_match_query, estimate_tokens, passage_key,
    prompt_tag_pattern, related_query_texts,
};
use kangentic_search_index::query_vectors::{PrecomputedEmbedder, embed_query_texts};
use kangentic_search_index::remote_targets::{
    RemoteExecutionAgents, RemoteTargets, adopt_remote_targets, collect_remote_targets,
};
use kangentic_search_index::types::{EmbedError, EmbedOptions, Embedded, Embedder};
use kangentic_shared_types::ResolvedExecutionTarget;
use serde_json::{Value, json};

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

#[test]
fn reads_a_question_as_the_original() {
    for case in cases("fts-query") {
        case.assert_returns(&escape_fts_match_query(&case.argument::<String>(0)));
    }
    for case in cases("content-words") {
        case.assert_returns(&content_words(&case.argument::<String>(0)));
    }
    for case in cases("related-query-texts") {
        let anchors: Vec<String> = case.argument(1);
        case.assert_returns(&related_query_texts(&case.argument::<String>(0), &anchors));
    }
    for case in cases("token-estimate") {
        case.assert_returns(&estimate_tokens(&case.argument::<String>(0)));
    }
    for case in cases("passage-key") {
        case.assert_returns(&passage_key(&case.argument::<String>(0), case.argument(1)));
    }
}

#[test]
fn defuses_the_tags_the_original_does() {
    for case in cases("prompt-tags") {
        let tags: Vec<String> = case.argument(1);
        let tags: Vec<&str> = tags.iter().map(String::as_str).collect();
        case.assert_returns(&defuse_prompt_tags(
            &case.argument::<String>(0),
            &prompt_tag_pattern(&tags),
        ));
    }
}

#[test]
fn knows_the_corpora_of_the_original() {
    for case in cases("corpora") {
        let name: String = case.argument(0);
        match index_corpus(&name) {
            Some(corpus) => {
                let place = INDEX_CORPORA.iter().position(|known| *known == corpus);
                case.assert_returns(&json!([
                    true,
                    is_embedded_corpus(corpus),
                    place,
                    vec_table_name(corpus)
                ]));
            }
            None => case.assert_returns(&json!([false, false, -1, format!("memory_vec_{name}")])),
        }
    }
}

#[test]
fn merges_two_lists_as_the_original() {
    for case in cases("fusion") {
        let (lexical, semantic): (Vec<_>, Vec<_>) = (case.argument(0), case.argument(1));
        case.assert_returns(&reciprocal_rank_fusion(&lexical, &semantic));
    }
}

/// A model that answers the same whatever it is asked, and notes what that was.
struct Model {
    answer: Embedded,
    asked: Arc<Mutex<Vec<Value>>>,
}

impl Embedder for Model {
    fn embed(&self, texts: Vec<String>, options: EmbedOptions) -> Later<Embedded> {
        let mut noted = json!([texts, { "isQuery": options.is_query }]);
        if let Some(timeout_ms) = options.timeout_ms {
            noted[1] = json!({ "timeoutMs": timeout_ms, "isQuery": options.is_query });
        }
        self.asked.lock().unwrap().push(noted);
        Box::pin(std::future::ready(self.answer.clone()))
    }

    fn dimensions(&self) -> usize {
        2
    }

    fn model_tag(&self) -> &'static str {
        "model@2"
    }

    fn noise_floor(&self) -> f64 {
        0.25
    }
}

/// `f32` has fewer digits than the numbers a recording was made from, so both go through it.
fn as_f32(vectors: Vec<Vec<f64>>) -> Vec<Vec<f32>> {
    #[expect(clippy::cast_possible_truncation, reason = "what Float32Array does")]
    let narrow = |vector: Vec<f64>| vector.into_iter().map(|value| value as f32).collect();
    vectors.into_iter().map(narrow).collect()
}

#[tokio::test]
async fn sends_the_vectors_the_original_sends() {
    for case in cases("query-vectors") {
        let texts: Vec<String> = case.argument(0);
        let answer: Value = case.argument(1);
        let model = Model {
            answer: match answer {
                Value::Null => Ok(None),
                Value::String(_) => Err(EmbedError("timed out".to_owned())),
                vectors => Ok(Some(as_f32(serde_json::from_value(vectors).unwrap()))),
            },
            asked: Arc::default(),
        };
        let made = embed_query_texts(Some(&model), &texts, case.argument(2))
            .await
            .unwrap();
        let sent = PrecomputedEmbedder::from(made.clone());
        assert_eq!((sent.dimensions(), sent.model_tag()), (2, "model@2"));
        assert!((sent.noise_floor() - 0.25).abs() < f64::EPSILON);
        let mut answers = Vec::new();
        let known: Vec<String> = texts.into_iter().filter(|text| !text.is_empty()).collect();
        for (texts, is_query) in [
            (known, true),
            (vec!["unknown".to_owned()], true),
            (vec!["one".to_owned()], false),
            (Vec::new(), true),
        ] {
            let options = EmbedOptions {
                timeout_ms: None,
                is_query,
            };
            answers.push(match sent.embed(texts, options).await {
                Ok(vectors) => json!(vectors),
                Err(error) => json!(error.to_string()),
            });
        }
        let asked = model.asked.lock().unwrap().clone();
        case.assert_returns(&json!({ "asked": asked, "made": made, "answers": answers }));
    }
    assert!(embed_query_texts(None, &["one".to_owned()], None).await.is_none());
}

type Targets = Vec<(String, ResolvedExecutionTarget)>;

/// Each agent, and what it knows. None for one that never runs on a server.
struct Agents {
    known: Vec<(String, Option<Targets>)>,
    got: Mutex<Vec<(String, Targets)>>,
}

impl RemoteExecutionAgents for Agents {
    fn names(&self) -> Vec<String> {
        self.known.iter().map(|(name, _)| name.clone()).collect()
    }

    fn known_targets(&self, agent: &str) -> Targets {
        let known = self.known.iter().find(|(name, _)| name == agent);
        known.and_then(|(_, targets)| targets.clone()).unwrap_or_default()
    }

    fn adopt_targets(&self, agent: &str, targets: Targets) {
        let known = self.known.iter().find(|(name, _)| name == agent);
        if known.is_some_and(|(_, targets)| targets.is_some()) {
            self.got.lock().unwrap().push((agent.to_owned(), targets));
        }
    }
}

#[test]
fn hands_over_the_servers_the_original_does() {
    for case in cases("remote-targets") {
        let agents = Agents {
            known: case.argument(0),
            got: Mutex::default(),
        };
        let collected = collect_remote_targets(&agents);
        adopt_remote_targets(&agents, case.argument::<RemoteTargets>(1));
        case.assert_returns(&json!({ "collected": collected, "got": *agents.got.lock().unwrap() }));
    }
}
