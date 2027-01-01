//! The OpenCode adapter: what it says of itself, and how it starts and reads a session here, on a server, in a distro
//! and on a host. The cases are those of `opencode-adapter.test.ts`, `opencode-ssh-remote.test.ts`,
//! `opencode-ssh-transcript.test.ts` and `opencode-remote-execution.test.ts`.

use std::collections::{HashSet, VecDeque};
use std::io::ErrorKind;
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectOptions;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget, place_from_stored};
use kangentic_agent_common::agent::host_files::{
    HostAnswer, HostCommandRequest, HostCommandResult, HostFileContent, HostFileWrite,
    HostFilesChanged, JsonPatchRequest, JsonPatchResult, PathPresence, PlaceFiles, SshPlaceFiles,
};
use kangentic_agent_common::utility_process::off_main_exec::ExecError;
use kangentic_agent_opencode::opencode::*;
use kangentic_agent_opencode::spawn::{ParsedTranscript, RemoteProgramRun, SpawnOptions};
use kangentic_agent_opencode::store::TimeWindow;
use kangentic_shared_types::{
    AgentExecutionServer, Number, PermissionMode, ResolvedExecutionTarget, StoredCliTarget,
    SubmissionContext,
};
use serde_json::{Value, json};

use crate::bench::{Bench, distro_target, printed, variables};
use crate::load;
use crate::support::{page_answer, window};

const CLI: &str = "/usr/local/bin/opencode";
const FOLDER: &str = "/projects/my-app";
const EVENTS: &str = "/projects/my-app/.kangentic/sessions/s1/events.jsonl";
const SESSION: &str = "ses_2349b5c91ffeKd6qajuUTR4clq";
const DATABASE: &str = "/home/dev/.local/share/opencode/opencode.db";
const LOGINS: &str = "/home/dev/.local/share/opencode/auth.json";
const EXPORT_1: &str =
    include_str!("../../../../../../../tests/fixtures/opencode-1.19.5-export.json");
const URL: &str = "http://10.0.0.5:4096";

#[test]
fn declares_what_the_original_does() {
    type Adapter = OpenCodeAdapter;
    let bench = Bench::new(Platform::Linux, variables([]));
    let adapter = Adapter::new(bench.services);
    for case in load("opencode-adapter-facts") {
        let files = Adapter::REMOTE_FILES;
        assert!(files.private.is_empty());
        let tools = Adapter::file_change_tools().into_iter();
        let tools = tools.map(|tool| json!({ "tool": tool.tool, "pathField": tool.path_field }));
        let variables = [("title".to_owned(), "test".to_owned())];
        case.assert_returns(&json!({
            "name": Adapter::NAME,
            "displayName": Adapter::DISPLAY_NAME,
            "reportsCompaction": Adapter::REPORTS_COMPACTION,
            "sessionType": Adapter::SESSION_TYPE,
            "processNames": Adapter::PROCESS_NAMES,
            "supportsCallerSessionId": Adapter::SUPPORTS_CALLER_SESSION_ID,
            "resumePromptDelivery": Adapter::RESUME_PROMPT_DELIVERY,
            "resumeKeepsSessionModel": adapter.resume_keeps_session_model(),
            "capturesInteractiveSessionId": Adapter::CAPTURES_INTERACTIVE_SESSION_ID,
            "kangenticMcp": Adapter::KANGENTIC_MCP,
            "permissions": Adapter::permissions(),
            "defaultPermission": Adapter::DEFAULT_PERMISSION,
            "supportsWslCli": Adapter::SUPPORTS_WSL_CLI,
            "remoteCliName": Adapter::REMOTE_CLI_NAME,
            "remoteFiles": { "home": files.home, "project": files.project },
            "pastedImageNativeExtensions": Adapter::PASTED_IMAGE_NATIVE_EXTENSIONS,
            "liveTelemetryUnsupported": Adapter::live_telemetry_unsupported(),
            "remoteExecutionInfo": Adapter::remote_execution_info(),
            "fileChangeTools": tools.collect::<Vec<_>>(),
            "scopesTranscriptReadsByTime": Adapter::SCOPES_TRANSCRIPT_READS_BY_TIME,
            "subagentSpawnToolName": Adapter::SUBAGENT_SPAWN_TOOLS,
            "answerCapabilities": Adapter::ANSWER_CAPABILITIES,
            "exitSequence": Adapter::EXIT_SEQUENCE,
            "injectionSequence": Adapter::INJECTION_SEQUENCE,
            "canVerifySlashSubmission": Adapter::CAN_VERIFY_SLASH_SUBMISSION,
            "canEscalateOnVerificationFailure": Adapter::CAN_ESCALATE_ON_VERIFICATION_FAILURE,
            "reportsTurnEnd": Adapter::REPORTS_TURN_END,
            "activity": Adapter::ACTIVITY,
            "isFullRewrite": Adapter::STATUS_FILE_IS_FULL_REWRITE,
            "conversationStartsAtFirstPrompt": Adapter::CONVERSATION_STARTS_AT_FIRST_PROMPT,
            "firstOutput": (["", "x\x1b[?25l", "\x1b[?25h"].map(Adapter::detect_first_output)),
            "template": Adapter::interpolate_template("{{title}} - {{unknown}}", &variables.into()),
        }));
    }
    for case in load("opencode-configured-models") {
        let model = adapter.configured_model_from_command(&case.argument::<String>(0));
        let model = model.map(|model| json!({ "id": model.id, "displayName": model.display_name }));
        case.assert_returns(&model);
    }
}

#[test]
fn reads_events_and_session_ids() {
    for case in load("opencode-events") {
        let line = case.argument::<String>(0);
        let mut event = serde_json::to_value(OpenCodeAdapter::parse_event(&line)).unwrap();
        // The original's event keeps this key, and nothing takes it from there: the app reads it from the line.
        let context = serde_json::from_str::<Value>(&line).ok();
        if let Some(context) = context.as_ref().and_then(|line| line.get("hookContext")) {
            event["hookContext"] = context.clone();
        }
        case.assert_returns(&event);
    }
    for case in load("opencode-session-ids-from-hooks") {
        case.assert_returns(&OpenCodeAdapter::session_id_from_hook(
            &case.argument::<String>(0),
        ));
    }
    for case in load("opencode-session-ids-from-output") {
        case.assert_returns(&OpenCodeAdapter::session_id_from_output(
            &case.argument::<String>(0),
        ));
    }
}

fn prints(bench: &Bench, text: &str) {
    bench
        .programs
        .answers
        .lock()
        .unwrap()
        .push_back(printed(text));
}

/// An OpenCode at [`CLI`] that prints this version, already detected.
async fn installed(version: &str) -> (Bench, OpenCodeAdapter) {
    let bench = Bench::new(Platform::Linux, variables([]));
    for plugin in ["kangentic-activity.mjs", "kangentic-activity-v2.mjs"] {
        let path = format!("/app/plugins/opencode/{plugin}");
        bench.disk.put(&path, format!("// {plugin}"));
    }
    bench.disk.put(CLI, "");
    let adapter = OpenCodeAdapter::new(bench.services.clone());
    prints(&bench, version);
    adapter.detect(Some(CLI), DetectOptions::default()).await;
    (bench, adapter)
}

