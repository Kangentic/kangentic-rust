//! What each caller gets from the server, and what the server does beside its answers.

use std::sync::{Arc, LazyLock, Mutex};

use kangentic_agent_mcp_http::tools::browser_capture_file::CapturePrefix;
use kangentic_browser_cdp::{ImageFormat, Screenshot, ScreenshotImage};
use kangentic_port_fixtures::load;
use serde_json::{Value, json};

use crate::running_app::{Answer, Served};
use crate::world::{OWN, lock};

/// The tools whose words depend on the caller. The recording has them whole, and the names of all others.
const TOOLS_OF_A_ROLE: [&str; 2] = ["kangentic_artifact_save", "kangentic_send_session_message"];

const HELLO: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"trial","version":"1"}}}"#;

fn message(method: &str, params: &Value) -> String {
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string()
}

/// An answer as the recorder keeps it. `words` is what it keeps of the instructions.
fn short(answer: &Answer, words: fn(&Value) -> Value) -> Value {
    if answer.body.is_empty() {
        return json!({ "status": answer.status });
    }
    let body: Value = serde_json::from_str(&answer.body).unwrap();
    let result = &body["result"];
    if let Some(instructions) = result.get("instructions") {
        return json!({ "status": answer.status, "instructions": words(instructions) });
    }
    let Some(tools) = result["tools"].as_array() else {
        return json!({ "status": answer.status, "result": result });
    };
    let names: Vec<_> = tools
        .iter()
        .map(|tool| &tool["name"])
        .filter(|name| !place_tools().contains(name))
        .collect();
    let is_of_a_role = |tool: &&Value| TOOLS_OF_A_ROLE.iter().any(|name| tool["name"] == *name);
    let of_a_role: Vec<_> = tools.iter().filter(is_of_a_role).collect();
    json!({ "status": answer.status, "names": names, "tools": of_a_role })
}

/// The tools that change projects, groups and boards came after 0.74.0. A recording of their own says who gets them.
fn place_tools() -> &'static [Value] {
    static TOOLS: LazyLock<Vec<Value>> = LazyLock::new(|| {
        let tools_crate = concat!(env!("CARGO_MANIFEST_DIR"), "/../mcp-http");
        let recorded = load(tools_crate, "newer/place-tools")[0].returned();
        let recorded = recorded.unwrap();
        let tools = recorded.as_array().unwrap().iter();
        let names = tools.map(|tool| tool["name"].clone());
        // This one only got a new argument.
        names
            .filter(|name| name != "kangentic_register_project")
            .collect()
    });
    &TOOLS
}

