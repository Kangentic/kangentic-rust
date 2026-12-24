//! The report of a terminal's round trips, and the route that drives a terminal for it.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_browser_driver::CommandError;
use kangentic_devtools::reply::Reply;
use kangentic_devtools::scroll_latency::report::{WindowReading, build_scroll_latency_report, latency_stats};
use kangentic_devtools::scroll_latency::{HostDiagnostics, HostError, ProcessorTimes, ScrollLatencyParts};
use kangentic_diagnostics::round_trip_probe::HostRoundTripReading;
use kangentic_shared_types::Number;
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::fakes::{FakePage, attached_driver, memory};
use crate::load;
use crate::memory::MemoryFiles;

#[test]
fn reports_as_the_original_does() {
    for case in load("latency-stats") {
        case.assert_returns(&latency_stats(case.argument::<Vec<f64>>(0)));
    }
    for case in load("build-scroll-latency-report") {
        let host: Option<HostRoundTripReading> = case.argument(1);
        let session: Option<String> = case.argument(2);
        case.assert_returns(&build_scroll_latency_report(
            &case.argument::<WindowReading>(0),
            host.as_ref(),
            session.as_deref(),
            case.argument(3),
        ));
    }
}

/// 2026-01-01T00:00:00.000Z
const START: i64 = 1_767_225_600_000;

/// Goes with the time of the runtime, which stands still in these tests until everything waits.
struct Virtual(Instant);

impl Virtual {
    fn since_start(&self) -> i64 {
        i64::try_from(self.0.elapsed().as_millis()).unwrap()
    }
}

impl Clock for Virtual {
    fn now_ms(&self) -> i64 {
        START + self.since_start()
    }
}

/// The process that holds the terminals. Its processor time grows by half of what passes.
struct FakeHost {
    clock: Virtual,
    asked: Mutex<Vec<String>>,
    profile: Result<String, HostError>,
    reading: Result<HostRoundTripReading, HostError>,
}

impl FakeHost {
    fn note(&self, question: String) {
        let at = self.clock.since_start();
        self.asked.lock().unwrap().push(format!("{at} {question}"));
    }
}

#[async_trait]
impl HostDiagnostics for FakeHost {
    async fn lag_report(&self) -> Result<Value, HostError> {
        self.note("lag".to_owned());
        let calls = if self.clock.since_start() == 0 { 2 } else { 5 };
        Ok(json!({
            "recentSpikes": [{ "at": "2026-01-01T00:00:00.040Z", "lagMs": 90 }, { "at": "2025-01-01T00:00:00.000Z", "lagMs": 91 }],
            "recentSlowSyncWork": [],
            "recentDelayWindows": [{ "at": "2026-01-01T00:00:10.000Z", "maxMs": 90 }],
            "syncWorkByLabel": { "pty:flush": { "count": calls, "totalMs": calls } },
        }))
    }

    async fn arm_round_trip_probe(&self, duration_ms: Number) -> Result<(), HostError> {
        self.note(format!("arm {duration_ms}"));
        Ok(())
    }

    async fn read_round_trip_probe(&self) -> Result<HostRoundTripReading, HostError> {
        self.note("read".to_owned());
        self.reading.clone()
    }

    async fn cpu_profile(&self, duration_ms: Number, timeout: Duration) -> Result<String, HostError> {
        self.note(format!("profile {duration_ms} within {}", timeout.as_millis()));
        self.profile.clone()
    }
}

impl ProcessorTimes for FakeHost {
    fn read(&self) -> IndexMap<String, f64> {
        let seconds = f64::from(i32::try_from(self.clock.since_start()).unwrap()) / 2000.0;
        IndexMap::from([
            ("Browser:7".to_owned(), 1.0 + seconds),
            ("GPU:GPU".to_owned(), 3.0),
        ])
    }
}

struct Run {
    host: Arc<FakeHost>,
    page: Arc<FakePage>,
    files: Arc<MemoryFiles>,
    reply: Result<Reply, String>,
}

