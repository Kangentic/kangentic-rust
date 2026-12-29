//! The cases of the original's `command-terminal-namer.test.ts`.

use std::sync::{Arc, Mutex};

use kangentic_agent_launch::launch::SummarizeSlots;
use kangentic_agent_launch::terminal_namer::*;
use kangentic_shared_types::{Session, SessionEvent};
use serde_json::{Value, json};
use tokio::sync::Notify;

use crate::finish;

/// A Command Terminal, changed by `changes`.
pub fn terminal(changes: &Value) -> Session {
    let mut session = json!({
        "id": "term-1", "taskId": "made-up-uuid", "projectId": "proj-1", "pid": 1, "status": "running", "shell": "pwsh",
        "cwd": "/mock/project-root", "startedAt": "2026-10-11T12:00:00.000Z", "exitCode": null, "resuming": false,
        "transient": true, "commandTerminalSlot": "slot-1", "commandTerminalLabel": null, "agentSessionId": null,
    });
    let changes = changes.as_object().unwrap().clone();
    session.as_object_mut().unwrap().extend(changes);
    serde_json::from_value(session).unwrap()
}

fn event(kind: &str, detail: &str) -> SessionEvent {
    serde_json::from_value(json!({ "ts": 1, "type": kind, "detail": detail })).unwrap()
}

fn prompt(detail: &str) -> SessionEvent {
    event("prompt", detail)
}

struct Host {
    session: Session,
    agent: Result<Option<&'static str>, String>,
    title: Result<Option<String>, String>,
    rate_limit: f64,
    calls: Arc<Mutex<Vec<String>>>,
}

impl TerminalNamerHost for Host {
    type Agent = &'static str;
    type Failure = String;

    fn session(&self, session_id: &str) -> Option<Session> {
        (session_id == "term-1").then(|| self.session.clone())
    }

    fn set_label(&self, session_id: &str, label: &str) {
        self.note(format!("label {session_id} {label}"));
    }

    async fn resolve_naming_agent(
        &self,
        project_id: Option<&str>,
    ) -> Result<Option<&'static str>, String> {
        self.note(format!("agent for {project_id:?}"));
        self.agent.clone()
    }

    fn rate_limit(&self) -> f64 {
        self.rate_limit
    }

    fn now_ms(&self) -> i64 {
        0
    }

    async fn run_naming_call(
        &self,
        agent: &&'static str,
        prompt: &str,
        project_id: Option<&str>,
    ) -> Result<Option<String>, String> {
        self.note(format!("ask {agent} {prompt} {project_id:?}"));
        self.title.clone()
    }
}

impl Host {
    fn note(&self, call: String) {
        self.calls.lock().unwrap().push(call);
    }
}

/// A host with one terminal, changed by `changes`, and what the namer asked it for.
fn host(changes: Value) -> (Host, Arc<Mutex<Vec<String>>>) {
    let calls = Arc::default();
    let host = Host {
        session: terminal(&changes),
        agent: Ok(Some("claude")),
        title: Ok(Some("Audit Flags".to_owned())),
        rate_limit: 60.0,
        calls: Arc::clone(&calls),
    };
    (host, calls)
}

/// What the namer does for these events of the terminal.
fn calls_for(host: Host, calls: &Mutex<Vec<String>>, events: &[SessionEvent]) -> Vec<String> {
    let namer = CommandTerminalNamer::new(host, Arc::default());
    for event in events {
        if let Some(job) = namer.on_event("term-1", event) {
            finish(namer.name(job));
        }
    }
    calls.lock().unwrap().clone()
}

const NAMED: [&str; 3] = [
    "agent for Some(\"proj-1\")",
    "ask claude find flags Some(\"proj-1\")",
    "label term-1 Audit Flags",
];

#[test]
fn names_a_terminal_from_its_first_prompt() {
    let (host, calls) = host(json!({}));
    let events = [
        prompt("pty-activity"),
        prompt("  "),
        event("tool_start", "Bash"),
        prompt(" find flags\n"),
        prompt("second"),
    ];
    assert_eq!(calls_for(host, &calls, &events), NAMED);
}

