//! The headless runs of the OpenCode adapter, against programs that print what a test told them to.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::hooks::wsl_hook_transport::McpServerLaunch;
use kangentic_agent_launch::answer::AnswerStreamEvent;
use kangentic_agent_launch::hooks::KangenticMcpServer;
use kangentic_agent_opencode::opencode::*;
use kangentic_agent_opencode::spawn::{AnswerOptions, AnswerRetrieval};
use serde_json::{Value, json};

use crate::bench::{Bench, Started, printed, variables};
use crate::load;

const CLI: &str = "/usr/local/bin/opencode";
const SESSION: &str = "ses_f19901e1fffekSE4Do8fuQuTEb";

fn server(value: &Value) -> Option<KangenticMcpServer> {
    let text = |name: &str| value[name].as_str().unwrap().to_owned();
    match value["kind"].as_str()? {
        "http" => Some(KangenticMcpServer::Http {
            url: text("url"),
            token: text("token"),
        }),
        _ => Some(KangenticMcpServer::Stdio {
            launch: McpServerLaunch {
                command: text("command"),
                args: serde_json::from_value(value["args"].clone()).unwrap(),
            },
            token_env: text("tokenEnv"),
            token: text("token"),
        }),
    }
}

#[test]
fn builds_a_run_as_the_original() {
    for case in load("opencode-answer-args") {
        let text = |index| case.argument::<Option<String>>(index);
        let (model, effort, version) = (text(0), text(1), text(2));
        case.assert_returns(&open_code_answer_args(
            model.as_deref(),
            effort.as_deref(),
            version.as_deref(),
        ));
    }
    for case in load("opencode-delete-args") {
        case.assert_returns(&open_code_session_delete_args(
            &case.argument::<String>(0),
            case.argument(1),
        ));
    }
    for case in load("opencode-answer-config") {
        let server = server(&case.argument(0));
        case.assert_returns(&open_code_answer_config(server.as_ref(), case.argument(1)));
    }
}

/// What a run prints that answers `text` in `session`.
fn answer(session: &str, text: &str) -> String {
    let part =
        json!({ "type": "text", "sessionID": session, "part": { "type": "text", "text": text } });
    let start = json!({ "type": "step_start", "sessionID": session, "part": {} });
    format!("{start}\n{part}\n")
}

/// An OpenCode of this version, whose runs print these texts.
fn adapter(version: &str, prints: &[String]) -> (Bench, OpenCodeAdapter) {
    let bench = Bench::new(Platform::Linux, variables([("PATH", "/usr/bin")]));
    bench.disk.put(CLI, "");
    bench
        .programs
        .answers
        .lock()
        .unwrap()
        .push_back(printed(version));
    let prints = prints.iter().map(|text| (text.clone(), 0));
    bench.replays.prints.lock().unwrap().extend(prints);
    let adapter = OpenCodeAdapter::new(bench.services.clone());
    (bench, adapter)
}

fn started(bench: &Bench) -> Vec<Arc<Started>> {
    bench.replays.started.lock().unwrap().clone()
}

fn config(run: &Started) -> Option<Value> {
    let text = run.options.env.get("OPENCODE_CONFIG_CONTENT")?;
    Some(serde_json::from_str(text).unwrap())
}

fn is_send<T: Send>(future: T) -> T {
    future
}

/// `opencode-session-delete.test.ts`
#[tokio::test]
async fn deletes_the_session_of_an_answer() {
    let (bench, adapter) = adapter("v2.4.5", &[answer(SESSION, "Four."), String::new()]);
    let options = AnswerOptions {
        effort: Some("high"),
        ..AnswerOptions::default()
    };
    let run = adapter.answer_from_context(
        "2 + 2?".to_owned(),
        CLI,
        "/work",
        Some("stub/model"),
        options,
    );
    assert_eq!(is_send(run).await.unwrap(), "Four.");
    let started = started(&bench);
    let [run, delete] = &*started else {
        unreachable!("{} programs", started.len())
    };
    assert_eq!(run.stdin(), "2 + 2?");
    assert_eq!(run.options.cwd.as_deref(), Some("/work"));
    assert_eq!((&*run.command, &*delete.command), (CLI, CLI));
    let args = "run --agent plan --format json --standalone --archived --model stub/model#high";
    assert_eq!(run.args.join(" "), args);
    let denied = config(run).unwrap();
    assert_eq!(denied["permissions"].as_array().unwrap().len(), 2);
    assert_eq!(delete.args, ["session", "delete", SESSION, "--standalone"]);
    assert_eq!(delete.options.cwd.as_deref(), Some("/work"));
    assert_eq!(config(delete), None);
}

#[tokio::test]
async fn an_open_code_1_gets_no_config_and_names_a_task() {
    let (bench, adapter) = adapter(
        "1.18.31",
        &[answer(SESSION, "\"Fix the login\"\n"), String::new()],
    );
    let title = adapter.summarize(
        "The login fails",
        CLI,
        "/work",
        None,
        AnswerOptions::default(),
    );
    assert_eq!(is_send(title).await.unwrap(), "Fix the login");
    let started = started(&bench);
    assert_eq!(
        started[0].args.join(" "),
        "run --agent plan --format json --pure"
    );
    assert!(started[0].stdin().contains("The login fails"));
    assert_eq!(config(&started[0]), None);
    assert_eq!(started[1].args, ["session", "delete", SESSION]);
}

