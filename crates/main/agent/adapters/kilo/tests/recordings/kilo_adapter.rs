//! The Kilo adapter. The cases are those of `kilo-adapter.test.ts` and of Kilo's part in
//! `opencode-session-delete.test.ts`. What it reads from its database is held against the recordings of OpenCode.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::{DetectOptions, DetectionServices};
use kangentic_agent_common::utility_process::off_main_exec::ExecError;
use kangentic_agent_kilo::*;
use kangentic_agent_kilo::{ExitStep, SpawnCommandOptions};
use kangentic_agent_launch::answer::AnswerStreamEvent;
use kangentic_agent_opencode::opencode::{
    OpenCodeStore, OpenCodeTranscriptInput, SessionRowPresence,
};
use kangentic_agent_opencode::spawn::{AnswerOptions, AnswerRetrieval};
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{PermissionMode, RemoteServerStatus, ResolvedExecutionTarget};
use serde_json::{Value, json};

use crate::bench::{Bench, Started, distro_target, printed, variables};
use crate::support::{PageRequest, page_answer, window};
use crate::{load, load_open_code};

const CLI: &str = "/usr/local/bin/kilo";
const FOLDER: &str = "/repo";
const SESSION: &str = "ses_f19901e1fffekSE4Do8fuQuTEb";
const DATABASE: &str = "/home/dev/.local/share/kilo/kilo.db";
const LOGINS: &str = "/home/dev/.local/share/kilo/auth.json";
const LISTED_MODELS: &str =
    include_str!("../../../../../../../tests/fixtures/kilo-models-verbose-7.8.40.txt");

fn kilo() -> (Bench, KiloAdapter) {
    let bench = Bench::new(Platform::Linux, variables([("PATH", "/usr/bin")]));
    let adapter = KiloAdapter::new(bench.services.clone());
    (bench, adapter)
}

fn server() -> ResolvedExecutionTarget {
    let auth = json!({ "kind": "basic", "username": "", "password": "server-secret" });
    let target =
        json!({ "url": "http://10.0.0.5:4096", "auth": auth, "workingDirectory": "/srv/project" });
    serde_json::from_value(target).unwrap()
}

fn options(cwd: &str) -> SpawnCommandOptions {
    SpawnCommandOptions {
        shell: Some("bash".to_owned()),
        ..SpawnCommandOptions::new(CLI, cwd, PermissionMode::BypassPermissions)
    }
}

fn on_server(cwd: &str, session_id: Option<&str>) -> SpawnCommandOptions {
    SpawnCommandOptions {
        execution_target: Some(server()),
        session_id: session_id.map(str::to_owned),
        ..options(cwd)
    }
}

