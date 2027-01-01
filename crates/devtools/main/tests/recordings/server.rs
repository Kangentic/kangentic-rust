//! The routes of the inspection server.
//!
//! The recordings hold what the original answered and what it sent to the page. The recorder has no network
//! and no window to photograph, so the order of the gates, the screenshots and the server itself are proven
//! with the cases of `tests/unit/devtools-inspection-server.test.ts`.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_devtools::lag::cpu_profile::{CpuProfiles, ProfileError, RunningProfile};
use kangentic_devtools::lag::journal::{LagJournalOptions, lag_journal_directory};
use kangentic_devtools::lag::stall_profiler::{StallProfiler, StallProfilerParts};
use kangentic_devtools::reply::Reply;
use kangentic_devtools::server::app::InspectedApp;
use kangentic_devtools::server::{InspectionParts, InspectionServer};
use kangentic_diagnostics::memory::host_memory_census::{
    CensusReports, CensusTaskStanding, HostMemoryCensusOptions, HostMemoryCensusRequester,
    HostMemoryCensusSendRecord, HostMemoryCensusTaker,
};
use kangentic_diagnostics::memory::process_metrics::AppProcesses;
use kangentic_pty_output::process_tag::census::{CensusSum, HostMemoryCensus};
use kangentic_shared_types::ProcessMetricsProcess;
use reqwest::Client;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{sleep, timeout};

use crate::fakes::{START, Virtual};
use crate::load;
use crate::memory::MemoryFiles;
use crate::server_scene::Stage;

async fn plays(recording: &str) {
    for case in load(recording) {
        let stage = Stage::open(case.argument(0)).await;
        case.assert_returns(&stage.play().await);
    }
}

#[tokio::test(start_paused = true)]
async fn reads_the_page_as_the_original_does() {
    plays("server-page").await;
}

#[tokio::test(start_paused = true)]
async fn drives_the_page_as_the_original_does() {
    plays("server-input").await;
}

#[tokio::test(start_paused = true)]
async fn runs_scripts_as_the_original_does() {
    plays("server-script").await;
}

#[tokio::test(start_paused = true)]
async fn compares_the_terminals_as_the_original_does() {
    plays("server-terminals").await;
}

#[tokio::test(start_paused = true)]
async fn reaches_the_sessions_as_the_original_does() {
    plays("server-sessions").await;
}

#[tokio::test(start_paused = true)]
async fn reads_the_logs_as_the_original_does() {
    plays("server-logs").await;
}

fn body(reply: &Reply) -> &Value {
    reply.body.as_ref().unwrap()
}

/// The status and the kind of a refusal.
fn refusal(reply: &Reply) -> (u16, &str) {
    (reply.status, body(reply)["error"]["kind"].as_str().unwrap())
}

fn detail(reply: &Reply) -> &str {
    body(reply)["error"]["detail"].as_str().unwrap()
}

/// Every route that can hand out a secret or freeze the app is closed before it reads anything.
#[tokio::test(start_paused = true)]
async fn asks_for_unsafe_operations_before_it_reads_a_request() {
    let stage = Stage::of(json!({ "noWindow": true })).await;
    for (route, about) in [
        ("cookie-jar-list", "cookie values are credentials"),
        ("cookie-jar-copy", "cookie values are credentials"),
        ("workflow-agent-launch", "it carries the MCP token"),
        ("artifact-picture", "it reads any project"),
        ("block-main", "it freezes the main process"),
    ] {
        for text in ["{}", "{"] {
            let reply = stage.ask(&format!("POST /{route}"), text).await;
            assert_eq!(refusal(&reply), (403, "eval-disabled"), "{route}");
            assert!(detail(&reply).contains("Allow Unsafe Operations is off"));
            assert!(detail(&reply).contains(about), "{}", detail(&reply));
        }
    }
    assert_eq!(stage.app.times_context_asked.load(Ordering::SeqCst), 0);
}

