//! The runs of Qwen that its adapter starts, played by the tests, and what it reads around a session.

use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectOptions;
use kangentic_agent_common::agent::cli::cli_target::to_stored_cli_target;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::conversation::{CallWindow, RunTranscriptInput, TranscriptPageRead};
use kangentic_agent_qwen_code::QwenAdapter;
use kangentic_shared_types::SubmissionContext;
use serde_json::{Value, json};

use crate::bench::{Bench, failed, printed, variables};
use crate::support::{first_page, place_of};

const ID: &str = "6f0c1a52-4c1e-4b6e-9d7f-0a1b2c3d4e5f";
const HELP: &str =
    "  -m, --model              Model  [string]\n  -p, --prompt             Prompt\n";
const CHATS: &str = "/home/dev/.qwen/projects/-work/chats";
/// The same of a Qwen in a distro, for `C:\work`.
const CHATS_IN_DISTRO: &str = "//wsl.localhost/Ubuntu/home/dev/.qwen/projects/-mnt-c-work/chats";

#[tokio::test(start_paused = true)]
async fn titles_a_task() {
    let bench = Bench::new(Platform::Linux, Environment::new());
    let adapter = QwenAdapter::new(bench.services);
    let title = tokio::spawn(async move {
        let asked = adapter.summarize("the task", "/usr/bin/qwen", "/work", Some("m1"));
        asked.await.map_err(|error| error.to_string())
    });
    let run = bench.runs.next().await;
    run.prints("\"Fix the login timeout bug.\"\n");
    run.exits(0);
    assert_eq!(title.await.unwrap().unwrap(), "Fix the login timeout bug");
    assert_eq!(
        (run.command.as_str(), run.cwd.as_deref()),
        ("/usr/bin/qwen", Some("/work"))
    );
    let args = [
        "--output-format",
        "text",
        "--chat-recording=false",
        "--model",
        "m1",
    ];
    assert_eq!(run.args, args);
    assert!(run.written().contains("the task"));
}

#[tokio::test(start_paused = true)]
async fn answers_a_question() {
    let bench = Bench::new(Platform::Linux, Environment::new());
    let adapter = QwenAdapter::new(bench.services);
    let answer = tokio::spawn(async move {
        let asked = adapter.answer_from_context("why?\nsay", "/usr/bin/qwen", "/answers", Some(""));
        asked.await.map_err(|error| error.to_string())
    });
    let run = bench.runs.next().await;
    run.prints("Because.\n");
    run.exits(0);
    assert_eq!(answer.await.unwrap().unwrap(), "Because.");
    let args = [
        "--output-format",
        "text",
        "--approval-mode",
        "plan",
        "--chat-recording=false",
    ];
    assert_eq!(run.args, args);
    assert_eq!(run.written(), "why?\nsay");
}

/// `qwen-capability-discovery.test.ts` and `qwen-capability-discovery-runtime.test.ts`
#[tokio::test]
async fn asks_a_cli_what_it_can_do() {
    let bench = Bench::new(
        Platform::Linux,
        variables([("QWEN_RUNTIME_DIR", "/runtime")]),
    );
    let adapter = QwenAdapter::new(bench.services);
    let chat = |root: &str, project: &str| format!("{root}/projects/{project}/chats/s.jsonl");
    let answered = |model: &str| json!({ "type": "assistant", "model": model }).to_string();
    let measured =
        json!({ "type": "system", "systemPayload": { "uiEvent": { "model": "qwen3-coder-plus" } } })
            .to_string();
    bench.programs.answer(printed(HELP));
    let without_models = adapter.discover_capabilities("/usr/bin/qwen").await;
    assert_eq!(
        json!(without_models),
        json!({ "supportsModelOverride": true, "effortLevels": [] })
    );

    let text = [
        answered("model-b"),
        measured,
        answered("model-b"),
        json!({ "type": "user" }).to_string(),
    ];
    bench.disk.put(&chat("/runtime", "a"), text.join("\n"));
    bench.disk.put(&chat("/runtime", "b"), answered("model-a"));
    bench
        .disk
        .put(&chat("/home/dev/.qwen", "c"), answered("left-in-home"));
    bench.programs.answer(printed(HELP));
    let capabilities = adapter.discover_capabilities("/usr/bin/qwen").await;
    assert_eq!(
        capabilities.models,
        Some(
            ["model-a", "model-b", "qwen3-coder-plus"]
                .map(str::to_owned)
                .into()
        )
    );
    assert_eq!(bench.programs.asked()[0], "/usr/bin/qwen --help");

    for answer in [printed("  --prompt"), Err(failed(1, HELP, ""))] {
        bench.programs.answer(answer);
        let capabilities = adapter.discover_capabilities("/usr/bin/qwen").await;
        assert_eq!(
            json!(capabilities),
            json!({ "supportsModelOverride": false, "effortLevels": [] })
        );
    }
}