#[tokio::test(flavor = "multi_thread")]
async fn each_caller_gets_the_newer_tools_it_may_use() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "newer/place-tools-of-callers") {
        let scene: Value = case.argument(0);
        let served = Served::start(&scene).await;
        let mut lists = Vec::new();
        for post in scene["posts"].as_array().unwrap() {
            let asked = message("tools/list", &json!({}));
            let answer = served.post(post[0].as_str().unwrap(), &asked).await;
            let body: Value = serde_json::from_str(&answer.body).unwrap();
            let names = body["result"]["tools"].as_array().unwrap().iter();
            let names = names.map(|tool| tool["name"].clone());
            let newer = names.filter(|name| place_tools().contains(name));
            lists.push(newer.collect::<Vec<_>>());
        }
        served.server.close();
        case.assert_returns(&lists);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn each_caller_gets_what_the_original_gives_it() {
    plays("server-callers", |_| json!("told")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_of_a_tasks_agent_means_the_board_of_that_task() {
    plays("newer/calls-of-callers", |_| json!("told")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn each_caller_is_told_about_the_tools_it_has() {
    plays("newer/server-instructions-of-callers", Value::clone).await;
}

async fn plays(recording: &str, words: fn(&Value) -> Value) {
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        let scene: Value = case.argument(0);
        let served = Served::start(&scene).await;
        let mut answers = Vec::new();
        for post in scene["posts"].as_array().unwrap() {
            let asked = &post[1];
            let mut body = json!({ "jsonrpc": "2.0", "id": 1 });
            body.as_object_mut()
                .unwrap()
                .extend(asked.as_object().unwrap().clone());
            let mut answer = Value::Null;
            for _ in 0..post[2].as_u64().unwrap_or(1) {
                served.log.take();
                answer = short(
                    &served
                        .post(post[0].as_str().unwrap(), &body.to_string())
                        .await,
                    words,
                );
            }
            let mut log = served.log.take();
            log.retain(|entry| entry.get("read").is_none());
            if recording == "server-callers" {
                // 0.74.0 had one board for each project. The newer recording of these calls has it.
                for facts in log.iter_mut().filter_map(|entry| entry.get_mut("facts")) {
                    facts.as_object_mut().unwrap().remove("ownBoardTaskId");
                }
            }
            answer["log"] = json!(log);
            answers.push(answer);
        }
        served.server.close();
        let listeners = served.changes.receiver_count();
        case.assert_returns(&json!({ "answers": answers, "listeners": listeners }));
    }
}

fn running() -> Value {
    json!({ "sessions": { "own": { "task": "task-1", "project": OWN }, "mate": { "project": OWN } } })
}

/// `mcp-http-server-steering-lifecycle.test.ts`: a request after the first must not start the counts anew, and a
/// server that closed lets go of the messages that wait.
#[tokio::test(flavor = "multi_thread")]
async fn all_requests_share_the_messages_that_wait_until_the_server_closes() {
    let served = Served::start(&running()).await;
    assert!(served.server.sends().is_none(), "nobody called yet");
    served.post(&format!("{OWN}/own"), HELLO).await;
    let sends = served.server.sends().unwrap();
    served.post(&format!("{OWN}/mate"), HELLO).await;
    assert!(Arc::ptr_eq(&sends, &served.server.sends().unwrap()));

    let call = json!({
        "name": "kangentic_send_session_message",
        "arguments": { "sessionId": "own", "message": "Go.", "deliverWhen": "idle" },
    });
    let mut busy = running();
    busy["sessions"]["own"]["state"] = json!("thinking");
    let served = Served::start(&busy).await;
    served
        .post(&format!("{OWN}/mate"), &message("tools/call", &call))
        .await;
    let sends = served.server.sends().unwrap();
    assert_eq!(sends.pending_for("own"), 1);
    served.server.close();
    assert_eq!(sends.pending_for("own"), 0);
}

/// `mcp-http-server-track-feature-used.test.ts`: a client that connects is counted, a call is not.
#[tokio::test(flavor = "multi_thread")]
async fn counts_a_client_that_connects() {
    let list = message("tools/list", &json!({}));
    let bodies = [
        (HELLO.to_owned(), 1),
        (format!("[{HELLO}]"), 1),
        (format!("[{list},{HELLO}]"), 1),
        (list, 0),
        ("null".to_owned(), 0),
        ("[null]".to_owned(), 0),
        ("{".to_owned(), 0),
    ];
    for caller in ["own", "answer-1", "workflow-w-1"] {
        for (body, count) in &bodies {
            // It counts once a day, so each has an app of its own.
            let served = Served::start(&running()).await;
            served.post(&format!("{OWN}/{caller}"), body).await;
            let expected = vec![json!(["feature_used", { "feature": "mcp_server" }]); *count];
            assert_eq!(served.counted.take(), expected, "{caller}: {body}");
        }
    }
}

/// A request whose projects cannot be read is a failure, and no project that is not there.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_whose_projects_cannot_be_read_fails_and_is_reported() {
    let mut scene = running();
    scene["projectsFail"] = json!(true);
    let served = Served::start(&scene).await;
    let answer = served.post(&format!("{OWN}/own"), HELLO).await;
    assert_eq!(answer.status, 500, "{}", answer.body);
    let report = json!({
        "reporter": "mcp_request", "error": "Error", "tags": { "stage": "request" }, "detailTags": {},
    });
    assert_eq!(served.log.take(), [report]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_address_nobody_can_read_fails_and_is_reported() {
    let served = Served::start(&running()).await;
    let answer = served.post_to("//[bad", HELLO).await;
    assert_eq!(answer.status, 500, "{}", answer.body);
    let report = json!({
        "reporter": "mcp_request", "error": "TypeError", "tags": { "stage": "request" }, "detailTags": {},
    });
    assert_eq!(served.log.take(), [report]);
}

/// The Knowledge Graph shows the searches of an answer, so they have to carry the chat they are of.
#[tokio::test(flavor = "multi_thread")]
async fn tells_the_knowledge_graph_what_an_answer_searched_for() {
    let served = Served::start(&running()).await;
    let heard = Arc::new(Mutex::new(Vec::new()));
    let listener = {
        let heard = Arc::clone(&heard);
        move |event: &kangentic_agent_mcp_http::tools::answer_searches::AnswerSearchEvent| {
            lock(&heard).push(event.query.clone());
        }
    };
    let watch = served.answers.watch("answer-1", listener, None);
    let search = json!({ "name": "kangentic_search", "arguments": { "query": "login" } });
    for caller in ["answer-1", "answer-2", "own", "workflow-w-1"] {
        let answer = served
            .post(&format!("{OWN}/{caller}"), &message("tools/call", &search))
            .await;
        assert_eq!(answer.status, 200, "{caller}: {}", answer.body);
    }
    watch.stop();
    assert_eq!(*lock(&heard), ["login"]);
}

/// Saves a page's text and a screenshot's copy as the caller at `address` would, and gives their paths.
async fn saved_by(scene: &Value, address: &str) -> (Result<String, String>, Option<String>) {
    let served = Served::start(scene).await;
    served.post(address, HELLO).await;
    let captures = lock(&served.captures).take().unwrap();
    let saved = captures
        .save(CapturePrefix::Dom, "html", b"<p>".to_vec())
        .await;
    let shot = Screenshot {
        image: ScreenshotImage::Inline {
            base64: "aGk=".to_owned(),
        },
        format: ImageFormat::Png,
        byte_length: 2,
        width: 1,
        height: 1,
        viewport_width: 1.0,
        viewport_height: 1.0,
        device_scale_factor: 1.0,
        pixels_per_css_pixel: 1.0,
        metrics_available: true,
        scale: 1.0,
        full_page: false,
        element_clip: None,
        retries: 0,
        note: None,
    };
    let copy = captures
        .copy_screenshot(CapturePrefix::Screenshot, &shot)
        .await;
    let folder = |file: String| file.rsplit_once('/').unwrap().0.to_owned();
    (
        saved
            .map(|saved| folder(saved.file_path))
            .map_err(|error| error.to_string()),
        copy.unwrap().map(|copy| folder(copy.file_path)),
    )
}

/// `mcp-http-server-browser-scope.test.ts`: an agent reads its captures back without a prompt only from its own
/// folder, and an agent on a host cannot read them from this computer at all.
#[tokio::test(flavor = "multi_thread")]
async fn a_capture_goes_to_the_folder_of_its_caller() {
    let worktree = "/repos/kangentic/.kangentic/worktrees/7";
    let mut scene = running();
    scene["devtools"] = json!(true);
    scene["sessions"]["own"]["cwd"] = json!(worktree);
    let shared = "/repos/kangentic/.kangentic/captures/shared";
    let folders = [
        (
            format!("{OWN}/own"),
            format!("{worktree}/.kangentic/captures/own"),
        ),
        (OWN.to_owned(), shared.to_owned()),
    ];
    for (address, folder) in folders {
        let (saved, copy) = saved_by(&scene, &address).await;
        assert_eq!(saved, Ok(folder.clone()));
        assert_eq!(copy, Some(format!("{folder}/copies")));
    }

    scene["remote"] = json!(true);
    let (saved, copy) = saved_by(&scene, &format!("{OWN}/own")).await;
    // Its host cannot be reached.
    assert!(saved.is_err(), "{saved:?}");
    assert_eq!(copy, None);
}