#[tokio::test]
async fn deletes_nothing_when_the_id_is_none() {
    for id in ["ses_a b", "ses_a;b", "../ses", "--x=1", "ses\"a", ""] {
        let (bench, adapter) = adapter("v2.4.5", &[answer(id, "Four.")]);
        let run = adapter.answer_from_context(
            "?".to_owned(),
            CLI,
            "/work",
            None,
            AnswerOptions::default(),
        );
        assert_eq!(run.await.unwrap(), "Four.");
        assert_eq!(started(&bench).len(), 1, "{id}");
    }
}

/// A run that failed leaves a session too.
#[tokio::test]
async fn deletes_the_session_of_a_run_that_failed() {
    let (bench, adapter) = adapter("v2.4.5", &[]);
    let failed =
        json!({ "type": "error", "sessionID": SESSION, "error": { "message": "No credits" } });
    let prints = [(format!("{failed}\n"), 0), (String::new(), 0)];
    bench.replays.prints.lock().unwrap().extend(prints);
    let run =
        adapter.answer_from_context("?".to_owned(), CLI, "/work", None, AnswerOptions::default());
    let error = run.await.unwrap_err();
    assert!(error.to_string().contains("No credits"), "{error}");
    assert_eq!(started(&bench).len(), 2);
}

#[tokio::test]
async fn reaches_the_apps_search_and_tells_what_it_reads() {
    let tool = json!({ "type": "tool_use", "sessionID": SESSION, "part": { "type": "tool", "tool": "kangentic_search", "state": { "status": "completed" } } });
    let text = format!("{tool}\n{}", answer(SESSION, "Found."));
    let (bench, adapter) = adapter("v2.4.5", &[text, String::new()]);
    let heard: Arc<Mutex<Vec<AnswerStreamEvent>>> = Arc::default();
    let hear = Arc::clone(&heard);
    let options = AnswerOptions {
        retrieval: Some(AnswerRetrieval {
            url: "http://127.0.0.1:4100/mcp/p",
            token: "token-7d20",
        }),
        on_event: Some(Box::new(move |event| hear.lock().unwrap().push(event))),
        ..AnswerOptions::default()
    };
    let run = adapter.answer_from_context("?".to_owned(), CLI, "/work", None, options);
    assert_eq!(run.await.unwrap(), "Found.");
    let entry = &config(&started(&bench)[0]).unwrap()["mcp"]["kangentic"];
    assert_eq!(entry["url"], "http://127.0.0.1:4100/mcp/p");
    assert_eq!(entry["headers"]["X-Kangentic-Token"], "token-7d20");
    assert_eq!(heard.lock().unwrap().len(), 2, "{heard:?}");
}

/// Counts the inboxes that are open.
struct Inbox(Arc<AtomicUsize>);

impl Drop for Inbox {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Runs an answer that may search, in a distro on a network of its own. Its tools are reached through a folder, whose
/// path comes back.
async fn run_in_a_distro(run_directory: Option<&str>) -> (Bench, String) {
    let mut bench = Bench::new(Platform::Windows, variables([]));
    bench.programs.have_a_distro("");
    let folders: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
    let open = Arc::new(AtomicUsize::new(0));
    let (seen, opened) = (Arc::clone(&folders), Arc::clone(&open));
    bench.services.start_hook_inbox = Arc::new(move |folder, events| {
        seen.lock()
            .unwrap()
            .push((folder.to_owned(), events.to_owned()));
        opened.fetch_add(1, Ordering::Relaxed);
        Box::new(Inbox(Arc::clone(&opened)))
    });
    let answers = [printed("v2.4.5"), printed("v2.4.5")];
    bench.programs.answers.lock().unwrap().extend(answers);
    let prints = [(answer(SESSION, "Four."), 0), (String::new(), 0)];
    bench.replays.prints.lock().unwrap().extend(prints);
    let adapter = OpenCodeAdapter::new(bench.services.clone());
    let options = AnswerOptions {
        retrieval: Some(AnswerRetrieval {
            url: "http://127.0.0.1:4100/mcp/p",
            token: "token-7d20",
        }),
        run_directory,
        ..AnswerOptions::default()
    };
    let cli = r"\\wsl.localhost\Ubuntu\usr\bin\opencode";
    let run = adapter.answer_from_context("?".to_owned(), cli, r"C:\work", None, options);
    assert_eq!(is_send(run).await.unwrap(), "Four.");
    let folders = folders.lock().unwrap().clone();
    let [(folder, events)] = &*folders else {
        unreachable!("{} inboxes", folders.len())
    };
    assert_eq!(*events, Platform::Windows.join(&[folder, "events.jsonl"]));
    assert_eq!(open.load(Ordering::Relaxed), 0);
    let started = started(&bench);
    assert_eq!(started.len(), 2);
    let command = |run: &Started| format!("{} {}", run.command, run.args.join(" "));
    assert!(
        command(&started[0]).contains("/usr/bin/opencode"),
        "{}",
        command(&started[0])
    );
    assert!(
        command(&started[1]).contains(SESSION),
        "{}",
        command(&started[1])
    );
    (bench, folder.clone())
}

#[tokio::test]
async fn gives_a_run_in_a_distro_a_folder_for_its_tool_calls() {
    let holds = |bench: &Bench, folder: &str| {
        let files = bench.disk.files();
        files.keys().any(|path| path.starts_with(folder))
    };
    // The app's own folder goes with the run, and the caller's stays.
    let (bench, folder) = run_in_a_distro(None).await;
    assert!(folder.starts_with("C:/Temp/"), "{folder}");
    assert!(!holds(&bench, &folder));
    let (bench, folder) = run_in_a_distro(Some("C:/runs/run-1")).await;
    assert_eq!(folder, "C:/runs/run-1");
    assert!(holds(&bench, &folder));
}