fn not_installed(platform: Platform) -> (Bench, OpenCodeAdapter) {
    let bench = Bench::new(platform, variables([]));
    let adapter = OpenCodeAdapter::new(bench.services.clone());
    (bench, adapter)
}

fn server(directory: Option<&str>) -> ResolvedExecutionTarget {
    serde_json::from_value(json!({
        "url": URL, "auth": { "kind": "none" }, "workingDirectory": directory,
    }))
    .unwrap()
}

fn terminal<'a>(pty_session_id: &'a str) -> SpawnOptions<'a> {
    SpawnOptions {
        shell: Some("bash"),
        pty_session_id: Some(pty_session_id),
        events_output_path: Some(EVENTS),
        ..SpawnOptions::new(CLI, FOLDER)
    }
}

fn config(env: Option<IndexMap<String, String>>) -> Value {
    serde_json::from_str(&env.unwrap()["OPENCODE_CONFIG_CONTENT"]).unwrap()
}

#[tokio::test]
async fn starts_a_version_it_cannot_read_as_the_newest() {
    let (bench, adapter) = not_installed(Platform::Linux);
    bench.disk.put(
        "/app/plugins/opencode/kangentic-activity-v2.mjs",
        "// kangentic-activity\n",
    );
    let options = SpawnOptions {
        permission_mode: PermissionMode::Plan.into(),
        ..terminal("pty-1")
    };
    let command = adapter.build_command(&options).unwrap();
    assert!(command.contains(" --standalone"), "{command}");
    let env = adapter.build_env(&options).unwrap();
    assert_eq!(config(env), json!({ "default_agent": "plan" }));
    let plugin = "/projects/my-app/.opencode/plugins/kangentic-activity/index.js";
    assert!(bench.disk.files().contains_key(plugin));
    assert_eq!(json!(adapter.take_spawn_plugin_major("pty-1")), "2");
    assert_eq!(adapter.take_spawn_plugin_major("pty-1"), None);

    // The copy outlives the session, and goes with the project's hooks.
    adapter.remove_hooks(FOLDER, Some("pty-1"));
    assert!(bench.disk.files().contains_key(plugin));
    adapter.remove_hooks(FOLDER, None);
    assert!(!bench.disk.files().contains_key(plugin));

    let server = server(None);
    let remote = SpawnOptions {
        execution_target: Some(&server),
        ..terminal("pty-2")
    };
    assert_eq!(
        adapter.build_command(&remote).unwrap_err().to_string(),
        format!("{OPENCODE_VERSION_UNREADABLE} Run opencode --version to check the install.")
    );
    assert_eq!(adapter.take_spawn_plugin_major("pty-2"), None);
    assert!(adapter.known_targets().is_empty());
}

#[tokio::test]
async fn says_which_plugin_a_command_wired() {
    let server = server(None);
    for (version, major) in [("1.18.31", "1"), ("v2.4.5", "2")] {
        let (_bench, adapter) = installed(version).await;
        adapter.build_command(&terminal("pty-1")).unwrap();
        assert_eq!(json!(adapter.take_spawn_plugin_major("pty-1")), major);
        assert_eq!(adapter.take_spawn_plugin_major("pty-1"), None);
        let quiet = SpawnOptions {
            events_output_path: None,
            ..terminal("pty-1")
        };
        adapter.build_command(&quiet).unwrap();
        assert_eq!(json!(adapter.take_spawn_plugin_major("pty-1")), "none");
        let remote = SpawnOptions {
            execution_target: Some(&server),
            session_id: Some(SESSION),
            ..terminal("pty-1")
        };
        adapter.build_command(&remote).unwrap();
        assert_eq!(json!(adapter.take_spawn_plugin_major("pty-1")), "none");
        adapter.build_command(&terminal("pty-1")).unwrap();
        adapter.remove_hooks(FOLDER, Some("pty-1"));
        assert_eq!(adapter.take_spawn_plugin_major("pty-1"), None);
    }
    let (_bench, adapter) = installed("v2.1.0").await;
    let remote = SpawnOptions {
        execution_target: Some(&server),
        ..terminal("pty-1")
    };
    let refusal = adapter.build_command(&remote).unwrap_err();
    assert_eq!(refusal, OpenCodeCommandError::NeedsServerFlag);
    assert_eq!(adapter.take_spawn_plugin_major("pty-1"), None);
    assert!(adapter.known_targets().is_empty());
}

/// The last session of a folder decides whether it is on a server.
#[tokio::test]
async fn remembers_which_folders_are_on_a_server() {
    let (_bench, adapter) = installed("1.18.31").await;
    let server = server(None);
    let remote = SpawnOptions {
        execution_target: Some(&server),
        ..terminal("pty-1")
    };
    adapter.build_command(&remote).unwrap();
    assert_eq!(
        adapter.known_targets(),
        [(FOLDER.to_owned(), server.clone())]
    );
    adapter.build_command(&terminal("pty-1")).unwrap();
    assert!(adapter.known_targets().is_empty());
    let targets = ["/b", "/a"].map(|cwd| (cwd.to_owned(), server.clone()));
    adapter.adopt_targets(targets.clone());
    assert_eq!(adapter.known_targets(), targets);
    adapter.adopt_targets([]);
    assert!(adapter.known_targets().is_empty());
}