/// A Qwen in a distro is asked there, and its models are those of the conversations there.
#[tokio::test]
async fn asks_a_cli_in_a_distro_what_it_can_do() {
    let bench = Bench::new(
        Platform::Windows,
        variables([("QWEN_RUNTIME_DIR", r"C:\runtime")]),
    );
    let answered = |model: &str| json!({ "type": "assistant", "model": model }).to_string();
    bench.disk.put(
        "C:/runtime/projects/a/chats/s.jsonl",
        answered("of-windows"),
    );
    bench.disk.put(
        &format!("{CHATS_IN_DISTRO}/s.jsonl"),
        answered("of-the-distro"),
    );
    bench.programs.answer(printed(HELP));
    let adapter = QwenAdapter::new(bench.services);
    let capabilities = adapter
        .discover_capabilities(r"\\wsl.localhost\Ubuntu\usr\bin\qwen")
        .await;
    assert_eq!(capabilities.models, Some(vec!["of-the-distro".to_owned()]));
    assert_eq!(
        bench.programs.asked(),
        [r"C:\Windows\System32\wsl.exe -d Ubuntu -e env PATH=/usr/bin /usr/bin/qwen --help"]
    );
}

/// `qwen-integration.test.ts`
#[tokio::test]
async fn finds_qwen() {
    let bench = Bench::new(Platform::Linux, Environment::new());
    let adapter = QwenAdapter::new(bench.services);
    let missing = adapter
        .detect(Some("/none/qwen"), DetectOptions::default())
        .await;
    assert!(!missing.found);
    adapter.invalidate_detection_cache();
    bench.disk.put("/custom/qwen", "");
    bench.programs.answer(printed(" 0.25.2\n"));
    let found = adapter
        .detect(Some("/custom/qwen"), DetectOptions::default())
        .await;
    assert_eq!(
        (found.found, found.version.as_deref()),
        (true, Some("0.25.2"))
    );

    let bench = Bench::new(Platform::Linux, Environment::new());
    let program = "/home/dev/.bun/bin/qwen";
    bench.disk.put(program, "");
    bench.programs.answer(printed("0.25.2"));
    let adapter = QwenAdapter::new(bench.services);
    let found = adapter.detect(None, DetectOptions::default()).await;
    assert_eq!((found.found, found.path.as_deref()), (true, Some(program)));
}