#[test]
fn leaves_other_sessions_and_named_terminals_alone() {
    for changes in [
        json!({ "transient": false }),
        json!({ "workflowId": "workflow-1", "commandTerminalSlot": null }),
        json!({ "commandTerminalLabel": "Named Already" }),
        json!({ "commandTerminalNamedByUser": true }),
    ] {
        let (host, calls) = host(changes);
        assert!(calls_for(host, &calls, &[prompt("find flags")]).is_empty());
    }
    let (host, _) = host(json!({}));
    let namer = CommandTerminalNamer::new(host, Arc::default());
    assert_eq!(namer.on_event("gone", &prompt("find flags")), None);
}

#[test]
fn spends_no_slot_without_an_agent() {
    let slots = Arc::new(SummarizeSlots::default());
    let (mut without_agent, _) = host(json!({}));
    without_agent.agent = Ok(None);
    without_agent.rate_limit = 1.0;
    let namer = CommandTerminalNamer::new(without_agent, Arc::clone(&slots));
    finish(namer.name(namer.on_event("term-1", &prompt("find flags")).unwrap()));

    let (mut limited, calls) = host(json!({}));
    limited.rate_limit = 1.0;
    let namer = CommandTerminalNamer::new(limited, slots);
    finish(namer.name(namer.on_event("term-1", &prompt("find flags")).unwrap()));
    assert_eq!(*calls.lock().unwrap(), NAMED);

    namer.on_session_removed("term-1");
    finish(namer.name(namer.on_event("term-1", &prompt("find flags")).unwrap()));
    assert_eq!(calls.lock().unwrap()[3..], NAMED[..1]);
}

#[test]
fn keeps_the_title_when_no_name_comes() {
    for title in [
        Err("cli crashed".to_owned()),
        Ok(None),
        Ok(Some(String::new())),
    ] {
        let (mut host, calls) = host(json!({}));
        host.title = title;
        assert_eq!(calls_for(host, &calls, &[prompt("find flags")]), NAMED[..2]);
    }
}

/// A host with any number of terminals. The answer to the prompt "first" comes after that to another one.
#[derive(Default)]
struct SlowFirst {
    first_may_end: Notify,
    labels: Arc<Mutex<Vec<(String, String)>>>,
}

impl TerminalNamerHost for SlowFirst {
    type Agent = ();
    type Failure = String;

    fn session(&self, session_id: &str) -> Option<Session> {
        Some(terminal(&json!({ "id": session_id })))
    }

    fn set_label(&self, session_id: &str, label: &str) {
        let named = (session_id.to_owned(), label.to_owned());
        self.labels.lock().unwrap().push(named);
    }

    async fn resolve_naming_agent(&self, _: Option<&str>) -> Result<Option<()>, String> {
        Ok(Some(()))
    }

    fn rate_limit(&self) -> f64 {
        60.0
    }

    fn now_ms(&self) -> i64 {
        0
    }

    async fn run_naming_call(
        &self,
        _: &(),
        prompt: &str,
        _: Option<&str>,
    ) -> Result<Option<String>, String> {
        if prompt == "first" {
            self.first_may_end.notified().await;
        } else {
            self.first_may_end.notify_one();
        }
        Ok(Some(format!("Name of {prompt}")))
    }
}

#[test]
fn each_terminal_gets_its_own_name_when_two_are_asked_for_at_once() {
    let host = SlowFirst::default();
    let labels = Arc::clone(&host.labels);
    let namer = CommandTerminalNamer::new(host, Arc::default());
    let first = namer.on_event("term-1", &prompt("first")).unwrap();
    let second = namer.on_event("term-2", &prompt("second")).unwrap();
    finish(async { tokio::join!(namer.name(first), namer.name(second)) });
    let named = |id: &str, label: &str| (id.to_owned(), label.to_owned());
    assert_eq!(
        *labels.lock().unwrap(),
        [
            named("term-2", "Name of second"),
            named("term-1", "Name of first")
        ]
    );
}

#[test]
fn names_nothing_once_it_is_disposed() {
    let (host, calls) = host(json!({}));
    let namer = CommandTerminalNamer::new(host, Arc::default());
    let job = namer.on_event("term-1", &prompt("find flags")).unwrap();
    namer.dispose();
    finish(namer.name(job));
    assert_eq!(*calls.lock().unwrap(), NAMED[..2]);
    assert_eq!(namer.on_event("term-1", &prompt("again")), None);
}
