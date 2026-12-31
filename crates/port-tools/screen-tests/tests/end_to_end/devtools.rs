//! What the files about the tools for developers share: a program that has them on, and questions to its inspection server. Each answer is
//! kept beside the results of the run, so the two programs can be compared.
use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::expect::poll;
use crate::folders::Project;
use crate::http;
use crate::steps::{from_script, must};

/// Settings that turn the server and its unsafe questions on.
pub fn settings() -> Value {
    json!({
        "developer": { "previewInspectionServer": true, "activityDebugOverlay": true, "previewEvalEnabled": true },
        "git": { "worktreesEnabled": false },
    })
}

/// What the server writes down for those who look for it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Lockfile {
    pub pid: u32,
    pub port: u16,
    pub kangentic_version: String,
}

/// Nothing while there is no server for this project.
pub fn lockfile(project: &Project) -> Option<Lockfile> {
    let text = fs::read_to_string(project.path().join(".kangentic/preview.lock")).ok()?;
    serde_json::from_str(&text).ok()
}

#[derive(Clone, Serialize)]
pub struct Answer {
    pub route: String,
    pub status: u16,
    milliseconds: u64,
    pub body: Value,
}

/// The questions to one server, and what it answered.
pub struct Asked {
    host: String,
    answers: RefCell<Vec<Answer>>,
}

impl Asked {
    pub fn new(server: &Lockfile) -> Self {
        Self {
            host: format!("127.0.0.1:{}", server.port),
            answers: RefCell::default(),
        }
    }

    /// The server of this project, once it is there.
    #[track_caller]
    pub fn of(project: &Project) -> Self {
        poll(|| lockfile(project).is_some())
            .timeout(10_000)
            .to_be(true);
        Self::new(&must(
            "the server",
            lockfile(project).ok_or("it is gone again"),
        ))
    }

    /// `route` can have its own question mark.
    #[track_caller]
    pub fn ask(&self, route: &str) -> Answer {
        self.send(route, None)
    }

    #[track_caller]
    pub fn post(&self, route: &str, body: &Value) -> Answer {
        self.send(route, Some(&body.to_string()))
    }

    #[track_caller]
    fn send(&self, route: &str, body: Option<&str>) -> Answer {
        let begun = Instant::now();
        let reply = must(route, http::ask(&self.host, route, "", body));
        // It can be a page's own text and no JSON.
        let body = serde_json::from_slice(&reply.body)
            .unwrap_or_else(|_| json!(String::from_utf8_lossy(&reply.body)));
        let answer = Answer {
            route: route.to_owned(),
            status: reply.status,
            milliseconds: u64::try_from(begun.elapsed().as_millis()).unwrap_or(u64::MAX),
            body,
        };
        self.answers.borrow_mut().push(answer.clone());
        answer
    }

    /// Keeps something beside the answers.
    pub fn note(&self, route: &str, body: Value) {
        self.answers.borrow_mut().push(Answer {
            route: route.to_owned(),
            status: 200,
            milliseconds: 0,
            body,
        });
    }

    /// The routes with a question that was refused, in the order of their first question.
    pub fn refused(&self) -> Vec<String> {
        let answers = self.answers.borrow();
        let mut routes: Vec<(&str, bool)> = Vec::new();
        for Answer { route, status, .. } in answers.iter() {
            let name = route.split('?').next().unwrap_or(route);
            let is_refused = *status != 200;
            match routes.iter_mut().find(|(known, _)| *known == name) {
                // One that failed is not hidden by a later one that did not.
                Some((_, before)) => *before |= is_refused,
                None => routes.push((name, is_refused)),
            }
        }
        let refused = routes.into_iter().filter(|(_, is_refused)| *is_refused);
        refused.map(|(route, _)| route.to_owned()).collect()
    }

    /// Writes all answers to `<name>.json` beside the results. `scripts/port-box/inside.mjs` prints it.
    pub fn keep(&self, name: &str) {
        let file = Path::new(&from_script("PORT_SPEC_OUTPUT")).join(format!("{name}.json"));
        let text = serde_json::to_string_pretty(&*self.answers.borrow()).expect("answers");
        fs::write(file, text).expect("the answers are kept");
    }
}

/// Whether all that is wanted is there. An object can have more members, and a list can not have more entries.
fn holds(found: &Value, wanted: &Value) -> bool {
    match (found, wanted) {
        (Value::Object(found), Value::Object(wanted)) => wanted
            .iter()
            .all(|(name, wanted)| found.get(name).is_some_and(|found| holds(found, wanted))),
        (Value::Array(found), Value::Array(wanted)) => {
            found.len() == wanted.len()
                && found
                    .iter()
                    .zip(wanted)
                    .all(|(found, wanted)| holds(found, wanted))
        }
        // One program writes `2`, and the other can write `2.0`.
        (Value::Number(found), Value::Number(wanted)) => found.as_f64() == wanted.as_f64(),
        _ => found == wanted,
    }
}

/// Claims that an answer has all of this.
#[track_caller]
pub fn has(found: &Value, wanted: &Value) {
    // A picture would fill the screen.
    let shown: String = found.to_string().chars().take(2_000).collect();
    assert!(
        holds(found, wanted),
        "wanted {wanted}, and it answered {shown}"
    );
}

/// The list of this name in an answer. Without one it is empty.
pub fn list<'a>(found: &'a Value, name: &str) -> &'a [Value] {
    found[name].as_array().map_or(&[], Vec::as_slice)
}

/// What is there, and what is missing.
pub fn prove() {
    let found = json!({ "a": 1.0, "b": [{ "c": "x", "d": null }], "e": {} });
    for wanted in [
        json!({}),
        json!({ "a": 1 }),
        json!({ "b": [{ "c": "x" }] }),
        json!({ "b": [{ "d": null }], "e": {} }),
    ] {
        assert!(holds(&found, &wanted), "{wanted}");
    }
    for wanted in [
        json!({ "a": 2 }),
        json!({ "f": null }),
        json!({ "b": [] }),
        json!({ "b": [{ "c": "y" }] }),
        json!({ "b": {} }),
        json!([]),
    ] {
        assert!(!holds(&found, &wanted), "{wanted}");
    }

    let asked = Asked {
        host: String::new(),
        answers: RefCell::default(),
    };
    for (route, status) in [("/a", 200), ("/b?c=1", 404), ("/a", 500), ("/b", 200)] {
        asked.note(route, Value::Null);
        asked
            .answers
            .borrow_mut()
            .last_mut()
            .expect("a note")
            .status = status;
    }
    assert_eq!(asked.refused(), ["/a", "/b"]);
}