#[test]
fn declares_what_the_original_does() {
    type Adapter = KiloAdapter;
    let first_output = ["", "x\x1b[?25l", "\x1b[?25h"].map(Adapter::detect_first_output);
    let exit = Adapter::EXIT_SEQUENCE.map(|step| match step {
        ExitStep::Keys(keys) => json!(keys),
        ExitStep::Wait(wait) => json!({ "delayMs": u64::try_from(wait.as_millis()).unwrap() }),
    });
    for case in load("kilo-facts") {
        let tools = Adapter::file_change_tools().into_iter();
        let tools = tools.map(|tool| json!({ "tool": tool.tool, "pathField": tool.path_field }));
        case.assert_returns(&json!({
            "name": Adapter::NAME,
            "displayName": Adapter::DISPLAY_NAME,
            "reportsCompaction": Adapter::REPORTS_COMPACTION,
            "sessionType": Adapter::SESSION_TYPE,
            "processNames": Adapter::PROCESS_NAMES,
            "supportsCallerSessionId": Adapter::SUPPORTS_CALLER_SESSION_ID,
            "resumePromptDelivery": Adapter::RESUME_PROMPT_DELIVERY,
            "capturesInteractiveSessionId": Adapter::CAPTURES_INTERACTIVE_SESSION_ID,
            "kangenticMcp": Adapter::KANGENTIC_MCP,
            "permissions": Adapter::permissions(),
            "defaultPermission": Adapter::DEFAULT_PERMISSION,
            "restoresPermissionModeOnResume": Adapter::RESTORES_PERMISSION_MODE_ON_RESUME,
            "statedPermissionModeWinsOnResume": Adapter::STATED_PERMISSION_MODE_WINS_ON_RESUME,
            "supportsReadOnlyLaunch": Adapter::SUPPORTS_READ_ONLY_LAUNCH,
            "pastedImageNativeExtensions": Adapter::PASTED_IMAGE_NATIVE_EXTENSIONS,
            "liveTelemetryUnsupported": Adapter::live_telemetry_unsupported(),
            "remoteExecutionInfo": Adapter::remote_execution_info(),
            "fileChangeTools": tools.collect::<Vec<_>>(),
            "provesConversationGoneWithoutReportedPath": Adapter::PROVES_CONVERSATION_GONE_WITHOUT_REPORTED_PATH,
            "scopesTranscriptReadsByTime": Adapter::SCOPES_TRANSCRIPT_READS_BY_TIME,
            "subagentSpawnToolName": Adapter::SUBAGENT_SPAWN_TOOL,
            "answerCapabilities": Adapter::ANSWER_CAPABILITIES,
            "exitSequence": exit,
            "canVerifySlashSubmission": Adapter::CAN_VERIFY_SLASH_SUBMISSION,
            "reportsTurnEnd": Adapter::REPORTS_TURN_END,
            "activity": Adapter::ACTIVITY,
            "isFullRewrite": Adapter::STATUS_FILE_IS_FULL_REWRITE,
            "followsSessionStartMoves": Adapter::FOLLOWS_SESSION_START_MOVES,
            "conversationStartsAtFirstPrompt": Adapter::CONVERSATION_STARTS_AT_FIRST_PROMPT,
            "firstOutput": first_output,
        }));
    }
}

/// `--auto` needs the version of the CLI that was found.
#[tokio::test]
async fn starts_the_kilo_it_found() {
    let bench = Bench::new(Platform::Linux, variables([]));
    let own_path = "/home/dev/.kilo/bin/kilo";
    bench.disk.put(own_path, "");
    let adapter = KiloAdapter::new(bench.services.clone());
    let version = printed("kilo 7.8.40\n");
    bench.programs.answers.lock().unwrap().push_back(version);
    let found = SpawnCommandOptions {
        agent_path: own_path.to_owned(),
        ..options(FOLDER)
    };
    let command = || adapter.build_command(&found).unwrap();
    assert_eq!(command(), format!("{own_path} --agent code"));
    let detected = adapter.detect(None, DetectOptions::default()).await;
    assert_eq!(detected.path.as_deref(), Some(own_path));
    assert_eq!(command(), format!("{own_path} --auto --agent code"));
    adapter.invalidate_detection_cache();
    assert_eq!(command(), format!("{own_path} --agent code"));
}

/// npm installs the CLI under two names. The names and their order are those of `detector.ts`.
#[tokio::test]
async fn finds_kilo_by_its_other_name() {
    let bench = Bench::new(Platform::Linux, variables([]));
    let shared = &bench.services.detection;
    let mut services = DetectionServices::new(
        shared.files.clone(),
        shared.off_main.clone(),
        shared.distros.clone(),
        shared.targets.clone(),
        shared.clock.clone(),
        Platform::Linux,
    );
    let asked = Arc::new(Mutex::new(Vec::new()));
    let asks = asked.clone();
    services.look_up = Arc::new(move |name| {
        let found = (name == "kilocode").then(|| "/usr/bin/kilocode".to_owned());
        asks.lock().unwrap().push(name);
        Box::pin(async { Vec::from_iter(found) })
    });
    bench.disk.put("/usr/bin/kilocode", "");
    let version = printed("kilocode 7.8.40\n");
    bench.programs.answers.lock().unwrap().push_back(version);
    let detector = kilo_detector(Arc::new(services), "/home/dev");
    let found = detector.detect(None, DetectOptions::default()).await;
    assert_eq!(*asked.lock().unwrap(), ["kilo", "kilocode"]);
    assert_eq!(found.path.as_deref(), Some("/usr/bin/kilocode"));
    assert_eq!(found.version.as_deref(), Some("7.8.40"));
}

