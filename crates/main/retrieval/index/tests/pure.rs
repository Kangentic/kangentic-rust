//! What turns a question into a search, against recordings of the original.
#![expect(
    clippy::unwrap_used,
    reason = "a helper of a test fails it by panicking"
)]

mod common;

use std::sync::Mutex;

use common::Model;
use kangentic_port_fixtures::{Case, load};
use kangentic_retrieval_index::corpora::{
    INDEX_CORPORA, index_corpus, is_embedded_corpus, vec_table_name,
};
use kangentic_retrieval_index::fusion::reciprocal_rank_fusion;
use kangentic_retrieval_index::query_text::{
    content_words, defuse_prompt_tags, escape_fts_match_query, estimate_tokens, passage_key,
    prompt_tag_pattern, related_query_texts,
};
use kangentic_retrieval_index::query_vectors::{PrecomputedEmbedder, embed_query_texts};
use kangentic_retrieval_index::remote_targets::{
    RemoteExecutionAgents, RemoteTargets, adopt_remote_targets, collect_remote_targets,
};
use kangentic_retrieval_index::types::{EmbedOptions, Embedder};
use kangentic_shared_types::ResolvedExecutionTarget;
use serde_json::json;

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

#[tokio::test]
async fn sends_the_vectors_the_original_sends() {
    for case in cases("query-vectors") {
        let texts: Vec<String> = case.argument(0);
        let model = Model::new("model@2", 2, 0.25, case.argument(1));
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
        case.assert_returns(&json!({ "asked": model.asked(), "made": made, "answers": answers }));
    }
    assert!(
        embed_query_texts(None, &["one".to_owned()], None)
            .await
            .is_none()
    );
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
        known
            .and_then(|(_, targets)| targets.clone())
            .unwrap_or_default()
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
