//! Reading the list of models from `codex app-server`, and keeping it: `tests/unit/codex-model-catalog.test.ts`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use kangentic_agent_codex::codex::app_server_rpc::AppServerError;
use kangentic_agent_codex::codex::model_catalog::*;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_print::CliRuns;
use kangentic_agent_common::process::{ChildEvent, NodeError};
use serde_json::{Value, json};

use crate::Computer;
use crate::fake_disk::FakeDisk;
use crate::outside::{AppServers, detection_of, failed, pretend_programs};

const CODEX: &str = "/bin/codex";
const SECOND: Duration = Duration::from_secs(1);

fn entry(model: &str) -> Value {
    let efforts = json!([{ "reasoningEffort": "low" }, { "reasoningEffort": "high" }]);
    json!({ "model": model, "displayName": model.to_uppercase(), "supportedReasoningEfforts": efforts })
}

/// Answers `initialize`, and each `model/list` with what `list` says to its params.
fn listing(list: impl Fn(&Value) -> Value) -> impl Fn(&str, &Value) -> Vec<Value> {
    move |method, params| match method {
        "initialize" => vec![json!({ "result": {} })],
        "model/list" => vec![list(params)],
        _ => Vec::new(),
    }
}

/// A list of one page with one model.
fn one_model() -> Value {
    json!({ "result": { "data": [entry("model-a")], "nextCursor": null } })
}

fn runs_on(
    computer: &Computer,
    reply: impl Fn(&str, &Value) -> Vec<Value> + Send + Sync + 'static,
) -> (Arc<CliRuns>, AppServers) {
    let platform = computer.machine.platform;
    let (off_main, _) = pretend_programs(platform, |_| failed("not-started"));
    let servers = AppServers::played_by(&off_main, reply);
    let targets = Arc::clone(&detection_of(computer, Arc::clone(&off_main)).targets);
    let runs = CliRuns::new(off_main, targets, Arc::clone(&computer.disk) as _, platform);
    (Arc::new(runs), servers)
}

/// What one read gives, and the app-server it asked.
async fn read_from(
    reply: impl Fn(&str, &Value) -> Vec<Value> + Send + Sync + 'static,
) -> (
    Result<Option<CodexModelCatalog>, AppServerError>,
    AppServers,
) {
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    let (runs, servers) = runs_on(&computer, reply);
    let catalog = read_codex_model_catalog(&runs, &computer.machine, CODEX, None).await;
    (catalog, servers)
}

#[tokio::test]
async fn follows_the_pages_of_the_list_and_stops_the_server() {
    let (catalog, servers) = read_from(listing(|params| {
        if params["cursor"] == "page-2" {
            json!({ "result": { "data": [entry("second")], "nextCursor": null } })
        } else {
            json!({ "result": { "data": [entry("first")], "nextCursor": "page-2" } })
        }
    }))
    .await;
    assert_eq!(catalog.unwrap().unwrap().models, ["first", "second"]);
    let server = &servers.started()[0];
    assert_eq!(
        (server.command.as_str(), &server.args[..]),
        (CODEX, &["app-server".to_owned()][..])
    );
    assert_eq!(server.options.cwd.as_deref(), Some("/tmp"));
    assert!(
        server.options.env.is_empty(),
        "the list is the account's own"
    );
    let client = json!({ "name": "kangentic", "title": "Kangentic", "version": "0" });
    let sent = [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "clientInfo": client } }),
        json!({ "jsonrpc": "2.0", "method": "initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "model/list", "params": { "includeHidden": false } }),
        json!({ "jsonrpc": "2.0", "id": 3, "method": "model/list", "params": { "includeHidden": false, "cursor": "page-2" } }),
    ];
    assert_eq!(server.messages(), sent);
    assert!(server.is_stopped());
}