#[tokio::test]
async fn makes_a_session_id_only_for_a_version_that_takes_one() {
    for (version, takes) in [
        ("v2.4.5", true),
        ("v2.2.5", true),
        ("v2.2.4", false),
        ("v2.0.23", false),
        ("1.18.31", false),
    ] {
        let (bench, adapter) = installed(version).await;
        let made = json!(adapter.create_session_id(CLI, None, None).await);
        assert_eq!(
            made["outcome"],
            if takes { "ok" } else { "not_asked" },
            "{version}"
        );
        let id = made["agentSessionId"].as_str();
        assert_eq!(
            id.is_some_and(|id| id.starts_with("ses_")),
            takes,
            "{version}"
        );

        let target = server(Some("/srv/app"));
        if takes {
            bench
                .server
                .answers(200, &json!({ "data": { "id": SESSION } }))
                .answers(500, &json!({}));
        }
        let made = json!(adapter.create_session_id(CLI, None, Some(&target)).await);
        if !takes {
            assert_eq!(made["outcome"], "not_asked", "{version}");
            assert!(bench.server.asked().is_empty());
            continue;
        }
        let ok = json!({ "agentSessionId": SESSION, "outcome": "ok" });
        assert_eq!(made, ok);
        let made = json!(adapter.create_session_id(CLI, None, Some(&target)).await);
        assert_eq!(made, json!({ "agentSessionId": null, "outcome": "failed" }));
        assert_eq!(bench.server.asked().len(), 2);
    }
    let (bench, adapter) = not_installed(Platform::Linux);
    let made = json!(
        adapter
            .create_session_id("/gone/opencode", None, None)
            .await
    );
    assert_eq!(made["outcome"], "not_asked");
    assert!(bench.programs.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn asks_a_server_as_the_version_here_would() {
    let asked: AgentExecutionServer =
        serde_json::from_value(json!({ "url": URL, "auth": { "kind": "none" } })).unwrap();
    for (version, path) in [("1.18.31", "/global/health"), ("v2.4.5", "/api/info")] {
        let (bench, adapter) = installed(version).await;
        bench.server.is_down();
        let status = json!(adapter.probe_server(&asked).await);
        assert_eq!(status["reachable"], false);
        assert_eq!(bench.server.asked()[0].url, format!("{URL}{path}"));
    }
    let (bench, adapter) = installed("v2.1.0").await;
    let status = json!(adapter.probe_server(&asked).await);
    assert_eq!(status["reason"], OPENCODE_REMOTE_NEEDS_SERVER_FLAG);
    assert!(bench.server.asked().is_empty());
}

fn credentials() -> Vec<String> {
    let held = |case: kangentic_port_fixtures::Case| {
        let sql: Vec<String> = case.argument(0);
        sql.iter()
            .any(|line| line.starts_with("INSERT"))
            .then_some(sql)
    };
    load("opencode-credentials")
        .into_iter()
        .find_map(held)
        .unwrap()
}

#[tokio::test]
async fn knows_whether_somebody_is_signed_in() {
    let (bench, adapter) = installed("v2.4.5").await;
    assert_eq!(adapter.probe_auth(CLI).await, Some(false));
    for (logins, expected) in [
        (r#"{"openai":{"type":"api"}}"#, Some(true)),
        ("{}", Some(false)),
        ("[]", Some(false)),
        (r#"["x"]"#, Some(false)),
        ("null", Some(false)),
        ("{bad", None),
    ] {
        bench.disk.put(LOGINS, logins);
        assert_eq!(adapter.probe_auth(CLI).await, expected, "{logins}");
    }
    bench.disk.fail("read", LOGINS, ErrorKind::PermissionDenied);
    assert_eq!(adapter.probe_auth(CLI).await, None);
    // OpenCode 2 keeps them in its database.
    *bench.databases.0.lock().unwrap() = credentials();
    bench.disk.put(DATABASE, "");
    assert_eq!(adapter.probe_auth(CLI).await, Some(true));

    let (bench, adapter) = installed("1.18.31").await;
    *bench.databases.0.lock().unwrap() = credentials();
    bench.disk.put(DATABASE, "");
    assert_eq!(adapter.probe_auth(CLI).await, Some(false));
}

/// A distro's database is never opened over its share.
#[tokio::test]
async fn knows_whether_somebody_is_signed_in_to_a_distro() {
    let cli = r"\\wsl.localhost\Ubuntu\usr\bin\opencode";
    for (variable, folder) in [
        ("", "//wsl.localhost/Ubuntu/home/dev/.local/share"),
        ("XDG_DATA_HOME= /data ", "//wsl.localhost/Ubuntu/data"),
        (
            "XDG_DATA_HOME=data",
            "//wsl.localhost/Ubuntu/home/dev/.local/share",
        ),
    ] {
        let (bench, adapter) = not_installed(Platform::Windows);
        bench.programs.have_a_distro(variable);
        *bench.databases.0.lock().unwrap() = credentials();
        bench
            .disk
            .put(&format!("{folder}/opencode/opencode.db"), "");
        assert_eq!(adapter.probe_auth(cli).await, Some(false), "{variable}");
        bench
            .disk
            .put(&format!("{folder}/opencode/auth.json"), r#"{"openai":{}}"#);
        assert_eq!(adapter.probe_auth(cli).await, Some(true), "{variable}");
    }
}

#[tokio::test]
async fn lists_the_models_and_drops_a_level_the_model_has_not() {
    let (bench, adapter) = installed("1.18.31").await;
    let model = |effort| SpawnOptions {
        model: Some("a/one"),
        effort: Some(effort),
        ..terminal("pty-1")
    };
    assert!(!adapter.resume_keeps_session_model());
    let listed = "a/one\n{\n \"name\": \"One\",\n \"variants\": { \"high\": {} }\n}\nb/two\n";
    prints(&bench, "  -m, --model        model to use\n");
    prints(&bench, listed);
    let found = json!(adapter.discover_capabilities(CLI, true).await);
    assert_eq!(found["supportsModelOverride"], true);
    assert_eq!(found["models"], json!(["a/one", "b/two"]));
    assert_eq!(found["modelDisplayNames"]["a/one"], "One");
    assert_eq!(adapter.model_display_name("a/one").as_deref(), Some("One"));
    let configured = adapter.configured_model_from_command("opencode --model a/one");
    assert_eq!(configured.unwrap().display_name, "One");
    prints(&bench, "Usage: opencode\n");
    let found = json!(adapter.discover_capabilities(CLI, true).await);
    assert_eq!(
        found,
        json!({ "supportsModelOverride": false, "effortLevels": [] })
    );

    let (bench, adapter) = installed("v2.4.5").await;
    assert!(adapter.resume_keeps_session_model());
    let variant = |effort| {
        let config = config(adapter.build_env(&model(effort)).unwrap());
        config["model"].get("variant").cloned()
    };
    // Before a list, any level is passed on.
    assert_eq!(variant("xhigh"), Some(json!("xhigh")));
    prints(&bench, "a/one\n");
    let found = json!(adapter.discover_capabilities(CLI, true).await);
    assert_eq!(found["sessionEffortFollowsModel"], true);
    assert_eq!(found["models"], json!(["a/one"]));
    assert_eq!(found.get("effortLevelsByModel"), None);
    // This list has no levels, because no plugin wrote the catalog.
    assert_eq!(variant("xhigh"), Some(json!("xhigh")));
    bench.disk.put(CLI, "changed");
    adapter.invalidate_detection_cache();
    assert!(!adapter.resume_keeps_session_model());
}

/// The levels come from the catalog the plugin of OpenCode 2 writes.
#[tokio::test]
async fn passes_a_level_the_model_has() {
    let catalog = json!({ "kangenticOpenCodeCatalog": 1, "models": [{ "id": "a/one", "variants": ["high"] }] });
    let bench = Bench::new(Platform::Linux, variables([]));
    bench.disk.put(CLI, "");
    let disk = Arc::clone(&bench.disk);
    let answers = Mutex::new(VecDeque::from(["v2.4.5", "a/one\n"]));
    let write =
        move |request: kangentic_agent_common::utility_process::off_main_exec::HostExecRequest,
              _| {
            let env = request.options.env.unwrap_or_default();
            if let Some(path) = env.get("KANGENTIC_OPENCODE_CATALOG_PATH") {
                disk.put(path, catalog.to_string());
            }
            let answer = printed(answers.lock().unwrap().pop_front().unwrap());
            Box::pin(async move { answer }) as _
        };
    bench
        .services
        .detection
        .off_main
        .set_executor(Some(Arc::new(write)));
    let adapter = OpenCodeAdapter::new(bench.services.clone());
    let found = json!(adapter.discover_capabilities(CLI, true).await);
    assert_eq!(found["effortLevelsByModel"], json!({ "a/one": ["high"] }));
    let model = |model, effort| {
        let options = SpawnOptions {
            model: Some(model),
            effort: Some(effort),
            ..terminal("pty-1")
        };
        config(adapter.build_env(&options).unwrap())["model"].clone()
    };
    let high = json!({ "providerID": "a", "model": "one", "variant": "high" });
    assert_eq!(model("a/one", "high"), high);
    assert_eq!(model(" a/one ", "high"), high);
    assert_eq!(model("a/one", "xhigh").get("variant"), None);
    assert_eq!(model("b/two", "high").get("variant"), None);
}

/// The first database of a recording that has something in it, with its session.
fn with_database(bench: &Bench, case: &kangentic_port_fixtures::Case) -> String {
    *bench.databases.0.lock().unwrap() = case.argument(0);
    bench.disk.put(DATABASE, "");
    case.argument(1)
}

fn input<'a>(agent_session_id: &'a str) -> OpenCodeTranscriptInput<'a> {
    OpenCodeTranscriptInput {
        agent_session_id: Some(agent_session_id),
        cwd: Some(FOLDER),
        ..OpenCodeTranscriptInput::default()
    }
}

#[tokio::test]
async fn reads_a_session_of_this_computer_from_its_database() {
    let (bench, adapter) = not_installed(Platform::Linux);
    for case in load("opencode-usage") {
        let session = with_database(&bench, &case);
        case.assert_returns(&adapter.transcript_usage(&input(&session)));
    }
    for case in load("opencode-tool-counts") {
        let session = with_database(&bench, &case);
        let input = OpenCodeTranscriptInput {
            window: window(&case, 2),
            ..input(&session)
        };
        case.assert_returns(&(
            adapter.transcript_tool_counts(&input),
            adapter.transcript_tool_result_tokens(&input),
        ));
    }
    for case in load("opencode-subagents") {
        let session = with_database(&bench, &case);
        let usage = adapter.subagent_usage(&session, FOLDER, None);
        case.assert_returns(&json!([
            adapter.subagent_signature(&session, FOLDER, None),
            {
                "directoryPresent": usage.directory_present,
                "complete": usage.complete,
                "turns": usage.turns,
                "spawnLinks": usage.spawn_links,
            },
            usage.source_path == DATABASE,
        ]));
    }
    for case in load("opencode-windows") {
        let session = with_database(&bench, &case);
        let spans = case.argument::<Vec<(u64, u64)>>(2).into_iter();
        let answers = spans.map(|span| {
            let read = adapter.parse_transcript_window(&session, FOLDER, span, None);
            assert_eq!(read.source_path.as_deref(), Some(DATABASE));
            json!({
                "entries": read.window.entries,
                "nextByteOffset": read.window.next_byte_offset,
                "totalBytes": read.window.total_bytes,
                "firstByteOffset": read.window.first_byte_offset,
                "endByte": read.window.end_byte,
            })
        });
        case.assert_returns(&answers.collect::<Vec<_>>());
        let whole = adapter.parse_transcript(&session, FOLDER, None).await;
        assert_eq!(whole.source_path.as_deref(), Some(DATABASE));
        assert!(whole.total_position.is_some());
    }
    for case in load("opencode-presence") {
        let session = with_database(&bench, &case);
        let store = OpenCodeStore::new(bench.services.store.clone(), Platform::Linux);
        let presence = store.session_row_presence(DATABASE, &session);
        let presence = presence.map(|presence| match presence {
            SessionRowPresence::Present => "present",
            SessionRowPresence::Absent => "absent",
        });
        let file = adapter.locate_session_history_file(&session, FOLDER, None);
        case.assert_returns(&(presence, file.as_deref() == Some(DATABASE)));
    }
    let case = load("opencode-usage").into_iter().next().unwrap();
    let session = with_database(&bench, &case);
    let asked: crate::support::PageRequest =
        serde_json::from_value(json!({ "maxBytes": 200 })).unwrap();
    let page = page_answer(adapter.read_transcript_page(&session, FOLDER, &asked.into(), None));
    // The user's message takes 66 characters, and with the answer after it the page would have 208.
    let origin = json!({ "conversationId": "ses_main", "position": 0 });
    assert_eq!(
        page,
        json!({
            "status": "ok",
            "page": {
                "sourceToken": "opencode:msg_user",
                "startCursor": "o:1000:msg_user",
                "endCursor": "o:2000:msg_a0",
                "startPosition": 0,
                "endPosition": 66,
                "totalPosition": 2024,
                "reachedStart": true,
                "reachedEnd": false,
                "entries": [{
                    "kind": "user",
                    "uuid": "msg_user",
                    "ts": 1000,
                    "text": "Fix the login redirect. é🚀",
                    "origin": origin,
                }],
            },
        })
    );
}

/// The waits the recording has and the adapter can make: nothing is written while it waits, and it is never stopped.
#[tokio::test(start_paused = true)]
async fn finds_the_session_of_a_terminal_in_the_database() {
    let mut found = 0;
    for case in load("opencode-capture") {
        let capture: Value = case.argument(0);
        let is_plain = ["maxAttempts", "stopAfter", "later"]
            .iter()
            .all(|option| capture.get(option).is_none());
        if !is_plain {
            continue;
        }
        let (bench, adapter) = not_installed(Platform::Linux);
        *bench.databases.0.lock().unwrap() =
            serde_json::from_value(capture["sql"].clone()).unwrap();
        bench.disk.put(DATABASE, "");
        let started = tokio::time::Instant::now();
        let cwd = capture["cwd"].as_str().unwrap_or("/repo");
        let id =
            adapter.session_id_from_filesystem(1_798_081_200_000, cwd, None, Arc::new(|| true));
        let id = id.await;
        found += usize::from(id.is_some());
        let waited = u64::try_from(started.elapsed().as_millis()).unwrap();
        case.assert_returns(&json!({ "id": id, "waited": waited }));
    }
    assert!(found > 0);
}

#[test]
fn a_projects_move_reaches_its_database() {
    for case in load("opencode-relocation-linux") {
        let (old, new): (String, String) = (case.argument(1), case.argument(2));
        let (bench, adapter) = not_installed(Platform::Linux);
        *bench.databases.0.lock().unwrap() = case.argument(0);
        // Without a database there is nothing to open.
        adapter.on_project_relocated(&old, &new);
        assert_eq!(bench.databases.opened(), Vec::<String>::new());
        bench.disk.put(DATABASE, "");
        adapter.on_project_relocated(&old, &new);
        assert_eq!(bench.databases.opened(), [DATABASE]);
    }
}

/// A clock that goes on by a second with each program that is asked.
struct AfterEachProgram(Arc<crate::bench::Programs>);

impl kangentic_agent_common::clock::Clock for AfterEachProgram {
    fn now_ms(&self) -> i64 {
        let asked = self.0.asked.lock().unwrap().len();
        1000 * i64::try_from(asked).unwrap()
    }
}

/// The original asks for the time once the messages are here.
#[tokio::test]
async fn a_text_without_a_time_counts_as_sent_after_the_export() {
    let mut bench = Bench::new(Platform::Windows, variables([]));
    let clock = Arc::new(AfterEachProgram(Arc::clone(&bench.programs)));
    Arc::get_mut(&mut bench.services.detection).unwrap().clock = clock;
    let adapter = OpenCodeAdapter::new(bench.services.clone());
    let typed: SubmissionContext = serde_json::from_value(json!({
        "type": "command-injection", "text": "/compact", "agentSessionId": SESSION, "cwd": FOLDER,
        "mode": "submitted", "cliTarget": stored_distro(),
    }))
    .unwrap();
    let verify = async |created: i64| {
        bench.programs.asked.lock().unwrap().clear();
        adapter.invalidate_detection_cache();
        prints(&bench, "1.19.5");
        let message = json!({
            "info": { "id": "m1", "role": "user", "time": { "created": created } },
            "parts": [{ "type": "text", "text": "/compact" }],
        });
        prints(
            &bench,
            &json!({ "info": {}, "messages": [message] }).to_string(),
        );
        adapter.verify_submission(&typed).await
    };
    assert_eq!(verify(2000).await, Some(true));
    // The export is the second program, so a second ago is too long ago.
    assert_eq!(verify(1000).await, Some(false));
}

#[tokio::test]
async fn looks_for_a_typed_text_in_the_database_here() {
    for case in load("opencode-submitted-stored") {
        let (bench, adapter) = not_installed(Platform::Linux);
        *bench.databases.0.lock().unwrap() = case.argument(0);
        bench.disk.put(DATABASE, "");
        let mut typed = json!({
            "type": "command-injection", "text": case.argument::<String>(1), "agentSessionId": SESSION,
            "cwd": "/repo", "sentAt": 2000, "mode": "submitted",
        });
        let context = serde_json::from_value(typed.clone()).unwrap();
        case.assert_returns(&adapter.verify_submission(&context).await);
        // Sent now, long after every message here.
        typed.as_object_mut().unwrap().remove("sentAt");
        let context = serde_json::from_value(typed).unwrap();
        assert_eq!(adapter.verify_submission(&context).await, Some(false));
    }
}

#[tokio::test]
async fn never_looks_here_for_a_session_that_is_elsewhere() {
    let (bench, adapter) = not_installed(Platform::Windows);
    let case = load("opencode-usage").into_iter().next().unwrap();
    let session = with_database(&bench, &case);
    let distro = distro_target("/usr/bin/opencode");
    let remote = "/srv/remote";
    adapter.adopt_targets([(remote.to_owned(), server(None))]);
    let asked =
        serde_json::from_value::<crate::support::PageRequest>(json!({ "maxBytes": 200 })).unwrap();
    let asked = asked.into();
    for (cwd, place) in [(FOLDER, Some(distro.place())), (remote, None)] {
        let input = OpenCodeTranscriptInput {
            cwd: Some(cwd),
            place,
            ..input(&session)
        };
        assert!(adapter.transcript_usage(&input).is_none());
        assert!(adapter.transcript_tool_counts(&input).is_none());
        assert!(adapter.transcript_tool_result_tokens(&input).is_none());
        assert!(adapter.subagent_signature(&session, cwd, place).is_none());
        let usage = adapter.subagent_usage(&session, cwd, place);
        assert!(!usage.directory_present && usage.complete);
        assert!(usage.turns.is_empty() && usage.spawn_links.is_empty());
        assert!(usage.source_path.ends_with("opencode.db"));
        let read = adapter.parse_transcript_window(&session, cwd, (50, 1000), place);
        assert_eq!(read.source_path, None);
        let offsets = (read.window.next_byte_offset, read.window.end_byte);
        assert_eq!((offsets, read.window.total_bytes), ((50, 50), 0));
        assert_eq!(
            adapter.locate_session_history_file(&session, cwd, place),
            None
        );
        assert_eq!(
            page_answer(adapter.read_transcript_page(&session, cwd, &asked, place)),
            json!({ "status": "unavailable", "reason": "unsupported_agent" })
        );
    }
    let nobody = OpenCodeTranscriptInput::default();
    assert!(adapter.transcript_usage(&nobody).is_none());
}

/// A host whose programs answer one after another.
#[derive(Default)]
struct Host {
    answers: Mutex<VecDeque<HostCommandResult>>,
    asked: Mutex<Vec<HostCommandRequest>>,
}

impl SshPlaceFiles for Host {
    fn read_file<'a>(&'a self, _: &'a str) -> HostAnswer<'a, HostFileContent> {
        unreachable!("a test read a file of a host")
    }

    fn json_patch(&self, _: JsonPatchRequest) -> HostAnswer<'_, JsonPatchResult> {
        unreachable!("a test changed a file of a host")
    }

    fn write_files(&self, _: Vec<HostFileWrite>) -> HostAnswer<'_, HostFilesChanged> {
        unreachable!("a test wrote to a host")
    }

    fn remove_files(
        &self,
        _: Vec<String>,
        _: Option<IndexMap<String, String>>,
    ) -> HostAnswer<'_, HostFilesChanged> {
        unreachable!("a test removed a file of a host")
    }

    fn path_presence(&self, _: Vec<String>) -> HostAnswer<'_, Vec<PathPresence>> {
        unreachable!("a test looked for a file of a host")
    }

    fn run_command(&self, request: HostCommandRequest) -> HostAnswer<'_, HostCommandResult> {
        self.asked.lock().unwrap().push(request);
        let answer = self.answers.lock().unwrap().pop_front().unwrap();
        Box::pin(async move { Ok(answer) })
    }

    fn is_command_not_started(&self, _: &str) -> bool {
        false
    }
}

