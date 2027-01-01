//! What OpenCode's CLI and its servers answer.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget};
use kangentic_agent_common::utility_process::off_main_exec::{ExecCommand, ExecError};
use kangentic_agent_opencode::opencode::*;
use kangentic_agent_opencode::store::TimeWindow;
use kangentic_shared_types::{
    AgentExecutionServer, AgentExecutionServerAuth, Number, ResolvedExecutionTarget, Secret,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

use crate::bench::{Bench, distro_target, printed, variables};
use crate::fake_server::FakeServer;
use crate::load;
use crate::support::{TestDatabase, store_access};

#[test]
fn reads_what_the_cli_lists() {
    for case in load("opencode-detected-versions") {
        case.assert_returns(&parse_open_code_version(&case.argument::<String>(0)));
    }
    for case in load("opencode-models") {
        case.assert_returns(&parse_open_code_models(&case.argument::<String>(0)));
    }
    for case in load("opencode-catalogs") {
        case.assert_returns(&parse_open_code_catalog(&case.argument::<String>(0)));
    }
    for case in load("opencode-inventories") {
        let catalog = parse_open_code_catalog(&case.argument::<String>(1));
        case.assert_returns(&open_code_v2_inventory(
            &case.argument::<String>(0),
            &catalog,
        ));
    }
    for case in load("opencode-safe-session-ids") {
        case.assert_returns(&is_open_code_session_id(&case.argument::<String>(0)));
    }
    for case in load("opencode-session-lists") {
        case.assert_returns(&parse_open_code_session_list(&case.argument::<String>(0)));
    }
    for case in load("opencode-session-args") {
        let is_version_2 = case.argument(0);
        case.assert_returns(&json!([
            distro_session_list_args(is_version_2),
            distro_session_export_args(SESSION, is_version_2),
        ]));
    }
}

/// The plugin is JavaScript that the app ships as it is, so its own words are recorded: `catalogEntries` of models whose
/// settings, headers and variants hold a key.
#[test]
fn the_catalog_of_the_plugin_names_models_and_holds_no_key() {
    let catalogs = load("opencode-catalogs").into_iter();
    let written: Vec<String> = catalogs
        .map(|case| case.argument(0))
        .filter(|text: &String| text.contains("keyed/"))
        .collect();
    let [written] = &written[..] else {
        unreachable!("one catalog of the plugin: {written:?}");
    };
    assert!(!written.contains("key-of-the-user"), "{written}");
    let models = parse_open_code_catalog(written);
    let models: Vec<_> = models
        .iter()
        .map(|model| (model.id.as_str(), model.variants.join(" ")))
        .collect();
    let expected = [("keyed/big-fast", "high"), ("keyed/small", "")];
    assert_eq!(
        models,
        expected.map(|(id, variants)| (id, variants.to_owned()))
    );
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    since_ms: Option<Number>,
    until_ms: Option<Number>,
}

fn entries(messages: &[OpenCodeRemoteMessageEntry]) -> Value {
    let messages = messages
        .iter()
        .map(|message| json!({ "info": message.info, "parts": message.parts }));
    messages.collect()
}

#[test]
fn reads_an_export() {
    for case in load("opencode-exports") {
        let messages = parse_open_code_export(&case.argument::<String>(0));
        let windows: Vec<Window> = case.argument(1);
        let windows = windows.into_iter().map(|Window { since_ms, until_ms }| {
            let window = TimeWindow { since_ms, until_ms };
            json!([
                open_code_export_tool_counts(&messages, window),
                open_code_export_tool_result_tokens(&messages, window),
            ])
        });
        case.assert_returns(&json!([
            entries(&messages),
            open_code_export_usage(&messages),
            windows.collect::<Value>(),
        ]));
    }
    for case in load("opencode-export-parts") {
        let messages: Vec<OpenCodeRemoteMessageEntry> = case.argument(0);
        let starts: Vec<u64> = case.argument(1);
        let parts = starts.into_iter().map(|start| {
            let part = open_code_export_from(&messages, start);
            json!([
                part.messages.len(),
                part.first_position,
                part.total_position
            ])
        });
        case.assert_returns(&parts.collect::<Value>());
    }
}

fn named(headers: RequestHeaders) -> Map<String, Value> {
    headers
        .into_iter()
        .map(|(name, value)| (name, value.into()))
        .collect()
}

#[test]
fn talks_to_a_server() {
    for case in load("opencode-server-versions") {
        case.assert_returns(&open_code_server_major_version(&case.argument::<String>(0)));
    }
    for case in load("opencode-auth-headers") {
        let auth: AgentExecutionServerAuth = case.argument(0);
        case.assert_returns(&json!([
            named(open_code_auth_headers(&auth)),
            named(open_code_v2_auth_headers(&auth)),
        ]));
    }
    for case in load("opencode-server-urls") {
        case.assert_returns(&trim_trailing_slash(&case.argument::<String>(0)));
    }
    for case in load("opencode-v2-server-messages") {
        let now = Number::from(1_798_081_200_000_i64);
        case.assert_returns(&map_open_code_v2_messages(
            &case.argument::<Vec<Value>>(0),
            now,
        ));
    }
}

#[derive(Deserialize)]
struct PartRow {
    message_id: String,
    data: String,
}

#[derive(Deserialize)]
struct MessageRow {
    id: String,
    time_created: Number,
    data: String,
}

#[test]
fn finds_a_submitted_text() {
    for case in load("opencode-submitted") {
        let messages: Vec<MessageRow> = case.argument(0);
        let parts: Vec<PartRow> = case.argument(1);
        let messages: Vec<_> = messages
            .into_iter()
            .map(|row| OpenCodeMessageRow {
                id: row.id,
                time_created: row.time_created,
                data: row.data,
            })
            .collect();
        let parts: Vec<_> = parts
            .into_iter()
            .map(|row| OpenCodePartRow {
                message_id: row.message_id,
                data: row.data,
            })
            .collect();
        let text: String = case.argument(2);
        case.assert_returns(&find_open_code_submitted_text(
            &messages,
            &parts,
            &text,
            case.argument(3),
        ));
    }
    for case in load("opencode-submitted-messages") {
        let messages: Vec<OpenCodeRemoteMessageEntry> = case.argument(0);
        let text: String = case.argument(1);
        case.assert_returns(&find_open_code_submitted_text_in_messages(
            &messages,
            &text,
            case.argument(2),
        ));
    }
    for case in load("opencode-submitted-stored") {
        let database = TestDatabase::holding(&case.argument::<Vec<String>>(0));
        let store = OpenCodeStore::new(store_access(), Platform::Linux);
        let text: String = case.argument(1);
        let sent_at = Number::from(2000);
        case.assert_returns(&store.holds_submitted_text(&database.path(), SESSION, &text, sent_at));
    }
}

const SESSION: &str = "ses_2349b5c91ffeKd6qajuUTR4clq";
const URL: &str = "http://10.0.0.5:4096/";
const AS_OPENCODE: &str = "Basic b3BlbmNvZGU6aHVudGVyMg==";
const AS_ALICE: &str = "Basic YWxpY2U6aHVudGVyMg==";
const PAGE: &str = "<!doctype html>";

fn auth(username: &str, password: &str) -> AgentExecutionServerAuth {
    AgentExecutionServerAuth::Basic {
        username: username.to_owned(),
        password: Secret(password.to_owned()),
    }
}

fn server(auth: AgentExecutionServerAuth) -> AgentExecutionServer {
    AgentExecutionServer {
        url: Some(URL.to_owned()),
        auth,
    }
}

fn alice() -> AgentExecutionServer {
    server(auth("alice", "hunter2"))
}

fn target(directory: Option<&str>) -> ResolvedExecutionTarget {
    ResolvedExecutionTarget {
        url: URL.to_owned(),
        auth: auth("alice", "hunter2"),
        working_directory: directory.map(str::to_owned),
    }
}

fn no_server() -> ResolvedExecutionTarget {
    ResolvedExecutionTarget {
        url: String::new(),
        ..target(None)
    }
}

fn sign_in(request: &kangentic_boards_shared::outside::HttpRequest) -> Option<&str> {
    let header = request
        .headers
        .iter()
        .find(|(name, _)| name == "Authorization");
    header.map(|(_, value)| value.as_str())
}

fn unreachable_because(reason: &str) -> Value {
    json!({ "reachable": false, "reason": reason })
}

fn fixture(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn info_2() -> Value {
    fixture(include_str!(
        "../../../../../../../tests/fixtures/opencode-v2/server-info.json"
    ))
}

fn health_1() -> Value {
    fixture(include_str!(
        "../../../../../../../tests/fixtures/opencode-v2/opencode1-global-health.json"
    ))
}

async fn probe_1(http: &FakeServer, server: &AgentExecutionServer) -> Value {
    serde_json::to_value(probe_open_code_server(http, server).await).unwrap()
}

async fn probe_2(http: &FakeServer, server: &AgentExecutionServer) -> Value {
    serde_json::to_value(probe_open_code_v2_server(http, server).await).unwrap()
}

#[tokio::test(start_paused = true)]
async fn tests_the_connection_to_an_open_code_1() {
    let http = FakeServer::default();
    http.answers(200, &health_1());
    let answer_1 = json!({ "reachable": true, "version": "1.18.31" });
    assert_eq!(probe_1(&http, &alice()).await, answer_1);
    let asked = http.asked();
    assert_eq!(asked[0].url, "http://10.0.0.5:4096/global/health");
    assert_eq!(sign_in(&asked[0]), Some(AS_ALICE));

    let no_version = json!({ "healthy": true, "version": 1 });
    let refused = "Authentication failed - check the username and password";
    let other = "The server did not answer as an OpenCode server";
    let mismatch = "The server runs OpenCode 2.2.5, and the local OpenCode is version 1";
    let opencode = || server(auth("opencode", "hunter2"));

    http.answers(200, &no_version);
    let answer = probe_1(&http, &alice()).await;
    assert_eq!(answer.get("reachable"), Some(&Value::Bool(true)));
    assert_eq!(answer.get("version").and_then(Value::as_str), None);
    http.asked();

    for (status, body, reason) in [
        (503, json!({}), "Server responded with HTTP 503"),
        (
            200,
            json!({ "healthy": false }),
            "Server reported unhealthy",
        ),
        (200, json!({ "healthy": 0 }), "Server reported unhealthy"),
        (200, json!([]), "Server reported unhealthy"),
        (
            200,
            json!(null),
            "Cannot read properties of null (reading 'healthy')",
        ),
        (401, json!({}), refused),
        (403, json!({}), refused),
    ] {
        http.answers(status, &body);
        assert_eq!(
            probe_1(&http, &opencode()).await,
            unreachable_because(reason)
        );
        assert_eq!(http.asked().len(), 1);
    }

    http.is_down();
    assert_eq!(
        probe_1(&http, &alice()).await,
        unreachable_because("fetch failed")
    );
    http.answers_after(Duration::from_secs(11), 200, "{}");
    let late = "The operation was aborted due to timeout";
    assert_eq!(probe_1(&http, &alice()).await, unreachable_because(late));
    http.answers_after(Duration::from_secs(9), 200, health_1().to_string());
    assert_eq!(probe_1(&http, &alice()).await, answer_1);
    http.asked();

    // An OpenCode 2 knows only its own user, and answers other routes with its web page.
    for (status, body) in [(200, PAGE), (401, "{}")] {
        http.prints(status, body).answers(200, &info_2());
        assert_eq!(
            probe_1(&http, &alice()).await,
            unreachable_because(mismatch)
        );
        let asked = http.asked();
        assert_eq!(asked[1].url, "http://10.0.0.5:4096/api/info");
        assert_eq!(sign_in(&asked[1]), Some(AS_OPENCODE));
    }
    for (status, body) in [
        (404, json!({})),
        (200, json!({ "version": "1.2.0" })),
        (200, json!({})),
    ] {
        http.prints(200, PAGE).answers(status, &body);
        assert_eq!(probe_1(&http, &alice()).await, unreachable_because(other));
    }
    http.prints(200, PAGE).prints(200, PAGE);
    assert_eq!(probe_1(&http, &alice()).await, unreachable_because(other));
    http.answers(401, &json!({})).is_down();
    assert_eq!(probe_1(&http, &alice()).await, unreachable_because(refused));
    http.asked();
    for nobody in [AgentExecutionServerAuth::None, auth("alice", "")] {
        http.prints(200, PAGE).answers(200, &info_2());
        probe_1(&http, &server(nobody)).await;
        assert_eq!(sign_in(&http.asked()[1]), None);
    }
}

#[tokio::test]
async fn refuses_an_address_that_is_none() {
    let http = FakeServer::default();
    let at = |url: Option<&str>| AgentExecutionServer {
        url: url.map(str::to_owned),
        auth: AgentExecutionServerAuth::None,
    };
    let bad = "Failed to parse URL from nowhere/global/health";
    let signed = "Request cannot be constructed from a URL that includes credentials: http://a:b@host/global/health";
    for (url, reason) in [
        (None, "No server URL configured"),
        (Some(""), "No server URL configured"),
        (Some("nowhere"), bad),
        (Some("http://a:b@host"), signed),
    ] {
        assert_eq!(probe_1(&http, &at(url)).await, unreachable_because(reason));
        let reason = reason.replace("/global/health", "/api/info");
        assert_eq!(probe_2(&http, &at(url)).await, unreachable_because(&reason));
    }
    assert_eq!(http.asked().len(), 0);
}

#[tokio::test]
async fn tests_the_connection_to_an_open_code_2() {
    let http = FakeServer::default();
    http.answers(200, &info_2());
    let answer = json!({ "reachable": true, "version": "2.2.5" });
    assert_eq!(probe_2(&http, &alice()).await, answer);
    let asked = http.asked();
    assert_eq!(asked[0].url, "http://10.0.0.5:4096/api/info");
    assert_eq!(sign_in(&asked[0]), Some(AS_OPENCODE));

    let wrong = "Authentication failed - check the password";
    let other = "The server did not answer as an OpenCode 2 server";
    let mismatch = "The server runs OpenCode 1.18.31, and the local OpenCode is version 2";
    let opencode = || server(auth("opencode", "hunter2"));
    let nobody = || server(AgentExecutionServerAuth::None);

    http.answers(200, &json!({ "version": "next" }));
    assert_eq!(
        probe_2(&http, &alice()).await,
        json!({ "reachable": true, "version": "next" })
    );
    for (server, status, reason) in [
        (alice(), 500, "Server responded with HTTP 500"),
        (alice(), 404, "Server responded with HTTP 404"),
        (opencode(), 401, wrong),
        (nobody(), 401, "The server requires a password"),
        (
            self::server(auth("", "")),
            403,
            "The server requires a password",
        ),
    ] {
        http.answers(status, &json!({}));
        assert_eq!(probe_2(&http, &server).await, unreachable_because(reason));
    }
    http.is_down();
    assert_eq!(
        probe_2(&http, &alice()).await,
        unreachable_because("fetch failed")
    );
    http.asked();

    // An OpenCode 1 has no such route, and a user of its own.
    for (status, body) in [
        (200, PAGE),
        (401, "{}"),
        (403, "{}"),
        (200, r#"{"version":"1.4.0"}"#),
    ] {
        http.prints(status, body).answers(200, &health_1());
        assert_eq!(
            probe_2(&http, &alice()).await,
            unreachable_because(mismatch)
        );
        let asked = http.asked();
        assert_eq!(asked[1].url, "http://10.0.0.5:4096/global/health");
        assert_eq!(sign_in(&asked[1]), Some(AS_ALICE));
    }
    http.prints(200, PAGE).answers(200, &health_1());
    probe_2(&http, &nobody()).await;
    assert_eq!(sign_in(&http.asked()[1]), None);
    for body in ["{}", r#"{"version":"1.4.0"}"#, PAGE, "null"] {
        http.prints(200, body).answers(404, &json!({}));
        assert_eq!(probe_2(&http, &alice()).await, unreachable_because(other));
    }
    http.answers(401, &json!({})).answers(401, &json!({}));
    assert_eq!(probe_2(&http, &alice()).await, unreachable_because(wrong));
    let version_2 = json!({ "healthy": true, "version": "2.0.0" });
    http.answers(401, &json!({})).answers(200, &version_2);
    assert_eq!(probe_2(&http, &alice()).await, unreachable_because(wrong));
    http.asked();
}

#[tokio::test]
async fn reads_the_messages_of_an_open_code_1_server() {
    let http = FakeServer::default();
    let message = json!({ "info": { "id": "m1", "role": "user" }, "parts": [{ "type": "text", "text": "hi" }] });
    http.answers(200, &json!([message, null, { "info": {} }]));
    let messages = fetch_open_code_session_messages(&http, &target(None), "ses/a b").await;
    assert_eq!(entries(&messages), json!([message]));
    let asked = http.asked();
    assert_eq!(
        asked[0].url,
        "http://10.0.0.5:4096/session/ses%2Fa%20b/message"
    );
    assert_eq!(sign_in(&asked[0]), Some(AS_ALICE));

    http.answers(500, &json!([message]))
        .answers(200, &json!({ "data": [] }))
        .prints(200, PAGE)
        .is_down();
    for _ in 0..4 {
        let messages = fetch_open_code_session_messages(&http, &target(None), SESSION).await;
        assert!(messages.is_empty());
    }
    let nowhere = fetch_open_code_session_messages(&http, &no_server(), SESSION).await;
    assert!(nowhere.is_empty());
    assert_eq!(http.asked().len(), 4);
}

#[tokio::test]
async fn makes_a_session_on_an_open_code_2_server() {
    let bench = Bench::new(Platform::Linux, variables([]));
    let (http, client) = (&bench.server, &*bench.services.http);
    let made = json!({ "data": { "id": "ses_server1" } });
    for (directory, body) in [
        (
            Some("/home/dev/project"),
            r#"{"location":{"directory":"/home/dev/project"}}"#,
        ),
        (Some(""), "{}"),
        (None, "{}"),
    ] {
        http.answers(200, &made);
        let session = create_open_code_v2_session(client, &target(directory)).await;
        assert_eq!(session.as_deref(), Some("ses_server1"));
        let asked = http.asked();
        assert_eq!(asked[0].url, "http://10.0.0.5:4096/api/session");
        assert_eq!(asked[0].body.as_deref(), Some(body));
        assert_eq!(sign_in(&asked[0]), Some(AS_OPENCODE));
        assert!(
            asked[0]
                .headers
                .contains(&("content-type".to_owned(), "application/json".to_owned()))
        );
    }
    http.answers(401, &made)
        .answers(200, &json!({ "data": { "id": "" } }))
        .answers(200, &json!({ "data": { "id": 7 } }))
        .answers(200, &json!({}))
        .prints(200, PAGE)
        .is_down();
    for _ in 0..6 {
        assert_eq!(
            create_open_code_v2_session(client, &target(None)).await,
            None
        );
    }
    assert_eq!(
        create_open_code_v2_session(client, &no_server()).await,
        None
    );
    assert_eq!(http.asked().len(), 6);
}

fn ids(messages: &[Value]) -> Vec<&str> {
    messages
        .iter()
        .filter_map(|message| message["id"].as_str())
        .collect()
}

#[tokio::test(start_paused = true)]
async fn reads_the_messages_of_an_open_code_2_server_page_by_page() {
    let pages = fixture(include_str!(
        "../../../../../../../tests/fixtures/opencode-v2/session-messages-desc-pages.json"
    ));
    let pages = pages.as_array().unwrap();
    let ascending = fixture(include_str!(
        "../../../../../../../tests/fixtures/opencode-v2/session-messages-asc.json"
    ));
    let http = FakeServer::default();
    let whole = OpenCodeV2Paging::default();
    let read = |paging| {
        let http = &http;
        async move { fetch_open_code_v2_session_messages(http, &target(None), "ses x", paging).await }
    };

    for page in pages {
        http.answers(200, page);
    }
    let all = read(whole).await;
    assert!(all.complete);
    assert_eq!(
        ids(&all.messages),
        ids(ascending["data"].as_array().unwrap())
    );
    let asked = http.asked();
    assert_eq!(asked.len(), 3);
    let base = "http://10.0.0.5:4096/api/session/ses%20x/message";
    assert_eq!(asked[0].url, format!("{base}?order=desc&limit=100"));
    let next = pages[0]["cursor"]["next"].as_str().unwrap();
    let next = kangentic_shared_domain::js::encode_uri_component(next);
    assert_eq!(asked[1].url, format!("{base}?limit=100&cursor={next}"));
    assert_eq!(sign_in(&asked[0]), Some(AS_OPENCODE));

    let newest: Vec<Value> = pages[0]["data"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .cloned()
        .collect();
    http.answers(200, &pages[0]);
    let part = read(OpenCodeV2Paging { budget: 1, ..whole }).await;
    assert_eq!((part.messages, part.complete), (newest.clone(), false));
    assert_eq!(http.asked().len(), 1);

    http.answers(200, &pages[0]).answers(200, &pages[1]);
    let part = read(OpenCodeV2Paging {
        max_pages: 2,
        ..whole
    })
    .await;
    assert!(!part.complete);
    assert_eq!(http.asked().len(), 2);

    // What came before a page that failed is kept.
    http.answers(200, &pages[0]).answers(500, &json!({}));
    let part = read(whole).await;
    assert_eq!((part.messages, part.complete), (newest, false));
    http.asked();

    let one = |next: Value| json!({ "data": [{ "id": "msg_1", "type": "user", "text": "hello" }], "cursor": { "previous": null, "next": next } });
    for (body, complete) in [
        (one(Value::Null), true),
        (one(json!("")), true),
        (json!({ "data": [], "cursor": { "next": "c1" } }), true),
        (json!({ "data": [] }), true),
        (json!({ "data": "x" }), false),
        (Value::Null, false),
    ] {
        http.answers(200, &body);
        assert_eq!(read(whole).await.complete, complete, "{body}");
        assert_eq!(http.asked().len(), 1);
    }
    http.answers(404, &json!({})).is_down();
    assert_eq!(read(whole).await, OpenCodeV2SessionMessages::default());
    assert_eq!(read(whole).await, OpenCodeV2SessionMessages::default());
    let nowhere = fetch_open_code_v2_session_messages(&http, &no_server(), SESSION, whole).await;
    assert_eq!(nowhere, OpenCodeV2SessionMessages::default());
    assert_eq!(http.asked().len(), 2);

    let hurried = |seconds| OpenCodeV2Paging {
        deadline: Duration::from_secs(seconds),
        ..whole
    };
    assert!(read(hurried(0)).await.messages.is_empty());
    assert_eq!(http.asked().len(), 0);
    // The second page gets what is left of the time.
    let slow = one(json!("c1")).to_string();
    http.answers_after(Duration::from_secs(3), 200, slow.clone())
        .answers_after(Duration::from_secs(3), 200, slow);
    let part = read(hurried(5)).await;
    assert_eq!((ids(&part.messages), part.complete), (vec!["msg_1"], false));
    assert_eq!(http.asked().len(), 2);

    // Without limits of the caller's: 20 pages, 10 seconds for each, 30 for all.
    let more = one(json!("c1")).to_string();
    let answers_each_after = |seconds, pages| {
        for _ in 0..pages {
            http.answers_after(Duration::from_secs(seconds), 200, more.clone());
        }
    };
    for (seconds, pages, messages) in [(0, 20, 20), (9, 4, 3), (11, 1, 0)] {
        answers_each_after(seconds, pages);
        let part = read(whole).await;
        assert_eq!((part.messages.len(), part.complete), (messages, false));
        assert_eq!(http.asked().len(), pages);
    }
}

#[tokio::test]
async fn stops_at_the_page_that_fills_the_budget() {
    let http = FakeServer::default();
    // Two UTF-16 units, and four bytes.
    let message = json!({ "id": "\u{1f680}" });
    let length = message.to_string().encode_utf16().count() as u64;
    let page = json!({ "data": [message], "cursor": { "next": "c1" } });
    for (budget, pages) in [(length, 1), (length + 1, 2), (2 * length, 2)] {
        for _ in 0..pages {
            http.answers(200, &page);
        }
        let paging = OpenCodeV2Paging {
            budget,
            ..OpenCodeV2Paging::default()
        };
        let read = fetch_open_code_v2_session_messages(&http, &target(None), SESSION, paging).await;
        assert_eq!((read.messages.len(), http.asked().len()), (pages, pages));
    }
}

/// The command lines a bench ran, as text.
fn command_lines(bench: &Bench) -> Vec<String> {
    let asked = std::mem::take(&mut *bench.programs.asked.lock().unwrap());
    let lines = asked.into_iter().map(|request| match request.command {
        ExecCommand::Line(line) => line,
        ExecCommand::File { file, args } => format!("{file} {}", args.join(" ")),
    });
    lines.collect()
}

fn failed() -> ExecError {
    ExecError::Other("it failed".to_owned())
}

#[tokio::test]
async fn asks_a_cli_for_its_models() {
    let verbose = "a/one\n{\n \"name\": \"One\"\n}\nb/two\n";
    for (platform, cli, line) in [
        (
            Platform::Linux,
            "/usr/bin/opencode",
            "/usr/bin/opencode models --verbose",
        ),
        (
            Platform::Windows,
            r"C:\cli\opencode.cmd",
            r#""C:\cli\opencode.cmd" models --verbose"#,
        ),
    ] {
        let bench = Bench::new(platform, variables([]));
        let discovery = OpenCodeDiscovery::new(bench.services.clone());
        let answers = [printed(verbose), printed(""), Err(failed())];
        bench.programs.answers.lock().unwrap().extend(answers);
        let models = discovery.models(cli, Some("1.18.31")).await.unwrap();
        assert_eq!(models.models, ["a/one", "b/two"]);
        assert_eq!(command_lines(&bench), [line]);
        assert_eq!(discovery.models(cli, None).await, None);
        assert_eq!(discovery.models(cli, None).await, None);
    }
}

#[tokio::test]
async fn asks_an_open_code_2_with_the_plugin_that_writes_a_catalog() {
    let bench = Bench::new(Platform::Linux, variables([("PATH", "/usr/bin")]));
    let plugin = "/app/plugins/opencode/kangentic-activity-v2.mjs";
    bench.disk.put(plugin, "// the plugin");
    let discovery = OpenCodeDiscovery::new(bench.services.clone());
    let answers = [printed("stub/a\nstub/b\n"), Err(failed())];
    bench.programs.answers.lock().unwrap().extend(answers);
    let models = discovery.models("/usr/bin/opencode", Some("v2.4.5")).await;
    assert_eq!(models.unwrap().models, ["stub/a", "stub/b"]);
    let asked = bench.programs.asked.lock().unwrap().remove(0);
    let home = bench.services.answers.answer_home_directory();
    assert_eq!(asked.options.cwd.as_deref(), Some(home.as_str()));
    let environment = asked.options.env.unwrap();
    assert_eq!(environment["PATH"], "/usr/bin");
    let catalog = &environment["KANGENTIC_OPENCODE_CATALOG_PATH"];
    assert!(catalog.ends_with("/opencode-catalog.json"), "{catalog}");
    assert!(!catalog.starts_with(&home), "{catalog}");
    let installed = format!("{home}/.opencode/plugins/kangentic-activity/index.js");
    assert!(bench.disk.files().contains_key(&installed));
    assert_eq!(
        discovery.models("/usr/bin/opencode", Some("v2.4.5")).await,
        None
    );
}

#[tokio::test]
async fn asks_a_cli_whether_it_takes_a_model() {
    let bench = Bench::new(Platform::Linux, variables([]));
    let discovery = OpenCodeDiscovery::new(bench.services.clone());
    for (help, takes) in [
        (Ok("  -m, --model        model to use\n"), true),
        (Ok("  --model <id>\n"), true),
        (Ok("  -m <id>\n"), true),
        (Ok("Usage: opencode\n  -h, --help    Show help\n"), false),
        (Err(failed()), false),
    ] {
        let answer = help.and_then(printed);
        bench.programs.answers.lock().unwrap().push_back(answer);
        let found = discovery
            .capabilities("/usr/bin/opencode", Some("1.18.31"))
            .await;
        let found = serde_json::to_value(found).unwrap();
        assert_eq!(
            found,
            json!({ "supportsModelOverride": takes, "effortLevels": [] })
        );
        assert_eq!(command_lines(&bench), ["/usr/bin/opencode --help"]);
    }
    let found = discovery
        .capabilities("/usr/bin/opencode", Some("v2.2.5"))
        .await;
    assert_eq!(
        serde_json::to_value(found).unwrap(),
        json!({ "supportsModelOverride": true, "effortLevels": [], "sessionEffortFollowsModel": true })
    );
    assert!(command_lines(&bench).is_empty());
}

/// The distro's own OpenCode is asked, and gets no plugin and no catalog.
#[tokio::test]
async fn asks_the_cli_of_a_distro_for_its_models() {
    let cli = r"\\wsl.localhost\Ubuntu\usr\bin\opencode";
    let bench = Bench::new(Platform::Windows, variables([]));
    bench.disk.put(
        "/app/plugins/opencode/kangentic-activity-v2.mjs",
        "// the plugin",
    );
    bench.programs.have_a_distro("");
    let discovery = OpenCodeDiscovery::new(bench.services.clone());
    let answers = [
        printed("a/one\nb/two\n"),
        printed("stub/a\n"),
        printed("  --model <id>\n"),
    ];
    bench.programs.answers.lock().unwrap().extend(answers);
    let before = bench.disk.files();
    let models = discovery.models(cli, Some("1.18.31")).await;
    assert_eq!(models.unwrap().models, ["a/one", "b/two"]);
    let models = discovery.models(cli, Some("v2.4.5")).await;
    assert_eq!(models.unwrap().models, ["stub/a"]);
    let found = discovery.capabilities(cli, Some("1.18.31")).await;
    assert_eq!(found.supports_model_override, Some(true));
    assert_eq!(bench.disk.files(), before);
    let asked = command_lines(&bench);
    for (line, args) in asked
        .iter()
        .zip(["models --verbose", "models --standalone", "--help"])
    {
        assert!(line.contains(" -d Ubuntu "), "{line}");
        assert!(
            line.ends_with(&format!("/usr/bin/opencode {args}")),
            "{line}"
        );
    }
    assert_eq!(asked.len(), 3);
}

#[tokio::test]
async fn lists_no_models_for_a_distro_it_cannot_read() {
    let cli = r"\\wsl.localhost\Ubuntu\usr\bin\opencode";
    let bench = Bench::new(Platform::Windows, variables([]));
    bench.programs.have_no_distro();
    let discovery = OpenCodeDiscovery::new(bench.services.clone());
    for version in ["1.18.31", "v2.4.5"] {
        assert_eq!(discovery.models(cli, Some(version)).await, None);
    }
    let found = discovery.capabilities(cli, Some("1.18.31")).await;
    assert_eq!(found.supports_model_override, Some(false));
    assert!(command_lines(&bench).is_empty());
}

fn inventory(models: &[&str]) -> OpenCodeModelInventory {
    OpenCodeModelInventory {
        models: models.iter().map(|&model| model.to_owned()).collect(),
        display_names: models
            .iter()
            .map(|&model| (model.to_owned(), format!("Name of {model}")))
            .collect(),
        effort_levels_by_model: None,
    }
}

/// Lets the tasks the cache started finish.
async fn settle() {
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
}

const CLI: &str = "/usr/local/bin/opencode";

#[tokio::test]
async fn keeps_the_models_of_a_cli() {
    let cache = OpenCodeModelInventoryCache::default();
    let changes = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&changes);
    cache.on_changed(Arc::new(move || {
        counted.fetch_add(1, Ordering::Relaxed);
    }));
    let (send, receive) = oneshot::channel();
    let first = cache.inventory_for(CLI, false, || async { receive.await.unwrap() });
    assert_eq!(first.await, None);
    settle().await;
    assert_eq!(changes.load(Ordering::Relaxed), 0);
    assert_eq!(cache.display_name("a/one"), None);
    send.send(Some(inventory(&["a/one"]))).unwrap();
    settle().await;
    assert_eq!(changes.load(Ordering::Relaxed), 1);
    assert_eq!(
        cache.inventory_of(CLI).as_deref(),
        Some(&inventory(&["a/one"]))
    );
    assert_eq!(cache.inventory_of("/other/opencode"), None);
    assert_eq!(
        cache.display_name("a/one").as_deref(),
        Some("Name of a/one")
    );
    assert_eq!(cache.display_name("a/missing"), None);

    // A list that is here and fresh is not read again.
    let reads = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&reads);
    let kept = cache.inventory_for(CLI, false, move || async move {
        counted.fetch_add(1, Ordering::Relaxed);
        None
    });
    assert_eq!(kept.await.as_deref(), Some(&inventory(&["a/one"])));
    settle().await;
    assert_eq!(reads.load(Ordering::Relaxed), 0);
    // The same list is no change.
    cache.mark_stale();
    let same = cache.inventory_for(CLI, false, || async { Some(inventory(&["a/one"])) });
    assert_eq!(same.await.as_deref(), Some(&inventory(&["a/one"])));
    settle().await;
    assert_eq!(changes.load(Ordering::Relaxed), 1);

    let forced = cache.inventory_for(CLI, true, || async { Some(inventory(&["a/new"])) });
    assert_eq!(forced.await.as_deref(), Some(&inventory(&["a/new"])));
    let kept = cache.inventory_for(CLI, true, || async { None });
    assert_eq!(kept.await.as_deref(), Some(&inventory(&["a/new"])));
    cache.mark_stale();
    let kept = cache.inventory_for(CLI, true, || async { None });
    assert_eq!(kept.await.as_deref(), Some(&inventory(&["a/new"])));
    assert_eq!(
        cache.inventory_of(CLI).as_deref(),
        Some(&inventory(&["a/new"]))
    );
    assert_eq!(changes.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn reads_the_models_once_for_everyone_who_waits() {
    let cache = OpenCodeModelInventoryCache::default();
    let (send, receive) = oneshot::channel();
    let first = cache.inventory_for(CLI, true, || async { receive.await.unwrap() });
    let reads = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&reads);
    let second = cache.inventory_for(CLI, true, move || async move {
        counted.fetch_add(1, Ordering::Relaxed);
        None
    });
    let answer = async {
        settle().await;
        send.send(Some(inventory(&["a/one"]))).unwrap();
    };
    let (first, second, ()) = tokio::join!(first, second, answer);
    assert_eq!(first, second);
    assert_eq!(first.as_deref(), Some(&inventory(&["a/one"])));
    assert_eq!(reads.load(Ordering::Relaxed), 0);

    // A read somebody overtook answers whoever waits for it, and is not kept.
    let cache = OpenCodeModelInventoryCache::default();
    let (send, receive) = oneshot::channel();
    let overtaken = cache.inventory_for(CLI, true, || async { receive.await.unwrap() });
    let overtaking = async {
        settle().await;
        cache.mark_stale();
        send.send(Some(inventory(&["a/old"]))).unwrap();
    };
    let (overtaken, ()) = tokio::join!(overtaken, overtaking);
    assert_eq!(overtaken.as_deref(), Some(&inventory(&["a/old"])));
    assert_eq!(cache.inventory_of(CLI), None);
}

#[tokio::test]
async fn reads_the_models_of_each_cli_for_itself() {
    let cache = OpenCodeModelInventoryCache::default();
    let (send, receive) = oneshot::channel();
    let first = cache.inventory_for(CLI, true, || async { receive.await.unwrap() });
    let second = async {
        settle().await;
        let models = || async { Some(inventory(&["b/two"])) };
        let answer = cache.inventory_for("/other/opencode", true, models);
        // It waits for no other program's list.
        let answer = tokio::time::timeout(Duration::from_secs(10), answer).await;
        send.send(Some(inventory(&["a/one"]))).unwrap();
        answer.unwrap()
    };
    let (first, second) = tokio::join!(first, second);
    assert_eq!(first.as_deref(), Some(&inventory(&["a/one"])));
    assert_eq!(second.as_deref(), Some(&inventory(&["b/two"])));
}

fn in_distro(distro: &str, cli: &str) -> CliTarget {
    let target = distro_target(cli);
    let CliPlace::Wsl(mut place) = target.place().clone() else {
        unreachable!("a distro is one")
    };
    distro.clone_into(&mut place.distro);
    CliTarget::new(CliPlace::Wsl(place), cli)
}

#[tokio::test]
async fn asks_each_cli_of_a_distro_for_its_version_once() {
    let bench = Bench::new(Platform::Windows, variables([]));
    let sessions = DistroSessions::new(Arc::clone(&bench.services.targets), Platform::Windows);
    let versions = HashMap::from([
        (("Ubuntu", "/opt/opencode"), "1.14.25"),
        (("Debian", "/opt/opencode"), "opencode v2.2.5"),
        (("Ubuntu", "/opt/opencode2"), " v2.2.5\n"),
    ]);
    let runs = Mutex::new(0);
    for _ in 0..2 {
        for (&(distro, cli), &version) in &versions {
            let target = in_distro(distro, cli);
            let answer = sessions.is_version_2_by(&target, || {
                *runs.lock().unwrap() += 1;
                async move { Some(version.to_owned()) }
            });
            assert_eq!(answer.await, Some(version.contains("v2")));
        }
    }
    assert_eq!(*runs.lock().unwrap(), 3);
    sessions.forget_versions();
    let ubuntu = in_distro("Ubuntu", "/opt/opencode");
    assert_eq!(
        sessions.is_version_2_by(&ubuntu, || async { None }).await,
        None
    );
    let again = sessions.is_version_2_by(&ubuntu, || async { Some("2.0".to_owned()) });
    assert_eq!(again.await, Some(true));
}

const PROJECT: &str = r"C:\Users\dev\project";

#[tokio::test]
async fn asks_the_cli_of_a_distro_for_its_sessions() {
    let bench = Bench::new(Platform::Windows, variables([]));
    let sessions = DistroSessions::new(Arc::clone(&bench.services.targets), Platform::Windows);
    let target = in_distro("Ubuntu", "/home/dev/.opencode/bin/opencode");
    let user = json!({ "info": { "id": "m", "role": "user" }, "parts": [{ "type": "text", "text": "hi" }] });
    let answers = [
        Err(failed()),
        Err(failed()),
        printed("opencode v2.2.5"),
        printed(&json!([{ "id": SESSION, "directory": "/mnt/c/work", "created": 1 }]).to_string()),
        printed(&json!({ "messages": [user] }).to_string()),
        Err(failed()),
    ];
    bench.programs.answers.lock().unwrap().extend(answers);
    // Neither is asked for while the version cannot be read.
    assert!(sessions.sessions(&target, PROJECT).await.is_empty());
    assert!(sessions.export(&target, SESSION, PROJECT).await.is_empty());
    let asked = command_lines(&bench);
    assert!(
        asked.len() == 2 && asked.iter().all(|line| line.ends_with(" --version")),
        "{asked:?}"
    );

    let found = sessions.sessions(&target, PROJECT).await;
    assert_eq!(found[0].id, SESSION);
    let messages = sessions.export(&target, SESSION, PROJECT).await;
    assert_eq!(entries(&messages), json!([user]));
    assert!(sessions.export(&target, SESSION, PROJECT).await.is_empty());
    let asked = command_lines(&bench);
    assert!(
        asked[1].ends_with("session list --format json -n 25 --standalone"),
        "{asked:?}"
    );
    assert!(
        asked[2].ends_with(&format!("session export {SESSION} --standalone")),
        "{asked:?}"
    );
    assert!(
        asked[2].contains("/home/dev/.opencode/bin/opencode"),
        "{asked:?}"
    );
    // An id that could be an option is never an argument.
    assert!(sessions.export(&target, "--help", PROJECT).await.is_empty());
    assert!(command_lines(&bench).is_empty());
}

#[tokio::test(start_paused = true)]
async fn waits_for_the_session_a_distro_terminal_makes() {
    let bench = Bench::new(Platform::Windows, variables([]));
    let sessions = DistroSessions::new(Arc::clone(&bench.services.targets), Platform::Windows);
    let target = in_distro("Ubuntu", "/opt/opencode");
    let own = "/mnt/c/Users/dev/project";
    let listed = |rows: &[(&str, &str, i64)]| {
        let rows = rows
            .iter()
            .map(|(id, directory, created)| json!({ "id": id, "directory": directory, "created": created }));
        printed(&rows.collect::<Value>().to_string())
    };
    let spawned = 1_000_000;
    let run = |answers: Vec<_>| {
        bench.programs.answers.lock().unwrap().extend(answers);
        sessions.capture_session_id(&target, PROJECT, spawned)
    };
    let first = run(vec![
        printed("1.14.25"),
        listed(&[
            ("ses_other", "/mnt/c/Users/dev/elsewhere", spawned + 1_000),
            ("ses_before", own, spawned - 5_001),
            ("ses_after", own, spawned + 30_001),
            ("ses_older", own, spawned - 5_000),
            (SESSION, "/mnt/c/USERS/dev/Project/", spawned + 2_000),
            ("ses_same_time", own, spawned + 2_000),
        ]),
    ])
    .await;
    assert_eq!(first.as_deref(), Some(SESSION));
    for created in [spawned - 5_000, spawned + 30_000] {
        let edge = run(vec![listed(&[("ses_edge", own, created)])]).await;
        assert_eq!(edge.as_deref(), Some("ses_edge"));
    }

    let started = tokio::time::Instant::now();
    let later = run(vec![
        listed(&[]),
        Err(failed()),
        listed(&[("--help", own, spawned)]),
        listed(&[("ses_late", own, spawned)]),
    ])
    .await;
    assert_eq!(later.as_deref(), Some("ses_late"));
    assert_eq!(started.elapsed(), Duration::from_secs(3));

    let started = tokio::time::Instant::now();
    assert_eq!(run((0..10).map(|_| listed(&[])).collect()).await, None);
    assert_eq!(started.elapsed(), Duration::from_secs(9));

    // Only a drive of Windows has no case.
    let in_linux = |directory| {
        let listing = (0..10).map(|_| listed(&[("ses_linux", directory, spawned)]));
        bench.programs.answers.lock().unwrap().extend(listing);
        let project = r"\\wsl.localhost\Ubuntu\home\dev\Project";
        sessions.capture_session_id(&target, project, spawned)
    };
    assert_eq!(in_linux("/home/dev/project").await, None);
    let same = in_linux("/home/dev/Project/").await;
    assert_eq!(same.as_deref(), Some("ses_linux"));
}
