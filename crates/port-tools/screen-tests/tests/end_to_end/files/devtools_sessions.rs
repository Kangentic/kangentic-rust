//! Each question of the inspection server about sessions and terminals, with one agent that runs. Who looks for the cause of a stuck terminal
//! reads these answers, and what they type through the server has to reach that agent.
use std::fs;
use std::path::PathBuf;

use serde_json::json;

use crate::agents::Desk;
use crate::board::{column_id, set_default_agent};
use crate::devtools::{Asked, has, list, settings};
use crate::expect::poll;
use crate::folders::{Data, mock};
use crate::program::is_port;
use crate::runner::File;
use crate::sessions::wait_for_task_session;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "each question about a running session has an answer",
    answers_about_a_session,
)])
.with_tools();

const SUITE: &str = "devtools-sessions";

/// The files that the trace wrote, in the order of their names.
fn traces(desk: &Desk) -> Vec<PathBuf> {
    let inside = |folder: PathBuf| {
        let entries = fs::read_dir(folder).into_iter().flatten().flatten();
        entries.map(|entry| entry.path()).collect::<Vec<_>>()
    };
    let folders = inside(desk.project.path().join(".kangentic/traces"));
    let mut files: Vec<PathBuf> = folders.into_iter().flat_map(inside).collect();
    files.sort();
    files
}

fn answers_about_a_session() {
    set_timeout(90_000);
    let mut settings = settings();
    settings["agent"] = json!({ "cliPaths": { "claude": mock("mock-claude") } });
    let desk = Desk::open(Data::new(SUITE), SUITE, &settings, &[]);
    let page = &desk.page;
    set_default_agent(page, "claude");
    let task = desk.task_in("Watched by a tool", "", &column_id(page, "Planning"));
    let session = wait_for_task_session(page, &task, 15_000);
    desk.mark_agent_started(&session);

    let asked = Asked::of(&desk.project);
    let info = asked.ask("/info");
    assert_eq!(info.body["sessionIds"], json!([session]));
    let state = format!("/engine-state?sessionId={session}");
    let engine = asked.ask(&state);
    let forensics = format!("/terminal-forensics?sessionId={session}&rawTailBytes=2000");
    asked.ask(&forensics);
    asked.ask("/pty-pipeline");
    asked.ask("/memory-census");
    asked.ask("/event-loop-lag");
    let typed = "typed by a tool";
    asked.post(
        "/pty-input",
        &json!({ "sessionId": session, "keys": typed }),
    );
    // The terminal writes back what is typed into it.
    poll(|| {
        let raw = asked.ask(&forensics).body["raw"]["tail"].take();
        raw.as_str().is_some_and(|tail| tail.contains(typed))
    })
    .timeout(10_000)
    .to_be(true);
    for kind in ["prompt", "interrupted"] {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("a clock after 1970");
        let at = u64::try_from(now.as_millis()).expect("a time of today");
        let event = json!({ "ts": at, "type": kind });
        asked.post(
            "/inject-session-event",
            &json!({ "sessionId": session, "event": event }),
        );
    }
    let ended = asked.ask(&state);
    let traced = asked.post("/capture-trace", &json!({ "sessionId": session }));
    let files = traces(&desk);
    let names: Vec<String> = files
        .iter()
        .filter_map(|file| Some(file.file_name()?.display().to_string()))
        .collect();
    asked.note("/capture-trace (files)", json!(names));
    asked.ask("/terminal-state");
    asked.post(
        "/scroll-latency",
        &json!({ "sessionId": session, "durationMs": 1000 }),
    );
    asked.keep(SUITE);

    assert_eq!(traced.status, 200);
    let wanted = ["events.jsonl", "meta.json", "transitions.json"];
    assert!(
        wanted
            .iter()
            .all(|name| names.iter().any(|one| one == name)),
        "{names:?}"
    );
    let is_empty = |file: &&PathBuf| fs::metadata(file).is_ok_and(|about| about.len() == 0);
    assert_eq!(files.iter().find(is_empty), None);
    has(&engine.body, &json!({ "activity": "thinking" }));
    has(
        &ended.body,
        &json!({ "activity": "idle", "turnActive": false }),
    );
    // Only a build for developers counts what a terminal wrote.
    assert!(!list(&engine.body, "recentPtyChunks").is_empty());
    let mut refused = asked.refused();
    refused.retain(|route| {
        // It is read on Windows only.
        let is_of_windows = route == "/memory-census";
        // A built page of the original has no probe. Only the one of its Vite server does.
        let is_of_vite = !is_port() && route == "/scroll-latency";
        !is_of_windows && !is_of_vite
    });
    assert_eq!(refused, Vec::<String>::new());
}