fn stored_host() -> StoredCliTarget {
    serde_json::from_value(json!({
        "kind": "ssh", "hostId": "host-a", "home": "/home/dev", "shellName": "bash", "localHome": "/mirror",
        "roots": [{ "local": "/shell", "host": "/home/dev/project" }], "linuxCliPath": "opencode",
    }))
    .unwrap()
}

fn stored_distro() -> StoredCliTarget {
    serde_json::from_value(json!({
        "kind": "wsl", "distro": "Ubuntu", "homeLinux": "/home/dev", "homeUnc": r"\\wsl.localhost\Ubuntu\home\dev",
        "uncRoot": r"\\wsl.localhost\Ubuntu", "linuxCliPath": "/usr/bin/opencode",
    }))
    .unwrap()
}

/// A host whose `opencode --version` ends with these codes and prints these texts.
fn host(answers: &[(i64, &str)]) -> (Arc<Host>, CliTarget) {
    let host = Arc::new(Host::default());
    for &(code, stdout) in answers {
        let answer = HostCommandResult {
            code: Some(code),
            stdout: stdout.to_owned(),
            ..HostCommandResult::default()
        };
        host.answers.lock().unwrap().push_back(answer);
    }
    let Some(CliPlace::Ssh(mut place)) = place_from_stored(&stored_host()) else {
        unreachable!("a host is one")
    };
    place.files = Some(PlaceFiles(host.clone()));
    (host, CliTarget::new(CliPlace::Ssh(place), "opencode"))
}

