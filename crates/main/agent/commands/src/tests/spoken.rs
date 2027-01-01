//! What is written in the log when an agent changes the design guide or relays notes, and what an agent is told
//! when something went or is new between two looks.

use std::fmt::Debug;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::DefaultGuard;
use tracing::{Event, Metadata, Subscriber};

use super::world::{answers_in, is_unknown, replay};

/// The messages this thread writes to the log.
#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<String>>>);

impl Lines {
    /// Notes what this thread logs until the answer is dropped.
    fn listen(&self) -> DefaultGuard {
        kangentic_port_fixtures::keep_every_line();
        tracing::subscriber::set_default(self.clone())
    }

    /// The messages that hold this.
    fn holding(&self, part: &str) -> Vec<String> {
        let lines = self.0.lock().unwrap();
        let holding = lines.iter().filter(|line| line.contains(part));
        holding.cloned().collect()
    }
}

struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}

impl Subscriber for Lines {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut message = Message(String::new());
        event.record(&mut message);
        self.0.lock().unwrap().push(message.0);
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

fn said(state: Value, commands: &[(&str, Value)]) -> Vec<Value> {
    answers_in(state.as_object().unwrap().clone(), commands)
}

#[test]
fn the_log_says_which_session_changed_the_design_guide_and_how() {
    let lines = Lines::default();
    let _listening = lines.listen();
    replay("newer/design-guide");

    let logged = lines.holding("[DESIGN-GUIDE]");
    for action in ["add", "replace", "drop"] {
        let line = format!("[DESIGN-GUIDE] {action} by session s1-sessi");
        assert!(logged.contains(&line), "{line}: {logged:?}");
    }
}

#[test]
fn the_log_says_who_relayed_notes_from_outside_the_task() {
    let lines = Lines::default();
    let _listening = lines.listen();
    replay("artifacts-notes");

    let logged = lines.holding("[DESIGN-AGENT] outside notes relay");
    for of in ["#2, session s1-sessi", "#1, session none"] {
        let line = format!("[DESIGN-AGENT] outside notes relay for evaluation (task {of})");
        assert!(logged.contains(&line), "{line}: {logged:?}");
    }
}

#[test]
fn a_prompt_that_went_while_it_was_changed_is_said_to_be_gone() {
    let state = json!({
        "prompts": { "team": [{ "id": "team-1", "name": "Ship", "message": "Go.", "icon": "bug" }], "local": [] },
        "promptsLeave": true,
    });
    let answered = said(
        state,
        &[(
            "update_prompt",
            json!({ "prompt": "team-1", "name": "Shipped" }),
        )],
    );
    let error = answered[0]["error"].as_str().unwrap();
    assert!(
        error.starts_with("That prompt is no longer saved in this project."),
        "{error}"
    );
}

#[test]
fn a_port_is_reserved_for_a_host_project_while_nothing_forwards_ports() {
    let state = json!({
        "remote": { "hostId": "host-1", "path": "/home/dev/a" },
        "host": { "listening": [] },
        "noForwards": true,
    });
    let answered = said(
        state,
        &[
            ("create_task", json!({ "title": "New" })),
            ("reserve_dev_ports", json!({ "taskId": "#1" })),
        ],
    );
    assert_eq!(answered[1]["success"], true, "{}", answered[1]);
}

/// A newer version of the app wrote the row. The list is refused, and the refusal names the type.
#[test]
fn an_automation_of_a_type_this_version_lacks_is_named_when_the_list_fails() {
    let row = "INSERT INTO column_automations (id, swimlane_id, name, trigger, type, position, enabled, \
               config_json, created_at, updated_at) SELECT 'row', id, 'Later', 'enter', 'from_a_newer_app', \
               0, 1, '{}', 't', 't' FROM swimlanes WHERE name = 'Executing'";
    let answered = said(
        json!({ "rows": { "a": [row] } }),
        &[("list_automations", json!({}))],
    );
    let told = answered[0].to_string();
    assert!(told.contains("Later"), "{told}");
    assert!(told.contains("from_a_newer_app"), "{told}");
}

#[test]
fn a_name_that_no_command_has_is_not_answered() {
    assert!(is_unknown("no_such_command"));
}