/// Kilo does not run from a distro. A path in one is said to be unsupported, and nothing is started for it.
#[tokio::test]
async fn takes_no_kilo_in_a_distro() {
    let bench = Bench::new(Platform::Windows, variables([]));
    let adapter = KiloAdapter::new(bench.services.clone());
    let path = r"\\wsl.localhost\Ubuntu\usr\bin\kilo";
    let info = adapter.detect(Some(path), DetectOptions::default()).await;
    assert!(!info.found && info.unsupported_target);
    assert_eq!((info.path.as_deref(), &info.version), (Some(path), &None));
    assert!(bench.programs.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_server_that_made_no_session_refuses_the_start() {
    let (bench, adapter) = kilo();
    let target = server();
    let made = json!(adapter.create_session_id(FOLDER, None, None).await);
    let not_asked = json!({ "agentSessionId": null, "outcome": "not_asked" });
    assert_eq!(made, not_asked);
    bench.server.prints(500, "");
    let made = json!(adapter.create_session_id(FOLDER, Some(&target), None).await);
    assert_eq!(made, json!({ "agentSessionId": null, "outcome": "failed" }));
    let refusal = |cwd| {
        let refused = adapter.build_command(&on_server(cwd, None));
        refused.unwrap_err().to_string()
    };
    // It is said as often as it is asked, and the folder is not one of the server's.
    let reason = "The folder /srv/project was not found on the Kilo CLI server.";
    assert_eq!([refusal(FOLDER), refusal(FOLDER)], [reason, reason]);
    assert_eq!(refusal("/other"), KILO_REMOTE_SESSION_NOT_CREATED);
    assert!(adapter.known_targets().is_empty());

    let session = json!({ "id": SESSION });
    bench.server.prints(200, "[]").answers(200, &session);
    let made = json!(adapter.create_session_id(FOLDER, Some(&target), None).await);
    assert_eq!(made, json!({ "agentSessionId": SESSION, "outcome": "ok" }));
    assert_eq!(refusal(FOLDER), KILO_REMOTE_SESSION_NOT_CREATED);
    adapter
        .build_command(&on_server(FOLDER, Some(SESSION)))
        .unwrap();
    assert_eq!(
        adapter.known_targets(),
        [(FOLDER.to_owned(), target.clone())]
    );

    // A start on this computer forgets both.
    bench.server.is_down();
    adapter.create_session_id(FOLDER, Some(&target), None).await;
    adapter.build_command(&options(FOLDER)).unwrap();
    assert!(adapter.known_targets().is_empty());
    assert_eq!(refusal(FOLDER), KILO_REMOTE_SESSION_NOT_CREATED);
    let targets = ["/b", "/a"].map(|cwd| (cwd.to_owned(), target.clone()));
    adapter.adopt_targets(targets.clone());
    assert_eq!(adapter.known_targets(), targets);
}

#[tokio::test(start_paused = true)]
async fn gives_a_server_session_up_without_waiting() {
    let (bench, adapter) = kilo();
    bench.server.prints(200, "").prints(200, "");
    adapter.abandon_fresh_session(SESSION, &server());
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    let asked = bench.server.asked();
    assert_eq!(asked.len(), 2);
    assert!(asked[0].url.contains(&format!("/session/{SESSION}/abort?")));
}

#[test]
fn knows_only_that_somebody_is_signed_in() {
    let (bench, adapter) = kilo();
    assert_eq!(adapter.probe_auth(), None);
    for (logins, expected) in [
        (r#"{"kilo":{"type":"api"}}"#, Some(true)),
        ("{}", None),
        (r#"["x"]"#, None),
        ("null", None),
        ("{bad", None),
    ] {
        bench.disk.put(LOGINS, logins);
        assert_eq!(adapter.probe_auth(), expected, "{logins}");
    }
}

fn input(agent_session_id: &str) -> OpenCodeTranscriptInput<'_> {
    OpenCodeTranscriptInput {
        agent_session_id: Some(agent_session_id),
        cwd: Some(FOLDER),
        ..OpenCodeTranscriptInput::default()
    }
}

/// The database of a recording, as Kilo's own, with its session.
fn with_database(bench: &Bench, case: &Case) -> String {
    *bench.databases.0.lock().unwrap() = case.argument(0);
    bench.disk.put(DATABASE, "");
    case.argument(1)
}

#[tokio::test]
async fn reads_its_sessions_from_its_own_database() {
    let (bench, adapter) = kilo();
    for case in load_open_code("opencode-usage") {
        let session = with_database(&bench, &case);
        case.assert_returns(&adapter.transcript_usage(&input(&session)));
    }
    for case in load_open_code("opencode-tool-counts") {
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
    for case in load_open_code("opencode-subagents") {
        let session = with_database(&bench, &case);
        let usage = adapter.subagent_usage(&session, FOLDER);
        case.assert_returns(&json!([
            adapter.subagent_signature(&session, FOLDER),
            {
                "directoryPresent": usage.directory_present,
                "complete": usage.complete,
                "turns": usage.turns,
                "spawnLinks": usage.spawn_links,
            },
            usage.source_path == DATABASE,
        ]));
    }
    let mut entries = 0;
    for case in load_open_code("opencode-windows") {
        let session = with_database(&bench, &case);
        let spans = case.argument::<Vec<(u64, u64)>>(2).into_iter();
        let answers = spans.map(|(start, length)| {
            let read = adapter.parse_transcript_window(&session, FOLDER, start, length);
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
        let whole = adapter.parse_transcript(&session, FOLDER).await;
        assert_eq!(whole.source_path.as_deref(), Some(DATABASE));
        assert!(whole.total_position.is_some());
        entries += whole.entries.len();
    }
    assert!(entries > 0);
}

/// Only a database that was read and has other sessions says a conversation is gone.
#[test]
fn says_a_conversation_is_gone_only_when_it_knows() {
    let target = distro_target("/usr/bin/kilo");
    let mut gone = 0;
    for case in load_open_code("opencode-presence") {
        let (bench, adapter) = kilo();
        let session = with_database(&bench, &case);
        let store = OpenCodeStore::new(bench.services.store.clone(), Platform::Linux);
        let presence = store.session_row_presence(DATABASE, &session);
        let is_gone = adapter.prove_conversation_gone(&session, FOLDER, None);
        assert_eq!(is_gone, presence == Some(SessionRowPresence::Absent));
        gone += usize::from(is_gone);
        let file = adapter.locate_session_history_file(&session, FOLDER);
        let presence = presence.map(|presence| match presence {
            SessionRowPresence::Present => "present",
            SessionRowPresence::Absent => "absent",
        });
        case.assert_returns(&(presence, file.as_deref() == Some(DATABASE)));
        assert!(!adapter.prove_conversation_gone(&session, FOLDER, Some(target.place())));
        let remote = on_server("/remote", Some(SESSION));
        adapter.build_command(&remote).unwrap();
        assert!(!adapter.prove_conversation_gone(&session, "/remote", None));
    }
    assert!(gone > 0);
}

/// The waits the recording has and the adapter can make: nothing is written while it waits, and it is never stopped.
#[tokio::test(start_paused = true)]
async fn finds_the_session_of_a_terminal() {
    let mut found = 0;
    for case in load_open_code("opencode-capture") {
        let capture: Value = case.argument(0);
        let mut changes = ["maxAttempts", "stopAfter", "later"].iter();
        if changes.any(|option| capture.get(option).is_some()) {
            continue;
        }
        let (bench, adapter) = kilo();
        *bench.databases.0.lock().unwrap() =
            serde_json::from_value(capture["sql"].clone()).unwrap();
        bench.disk.put(DATABASE, "");
        let started = tokio::time::Instant::now();
        let cwd = capture["cwd"].as_str().unwrap_or(FOLDER);
        let id = adapter.session_id_from_filesystem(1_798_081_200_000, cwd, Arc::new(|| true));
        let id = id.await;
        found += usize::from(id.is_some());
        let waited = u64::try_from(started.elapsed().as_millis()).unwrap();
        case.assert_returns(&json!({ "id": id, "waited": waited }));
    }
    assert!(found > 0);
}

/// A session on a server is read there, and never looked for here.
#[tokio::test]
async fn reads_a_session_of_a_server_from_the_server() {
    let (bench, adapter) = kilo();
    let case = load_open_code("opencode-usage").into_iter().next().unwrap();
    let session = with_database(&bench, &case);
    adapter.adopt_targets([(FOLDER.to_owned(), server())]);
    let input = input(&session);
    // Without a server the folder's session is paged from the database of this computer.
    let (local_bench, local) = kilo();
    with_database(&local_bench, &case);
    let asked: PageRequest = serde_json::from_value(json!({ "maxBytes": 200 })).unwrap();
    let page = page_answer(local.read_transcript_page(&session, FOLDER, &asked.into()));
    assert_eq!(page["status"], "ok", "{page}");
    assert!(adapter.transcript_usage(&input).is_none());
    assert!(adapter.transcript_tool_counts(&input).is_none());
    assert!(adapter.transcript_tool_result_tokens(&input).is_none());
    assert!(adapter.subagent_signature(&session, FOLDER).is_none());
    let usage = adapter.subagent_usage(&session, FOLDER);
    assert!(!usage.directory_present && usage.complete && usage.turns.is_empty());
    assert_eq!(usage.source_path, DATABASE);
    let read = adapter.parse_transcript_window(&session, FOLDER, 50, 1000);
    let offsets = [
        read.window.first_byte_offset,
        read.window.next_byte_offset,
        read.window.end_byte,
        read.window.total_bytes,
    ];
    assert_eq!((read.source_path, offsets), (None, [50, 50, 50, 0]));
    assert_eq!(adapter.locate_session_history_file(&session, FOLDER), None);
    let request: PageRequest = serde_json::from_value(json!({ "maxBytes": 200 })).unwrap();
    assert_eq!(
        page_answer(adapter.read_transcript_page(&session, FOLDER, &request.into())),
        json!({ "status": "unavailable", "reason": "unsupported_agent" })
    );
    let evidence = adapter.session_id_store_evidence(FOLDER, Some(0), &HashSet::new());
    assert_eq!(json!(evidence), "unknown");
    let evidence = adapter.session_id_hook_load_evidence(FOLDER, Some(0), Some("/events.jsonl"));
    assert_eq!(json!(evidence), "unknown");
    let found = adapter.session_id_from_filesystem(0, FOLDER, Arc::new(|| true));
    assert_eq!(found.await, None);

    let part = json!({ "type": "text", "text": "hello kilo" });
    let info = json!({ "id": "m1", "role": "user", "time": { "created": 5 } });
    let messages = json!([{ "info": info, "parts": [part] }]);
    bench.server.answers(200, &messages);
    let transcript = adapter.parse_transcript(SESSION, FOLDER).await;
    let address = format!("http://10.0.0.5:4096/session/{SESSION}/message");
    assert_eq!(transcript.source_path.as_deref(), Some(&*address));
    assert_eq!(transcript.total_position, None);
    let entries = json!(transcript.entries).to_string();
    assert!(entries.contains("hello kilo"), "{entries}");
    // The user name of the server's own default.
    let login = "Basic a2lsbzpzZXJ2ZXItc2VjcmV0".to_owned();
    let asked = bench.server.asked();
    assert!(
        asked[0]
            .headers
            .contains(&("Authorization".to_owned(), login))
    );
}

/// What the database says of a terminal that has no session yet, and what the plugin's marker says.
#[test]
fn looks_for_evidence_on_this_computer() {
    let (bench, adapter) = kilo();
    for case in load_open_code("opencode-evidence") {
        *bench.databases.0.lock().unwrap() = case.argument(0);
        bench.disk.put(DATABASE, "");
        let evidence = adapter.session_id_store_evidence(
            &case.argument::<String>(1),
            case.argument(2),
            &case.argument(3),
        );
        case.assert_returns(&evidence);
    }
    let folder = "/projects/my-app/.kangentic/sessions/s1";
    let events = format!("{folder}/events.jsonl");
    let spawned_at = 1_795_608_000_000_i64;
    let read =
        |events| json!(adapter.session_id_hook_load_evidence(FOLDER, Some(spawned_at), events));
    let state = json!({ "setupAt": spawned_at, "firstEventAt": spawned_at + 1 });
    let marker = format!("{folder}/opencode-plugin.json");
    bench.disk.put(&marker, state.to_string());
    assert_eq!(read(Some(&events)), "events");
    for nothing in [None, Some("")] {
        assert_eq!(read(nothing), "unknown");
    }
    // One of an earlier start.
    let earlier = json!({ "setupAt": spawned_at - 60_000, "firstEventAt": null });
    bench.disk.put(&marker, earlier.to_string());
    assert_eq!(read(Some(&events)), "none");
}

#[test]
fn a_projects_move_reaches_its_database() {
    let cases = load_open_code("opencode-relocation-linux");
    let (old, new): (String, String) = (cases[0].argument(1), cases[0].argument(2));
    let (bench, adapter) = kilo();
    *bench.databases.0.lock().unwrap() = cases[0].argument(0);
    adapter.on_project_relocated(&old, &new);
    assert_eq!(bench.databases.opened(), Vec::<String>::new());
    bench.disk.put(DATABASE, "");
    adapter.on_project_relocated(&old, &new);
    assert_eq!(bench.databases.opened(), [DATABASE]);
}

/// The models are those of `kilo models --verbose` 7.8.40.
#[tokio::test]
async fn lists_the_models() {
    let (bench, adapter) = kilo();
    bench.disk.put(CLI, "");
    let help = printed("  -m, --model        model to use\n");
    let answers = [help, printed(LISTED_MODELS)];
    bench.programs.answers.lock().unwrap().extend(answers);
    let found = json!(adapter.discover_capabilities(CLI, true).await);
    let models = found["models"].as_array().unwrap();
    assert!(models.contains(&json!("stub/stub-model")), "{models:?}");
    let names = found["modelDisplayNames"].as_object().unwrap();
    let (id, name) = names.iter().next().unwrap();
    assert_eq!(adapter.model_display_name(id).as_deref(), name.as_str());
    let configured = |model: &str| {
        let command = format!("kilo --model {model}");
        json!(adapter.configured_model_from_command(&command))
    };
    assert_eq!(configured(id), json!({ "id": id, "displayName": name }));
    assert_eq!(
        configured("a/b/c"),
        json!({ "id": "a/b/c", "displayName": "a/b/c" })
    );
    assert_eq!(adapter.configured_model_from_command("kilo"), None);
    let help = printed("Usage: kilo\n");
    bench.programs.answers.lock().unwrap().push_back(help);
    let found = json!(adapter.discover_capabilities(CLI, true).await);
    assert_eq!(
        found,
        json!({ "supportsModelOverride": false, "effortLevels": [] })
    );
}

/// What a run prints that answers `text` in `session`.
fn answer(session: &str, text: &str) -> String {
    let part = json!({ "type": "text", "text": text });
    let line = json!({ "type": "text", "sessionID": session, "part": part });
    format!("{line}\n")
}

fn started(bench: &Bench) -> Vec<Arc<Started>> {
    bench.replays.started.lock().unwrap().clone()
}

fn prints(bench: &Bench, texts: &[&str]) {
    let prints = texts.iter().map(|&text| (text.to_owned(), 0));
    bench.replays.prints.lock().unwrap().extend(prints);
}

#[tokio::test]
async fn deletes_the_session_of_an_answer() {
    let (bench, adapter) = kilo();
    prints(&bench, &[&answer(SESSION, "Four."), ""]);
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
    let prompt = "2 + 2?".to_owned();
    let run = adapter.answer_from_context(prompt, CLI, "/work", Some("stub/model"), options);
    assert_eq!(run.await.unwrap(), "Four.");
    assert_eq!(heard.lock().unwrap().len(), 1);
    let started = started(&bench);
    let [run, delete] = &*started else {
        unreachable!("{} programs", started.len())
    };
    assert_eq!(run.stdin(), "2 + 2?");
    let args = "run --agent plan --format json --pure --model stub/model";
    assert_eq!(run.args.join(" "), args);
    let config: Value = serde_json::from_str(&run.options.env["KILO_CONFIG_CONTENT"]).unwrap();
    let entry = &config["mcp"]["kangentic"];
    assert_eq!(entry["url"], "http://127.0.0.1:4100/mcp/p");
    assert_eq!(delete.args, ["session", "delete", SESSION]);
    assert_eq!(delete.options.env.get("KILO_CONFIG_CONTENT"), None);
    for program in [run, delete] {
        assert_eq!(program.command, CLI);
        assert_eq!(program.options.cwd.as_deref(), Some("/work"));
        assert_eq!(program.options.env["KILO_NO_DAEMON"], "1");
    }
}

#[tokio::test]
async fn deletes_nothing_when_the_id_is_not_kilos() {
    for id in [
        "abc_12345678",
        "ses_short",
        "ses_abc def12345",
        "ses_abc;calc12345",
    ] {
        let (bench, adapter) = kilo();
        prints(&bench, &[&answer(id, "Four.")]);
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

#[tokio::test]
async fn names_a_task() {
    let (bench, adapter) = kilo();
    prints(&bench, &[&answer(SESSION, "\"Fix the login\"\n"), ""]);
    let title = adapter.summarize("The login fails", CLI, "/work", None, None);
    assert_eq!(title.await.unwrap(), "Fix the login");
    assert!(started(&bench)[0].stdin().contains("The login fails"));
    // A run that failed leaves a session too.
    let error = json!({ "message": "No credits" });
    let failed = json!({ "type": "error", "sessionID": SESSION, "error": error });
    prints(&bench, &[&format!("{failed}\n"), ""]);
    let title = adapter.summarize("The login fails", CLI, "/work", None, None);
    let error = title.await.unwrap_err().to_string();
    assert!(error.contains("No credits"), "{error}");
    assert_eq!(started(&bench).len(), 4);
}

/// The server said it made the session, and the connection broke before it said which.
#[tokio::test]
async fn a_server_whose_answer_breaks_off_made_no_session() {
    let (bench, adapter) = kilo();
    bench.server.prints(200, "[]").prints(200, "breaks off");
    let made = json!(
        adapter
            .create_session_id(FOLDER, Some(&server()), None)
            .await
    );
    assert_eq!(made, json!({ "agentSessionId": null, "outcome": "failed" }));
    let refused = adapter.build_command(&on_server(FOLDER, None));
    assert_eq!(
        refused.unwrap_err().to_string(),
        "The Kilo CLI server could not be reached. Check its URL with Test connection."
    );
}

#[tokio::test]
async fn asks_the_server_it_is_given_how_it_is() {
    let (bench, adapter) = kilo();
    let target = server();
    let auth = serde_json::to_value(&target).unwrap()["auth"].take();
    let execution = json!({ "url": "http://10.0.0.5:4096", "auth": auth });
    let execution = serde_json::from_value(execution).unwrap();
    bench.server.is_down();
    let status = adapter.probe_server(&execution).await;
    assert!(
        matches!(status, RemoteServerStatus::NotReachable { .. }),
        "{status:?}"
    );
    let asked = bench.server.asked();
    assert!(
        asked[0].url.starts_with("http://10.0.0.5:4096/"),
        "{}",
        asked[0].url
    );
}

/// The help says that Kilo takes a model, and the list of them cannot be read.
#[tokio::test]
async fn takes_a_model_without_a_list_of_them() {
    let (bench, adapter) = kilo();
    bench.disk.put(CLI, "");
    let help = printed("  -m, --model        model to use\n");
    let answers = [help, Err(ExecError::Other("offline".to_owned()))];
    bench.programs.answers.lock().unwrap().extend(answers);
    let found = json!(adapter.discover_capabilities(CLI, true).await);
    assert_eq!(found["supportsModelOverride"], true, "{found}");
    assert!(found.get("models").is_none(), "{found}");
}