/// `ensureTrust` and `onWorktreeRemoved` of the adapter.
#[tokio::test]
async fn readies_a_folder_for_a_launch() {
    let bench = Bench::new(Platform::Linux, Environment::new());
    let settings = "/home/dev/.qwen/settings.json";
    bench
        .disk
        .put(settings, r#"{"security":{"folderTrust":{"enabled":true}}}"#);
    let adapter = QwenAdapter::new(bench.services);
    // Which files git tracks.
    bench.programs.answer(printed(""));
    adapter.ensure_trust("/work", None).await.unwrap();
    let trusted = "/home/dev/.qwen/trustedFolders.json";
    assert!(bench.disk.files()[trusted].contains("\"/work\": \"TRUST_FOLDER\""));
    adapter.on_worktree_removed("/work", None);
    assert!(!bench.disk.files()[trusted].contains("\"/work\""));

    let asked = bench.programs.asked().len();
    adapter
        .ensure_trust(r"C:\shop\app", place_of("host").as_ref())
        .await
        .unwrap();
    assert_eq!(bench.programs.asked().len(), asked);

    bench
        .disk
        .fail("write", trusted, std::io::ErrorKind::PermissionDenied);
    bench
        .disk
        .fail("replace", trusted, std::io::ErrorKind::PermissionDenied);
    assert!(adapter.ensure_trust("/other", None).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn waits_for_the_file_of_a_conversation() {
    let bench = Bench::new(Platform::Linux, Environment::new());
    let adapter = Arc::new(QwenAdapter::new(bench.services));
    let path = format!("{CHATS}/{ID}.jsonl");
    let started_at = tokio::time::Instant::now();
    assert_eq!(
        adapter.locate_session_history_file(ID, "/work", None).await,
        None
    );
    assert_eq!(started_at.elapsed(), Duration::from_secs(5));
    let looking = Arc::clone(&adapter);
    let found =
        tokio::spawn(async move { looking.locate_session_history_file(ID, "/work", None).await });
    tokio::time::sleep(Duration::from_millis(1200)).await;
    bench.disk.put(&path, "");
    assert_eq!(found.await.unwrap(), Some(path));

    // `qwen-ssh-remote.test.ts`: the file of one on a host is not here.
    let started_at = tokio::time::Instant::now();
    let host = place_of("host");
    let elsewhere = adapter.locate_session_history_file(ID, r"C:\shop\app", host.as_ref());
    assert_eq!(elsewhere.await, None);
    assert_eq!(started_at.elapsed(), Duration::ZERO);

    // While a session runs, not even the copy of a host's file is read.
    let live = |target: Option<Value>| {
        let (adapter, target) = (
            Arc::clone(&adapter),
            target.map(|target| serde_json::from_value(target).unwrap()),
        );
        async move {
            adapter
                .locate_live_session_history(ID, "/work", target.as_ref())
                .await
        }
    };
    assert_eq!(live(None).await, Some(format!("{CHATS}/{ID}.jsonl")));
    let host = json!({ "kind": "ssh", "hostId": "h", "home": "/home/dev", "shellName": "bash", "localHome": "/home/dev", "roots": [], "linuxCliPath": "qwen" });
    assert_eq!(live(Some(host)).await, None);
    assert_eq!(started_at.elapsed(), Duration::ZERO);
}

fn answer(call: &str, second: u32, prompt: u32, written: u32) -> String {
    json!({
        "uuid": call, "type": "assistant", "timestamp": format!("2026-06-12T10:00:0{second}.000Z"),
        "message": { "role": "model", "parts": [{ "functionCall": { "id": call, "name": "list_directory", "args": {} } }] },
        "usageMetadata": { "promptTokenCount": prompt, "candidatesTokenCount": written, "totalTokenCount": prompt + written },
    })
    .to_string()
}

/// `qwen-adapter.test.ts`: which file a run reads.
#[tokio::test]
async fn reads_the_conversation_of_a_run() {
    let bench = Bench::new(Platform::Linux, Environment::new());
    let adapter = QwenAdapter::new(bench.services);
    let chat = [answer("c1", 0, 200, 20), answer("c2", 1, 300, 30)].join("\n");
    bench
        .disk
        .put(&format!("{CHATS}/{ID}.jsonl"), format!("{chat}\n"));
    bench
        .disk
        .put("/reported.jsonl", answer("r1", 0, 100, 10) + "\n");
    let input = |transcript_path| RunTranscriptInput {
        transcript_path,
        agent_session_id: Some(ID),
        cwd: Some("/work"),
        place: None,
    };
    let cost = async |path| json!(adapter.transcript_usage(input(path)).await);
    let reported = json!({ "inputTokens": 100, "outputTokens": 10 });
    let whole = json!({ "inputTokens": 500, "outputTokens": 50 });
    assert_eq!(cost(Some("/reported.jsonl")).await, reported);
    assert_eq!(cost(Some("/none.jsonl")).await, whole);
    assert_eq!(cost(None).await, whole);

    let first = CallWindow {
        until_ms: Some(1_781_258_400_500.0),
        ..CallWindow::default()
    };
    let counts = async |window| {
        let counts = adapter.transcript_tool_counts(input(None), window).await;
        json!(counts)["toolCallCount"].clone()
    };
    assert_eq!(counts(first).await, 1);
    assert_eq!(counts(CallWindow::default()).await, 2);
    let tokens = adapter.transcript_tool_result_tokens(input(None), CallWindow::default());
    assert_eq!(json!(tokens.await), json!({}));

    let parsed = adapter.parse_transcript(ID, "/work", None);
    assert_eq!(parsed.entries.len(), 2);
    assert_eq!(parsed.source_path, Some(format!("{CHATS}/{ID}.jsonl")));
    let window = adapter.parse_transcript_window(ID, "/work", 0, 65_536, None);
    assert_eq!(
        (window.entries.len(), window.source_path),
        (2, parsed.source_path)
    );
    let request = first_page();
    let TranscriptPageRead::Page(page) = adapter.read_transcript_page(ID, "/work", &request, None)
    else {
        panic!("no page")
    };
    assert_eq!(page.entries.len(), 2);
    for (id, is_gone) in [(ID, false), ("gone", true)] {
        let reported = format!("{CHATS}/{id}.jsonl");
        assert_eq!(
            adapter.is_conversation_gone(id, &[&reported], "/work", None),
            is_gone
        );
    }
    assert!(
        adapter
            .stat_subagent_transcripts(ID, "/work", None)
            .is_none()
    );
    assert!(
        !adapter
            .parse_subagent_usage(ID, "/work", None)
            .directory_present
    );
}

/// `qwen-command-injection-verifier.test.ts`
#[test]
fn says_whether_qwen_took_a_message() {
    let bench = Bench::new(Platform::Linux, Environment::new());
    let adapter = QwenAdapter::new(bench.services);
    let sent_at = 1_781_258_400_000_i64;
    let injected = |text: &str, sent_at: i64| -> SubmissionContext {
        let context: Value = json!({ "type": "command-injection", "text": text, "agentSessionId": ID, "cwd": "/work", "sentAt": sent_at, "mode": "submitted" });
        serde_json::from_value(context).unwrap()
    };
    assert!(!adapter.was_submitted(&injected("/review", sent_at)));
    let turn = json!({ "type": "user", "provenance": "real_user", "timestamp": "2026-06-12T10:00:00.000Z", "message": { "role": "user", "parts": [{ "text": "/review" }] } });
    bench
        .disk
        .put(&format!("{CHATS}/{ID}.jsonl"), format!("{turn}\n"));
    assert!(adapter.was_submitted(&injected("/review", sent_at)));
    assert!(!adapter.was_submitted(&injected("review", sent_at)));
    assert!(!adapter.was_submitted(&injected("/review", sent_at + 60_000)));
    assert!(!adapter.was_submitted(&SubmissionContext::Paste));

    // The conversation of a Qwen in a distro is there.
    let bench = Bench::new(Platform::Windows, Environment::new());
    let adapter = QwenAdapter::new(bench.services);
    bench.disk.put(
        &format!("{CHATS_IN_DISTRO}/{ID}.jsonl"),
        format!("{turn}\n"),
    );
    let distro = to_stored_cli_target(&place_of("distro").unwrap());
    let mut context = json!({ "type": "command-injection", "text": "/review", "agentSessionId": ID, "cwd": "C:\\work", "sentAt": sent_at, "mode": "submitted" });
    let took =
        |context: &Value| adapter.was_submitted(&serde_json::from_value(context.clone()).unwrap());
    assert!(!took(&context));
    context["cliTarget"] = json!(distro);
    assert!(took(&context));
}

/// `qwen-ssh-remote.test.ts` and `gemini/startup-failure.ts`
#[test]
fn knows_the_files_of_a_host_and_of_the_user() {
    let mut bench = Bench::new(Platform::Windows, Environment::new());
    bench.services.identify_rejected_home_settings = Arc::new(|output, settings| {
        assert_eq!(settings, r"C:\Users\dev\.qwen\settings.json");
        let failure = json!({ "failure": "bad_configuration", "line": output });
        serde_json::from_value(failure).ok()
    });
    let adapter = QwenAdapter::new(bench.services);
    let host = serde_json::from_value(json!({
        "kind": "ssh", "hostId": "host-a", "home": "/home/dev", "shellName": "bash", "localHome": "C:\\mirror",
        "roots": [{ "local": "C:\\shop", "host": "/home/dev/shop" }], "linuxCliPath": "qwen",
    }))
    .unwrap();
    assert_eq!(
        adapter.remote_transcript_files(ID, r"C:\shop\app", &host),
        [format!(
            r"C:\mirror\.qwen\projects\-home-dev-shop-app\chats\{ID}.jsonl"
        )]
    );
    let distro = serde_json::from_value(json!({ "kind": "wsl", "distro": "Ubuntu" })).unwrap();
    assert!(
        adapter
            .remote_transcript_files(ID, r"C:\shop\app", &distro)
            .is_empty()
    );
    assert!(adapter.identify_user_setup_failure("refused").is_some());
}