fn on_host<'a>(target: &'a CliTarget, pty_session_id: &'a str) -> SpawnOptions<'a> {
    SpawnOptions {
        shell: Some("bash"),
        pty_session_id: Some(pty_session_id),
        cli_target: Some(target),
        events_output_path: Some("/shell/.kangentic/sessions/s1/events.jsonl"),
        ..SpawnOptions::new("opencode", "/shell")
    }
}

#[tokio::test]
async fn starts_the_version_a_host_has() {
    for (version, plugin) in [
        (
            "1.18.31\n",
            "/shell/.opencode/plugins/kangentic-activity.js",
        ),
        (
            "welcome\n opencode v2.2.5\r\n",
            "/shell/.opencode/plugins/kangentic-activity/index.js",
        ),
    ] {
        let (bench, adapter) = installed("v2.4.5").await;
        let (host, target) = host(&[(0, version)]);
        adapter.ensure_trust(Some(target.place())).await;
        adapter.ensure_trust(Some(target.place())).await;
        adapter.ensure_trust(None).await;
        let made = adapter.create_session_id("opencode", Some(target.place()), None);
        let outcome = if version.contains("v2") {
            "ok"
        } else {
            "not_asked"
        };
        assert_eq!(json!(made.await)["outcome"], outcome);
        let asked = std::mem::take(&mut *host.asked.lock().unwrap());
        assert_eq!(asked.len(), 1);
        assert_eq!(
            (&*asked[0].file, &*asked[0].args),
            ("opencode", &["--version".to_owned()][..])
        );
        assert_eq!(asked[0].timeout_ms, 15_000);

        let command = adapter.build_command(&on_host(&target, "pty-1")).unwrap();
        assert_eq!(command.contains("--standalone"), version.contains("v2"));
        adapter.build_command(&on_host(&target, "pty-2")).unwrap();
        assert!(bench.disk.files().contains_key(plugin), "{plugin}");
        // The last session on the host takes the copy out.
        adapter.remove_hooks("/shell", Some("pty-1"));
        assert!(bench.disk.files().contains_key(plugin));
        adapter.remove_hooks("/shell", Some("pty-2"));
        assert!(!bench.disk.files().contains_key(plugin), "{plugin}");
    }
}