#[tokio::test(start_paused = true)]
async fn answers_without_a_window_what_needs_none() {
    let stage = Stage::of(json!({ "noWindow": true, "isUnsafe": true })).await;
    let asks = async |ask: &str, body: &str| stage.ask(ask, body).await;
    let reply = asks("POST /cookie-jar-list", "{}").await;
    assert_eq!(refusal(&reply), (400, "missing-target"));
    let reply = asks("POST /cookie-jar-copy", "null").await;
    assert_eq!(refusal(&reply), (400, "invalid-json"));
    let reply = asks("POST /workflow-agent-launch", r#"{"projectId": "proj-1", "#).await;
    assert_eq!(refusal(&reply), (400, "invalid-json"));
    let whole = r#"{"projectId":"proj-1","workflowId":"wf-1"}"#;
    let reply = asks("POST /workflow-agent-launch", whole).await;
    assert_eq!(refusal(&reply), (503, "no-ipc-context"));
    let reply = asks("POST /artifact-picture", "{").await;
    assert_eq!(refusal(&reply), (400, "invalid-json"));
    let reply = asks("POST /artifact-picture", "{}").await;
    assert_eq!(refusal(&reply), (503, "no-ipc-context"));
    assert_eq!(asks("GET /process-metrics", "").await.status, 200);
    for ask in [
        "GET /pty-pipeline",
        "GET /engine-state",
        "GET /terminal-state",
    ] {
        assert_eq!(
            refusal(&asks(ask, "").await),
            (503, "no-session-manager"),
            "{ask}"
        );
    }
    for ask in ["GET /logs", "GET /crashes", "GET /ipc-log", "GET /console"] {
        assert_eq!(asks(ask, "").await.text(), "[]", "{ask}");
    }
    let owners = asks("GET /store-state?store=detailOwners", "").await;
    assert_eq!(
        *body(&owners),
        json!({ "store": "detailOwners", "value": { "owners": [] } })
    );
    let info = asks("GET /info", "").await;
    assert_eq!(
        *body(&info),
        json!({
            "pid": std::process::id(), "port": 4321, "sessionIds": [], "ts": "2026-01-01T00:00:00.000Z",
            "evalEnabled": true, "mainWindowAttached": false, "kangenticVersion": "0.0.0", "worktreePath": null,
        })
    );
    for ask in [
        "GET /dom",
        "GET /nothing",
        "POST /click",
        "POST /eval",
        "POST /scroll-latency",
    ] {
        assert_eq!(
            refusal(&asks(ask, "{").await),
            (503, "no-main-window"),
            "{ask}"
        );
    }
}

/// Each of these has an answer of its own, so none is taken for another.
#[tokio::test(start_paused = true)]
async fn hands_a_request_to_the_route_it_names() {
    let nodes = json!({ "nodes": [{ "nodeId": "1" }] });
    let scene = json!({
        "isUnsafe": true, "projects": [], "root": "/repo", "sessions": { "activity": { "a": {}, "b": {} } },
        "rules": [{ "on": "Accessibility.getFullAXTree", "value": nodes, "times": 1 },
                  { "on": "Accessibility.getFullAXTree", "refuse": "gone" }],
    });
    let stage = Stage::of(scene).await;
    let asks = async |ask: &str, body: Value| stage.ask(ask, &body.to_string()).await;
    let jar = json!({ "partition": "persist:a", "sourcePartition": "persist:a", "targetPartition": "persist:b" });
    let reply = asks("POST /cookie-jar-list", jar.clone()).await;
    assert_eq!(refusal(&reply), (500, "cookie-jar-failed"));
    let reply = asks("POST /cookie-jar-copy", jar).await;
    assert_eq!(refusal(&reply), (400, "missing-domains"));
    let launch = json!({ "projectId": "none", "workflowId": "wf-1" });
    let reply = asks("POST /workflow-agent-launch", launch).await;
    assert_eq!(refusal(&reply), (404, "unknown-project"));
    let reply = asks("POST /artifact-picture", json!({})).await;
    assert_eq!(refusal(&reply), (400, "missing-field"));

    assert_eq!(
        *body(&stage.ask("GET /accessibility-tree", "").await),
        nodes
    );
    let reply = stage.ask("GET /accessibility-tree", "").await;
    assert_eq!(*body(&reply), json!({ "nodes": [] }));

    let info = stage.ask("GET /info", "").await;
    let info = body(&info);
    assert_eq!(info["sessionIds"], json!(["a", "b"]));
    assert_eq!(
        (&info["mainWindowAttached"], &info["worktreePath"]),
        (&json!(true), &json!("/repo"))
    );
}

/// Profiles that hold nothing.
struct Blank;

impl CpuProfiles for Blank {
    fn start(&self) -> Result<Box<dyn RunningProfile>, ProfileError> {
        Ok(Box::new(Self))
    }
}

impl RunningProfile for Blank {
    fn stop(self: Box<Self>) -> Result<String, ProfileError> {
        Ok(r#"{"nodes":[]}"#.to_owned())
    }
}

#[tokio::test(start_paused = true)]
async fn profiles_the_app_on_demand() {
    let mut stage = Stage::of(json!({ "noWindow": true })).await;
    let refused = stage.ask("POST /cpu-profile", "{}").await;
    assert_eq!(refusal(&refused), (500, "internal-error"));

    let InspectionParts { files, monitor, .. } = stage.parts.clone();
    stage.parts.stall_profiler = Arc::new(StallProfiler::new(StallProfilerParts {
        profiles: Some(Arc::new(Blank)),
        monitor,
        clock: Arc::new(Virtual::new()),
        files,
        platform: Platform::Linux,
        directory: "/config/stall-profiles".to_owned(),
    }));
    for (asked, took_ms) in [
        (r#"{"durationMs":250}"#, 250),
        ("{", 10_000),
        ("null", 10_000),
        (r#"{"durationMs":"250"}"#, 10_000),
    ] {
        let reply = stage.ask("POST /cpu-profile", asked).await;
        assert_eq!(body(&reply)["durationMs"], took_ms, "{asked}");
        assert_eq!(body(&reply)["topFrames"], json!([]));
    }
}

/// A preview builds its page behind an open window, and the page from before a save is not the one that was asked for.
#[tokio::test(start_paused = true)]
async fn a_question_about_the_page_waits_for_the_one_of_the_last_save() {
    let mut stage = Stage::of(json!({ "sessions": {} })).await;
    let looks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let of_page = Arc::clone(&looks);
    stage.parts.page_behind = Arc::new(move || {
        let look = of_page.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        (look < 5).then(|| "it is being built".to_owned())
    });
    let with_it = stage.ask("GET /renderer-state", "").await;
    assert_eq!(looks.load(std::sync::atomic::Ordering::Relaxed), 6);
    stage.parts.page_behind = Arc::new(|| Some("it is being built".to_owned()));
    for route in [
        "GET /renderer-state",
        "GET /store-state?store=board",
        "GET /dom",
        "POST /eval",
    ] {
        let reply = stage.ask(route, "{}").await;
        assert_eq!(refusal(&reply), (503, "page-not-there-yet"), "{route}");
    }
    // These ask nothing of the page.
    assert_eq!(stage.ask("GET /info", "").await.status, 200);
    stage.parts.page_behind = Arc::new(|| None);
    assert_eq!(
        body(&stage.ask("GET /renderer-state", "").await),
        body(&with_it)
    );
}

/// A half of an emoji, which JavaScript keeps, is U+FFFD here.
#[tokio::test(start_paused = true)]
async fn takes_a_body_that_was_cut_inside_an_emoji() {
    let stage = Stage::of(json!({ "sessions": {} })).await;
    let reply = stage
        .ask("POST /pty-input", r#"{"sessionId":"a","keys":"x\ud83d"}"#)
        .await;
    assert_eq!(*body(&reply), json!({ "ok": true }));
}

#[tokio::test(start_paused = true)]
async fn drops_files_with_the_paths_of_windows() {
    let form = json!([
        { "on": "DOM.getDocument", "value": { "root": { "nodeId": 1 } } },
        { "on": "DOM.querySelector", "value": { "nodeId": 0 } },
    ]);
    let mut stage = Stage::of(json!({ "rules": form, "files": { "C:/files/a.png": "x" } })).await;
    stage.parts.platform = Platform::Windows;
    let drop = |path: &str| json!({ "selector": "#a", "paths": [path] }).to_string();
    for path in ["a.png", "C:a.png", "C:\\files\\b.png"] {
        let reply = stage.ask("POST /drop-files", &drop(path)).await;
        assert_eq!(refusal(&reply), (400, "path-not-found"), "{path}");
        assert!(detail(&reply).ends_with(path));
    }
    let reply = stage
        .ask("POST /drop-files", &drop("C:\\files\\a.png"))
        .await;
    assert_eq!(refusal(&reply), (404, "selector-not-found"));
}

/// How much of the output comes along when it is long. The limits are the original's.
#[tokio::test(start_paused = true)]
async fn hands_out_the_end_of_a_long_output() {
    let scene =
        json!({ "sessions": { "raw": { "a": "x".repeat(300_000) }, "frames": { "a": "" } } });
    let stage = Stage::of(scene).await;
    for (query, units) in [("", 48 * 1024), ("&rawTailBytes=999999", 256 * 1024)] {
        let ask = format!("GET /terminal-forensics?sessionId=a{query}");
        let reply = stage.ask(&ask, "").await;
        let raw = &body(&reply)["raw"];
        assert_eq!(
            (&raw["totalBytes"], &raw["tailBytes"]),
            (&json!(300_000), &json!(units))
        );
    }
}

#[tokio::test(start_paused = true)]
async fn says_so_when_the_window_is_not_attached() {
    let stage = Stage::of(json!({})).await;
    assert_eq!(
        refusal(&stage.ask("GET /nothing", "").await),
        (404, "unknown-route")
    );
    let reply = stage.ask("PUT /dom", "").await;
    assert_eq!(
        (refusal(&reply), detail(&reply)),
        ((404, "unknown-route"), "PUT /dom")
    );
    let reply = stage.ask("POST /scroll-latency", "{").await;
    assert_eq!(refusal(&reply), (503, "no-session-manager"));

    stage.app.main_window().unwrap().page.detach();
    for ask in ["GET /dom", "GET /nothing", "POST /click"] {
        assert_eq!(
            refusal(&stage.ask(ask, "").await),
            (503, "cdp-not-attached"),
            "{ask}"
        );
    }
    let lag = stage.ask("GET /event-loop-lag", "").await;
    assert_eq!(
        body(&lag)["renderer"],
        json!({ "unavailable": "cdp-not-attached" })
    );
}

#[tokio::test(start_paused = true)]
async fn hands_commands_to_the_app() {
    let stage = Stage::of(json!({ "projects": ["a"], "projectId": "a" })).await;
    let reply = stage
        .ask("POST /command", r#"{"command":"echo","params":null}"#)
        .await;
    assert_eq!(*body(&reply), json!({ "project": "a", "params": {} }));
    let reply = stage.ask("POST /command", r#"{"command":"nothing"}"#).await;
    assert_eq!((reply.status, reply.text().as_str()), (200, ""));
    let reply = stage.ask("POST /command", r#"{"command":"fail"}"#).await;
    let failed = json!({ "success": false, "error": "database is locked" });
    assert_eq!((reply.status, body(&reply)), (200, &failed));
    let reply = stage.ask("POST /command", r#"{"command":"other"}"#).await;
    assert_eq!(refusal(&reply), (400, "unknown-command"));
}

#[tokio::test(start_paused = true)]
async fn copies_what_a_session_did() {
    let folder = "/repo/.kangentic/sessions/a";
    let scene = json!({
        "root": "/repo",
        "sessions": { "activity": { "a": { "reason": "x" } } },
        "files": {
            format!("{folder}/events.jsonl"): "one\n",
            format!("{folder}/pty-chunks.jsonl.1"): "older\n",
            format!("{folder}/pty-chunks.jsonl"): "newer\n",
        },
    });
    let stage = Stage::of(scene).await;
    let reply = stage
        .ask("POST /capture-trace", r#"{"sessionId":"a"}"#)
        .await;
    let target = "/repo/.kangentic/traces/2026-01-01T00-00-00-000Z-a";
    let copied = json!(["events.jsonl", "pty-chunks.jsonl"]);
    assert_eq!(
        *body(&reply),
        json!({ "path": target, "copied": copied, "skipped": ["status-deltas.jsonl"] })
    );
    let left = stage.files.left();
    let file = |name: &str| left[&format!("{target}/{name}")].as_str();
    assert_eq!(file("events.jsonl"), "one\n");
    assert_eq!(file("pty-chunks.jsonl"), "older\nnewer\n");
    assert_eq!(file("transitions.json"), "{\n  \"reason\": \"x\"\n}");
    let meta: Value = serde_json::from_str(file("meta.json")).unwrap();
    let note = "Bundled by kangentic_devtools_capture_trace. Replay via tests/unit/activity-engine-trace-replay.test.ts:replayBundle.";
    let expected = json!({
        "capturedAt": "2026-01-01T00:00:00.000Z", "sessionId": "a", "kangenticVersion": "0.0.0",
        "copied": copied, "skipped": ["status-deltas.jsonl"], "note": note,
    });
    assert_eq!(meta, expected);

    // An older part counts only for the two files that turn over. A copy that fails is left out.
    let scene = json!({
        "root": "/repo",
        "sessions": {},
        "files": {
            format!("{folder}/events.jsonl.1"): "older\n",
            format!("{folder}/status-deltas.jsonl.1"): "older\n",
            format!("{folder}/pty-chunks.jsonl"): "newer\n",
        },
    });
    let stage = Stage::of(scene).await;
    stage.files.hold(&format!("{target}/pty-chunks.jsonl"));
    let reply = stage
        .ask("POST /capture-trace", r#"{"sessionId":"a"}"#)
        .await;
    assert_eq!(body(&reply)["copied"], json!(["status-deltas.jsonl"]));
    assert_eq!(
        body(&reply)["skipped"],
        json!(["events.jsonl", "pty-chunks.jsonl"])
    );
    assert_eq!(
        stage.files.left()[&format!("{target}/transitions.json")],
        "null"
    );
    let reply = stage
        .ask("POST /capture-trace", r#"{"sessionId":"b"}"#)
        .await;
    assert_eq!(
        (refusal(&reply), detail(&reply)),
        (
            (404, "no-session-dir"),
            "No session directory at /repo/.kangentic/sessions/b."
        )
    );
}

/// The start of a jpeg of 1280 by 720.
const JPEG: &str = "/9j/wAALCALQBQAA";

/// What the page does with each capture: how it answers, and for how many of them.
fn window_that(captures: Value) -> Value {
    let size = json!({
        "width": 1280, "height": 720, "devicePixelRatio": 1, "scrollX": 0, "scrollY": 0,
        "contentWidth": 1280, "contentHeight": 720,
    });
    let viewport = json!({ "clientWidth": 1280, "clientHeight": 720 });
    let quad = json!([10, 10, 110, 10, 110, 60, 10, 60]);
    let mut rules = captures.as_array().unwrap().clone();
    rules.extend([
        json!({ "on": "Page.captureScreenshot", "value": { "data": JPEG } }),
        json!({ "on": "Runtime.evaluate", "holds": "contentWidth", "value": { "result": { "value": size } } }),
        json!({ "on": "Runtime.evaluate", "holds": "devicePixelRatio", "value": { "result": { "value": 1 } } }),
        json!({ "on": "Page.getLayoutMetrics", "value": {
            "cssLayoutViewport": viewport, "cssVisualViewport": viewport,
            "cssContentSize": { "width": 1280, "height": 720 },
        } }),
        json!({ "on": "DOM.getDocument", "value": { "root": { "nodeId": 1, "backendNodeId": 1 } } }),
        json!({ "on": "DOM.querySelector", "value": { "nodeId": 5 } }),
        json!({ "on": "DOM.getBoxModel", "value": { "model": {
            "content": quad, "padding": quad, "border": quad, "margin": quad, "width": 100, "height": 50,
        } } }),
    ]);
    json!({ "rules": rules })
}

/// So many captures that come long after anybody waits for them.
fn late(times: u32) -> Value {
    json!([{ "on": "Page.captureScreenshot", "afterMs": 6000, "times": times, "value": { "data": JPEG } }])
}

async fn minimized(captures: Value) -> Stage {
    let stage = Stage::of(window_that(captures)).await;
    stage.page.is_minimized.store(true, Ordering::SeqCst);
    stage
}

fn captures(stage: &Stage) -> Vec<Value> {
    stage.page.sent("Page.captureScreenshot")
}

#[tokio::test(start_paused = true)]
async fn takes_a_missed_picture_of_a_minimized_window_once_more() {
    let stage = minimized(late(1)).await;
    let reply = stage
        .ask("GET /screenshot?format=jpeg&quality=60", "")
        .await;
    assert_eq!(
        (reply.status, &body(&reply)["mode"]),
        (200, &json!("inline"))
    );
    let sent = captures(&stage);
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0], sent[1]);
    assert_eq!(
        (&sent[1]["format"], &sent[1]["quality"]),
        (&json!("jpeg"), &json!(60))
    );

    // A page too busy to answer counts as a miss too.
    let busy =
        json!([{ "on": "Runtime.evaluate", "holds": "contentWidth", "never": true, "times": 1 }]);
    let stage = minimized(busy).await;
    assert_eq!(stage.ask("GET /screenshot", "").await.status, 200);

    let stage = minimized(late(2)).await;
    let reply = stage.ask("GET /screenshot", "").await;
    assert_eq!(refusal(&reply), (500, "internal-error"));
    assert_eq!(captures(&stage).len(), 2);

    let stage = minimized(late(1)).await;
    let reply = stage
        .ask("GET /screenshot-element?selector=%23app", "")
        .await;
    assert_eq!(reply.status, 200);
    assert_eq!(captures(&stage).len(), 2);

    // A step takes one picture after another, each smaller, because none fits its limit.
    let script = r#"{"steps":[{"type":"screenshot"}]}"#;
    let stage = minimized(json!([])).await;
    stage.ask("POST /script", script).await;
    let without_a_miss = captures(&stage).len();
    let stage = minimized(late(1)).await;
    let reply = stage.ask("POST /script", script).await;
    let step = &body(&reply)["trace"][0];
    assert_eq!(step["ok"], true);
    let path = step["screenshotPath"].as_str().unwrap().replace('\\', "/");
    assert!(path.contains("/repo/.kangentic/devtools-shots/"), "{path}");
    assert!(
        step["screenshotUri"]
            .as_str()
            .unwrap()
            .starts_with("file:///")
    );
    assert_eq!(captures(&stage).len(), without_a_miss + 1);
}

#[tokio::test(start_paused = true)]
async fn takes_no_second_picture_when_it_would_not_help() {
    let stage = Stage::of(window_that(late(1))).await;
    assert_eq!(stage.ask("GET /screenshot", "").await.status, 500);
    assert_eq!(captures(&stage).len(), 1);

    let refused = json!([{ "on": "Page.captureScreenshot", "refuse": "Debugger is not attached", "times": 1 }]);
    let stage = minimized(refused).await;
    let reply = stage.ask("GET /screenshot", "").await;
    assert_eq!(
        (reply.status, detail(&reply)),
        (500, "Debugger is not attached")
    );
    assert_eq!(captures(&stage).len(), 1);

    let stage = minimized(late(1)).await;
    let page = Arc::clone(&stage.page);
    tokio::spawn(async move {
        sleep(Duration::from_secs(1)).await;
        page.is_destroyed.store(true, Ordering::SeqCst);
    });
    assert_eq!(stage.ask("GET /screenshot", "").await.status, 500);
    assert_eq!(captures(&stage).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn takes_the_picture_a_request_describes() {
    let stage = Stage::of(window_that(json!([]))).await;
    for (query, format, quality) in [
        ("", "jpeg", json!(80)),
        ("?fullPage=true", "jpeg", json!(75)),
        ("?quality=", "jpeg", json!(80)),
        ("?format=png", "png", Value::Null),
    ] {
        assert_eq!(
            stage
                .ask(&format!("GET /screenshot{query}"), "")
                .await
                .status,
            200,
            "{query}"
        );
        let sent = captures(&stage).pop().unwrap();
        assert_eq!(
            (&sent["format"], &sent["quality"]),
            (&json!(format), &quality),
            "{query}"
        );
    }
    let empty = json!([{ "on": "Page.captureScreenshot", "value": {} }]);
    let stage = Stage::of(window_that(empty)).await;
    let reply = stage.ask("GET /screenshot", "").await;
    assert_eq!(refusal(&reply), (500, "screenshot-failed"));
    // A step of a script without a picture goes through and names no file.
    let script = r#"{"steps":[{"type":"screenshot"}]}"#;
    let reply = stage.ask("POST /script", script).await;
    let step = &body(&reply)["trace"][0];
    assert_eq!(
        (&step["ok"], step.get("screenshotPath")),
        (&json!(true), None)
    );
    let reply = stage.ask("GET /screenshot-element", "").await;
    assert_eq!(refusal(&reply), (400, "missing-selector"));
    let reply = stage.ask("GET /screenshot-element?selector=p", "").await;
    assert_eq!(
        (refusal(&reply), detail(&reply)),
        (
            (500, "screenshot-failed"),
            "Element clip capture returned no data."
        )
    );

    let stage = Stage::of(window_that(
        json!([{ "on": "DOM.querySelector", "value": { "nodeId": 0 } }]),
    ))
    .await;
    let reply = stage.ask("GET /screenshot-element?selector=p", "").await;
    assert_eq!(refusal(&reply), (404, "selector-not-found"));
    let stage = Stage::of(window_that(json!([]))).await;
    stage.ask("GET /screenshot-element?selector=p", "").await;
    assert_eq!(captures(&stage)[0]["format"], "png");
}

/// A picture over its limit is taken again, smaller.
#[tokio::test(start_paused = true)]
async fn keeps_a_picture_below_the_limit_of_the_request() {
    let data = format!("{JPEG}{}", "A".repeat(8_000));
    let large = json!([{ "on": "Page.captureScreenshot", "value": { "data": data } }]);
    for (query, fits) in [
        ("", true),
        ("maxBytes=6100", true),
        ("maxBytes=500", false),
        ("maxKb=6", true),
        ("maxKb=5", false),
        // A bug of the original: `maxBytes` counts in kilobytes when `maxKb` is there too.
        ("maxBytes=500&maxKb=1", true),
        ("maxBytes=0", true),
        ("maxBytes=abc&maxKb=5", true),
        ("maxBytes=&maxKb=5", true),
    ] {
        for ask in ["/screenshot?", "/screenshot-element?selector=p&"] {
            let stage = Stage::of(window_that(large.clone())).await;
            stage.ask(&format!("GET {ask}{query}"), "").await;
            assert_eq!(captures(&stage).len() == 1, fits, "{ask}{query}");
        }
    }
}

fn start_journal(stage: &Stage) {
    let directory = lag_journal_directory("/config", Platform::Linux);
    let options = LagJournalOptions::new(directory, Platform::Linux, START, 4242);
    let facts = json!({
        "versions": {}, "platform": "linux", "arch": "x64", "ephemeralPreview": false,
        "diagnostics": { "stallProfiler": true },
    });
    (stage.parts.journal).start(options, &serde_json::from_value(facts).unwrap());
    stage.queue.wait_until_written();
}

#[tokio::test(start_paused = true)]
async fn reports_what_held_the_app_up() {
    let report = json!({ "on": "Runtime.evaluate", "holds": "__kangenticLagReport", "value": { "result": { "value": { "frames": 1 } } }, "times": 1 });
    let threw = json!({ "on": "Runtime.evaluate", "refuse": "target closed", "times": 1 });
    let stage = Stage::of(json!({ "rules": [report, threw], "sessions": {} })).await;
    let reply = stage.ask("GET /event-loop-lag", "").await;
    let answer = body(&reply);
    assert_eq!(answer["diagnostics"]["pass"], true);
    assert_eq!(
        answer["diagnostics"]["budget"],
        json!({ "maxHoldMs": 16, "maxSharePercent": 0.1, "shareAfterMs": 600_000, "spikeMs": 75 })
    );
    assert_eq!(
        answer["launches"],
        json!({ "unavailable": "journal-not-started" })
    );
    assert_eq!(answer["ptyHost"], json!({ "recentSpikes": [] }));
    assert_eq!(answer["worker"], json!({ "error": "the worker is busy" }));
    assert_eq!(
        answer["workflowEngine"],
        json!({ "budgetMs": 2, "ticks": 3 })
    );
    assert_eq!(
        answer["stallProfiler"],
        json!({ "running": false, "profiles": [] })
    );
    assert_eq!(answer["renderer"], json!({ "frames": 1 }));
    let reply = stage.ask("GET /event-loop-lag?launch=", "").await;
    assert_eq!(
        body(&reply)["renderer"],
        json!({ "error": "target closed" })
    );
    let reply = stage.ask("GET /event-loop-lag", "").await;
    let unavailable = json!({ "unavailable": "recorder-not-installed" });
    assert_eq!(body(&reply)["renderer"], unavailable);
}

#[tokio::test(start_paused = true)]
async fn reads_the_journal_of_a_launch() {
    let stage = Stage::of(json!({ "noWindow": true })).await;
    let reply = stage.ask("GET /event-loop-lag?launch=previous", "").await;
    assert_eq!(refusal(&reply), (503, "journal-not-started"));

    start_journal(&stage);
    let live = stage.ask("GET /event-loop-lag", "").await;
    let launches = body(&live)["launches"].as_array().unwrap();
    assert_eq!((launches.len(), &launches[0]["current"]), (1, &json!(true)));
    let current = stage.ask("GET /event-loop-lag?launch=current", "").await;
    assert_eq!(body(&current)["launchId"], launches[0]["id"]);
    assert_eq!(
        body(&current)["launch"]["diagnostics"],
        json!({ "stallProfiler": true })
    );
    assert_eq!(body(&current)["exit"], Value::Null);
    let previous = stage.ask("GET /event-loop-lag?launch=previous", "").await;
    assert_eq!(refusal(&previous), (404, "launch-not-found"));
    assert!(detail(&previous).contains(launches[0]["id"].as_str().unwrap()));

    let times = [1, 2, 3].map(|second| format!("2026-11-24T10:00:0{second}.000Z"));
    for at in &times {
        let spike = json!({ "kind": "spike", "at": at, "lagMs": 100 });
        let spike = serde_json::from_value(spike).unwrap();
        stage.parts.monitor.relay_record("pty-host", &spike);
    }
    stage.queue.wait_until_written();
    for (query, expected, truncated) in [
        (String::new(), &times[..], false),
        (format!("&since={}", times[1]), &times[1..], false),
        (format!("&until={}", times[1]), &times[..2], false),
        ("&limit=1".to_owned(), &times[2..], true),
        ("&limit=abc".to_owned(), &times[..], false),
        ("&limit=0".to_owned(), &times[..], false),
    ] {
        let ask = format!("GET /event-loop-lag?launch=current{query}");
        let reply = stage.ask(&ask, "").await;
        let spikes = body(&reply)["spikes"].as_array().unwrap();
        let at: Vec<&Value> = spikes.iter().map(|spike| &spike["at"]).collect();
        assert_eq!(at, expected.iter().collect::<Vec<_>>(), "{query}");
        assert_eq!(body(&reply)["truncated"], truncated, "{query}");
    }
}

#[tokio::test(start_paused = true)]
async fn holds_the_app_up_on_demand() {
    let stage = Stage::of(json!({ "noWindow": true, "isUnsafe": true })).await;
    for (asked, requested_ms) in [
        (r#"{"ms":40}"#, 40),
        (r#"{"ms":0}"#, 1),
        (r#"{"ms":-5}"#, 1),
        (r#"{"ms":40.5}"#, 41),
        (r#"{"ms":"soon"}"#, 150),
        ("{", 150),
    ] {
        let reply = stage.ask("POST /block-main", asked).await;
        assert_eq!(body(&reply)["requestedMs"], requested_ms);
        assert!(body(&reply)["blockedMs"].as_i64().unwrap() >= requested_ms);
    }
}

/// Nothing of a census leaves the test.
struct Unsent;

impl AppProcesses for Unsent {
    fn list(&self) -> Vec<ProcessMetricsProcess> {
        Vec::new()
    }
}

impl CensusReports for Unsent {
    fn report(&self, _: &Tags) -> bool {
        panic!("a census on demand is not reported")
    }

    fn keep_on_scope(&self, _: &Tags) {
        panic!("a census on demand is not reported")
    }

    fn report_failure(&self, _: &Caught) {
        panic!("a census on demand is not reported")
    }
}

#[tokio::test(start_paused = true)]
async fn takes_a_census_on_demand() {
    let mut stage = Stage::of(json!({ "noWindow": true })).await;
    let reply = stage.ask("GET /memory-census", "").await;
    assert_eq!(refusal(&reply), (503, "census-unavailable"));

    let mut census = HostMemoryCensus::empty(true, false);
    census.live_pty = CensusSum {
        bytes: 3 << 30,
        count: 7,
    };
    let requester: HostMemoryCensusRequester = Arc::new(move |_, _| {
        let census = census.clone();
        Box::pin(async { Ok(census) })
    });
    let files = Arc::new(MemoryFiles::default()) as Arc<dyn Files>;
    let taker = HostMemoryCensusTaker::new(HostMemoryCensusOptions {
        platform: Platform::Windows,
        requester: Box::new(move || Some(Arc::clone(&requester))),
        processes: Arc::new(Unsent),
        agent_process_names: Box::new(Vec::new),
        classify: Box::new(|_| Ok(CensusTaskStanding::Unknown)),
        reports: Arc::new(Unsent),
        send_record: HostMemoryCensusSendRecord::new(
            files,
            Box::new(|_, _| Ok(())),
            "/census.json",
        ),
        clock: Arc::new(Virtual::new()),
    });
    stage.parts.census = Some(Arc::new(taker));
    let reply = stage.ask("GET /memory-census", "").await;
    let answer = body(&reply);
    assert_eq!(answer["ts"], "2026-01-01T00:00:00.000Z");
    assert_eq!(
        (&answer["tags"]["census"], &answer["tags"]["live_pty_gb"]),
        (&json!("ok"), &json!("2-4"))
    );
    assert_eq!(answer["detailLines"], json!([]));
}

/// Over a real connection, on a port the system gives.
#[tokio::test(flavor = "multi_thread")]
async fn serves_this_computer_until_it_is_stopped() {
    let stage = Stage::of(json!({ "noWindow": true })).await;
    let server = InspectionServer::new(stage.inspected(), stage.parts.clone());
    let port = server.start().unwrap();
    assert_eq!(server.start(), Some(port));
    let client = Client::builder().no_proxy().build().unwrap();
    let address = |path: &str| format!("http://127.0.0.1:{port}{path}");

    let info = client.get(address("/info")).send().await.unwrap();
    assert_eq!(info.headers()["content-type"], "application/json");
    let info: Value = serde_json::from_str(&info.text().await.unwrap()).unwrap();
    assert_eq!(info["port"], port);
    let refused = client
        .post(address("/click"))
        .body("{}")
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), 503);
    assert!(refused.text().await.unwrap().contains("no-main-window"));

    let quit = client.post(address("/quit")).send().await.unwrap();
    assert_eq!(quit.status(), 200);
    assert_eq!(quit.text().await.unwrap(), r#"{"ok":true}"#);
    until(|| stage.app.times_quit.load(Ordering::SeqCst) == 1).await;

    server.stop();
    let is_gone = async {
        while client.get(address("/info")).send().await.is_ok() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(Duration::from_secs(10), is_gone).await.unwrap();
    assert_eq!(stage.app.times_quit.load(Ordering::SeqCst), 1);
}

/// Waits for what another task does, and fails the test when it does not come.
async fn until(is_so: impl Fn() -> bool) {
    let wait = async {
        while !is_so() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(Duration::from_secs(10), wait).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn quits_for_one_who_hangs_up_before_the_answer() {
    let stage = Stage::of(json!({ "noWindow": true })).await;
    let server = InspectionServer::new(stage.inspected(), stage.parts.clone());
    let port = server.start().unwrap();
    for (path, times_quit) in [("/quit", 1), ("/x/../quit?now", 2)] {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let request =
            format!("POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\n\r\n");
        stream.write_all(request.as_bytes()).await.unwrap();
        drop(stream);
        until(|| stage.app.times_quit.load(Ordering::SeqCst) == times_quit).await;
    }
}

/// The body never comes, and what refuses the request does not read it.
#[tokio::test(flavor = "multi_thread")]
async fn refuses_a_request_before_its_body_is_there() {
    let stage = Stage::of(json!({ "noWindow": true })).await;
    let server = InspectionServer::new(stage.inspected(), stage.parts.clone());
    let port = server.start().unwrap();
    for (path, kind) in [
        ("/block-main", "eval-disabled"),
        ("/click", "no-main-window"),
    ] {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let request =
            format!("POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 100\r\n\r\n");
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut answer = String::new();
        let mut part = [0; 1024];
        while !answer.contains(kind) {
            let read = timeout(Duration::from_secs(10), stream.read(&mut part));
            let length = read.await.unwrap().unwrap();
            assert_ne!(length, 0, "{path}: {answer}");
            answer.push_str(std::str::from_utf8(&part[..length]).unwrap());
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_route_goes_on_when_the_server_stops() {
    let rules = json!([
        { "on": "DOM.getDocument", "value": { "root": { "nodeId": 1 } } },
        { "on": "DOM.querySelector", "value": { "nodeId": 5 }, "afterMs": 200 },
        { "on": "DOM.getBoxModel", "value": { "model": {
            "content": [0, 0, 9, 0, 9, 9, 0, 9], "padding": [], "border": [], "margin": [], "width": 9, "height": 9,
        } } },
    ]);
    let stage = Stage::of(json!({ "rules": rules })).await;
    let server = InspectionServer::new(stage.inspected(), stage.parts.clone());
    let port = server.start().unwrap();
    let client = Client::builder().no_proxy().build().unwrap();
    let click = client.post(format!("http://127.0.0.1:{port}/click"));
    let asked = tokio::spawn(click.body(r##"{"selector":"#a"}"##).send());
    until(|| !stage.page.sent("DOM.querySelector").is_empty()).await;
    server.stop();
    assert!(asked.await.unwrap().is_err());
    until(|| !stage.page.sent("Input.dispatchMouseEvent").is_empty()).await;
}

#[tokio::test(start_paused = true)]
async fn says_which_parts_of_the_app_are_not_there() {
    let stage = Stage::of(json!({ "noWindow": true, "engines": "absent" })).await;
    let reply = stage.ask("GET /event-loop-lag", "").await;
    let answer = body(&reply);
    assert_eq!(answer["worker"], json!({ "unavailable": "not-running" }));
    let engine = json!({ "unavailable": "not-registered" });
    assert_eq!(answer["workflowEngine"], engine);

    let stage = Stage::of(json!({ "noWindow": true, "engines": { "db:open": 2 } })).await;
    let reply = stage.ask("GET /event-loop-lag", "").await;
    let work = json!({ "syncWorkByLabel": { "db:open": 2 } });
    assert_eq!(body(&reply)["worker"], work);
}

#[tokio::test(start_paused = true)]
async fn says_that_the_journals_cannot_be_listed_or_that_there_is_none() {
    let stage = Stage::of(json!({ "noWindow": true })).await;
    start_journal(&stage);
    let directory = lag_journal_directory("/config", Platform::Linux);
    stage.files.remove_tree(&directory).unwrap();
    let reply = stage.ask("GET /event-loop-lag?launch=previous", "").await;
    assert_eq!(
        (refusal(&reply), detail(&reply)),
        (
            (404, "launch-not-found"),
            "No journal for launch \"previous\". Use \"previous\", \"current\", or one of: (none)."
        )
    );

    // A file where the folder of the journals has to be.
    stage.files.write(&directory, b"").unwrap();
    let reply = stage.ask("GET /event-loop-lag", "").await;
    assert!(body(&reply)["launches"]["error"].is_string(), "{reply:?}");
    let reply = stage.ask("GET /event-loop-lag?launch=current", "").await;
    assert_eq!(refusal(&reply), (500, "internal-error"));
}

#[tokio::test(start_paused = true)]
async fn refuses_what_it_cannot_read_or_do_and_says_why() {
    let stage = Stage::of(json!({ "rules": [
        { "on": "DOM.getDocument", "refuse": "target closed" },
    ] }))
    .await;
    // No address at all.
    let reply = stage.ask("GET http://[", "").await;
    assert_eq!(
        (refusal(&reply), detail(&reply)),
        ((500, "internal-error"), "Invalid URL")
    );
    let reply = stage.ask("GET /screenshot?format=webp", "").await;
    assert_eq!(refusal(&reply), (500, "screenshot-failed"));
    assert!(detail(&reply).starts_with("A screenshot is a png or a jpeg, not "));
    assert!(detail(&reply).contains("webp"), "{}", detail(&reply));
    let reply = stage.ask("GET /dom", "").await;
    assert_eq!(refusal(&reply), (500, "internal-error"));
    assert!(
        detail(&reply).contains("target closed"),
        "{}",
        detail(&reply)
    );
}

/// The route hands the app's sessions and the body on: the fake's probe cannot be armed, and a drive needs
/// the terminal it drives.
#[tokio::test(start_paused = true)]
async fn measures_a_scroll_through_the_sessions_of_the_app() {
    let stage = Stage::of(json!({ "sessions": {} })).await;
    let reply = stage.ask("POST /scroll-latency", "{}").await;
    assert_eq!(
        (refusal(&reply), detail(&reply)),
        ((500, "internal-error"), "no probe here")
    );
    let reply = stage.ask("POST /scroll-latency", r#"{"drive":{}}"#).await;
    assert_eq!(refusal(&reply), (400, "missing-session"));
}

/// A value with no JSON is an answer too, one that says what was wrong.
#[test]
fn answers_with_the_fault_when_a_value_has_no_json() {
    let reply = Reply::ok(&std::collections::BTreeMap::from([((1, 2), 3)]));
    assert_eq!(refusal(&reply), (500, "internal-error"));
    assert!(!detail(&reply).is_empty());
}
