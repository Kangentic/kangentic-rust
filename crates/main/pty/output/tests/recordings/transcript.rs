//! What is stored of each session's output, and where a cut text may start.

use std::collections::HashMap;

use kangentic_pty_output::buffer::scrollback::find_safe_start;
use kangentic_pty_output::buffer::transcript::{
    TranscriptStore, TranscriptWriter, filter_alt_screen_content,
};
use serde_json::{Value, json};

use crate::{each_case, short};

#[derive(Debug, thiserror::Error)]
enum StoreError {
    #[error("it does not open")]
    Closed,
    #[error("it is full")]
    Full,
}

#[derive(Default)]
struct Stores {
    projects: HashMap<String, String>,
    states: HashMap<String, String>,
    log: std::cell::RefCell<Vec<Value>>,
}

impl Stores {
    fn note(&self, entry: Value) {
        self.log.borrow_mut().push(entry);
    }

    fn state(&self, project_id: &str) -> &str {
        self.states.get(project_id).map_or("works", String::as_str)
    }
}

impl TranscriptStore for Stores {
    type Error = StoreError;

    fn project_of(&self, session_id: &str) -> Option<String> {
        self.note(json!(["project-of", session_id]));
        self.projects.get(session_id).cloned()
    }

    fn open(&mut self, project_id: &str) -> Result<bool, StoreError> {
        match self.state(project_id) {
            "closed" => Err(StoreError::Closed),
            state => Ok(state != "none"),
        }
    }

    fn append(&mut self, project_id: &str, session_id: &str, text: &str) -> Result<(), StoreError> {
        self.note(json!(["append", project_id, session_id, short(text)]));
        if self.state(project_id) == "full" {
            return Err(StoreError::Full);
        }
        Ok(())
    }

    fn flush_failed(&mut self, error: &StoreError) {
        self.note(json!(["failed", error.to_string()]));
    }
}

#[test]
fn stores_what_the_original_stores() {
    each_case("transcript-writer", |case| {
        let mut writer = TranscriptWriter::new(Stores::default());
        let mut now = 0;
        let mut steps = Vec::new();
        for event in case.argument::<Vec<Value>>(0) {
            let text = |index: usize| event[index].as_str().unwrap_or_default().to_owned();
            let session = text(1);
            match event[0].as_str().unwrap_or_default() {
                "project" => match event[2].as_str() {
                    Some(project) => drop(
                        writer
                            .store_mut()
                            .projects
                            .insert(session, project.to_owned()),
                    ),
                    None => drop(writer.store_mut().projects.remove(&session)),
                },
                "store" => drop(writer.store_mut().states.insert(session, text(2))),
                "data" => writer.on_data(&session, &text(2), now),
                "repeat" => {
                    let count = event[3].as_u64().unwrap_or_default() as usize;
                    writer.on_data(&session, &text(2).repeat(count), now);
                }
                "wait" => {
                    now += event[1].as_i64().unwrap_or_default();
                    let is_due = writer.next_flush_at().is_some_and(|at| at <= now);
                    writer.flush_due(now);
                    assert!(is_due || writer.store_mut().log.borrow().is_empty());
                }
                "flush" => writer.flush(&session),
                "remove" => writer.remove(&session),
                _ => writer.flush_all(),
            }
            steps.push(writer.store_mut().log.take());
        }
        case.assert_returns(&steps);
    });
}

#[test]
fn leaves_out_the_alternate_screen() {
    each_case("filter-alt-screen-content", |case| {
        let (content, in_alt_at_end) =
            filter_alt_screen_content(&case.argument::<String>(0), case.argument(1));
        case.assert_returns(&json!({ "content": content, "inAltAtEnd": in_alt_at_end }));
    });
}

#[test]
fn starts_a_cut_text_where_the_original_does() {
    each_case("find-safe-start", |case| {
        let text: String = case.argument(0);
        let rest: Vec<u16> = text[find_safe_start(&text)..].encode_utf16().collect();
        let start = String::from_utf16_lossy(&rest[..rest.len().min(80)]);
        case.assert_returns(&json!([rest.len(), start]));
    });
}