#[tokio::test]
async fn says_why_the_version_of_a_host_cannot_be_read() {
    let (_bench, adapter) = installed("v2.4.5").await;
    let execution_target = server(None);
    let (host, target) = host(&[(127, ""), (0, "welcome to opencode\n"), (0, "v2.2.5")]);
    host.answers.lock().unwrap().push_back(HostCommandResult {
        error: Some("x".repeat(200)),
        ..HostCommandResult::default()
    });
    let refusal = || {
        let options = SpawnOptions {
            execution_target: Some(&execution_target),
            session_id: Some(SESSION),
            ..on_host(&target, "pty-1")
        };
        let refusal = adapter.build_command(&options).err()?.to_string();
        let seen = refusal
            .strip_prefix(OPENCODE_VERSION_UNREADABLE)
            .map(str::trim_start);
        Some(seen?.to_owned())
    };
    let seen = |text: &str| Some(format!("opencode --version on the host {text}"));
    assert_eq!(refusal(), seen("gave no answer."));
    adapter.ensure_trust(Some(target.place())).await;
    assert_eq!(
        refusal(),
        seen("failed: opencode exited with code 127 on the host.")
    );
    assert_eq!(adapter.take_spawn_plugin_major("pty-1"), None);
    adapter.ensure_trust(Some(target.place())).await;
    assert_eq!(refusal(), seen("printed no version."));
    adapter.ensure_trust(Some(target.place())).await;
    assert_eq!(refusal(), None);
    adapter.invalidate_detection_cache();
    assert_eq!(refusal(), seen("gave no answer."));
    adapter.ensure_trust(Some(target.place())).await;
    // A host's own words are cut at 160 characters.
    assert_eq!(refusal(), seen(&format!("failed: {}...", "x".repeat(157))));
}

#[tokio::test]
async fn reads_the_copy_of_a_hosts_export() {
    let (bench, adapter) = not_installed(Platform::Linux);
    let stored = stored_host();
    let copy = format!("/mirror/.kangentic/transcripts/opencode/{SESSION}.json");
    let snapshot = |id: &'static str, code: i64, version: &'static str| {
        let (adapter, stored) = (&adapter, &stored);
        async move {
            let run = |file: String, args: Vec<String>| {
                assert_eq!(
                    (&*file, &*args),
                    ("opencode", &["--version".to_owned()][..])
                );
                let stdout = version.to_owned();
                async move {
                    Some(RemoteProgramRun {
                        code: Some(code),
                        stdout,
                    })
                }
            };
            json!(
                adapter
                    .remote_transcript_snapshot(id, "/shell/src", stored, run)
                    .await
            )
        }
    };
    assert_eq!(snapshot(SESSION, 1, "").await, Value::Null);
    assert_eq!(
        snapshot(SESSION, 0, "1.19.5").await,
        json!({ "file": "opencode", "args": ["export", SESSION, "--pure"], "cwd": "/home/dev/project/src", "localPath": copy })
    );
    for id in ["../../x", "--help", "; rm -rf ~", "", "ses.1"] {
        assert_eq!(snapshot(id, 0, "1.19.5").await, Value::Null, "{id}");
    }
    adapter.invalidate_detection_cache();
    let args = &snapshot(SESSION, 0, "opencode v2.2.5").await["args"];
    assert_eq!(*args, json!(["session", "export", SESSION, "--standalone"]));

    let place = place_from_stored(&stored).unwrap();
    let place = Some(&place);
    let input = OpenCodeTranscriptInput {
        place,
        ..input(SESSION)
    };
    let read = |start| adapter.parse_transcript_window(SESSION, "/shell", (start, 1000), place);
    for text in [None, Some("{bad"), Some("[]")] {
        if let Some(text) = text {
            bench.disk.put(&copy, text);
        }
        let parsed = adapter.parse_transcript(SESSION, "/shell", place).await;
        assert_eq!(parsed, ParsedTranscript::default());
        assert!(adapter.transcript_usage(&input).is_none());
        let empty = read(7);
        assert_eq!(
            (empty.source_path, empty.window.next_byte_offset),
            (None, 7)
        );
    }
    bench.disk.put(&copy, EXPORT_1);
    let located = adapter.locate_session_history_file(SESSION, "/shell", place);
    assert_eq!(located.as_deref(), Some(&*copy));
    let parsed = adapter.parse_transcript(SESSION, "/shell", place).await;
    assert_eq!(parsed.source_path.as_deref(), Some(&*copy));
    assert_eq!(parsed.total_position, None);
    let whole = read(0);
    assert_eq!(json!(whole.window.entries), json!(parsed.entries));
    assert_eq!(whole.source_path.as_deref(), Some(&*copy));
    let end = whole.window.end_byte;
    assert_eq!(
        (whole.window.next_byte_offset, whole.window.total_bytes),
        (end, end)
    );
    assert_eq!(read(end + 5).window.next_byte_offset, end + 5);
    assert_eq!(
        json!(adapter.transcript_usage(&input)),
        json!({ "inputTokens": 2468, "outputTokens": 112 })
    );
    assert!(adapter.transcript_tool_counts(&input).is_some());
    assert!(
        !adapter
            .transcript_tool_result_tokens(&input)
            .unwrap()
            .is_empty()
    );
    let later = OpenCodeTranscriptInput {
        window: TimeWindow {
            since_ms: Some(Number::new(9_007_199_254_740_991.0)),
            until_ms: None,
        },
        ..input
    };
    assert!(adapter.transcript_tool_counts(&later).is_none());
}