#[tokio::test]
async fn says_which_request_failed() {
    let refused = || json!({ "error": { "code": -32600, "message": "not available" } });
    let (catalog, servers) = read_from(listing(move |_| refused())).await;
    assert_eq!(catalog.unwrap_err().to_string(), "model/list failed");
    assert!(servers.started()[0].is_stopped());

    let (catalog, servers) = read_from(move |_, _| vec![refused()]).await;
    assert_eq!(catalog.unwrap_err().to_string(), "initialize failed");
    assert_eq!(servers.started()[0].methods(), ["initialize"]);
    assert!(servers.started()[0].is_stopped());
}

#[tokio::test]
async fn asks_for_five_pages_at_most() {
    let more = |_: &Value| json!({ "result": { "data": [entry("same")], "nextCursor": "more" } });
    let (catalog, servers) = read_from(listing(more)).await;
    assert_eq!(catalog.unwrap().unwrap().models, ["same"]);
    let methods = servers.started()[0].methods();
    assert_eq!(
        methods
            .iter()
            .filter(|method| *method == "model/list")
            .count(),
        5
    );
}

#[tokio::test]
async fn skips_what_is_not_the_answer() {
    let (catalog, servers) = read_from(|method, params| {
        let mut replies = vec![json!({ "method": "remoteControl/status/changed", "params": {} })];
        replies.extend(listing(|_| one_model())(method, params));
        replies
    })
    .await;
    assert_eq!(catalog.unwrap().unwrap().models, ["model-a"]);
    assert_eq!(servers.started()[0].methods().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn gives_up_on_a_server_that_does_not_answer() {
    let (catalog, servers) = read_from(|_, _| Vec::new()).await;
    assert_eq!(catalog.unwrap_err().to_string(), "timed out");
    assert!(servers.started()[0].is_stopped());
}

#[tokio::test]
async fn says_how_a_server_ended() {
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    let (runs, servers) = runs_on(&computer, |_, _| Vec::new());
    let ended = |end: fn(&crate::outside::AppServerRun)| {
        let read = read_codex_model_catalog(&runs, &computer.machine, CODEX, None);
        let servers = servers.clone();
        async move {
            let ends = async { end(servers.started().last().unwrap()) };
            let (catalog, ()) = tokio::join!(read, ends);
            catalog.unwrap_err().to_string()
        }
    };
    assert_eq!(
        ended(|server| server.exits(1)).await,
        "app-server exited before answering"
    );
    let not_found = ended(|server| {
        server.tell(ChildEvent::Failed(NodeError {
            message: "spawn codex ENOENT".to_owned(),
            code: Some("ENOENT".to_owned()),
        }));
    });
    assert_eq!(not_found.await, "spawn codex ENOENT");
}

#[tokio::test]
async fn shares_one_read_between_the_files_npm_makes() {
    let computer = Computer::with(FakeDisk::default(), Platform::Windows);
    let (runs, servers) = runs_on(&computer, listing(|_| one_model()));
    let cache = CodexModelCatalogCache::new(computer.machine.clone(), runs);
    cache.start(r"C:\Users\dev\npm\codex.cmd", None, false);
    cache.settle(SECOND).await;
    cache.start(r"C:\Users\dev\npm\codex.ps1", None, false);
    assert_eq!(servers.started().len(), 1);
    let catalog = cache.catalog_for(r"C:\Users\dev\npm\codex.ps1").unwrap();
    assert_eq!(catalog.models, ["model-a"]);
    assert!(cache.is_settled(r"C:\Users\dev\npm\codex"));
    assert_eq!(cache.catalog_for("/bin/other"), None);
    assert_eq!(cache.wait("/bin/other", SECOND).await, None);
}

#[tokio::test(start_paused = true)]
async fn a_slow_read_lands_for_the_next_caller() {
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    let (runs, servers) = runs_on(&computer, |_, _| Vec::new());
    let cache = CodexModelCatalogCache::new(computer.machine.clone(), runs);
    cache.start(CODEX, None, false);
    cache.start(CODEX, None, true);
    assert_eq!(cache.wait(CODEX, Duration::from_millis(5)).await, None);
    cache.settle(Duration::from_millis(5)).await;
    assert!(!cache.is_settled(CODEX));

    let server = Arc::clone(&servers.started()[0]);
    let answer = |id: u32, result: Value| {
        let line = json!({ "id": id, "result": result }).to_string();
        // A line can come in pieces.
        let (start, end) = line.split_at(9);
        server.tell(ChildEvent::Stdout(start.as_bytes().to_vec()));
        server.tell(ChildEvent::Stdout(format!("{end}\r\n").into_bytes()));
    };
    answer(1, json!({}));
    answer(2, one_model()["result"].clone());
    let catalog = cache.wait(CODEX, SECOND).await.unwrap();
    assert_eq!(catalog.models, ["model-a"]);
    assert_eq!(servers.started().len(), 1);
    assert_eq!(cache.display_name_of("model-a").as_deref(), Some("MODEL-A"));
    assert_eq!(cache.display_name_of("model-z"), None);
}

#[tokio::test]
async fn reads_again_when_the_list_is_old_or_a_refresh_is_asked_for() {
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    let (runs, servers) = runs_on(&computer, listing(|_| one_model()));
    let cache = CodexModelCatalogCache::new(computer.machine.clone(), runs);
    let minute = 60_000;
    // After this long, a refresh that is forced or not, makes this many reads in all.
    for (later, force, reads) in [
        (0, false, 1),
        (59_000, true, 1),
        (1_000, true, 2),
        (11 * 60 * minute, false, 2),
        (2 * 60 * minute, false, 3),
    ] {
        computer.clock.move_by(later);
        cache.start(CODEX, None, force);
        cache.wait(CODEX, SECOND).await;
        assert_eq!(servers.started().len(), reads, "{later} ms later");
    }
}

#[tokio::test]
async fn keeps_the_last_list_through_a_read_that_gives_none() {
    const LISTS: u8 = 0;
    const FAILS: u8 = 1;
    const NO_LIST: u8 = 2;
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    let answers = Arc::new(AtomicU8::new(LISTS));
    let now = Arc::clone(&answers);
    let (runs, servers) = runs_on(
        &computer,
        listing(move |_| match now.load(Ordering::SeqCst) {
            LISTS => one_model(),
            FAILS => json!({ "error": "offline" }),
            _ => json!({ "result": { "items": [] } }),
        }),
    );
    let cache = CodexModelCatalogCache::new(computer.machine.clone(), runs);
    let read_after = async |later: i64, force: bool| {
        computer.clock.move_by(later);
        cache.start(CODEX, None, force);
        let models = cache.wait(CODEX, SECOND).await.unwrap().models.clone();
        assert_eq!(models, ["model-a"]);
        servers.started().len()
    };
    assert_eq!(read_after(0, false).await, 1);
    answers.store(FAILS, Ordering::SeqCst);
    assert_eq!(read_after(60_000, true).await, 2);
    assert_eq!(read_after(FAILED_READ_RETRY_MS - 1, false).await, 2);
    // One that failed is asked again after five minutes, and one with no list only when it is old.
    answers.store(NO_LIST, Ordering::SeqCst);
    assert_eq!(read_after(1, false).await, 3);
    assert_eq!(read_after(CATALOG_TTL_MS - 1, false).await, 3);
    assert_eq!(read_after(1, false).await, 4);
}

#[tokio::test(start_paused = true)]
async fn gives_the_older_list_while_a_new_read_is_slow() {
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    let answers = Arc::new(AtomicU8::new(1));
    let now = Arc::clone(&answers);
    let list = listing(|_| one_model());
    let (runs, servers) = runs_on(&computer, move |method, params| {
        if now.load(Ordering::SeqCst) == 1 {
            list(method, params)
        } else {
            Vec::new()
        }
    });
    let cache = CodexModelCatalogCache::new(computer.machine.clone(), runs);
    cache.start(CODEX, None, false);
    cache.settle(SECOND).await;
    answers.store(0, Ordering::SeqCst);
    computer.clock.move_by(60_000);
    cache.start(CODEX, None, true);
    let list = cache.wait(CODEX, Duration::from_millis(5)).await.unwrap();
    assert_eq!(
        (&list.models[..], servers.started().len()),
        (&["model-a".to_owned()][..], 2)
    );
    assert!(!cache.is_settled(CODEX));
}