impl Run {
    /// Asks the route, with a page that answers each expression that contains a key with its value.
    async fn of(body: Value, answers: &[(&'static str, Value)], host: FakeHost) -> Self {
        let answers = answers.to_vec();
        let page = Arc::new(FakePage::new(move |method, params| {
            let expression = params["expression"].as_str().unwrap_or_default();
            let answer = answers.iter().find(|(part, _)| expression.contains(part));
            match (method, answer) {
                ("Runtime.evaluate", Some((_, value))) => Ok(json!({ "result": { "value": value } })),
                ("Runtime.evaluate", None) => Err(CommandError::new("nothing answers")),
                _ => Ok(json!({})),
            }
        }));
        let (host, files) = (Arc::new(host), memory(&BTreeMap::new()));
        let parts = ScrollLatencyParts {
            host: Arc::clone(&host) as Arc<dyn HostDiagnostics>,
            processor_times: Arc::clone(&host) as Arc<dyn ProcessorTimes>,
            clock: Arc::new(Virtual(host.clock.0)),
            files: Arc::clone(&files) as Arc<dyn Files>,
            platform: Platform::Linux,
            profile_directory: "/config/stall-profiles".to_owned(),
        };
        let reply = parts.respond(&body, &attached_driver(&page)).await;
        Self {
            host,
            page,
            files,
            reply: reply.map_err(|error| error.to_string()),
        }
    }

    fn body(&self) -> &Value {
        let reply = self.reply.as_ref().unwrap();
        assert_eq!(reply.status, 200);
        reply.body.as_ref().unwrap()
    }

    /// The status and the kind of a refusal.
    fn refusal(&self) -> (u16, &str) {
        let reply = self.reply.as_ref().unwrap();
        let kind = &reply.body.as_ref().unwrap()["error"]["kind"];
        (reply.status, kind.as_str().unwrap())
    }

    fn expressions(&self) -> Vec<String> {
        let sent = self.page.sent("Runtime.evaluate");
        sent.iter()
            .map(|params| params["expression"].as_str().unwrap().to_owned())
            .collect()
    }
}

fn host() -> FakeHost {
    let reading = json!({ "armedAt": 0, "armedUntil": 1, "now": 1, "events": [], "flushTimers": [], "eventLoopDelay": null, "droppedEvents": 2 });
    let frame = |name: &str| json!({ "functionName": name, "url": "", "lineNumber": 0 });
    let profile = json!({
        "nodes": [{ "id": 1, "callFrame": frame("(idle)") }, { "id": 2, "callFrame": frame("flush") }],
        "samples": [1, 2], "timeDeltas": [3000, 1000],
    });
    FakeHost {
        clock: Virtual(Instant::now()),
        asked: Mutex::default(),
        profile: Ok(profile.to_string()),
        reading: Ok(serde_json::from_value(reading).unwrap()),
    }
}

fn mounted() -> Vec<(&'static str, Value)> {
    let frame = |second: u32, duration_ms: u32| json!({ "at": format!("2026-01-01T00:00:{second:02}.000Z"), "durationMs": duration_ms });
    let reading =
        json!({ "armedAt": 0, "armedUntil": 1, "now": 1, "timeOrigin": 0, "events": [], "droppedEvents": 1 });
    vec![
        (
            "terminalRect(\"a\\\"b\")",
            json!({ "x": 10, "y": 20, "width": 101, "height": 50 }),
        ),
        ("terminalRect", Value::Null),
        ("focusTerminal", json!(true)),
        (".arm(", json!({})),
        (".read()", reading),
        (
            "__kangenticLagReport",
            json!({ "recentLongFrames": [frame(0, 60), frame(1, 90), frame(30, 500)] }),
        ),
    ]
}

#[tokio::test(start_paused = true)]
async fn turns_the_wheel_and_answers_with_everything() {
    let drive = json!({ "ticks": 2, "intervalMs": 100, "settleMs": 700, "deltaY": 120 });
    let body = json!({ "sessionId": "a\"b", "drive": drive, "profileHost": true });
    let run = Run::of(body, &mounted(), host()).await;
    let answer = run.body();
    assert_eq!(
        answer["window"],
        json!({
            "startedAt": "2026-01-01T00:00:00.000Z",
            "endedAt": "2026-01-01T00:00:01.600Z",
            "durationMs": 1600,
            "drive": {
                "kind": "wheel", "ticks": 2, "intervalMs": 100, "direction": "up-then-down",
                "deltaY": 120, "settleMs": 700, "dispatchedTicks": 4,
            },
        })
    );
    let turned: Vec<Value> = (run.page.sent("Input.dispatchMouseEvent").iter())
        .map(|event| json!([event["type"], event["x"], event["y"], event["deltaY"]]))
        .collect();
    let turn = |delta_y: i32| json!(["mouseWheel", 60.5, 45, delta_y]);
    assert_eq!(turned, [turn(-120), turn(-120), turn(120), turn(120)]);

    let mut asked = run.host.asked.lock().unwrap().clone();
    asked.sort();
    assert_eq!(
        asked,
        [
            "0 arm 1600",
            "0 lag",
            "0 profile 1100 within 16100",
            "1600 lag",
            "1600 read",
        ]
    );
    assert_eq!(
        answer["cpu"],
        json!([
            { "process": "Browser:7", "cpuMs": 800, "percentOfCore": 50 },
            { "process": "GPU:GPU", "cpuMs": 0, "percentOfCore": 0 },
        ])
    );
    assert_eq!(
        answer["hostStalls"],
        json!({
            "spikes": [{ "at": "2026-01-01T00:00:00.040Z", "lagMs": 90 }],
            "slowSyncWork": [],
            "delayWindows": [{ "at": "2026-01-01T00:00:10.000Z", "maxMs": 90 }],
            "syncWorkInWindow": { "pty:flush": { "count": 3, "totalMs": 3 } },
        })
    );
    assert_eq!(answer["rendererLongFrames"]["count"], 2);
    assert_eq!(answer["rendererLongFrames"]["maxMs"], 90);
    assert_eq!(answer["rendererLongFrames"]["heaviest"][0]["durationMs"], 90);
    let file = "/config/stall-profiles/pty-host-capture-2026-01-01T00-00-01-600Z.cpuprofile";
    assert_eq!(answer["hostProfile"]["file"], file);
    assert_eq!(answer["hostProfile"]["busyMs"], 1);
    assert_eq!(run.files.left()[file], *run.host.profile.as_ref().unwrap());
    assert_eq!(answer["input"], "mouse");
    assert_eq!(answer["sessions"][0]["sessionId"], "a\"b");
    assert_eq!(answer["droppedEvents"], json!({ "renderer": 1, "host": 2 }));
    assert_eq!(answer["hostError"], Value::Null);
    let keys: Vec<&String> = answer.as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        [
            "window",
            "input",
            "sessions",
            "streams",
            "hostFlushTimer",
            "hostEventLoopDelay",
            "droppedEvents",
            "cpu",
            "hostError",
            "hostStalls",
            "rendererLongFrames",
            "hostProfile",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn types_and_takes_back_when_it_drives_keys() {
    let drive = json!({ "kind": "keys", "ticks": 2, "intervalMs": 20, "settleMs": 0 });
    let run = Run::of(json!({ "sessionId": "a\"b", "drive": drive }), &mounted(), host()).await;
    assert_eq!(run.body()["input"], "key");
    assert_eq!(run.body()["window"]["durationMs"], 580);
    let downs: Vec<Value> = (run.page.sent("Input.dispatchKeyEvent").into_iter())
        .filter(|event| event["type"] == "keyDown")
        .map(|event| event["key"].clone())
        .collect();
    assert_eq!(downs, ["x", "Backspace", "x", "Backspace"]);
}

#[tokio::test(start_paused = true)]
async fn only_watches_without_a_drive() {
    let failing = FakeHost {
        profile: Err(HostError("too slow".to_owned())),
        reading: Err(HostError("the host is gone".to_owned())),
        ..host()
    };
    let body = json!({ "durationMs": 10, "input": "key", "profileHost": true });
    let run = Run::of(body, &mounted(), failing).await;
    assert_eq!(
        run.expressions()[0],
        "window.__kangenticScrollLatency?.arm(1000) ?? null"
    );
    let answer = run.body();
    assert_eq!(answer["window"]["durationMs"], 1000);
    assert_eq!(answer["window"]["drive"], Value::Null);
    assert_eq!(answer["input"], "key");
    assert_eq!(answer["hostError"], "the host is gone");
    assert_eq!(answer["hostFlushTimer"], Value::Null);
    assert_eq!(answer["hostProfile"], json!({ "error": "too slow" }));
    assert!(run.files.left().is_empty());

    let run = Run::of(Value::Null, &mounted(), host()).await;
    assert_eq!(run.body()["window"]["durationMs"], 15_500);
    assert_eq!(run.body()["hostProfile"], Value::Null);
}

#[tokio::test(start_paused = true)]
async fn says_why_it_cannot_drive() {
    let drive = json!({ "drive": { "kind": "keys", "ticks": 1, "settleMs": 0 } });
    let with = |session: &str| {
        let mut body = drive.clone();
        body["sessionId"] = json!(session);
        body
    };
    let refused = Run::of(with(""), &mounted(), host()).await;
    assert_eq!(refused.refusal(), (400, "missing-session"));
    let refused = Run::of(with("other"), &mounted(), host()).await;
    assert_eq!(refused.refusal(), (404, "terminal-not-mounted"));

    let without = |part: &str, value: Value| {
        let mut answers = mounted();
        answers.iter_mut().find(|(key, _)| *key == part).unwrap().1 = value;
        answers
    };
    let unfocused = without("focusTerminal", json!(false));
    let refused = Run::of(with("a\"b"), &unfocused, host()).await;
    assert_eq!(refused.refusal(), (404, "terminal-not-focusable"));
    assert!(refused.host.asked.lock().unwrap().is_empty());
    let unread = without(".read()", Value::Null);
    let refused = Run::of(with("a\"b"), &unread, host()).await;
    assert_eq!(refused.refusal(), (503, "probe-not-installed"));

    let failed = Run::of(json!({}), &[], host()).await;
    assert!(failed.reply.unwrap_err().contains("nothing answers"));
}
