//! What an agent that asks for a conversation is told when there is none, or the database turns the read down.

use serde_json::{Value, json};

use super::world::{answers, answers_in};

fn task_and_its_transcript() -> [(&'static str, Value); 2] {
    [
        ("create_task", json!({ "title": "New" })),
        ("get_transcript", json!({ "taskId": "#1" })),
    ]
}

#[test]
fn a_task_that_no_agent_worked_on_has_no_session() {
    let answered = answers(&task_and_its_transcript());
    assert_eq!(answered[1]["message"], "No session found for this task.");
}

#[test]
fn a_read_that_the_database_turns_down_says_why() {
    let state = json!({ "rows": { "a": ["DROP TABLE design_agent_usage"] } });
    let answered = answers_in(
        state.as_object().unwrap().clone(),
        &task_and_its_transcript(),
    );
    let said = answered[1]["error"].as_str().unwrap();
    assert!(said.starts_with("Failed to get transcript: "), "{said}");
    assert!(said.contains("design_agent_usage"), "{said}");
}
