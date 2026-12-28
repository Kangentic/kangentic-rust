//! The Knowledge Graph.

use std::rc::Rc;

use kangentic_shared_types::{
    KnowledgeGraphAnswerContext, KnowledgeGraphAnswerPrewarm, KnowledgeGraphAnswerResult,
    KnowledgeGraphBuildProgress, KnowledgeGraphProjectSummary, KnowledgeGraphSnapshotWire,
};
use kangentic_ui_stores::knowledge_graph::{AskOptions, KnowledgeGraphState, KnowledgeGraphWindow};
use kangentic_ui_stores::window::Answer;
use serde_json::{Value, json};

use crate::fake_window::FakeWindow;
use crate::play::{Arguments, Gave, later, nothing, now, read, rows_since};
use crate::recorded;
use crate::stage::Stage;

recorded! {
    knowledge_graph "knowledge-graph",
}

/// A recording runs all work between two steps, so it never asks while an answer is here and not yet taken.
#[test]
fn a_read_asked_for_when_the_answer_has_just_come() {
    let window = Rc::new(FakeWindow::new(Value::Null));
    let graph = Stage::new(&window, &json!({})).knowledge_graph;
    let reads = || window.log.borrow().len();

    drop(graph.load_snapshot(Some("alpha")));
    window.settle_call("knowledgeGraph.graphSnapshot", 0, Ok(Value::Null));
    drop(graph.load_snapshot(Some("beta")));
    assert_eq!(reads(), 2);
    assert_eq!(
        window.log.borrow()[1],
        json!(["call", "knowledgeGraph.graphSnapshot", "beta", null])
    );

    window.settle_call("knowledgeGraph.graphSnapshot", 0, Ok(Value::Null));
    window.run();
    assert_eq!(reads(), 2);
    drop(graph.load_snapshot(Some("gamma")));
    assert_eq!(reads(), 3);
}

fn options_of(given: &Value) -> AskOptions {
    AskOptions {
        granularity: read(given["granularity"].clone()),
        scope_doc_keys: read(given["scopeDocKeys"].clone()),
    }
}

pub fn act(stage: &Stage, name: &str, given: &Arguments) -> Option<Gave> {
    let graph = &stage.knowledge_graph;
    if name == "config.onChanged" {
        return Some(nothing(graph.apply_config_changed()));
    }
    Some(match name.strip_prefix("knowledgeGraph.")? {
        "open" => nothing(graph.open(given.maybe_text(0))),
        "close" => nothing(graph.close()),
        "toggle" => nothing(graph.toggle(given.maybe_text(0))),
        "attach" => nothing(graph.attach()),
        "detach" => nothing(graph.detach()),
        "setDraftQuestion" => nothing(graph.set(|state| state.draft_question = given.at(0))),
        "setFollowUpDraft" => nothing(graph.set(|state| state.follow_up_draft = given.at(0))),
        "askInGraph" => nothing(graph.ask_in_graph(given.text(0), given.maybe_text(1))),
        "takeQueuedQuestion" => now(graph.take_queued_question()),
        "askQuestion" => later(graph.ask_question(given.text(0), options_of(&given.at(1)))),
        "retryTurn" => later(graph.retry_turn(given.text(0), options_of(&given.at(1)))),
        "focusTurn" => nothing(graph.set(|state| state.focused_turn_id = given.at(0))),
        "endChat" => nothing(graph.end_chat()),
        "loadSnapshot" => later(graph.load_snapshot(given.maybe_text(0))),
        "loadProjects" => later(graph.load_projects()),
        "setScope" => nothing(graph.set_scope(given.at::<Option<Vec<String>>>(0).as_deref())),
        "loadScopeSnapshot" => later(graph.load_scope_snapshot(given.text(0))),
        "onAnswerStream" => nothing(graph.apply_answer_stream(given.at(0))),
        "onGraphBuildProgress" => nothing(graph.apply_build_progress(given.text(0), given.at(1))),
        "onGraphChanged" => nothing(graph.apply_graph_changed(given.text(0))),
        _ => return None,
    })
}

pub fn graph_rows(
    now: &KnowledgeGraphState,
    before: &KnowledgeGraphState,
    field: &str,
) -> Option<Value> {
    (field == "thread").then(|| rows_since(&now.thread, &before.thread, |turn| &turn.id))
}

impl KnowledgeGraphWindow for FakeWindow {
    fn graph_snapshot(
        &self,
        project_id: Option<&str>,
        known_key: Option<&str>,
    ) -> Answer<Option<KnowledgeGraphSnapshotWire>> {
        let arguments = vec![json!(project_id), json!(known_key)];
        self.call_with_null("knowledgeGraph.graphSnapshot", arguments)
    }

    fn refresh_graph(&self, project_id: &str) -> Answer<Option<KnowledgeGraphBuildProgress>> {
        self.call("knowledgeGraph.refreshGraph", vec![json!(project_id)])
    }

    fn graph_projects(&self) -> Answer<Vec<KnowledgeGraphProjectSummary>> {
        self.call("knowledgeGraph.graphProjects", Vec::new())
    }

    fn answer_from_graph(
        &self,
        question: &str,
        project_id: Option<&str>,
        granularity: Option<&str>,
        request_id: &str,
        context: &KnowledgeGraphAnswerContext,
    ) -> Answer<KnowledgeGraphAnswerResult> {
        let arguments = vec![
            json!(question),
            json!(project_id),
            json!(granularity),
            json!(request_id),
            json!(context),
        ];
        self.call("knowledgeGraph.answerFromGraph", arguments)
    }

    fn prewarm_answer(&self, chat: &KnowledgeGraphAnswerPrewarm) {
        drop(self.call::<()>("knowledgeGraph.prewarm", vec![json!(chat)]));
    }

    fn end_answer_chat(&self, chat_id: &str) {
        drop(self.call::<()>("knowledgeGraph.endChat", vec![json!(chat_id)]));
    }
}