fn paths(bench: &Bench) -> Vec<String> {
    let path = |url: String| {
        url.strip_prefix(URL)
            .unwrap()
            .split('?')
            .next()
            .unwrap()
            .to_owned()
    };
    let asked = bench.server.asked().into_iter();
    asked.map(|request| path(request.url)).collect()
}

/// The route of a conversation on a server, from `opencode-remote-execution.test.ts`.
#[tokio::test]
async fn reads_a_server_as_its_major_version_does() {
    let v1_path = format!("/session/{SESSION}/message");
    let v2_path = format!("/api/session/{SESSION}/message");
    let v1 = json!([{ "info": { "id": "m1", "role": "user", "time": { "created": 5 } }, "parts": [{ "type": "text", "text": "hi" }] }]);
    let v2 = json!({ "data": [{ "id": "m1", "type": "user", "text": "hi", "time": { "created": 5 } }], "cursor": {} });
    let nothing = json!({ "data": [], "cursor": {} });
    let read =
        async |adapter: &OpenCodeAdapter| adapter.parse_transcript(SESSION, FOLDER, None).await;
    let on_server = |adapter: &OpenCodeAdapter| {
        adapter.adopt_targets([(FOLDER.to_owned(), server(None))]);
    };

    let (bench, adapter) = installed("1.18.31").await;
    on_server(&adapter);
    bench.server.answers(200, &v1).answers(200, &json!([]));
    let parsed = read(&adapter).await;
    assert_eq!(parsed.entries.len(), 1);
    assert_eq!(parsed.source_path, Some(format!("{URL}{v1_path}")));
    assert!(read(&adapter).await.entries.is_empty());
    assert_eq!(paths(&bench), [&*v1_path, &*v1_path]);

    let (bench, adapter) = installed("v2.4.5").await;
    on_server(&adapter);
    bench.server.answers(200, &v2);
    let parsed = read(&adapter).await;
    assert_eq!(parsed.entries.len(), 1);
    assert_eq!(parsed.source_path, Some(format!("{URL}{v2_path}")));
    assert_eq!(paths(&bench), [&*v2_path]);
    // A page that fails leaves the conversation without its start.
    let more = json!({ "data": v2["data"], "cursor": { "next": "older" } });
    bench.server.answers(200, &more).is_down();
    let parsed = json!(read(&adapter).await.entries);
    assert_eq!(
        parsed[0],
        json!({
            "kind": "system",
            "uuid": format!("kangentic-truncated:{SESSION}:server"),
            "ts": 5,
            "subtype": "truncated",
            "text": "Earlier messages of this conversation are not shown. The server was not asked for them.",
        })
    );
    assert_eq!(parsed.as_array().unwrap().len(), 2);
    assert_eq!(paths(&bench).len(), 2);

    // With no version, the server is remembered while it answers as OpenCode 2.
    let (bench, adapter) = not_installed(Platform::Linux);
    on_server(&adapter);
    let page = json!("<!doctype html>");
    for (answers, entries, asked) in [
        (&[&page, &v2][..], 1, &[&*v1_path, &*v2_path][..]),
        (&[&v2], 1, &[&*v2_path]),
        (&[&nothing], 0, &[&*v2_path]),
        (&[&v1], 1, &[&*v1_path]),
    ] {
        for answer in answers {
            bench.server.answers(200, answer);
        }
        assert_eq!(read(&adapter).await.entries.len(), entries);
        assert_eq!(paths(&bench), asked);
    }
}

#[tokio::test]
async fn looks_for_a_typed_text_where_the_session_is() {
    let now = 1_798_081_200_000_i64;
    let message = json!({
        "info": { "id": "m1", "role": "user", "time": { "created": now } }, "parts": [{ "type": "text", "text": "/compact" }],
    });
    let context = |value: Value| -> SubmissionContext {
        let mut context = json!({
            "type": "command-injection", "text": "/compact", "agentSessionId": SESSION, "cwd": FOLDER,
            "sentAt": now, "mode": "submitted",
        });
        context
            .as_object_mut()
            .unwrap()
            .extend(value.as_object().unwrap().clone());
        serde_json::from_value(context).unwrap()
    };
    let (bench, adapter) = not_installed(Platform::Windows);
    assert_eq!(
        adapter.verify_submission(&SubmissionContext::Paste).await,
        None
    );
    let nobody = json!({ "agentSessionId": "" });
    assert_eq!(
        adapter.verify_submission(&context(nobody)).await,
        Some(false)
    );
    // No database here.
    assert_eq!(
        adapter.verify_submission(&context(json!({}))).await,
        Some(false)
    );

    let distro = json!(stored_distro());
    // No CLI is known there, and then no folder.
    let mut place = distro.clone();
    place.as_object_mut().unwrap().remove("linuxCliPath");
    let unknown = context(json!({ "cliTarget": place }));
    assert_eq!(adapter.verify_submission(&unknown).await, Some(false));
    let nowhere = context(json!({ "cliTarget": distro, "cwd": "" }));
    assert_eq!(adapter.verify_submission(&nowhere).await, Some(false));
    assert!(bench.programs.asked.lock().unwrap().is_empty());

    prints(&bench, "1.19.5");
    prints(
        &bench,
        &json!({ "info": {}, "messages": [message] }).to_string(),
    );
    let typed = context(json!({ "cliTarget": distro }));
    let found = adapter.verify_submission(&typed).await;
    let asked = bench.programs.asked.lock().unwrap().len();
    assert_eq!((found, asked), (Some(true), 2));
}

#[tokio::test(start_paused = true)]
async fn finds_the_session_a_terminal_made() {
    let (bench, adapter) = installed("1.18.31").await;
    let asked = Arc::new(Mutex::new(0));
    let ask = |answer: bool| -> Arc<dyn Fn() -> bool + Send + Sync> {
        let asked = Arc::clone(&asked);
        Arc::new(move || {
            *asked.lock().unwrap() += 1;
            answer
        })
    };
    // Nobody wants the id any more, so the wait for a database ends.
    let id = adapter.session_id_from_filesystem(1000, FOLDER, None, ask(false));
    assert_eq!(id.await, None);
    assert_eq!(*asked.lock().unwrap(), 1);
    // A host is not asked without a way to its files, and a server never.
    let host = stored_host();
    let before = tokio::time::Instant::now();
    let id = adapter.session_id_from_filesystem(1000, FOLDER, Some(&host), ask(true));
    assert_eq!(id.await, None);
    adapter.adopt_targets([(FOLDER.to_owned(), server(None))]);
    let id = adapter.session_id_from_filesystem(1000, FOLDER, None, ask(true));
    assert_eq!(id.await, None);
    assert_eq!(*asked.lock().unwrap(), 1);
    assert_eq!(before.elapsed(), std::time::Duration::ZERO);

    let claimed = HashSet::new();
    let store =
        |cwd, target| json!(adapter.session_id_store_evidence(cwd, target, Some(1000), &claimed));
    assert_eq!(store(FOLDER, None), "unknown");
    assert_eq!(store("/elsewhere", Some(&host)), "unknown");
    for case in load("opencode-evidence") {
        *bench.databases.0.lock().unwrap() = case.argument(0);
        bench.disk.put(DATABASE, "");
        let evidence = adapter.session_id_store_evidence(
            &case.argument::<String>(1),
            None,
            case.argument(2),
            &case.argument(3),
        );
        case.assert_returns(&evidence);
    }
}

