//! The chat and the text of its answers.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::KnowledgeGraphRelatedTask;
use kangentic_ui_knowledge_graph::knowledge_graph_chat::knowledge_graph_chat_text::{
    KnowledgeGraphChatText, TasksByTicket, break_paths_at_slashes, keep_marks_with_punctuation,
    linkify_tickets, strip_protocol_line, ticket_ref,
};
use kangentic_ui_knowledge_graph::knowledge_graph_chat::{CanOpenTask, KnowledgeGraphChat};
use kangentic_ui_utils_text::markdown_document_pipeline::Node;
use serde_json::Value;

use crate::load;
use crate::markup::{assert_drawn, assert_drawn_after};
use crate::quiet_app::turn;

#[test]
fn an_answer_without_its_protocol_line() {
    for case in load("strip-protocol-line") {
        case.assert_returns(&strip_protocol_line(&case.argument::<String>(0)));
    }
}

#[test]
fn what_an_answer_writes_for_a_task() {
    for case in load("ticket-ref") {
        case.assert_returns(&ticket_ref(&case.argument::<KnowledgeGraphRelatedTask>(0)));
    }
}

#[test]
fn links_for_tickets() {
    for case in load("linkify-tickets") {
        let text: String = case.argument(0);
        case.assert_returns(&linkify_tickets(&text, &case.argument(1)));
    }
}

fn assert_changed(recording: &str, change: fn(&mut [Node])) {
    for case in load(recording) {
        let mut nodes: Vec<Node> = case.argument(0);
        change(&mut nodes);
        case.assert_returns(&nodes);
    }
}

#[test]
fn marks_stay_with_their_punctuation() {
    assert_changed("keep-marks-with-punctuation", keep_marks_with_punctuation);
}

#[test]
fn paths_wrap_at_a_folder() {
    assert_changed("break-paths-at-slashes", break_paths_at_slashes);
}

#[test]
fn answers() {
    for case in load("chat-text") {
        let text: String = case.argument(0);
        let tasks = case.argument::<Vec<(String, KnowledgeGraphRelatedTask)>>(1);
        let tasks: TasksByTicket = Rc::new(tasks.into_iter().collect::<BTreeMap<_, _>>());
        let (closed, home_project_id): (Vec<String>, Option<String>) =
            (case.argument(2), case.argument(3));
        assert_drawn(&case, move || {
            let closed = closed.clone();
            rsx! {
                KnowledgeGraphChatText {
                    text: text.clone(),
                    tasks_by_ticket: tasks.clone(),
                    onopentask: |_| {},
                    can_open_task: move |task: KnowledgeGraphRelatedTask| !closed.contains(&task.key),
                    home_project_id: home_project_id.clone(),
                }
            }
        });
    }
}

#[test]
fn chats() {
    for case in load("chat") {
        let thread: Vec<Value> = case.argument(0);
        let thread: Vec<_> = thread.iter().map(|given| turn(given).unwrap()).collect();
        let (agent_name, closed): (Option<String>, Vec<String>) =
            (case.argument(1), case.argument(2));
        let (home_project_id, draft): (Option<String>, String) =
            (case.argument(3), case.argument(4));
        // Until the map is there nothing opens. The same turns then show what does.
        let can_open = Rc::new(RefCell::new(CanOpenTask::from(
            |_: &KnowledgeGraphRelatedTask| false,
        )));
        let shown = Rc::clone(&can_open);
        let map_arrives = move || {
            let opens = move |task: &KnowledgeGraphRelatedTask| !closed.contains(&task.key);
            can_open.replace(CanOpenTask::from(opens));
        };
        assert_drawn_after(&case, map_arrives, move || {
            rsx! {
                KnowledgeGraphChat {
                    thread: thread.clone(),
                    agent_name: agent_name.clone(),
                    onask: |_| true,
                    onretry: |_| {},
                    onend: |()| {},
                    onopentask: |_| {},
                    can_open_task: shown.borrow().clone(),
                    onfocusturn: |_| {},
                    home_project_id: home_project_id.clone(),
                    draft: draft.clone(),
                    ondraftchange: |_| {},
                }
            }
        });
    }
}