#[test]
fn knows_whether_the_plugin_loaded() {
    let (bench, adapter) = not_installed(Platform::Linux);
    let marker = "/projects/my-app/.kangentic/sessions/s1/opencode-plugin.json";
    let spawned_at = 1_795_608_000_000_i64;
    let (host, distro) = (stored_host(), stored_distro());
    let read = |target, events| {
        json!(adapter.session_id_hook_load_evidence(FOLDER, target, Some(spawned_at), events))
    };
    let state = json!({ "setupAt": spawned_at, "firstEventAt": spawned_at + 1 });
    bench.disk.put(marker, state.to_string());
    assert_eq!(read(None, Some(EVENTS)), "events");
    for events in [None, Some("")] {
        assert_eq!(read(None, events), "unknown");
    }
    assert_eq!(read(Some(&host), Some(EVENTS)), "unknown");
    let earlier = json!({ "setupAt": spawned_at - 60_000, "firstEventAt": null });
    bench.disk.put(marker, earlier.to_string());
    assert_eq!(read(None, Some(EVENTS)), "none");
    // The clock of a distro may be further off.
    let earlier = json!({ "setupAt": spawned_at - 30_000, "firstEventAt": null });
    bench.disk.put(marker, earlier.to_string());
    assert_eq!(read(None, Some(EVENTS)), "none");
    assert_eq!(read(Some(&distro), Some(EVENTS)), "setup");
    adapter.adopt_targets([(FOLDER.to_owned(), server(None))]);
    assert_eq!(read(None, Some(EVENTS)), "unknown");
}

/// A server that gave only the newest part, which starts with an answer of the agent.
#[tokio::test]
async fn says_that_earlier_messages_are_missing_before_an_answer() {
    let (bench, adapter) = installed("v2.4.5").await;
    adapter.adopt_targets([(FOLDER.to_owned(), server(None))]);
    let answer = json!({
        "id": "m2", "type": "assistant", "content": [{ "type": "text", "text": "hi" }],
        "time": { "created": 7 },
    });
    let page = json!({ "data": [answer], "cursor": { "next": "older" } });
    bench.server.answers(200, &page).is_down();
    let entries = json!(
        adapter
            .parse_transcript(SESSION, FOLDER, None)
            .await
            .entries
    );
    assert_eq!(
        (&entries[0]["kind"], &entries[0]["ts"]),
        (&json!("system"), &json!(7))
    );
    assert_eq!(entries[1]["kind"], "assistant");
}

#[tokio::test]
async fn leaves_out_what_a_server_sends_that_is_no_message() {
    let (bench, adapter) = installed("1.18.31").await;
    adapter.adopt_targets([(FOLDER.to_owned(), server(None))]);
    let message = json!({
        "info": { "id": "m1", "role": "user", "time": { "created": 5 } },
        "parts": [{ "type": "text", "text": "hi" }],
    });
    let listed = json!([{ "info": 1, "parts": [] }, message]);
    bench.server.answers(200, &listed);
    let parsed = adapter.parse_transcript(SESSION, FOLDER, None).await;
    assert_eq!(parsed.entries.len(), 1);
}

#[tokio::test]
async fn reads_a_session_of_a_distro_from_its_export() {
    let (bench, adapter) = not_installed(Platform::Windows);
    // Without the path of its OpenCode, a distro cannot be asked.
    let unknown = distro_target("opencode");
    let parsed = adapter.parse_transcript(SESSION, FOLDER, Some(unknown.place()));
    assert_eq!(parsed.await, ParsedTranscript::default());

    prints(&bench, "1.19.5");
    prints(&bench, EXPORT_1);
    let place = place_from_stored(&stored_distro()).unwrap();
    let parsed = adapter
        .parse_transcript(SESSION, FOLDER, Some(&place))
        .await;
    assert!(!parsed.entries.is_empty());
    let source = format!("/usr/bin/opencode export {SESSION} (WSL: Ubuntu)");
    assert_eq!(parsed.source_path, Some(source));
}

#[tokio::test(start_paused = true)]
async fn finds_the_session_a_terminal_made_in_a_distro() {
    let (bench, adapter) = not_installed(Platform::Windows);
    let spawned = 1_000_000;
    let listed = json!([{
        "id": SESSION, "directory": "/mnt/c/Users/dev/project", "created": spawned + 1,
    }]);
    prints(&bench, "1.19.5");
    prints(&bench, &listed.to_string());
    let stored = stored_distro();
    let wanted: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| true);
    let cwd = r"C:\Users\dev\project";
    let id = adapter.session_id_from_filesystem(spawned, cwd, Some(&stored), wanted);
    assert_eq!(id.await.as_deref(), Some(SESSION));
}

/// The server cannot be attached to, and the refusal quotes what the CLI here printed.
#[tokio::test]
async fn quotes_the_version_it_could_not_read() {
    let (_bench, adapter) = installed("nightly").await;
    let server = server(None);
    let remote = SpawnOptions {
        execution_target: Some(&server),
        ..terminal("pty-1")
    };
    let refusal = adapter.build_command(&remote).unwrap_err().to_string();
    assert_eq!(
        refusal,
        format!("{OPENCODE_VERSION_UNREADABLE} opencode --version printed: nightly")
    );
}

#[tokio::test]
async fn approves_everything_on_a_server_too() {
    let (_bench, adapter) = installed("v2.4.5").await;
    let server = server(None);
    for (permission_mode, approves) in [
        (PermissionMode::BypassPermissions, true),
        (PermissionMode::Plan, false),
    ] {
        let remote = SpawnOptions {
            execution_target: Some(&server),
            session_id: Some(SESSION),
            permission_mode: permission_mode.into(),
            ..terminal("pty-1")
        };
        let command = adapter.build_command(&remote).unwrap();
        assert_eq!(command.contains(" --auto"), approves, "{command}");
    }
}

/// The help says that OpenCode takes a model, and the list of them cannot be read.
#[tokio::test]
async fn takes_a_model_without_a_list_of_them() {
    let (bench, adapter) = installed("1.18.31").await;
    prints(&bench, "  -m, --model        model to use\n");
    let offline = Err(ExecError::Other("offline".to_owned()));
    bench.programs.answers.lock().unwrap().push_back(offline);
    let found = json!(adapter.discover_capabilities(CLI, true).await);
    assert_eq!(found["supportsModelOverride"], true, "{found}");
    assert!(found.get("models").is_none(), "{found}");
}
