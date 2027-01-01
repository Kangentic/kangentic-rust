use std::sync::mpsc;
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectOptions;
use kangentic_agent_common::agent::cli::cli_target::place_from_stored;
use kangentic_agent_common::agent::hooks::hook_utils::{AgentHook, HookShell};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_goose::spawn::{ParsedTranscript, SpawnOptions};
use kangentic_agent_goose::store::TimeWindow;
use kangentic_agent_goose::*;
use kangentic_shared_types::{
    Number, OrUnknown, PermissionMode, SessionUsagePatch, StoredCliTarget,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::bench::{Bench, distro_target, printed, variables};
use crate::load;
use crate::log::Log;

const NAME: &str = "11111111-2222-4333-8444-555555555555";
const EXPORT: &str =
    include_str!("../../../../../../../tests/fixtures/goose-1.57.0-session-export.json");

#[test]
fn declares_what_the_original_does() {
    for case in load("goose-adapter-facts") {
        let files = GooseAdapter::REMOTE_FILES;
        assert!(files.private.is_empty());
        let tools = GooseAdapter::file_change_tools().into_iter();
        let tools = tools.map(|tool| json!({ "tool": tool.tool, "pathField": tool.path_field }));
        let variables = [("name".to_owned(), "test".to_owned())];
        case.assert_returns(&json!({
            "name": GooseAdapter::NAME,
            "displayName": GooseAdapter::DISPLAY_NAME,
            "sessionType": GooseAdapter::SESSION_TYPE,
            "processNames": GooseAdapter::PROCESS_NAMES,
            "supportsCallerSessionId": GooseAdapter::SUPPORTS_CALLER_SESSION_ID,
            "kangenticMcp": GooseAdapter::KANGENTIC_MCP,
            "resumePromptDelivery": GooseAdapter::RESUME_PROMPT_DELIVERY,
            "supportsWslCli": GooseAdapter::SUPPORTS_WSL_CLI,
            "remoteCliName": GooseAdapter::REMOTE_CLI_NAME,
            "remoteFiles": { "home": files.home, "project": files.project },
            "permissions": GooseAdapter::permissions(),
            "defaultPermission": GooseAdapter::DEFAULT_PERMISSION,
            "pastedImageReferenceTemplate": GooseAdapter::PASTED_IMAGE_REFERENCE_TEMPLATE,
            "fileChangeTools": tools.collect::<Vec<_>>(),
            "scopesTranscriptReadsByTime": GooseAdapter::SCOPES_TRANSCRIPT_READS_BY_TIME,
            "answerCapabilities": GooseAdapter::ANSWER_CAPABILITIES,
            "exitSequence": GooseAdapter::EXIT_SEQUENCE,
            "reportsTurnEnd": GooseAdapter::REPORTS_TURN_END,
            "activity": GooseAdapter::ACTIVITY,
            "isFullRewrite": GooseAdapter::STATUS_FILE_IS_FULL_REWRITE,
            "suppressesPtyFallback": GooseAdapter::STREAM_SUPPRESSES_PTY_FALLBACK,
            "firstOutput": (GooseAdapter::detect_first_output(""), GooseAdapter::detect_first_output("x")),
            "template": GooseAdapter::interpolate_template("{{name}} - {{unknown}}", &variables.into()),
        }));
    }
    assert_eq!(
        json!(GooseAdapter::capabilities()),
        json!({ "supportsModelOverride": true })
    );
    assert_eq!(
        json!(GooseAdapter::parse_event(r#"{"ts":1,"type":"idle"}"#)),
        json!({ "ts": 1, "type": "idle" })
    );
    for line in ["not json", r#"{"ts":1}"#, "null", "[]", r#""x""#] {
        assert!(GooseAdapter::parse_event(line).is_none(), "{line}");
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Launch {
    agent_path: String,
    cwd: String,
    permission_mode: Option<OrUnknown<PermissionMode>>,
    prompt: Option<String>,
    session_id: Option<String>,
    #[serde(default)]
    resume: bool,
    #[serde(default)]
    non_interactive: bool,
    shell: Option<String>,
    model: Option<String>,
    events_output_path: Option<String>,
    mcp_server_enabled: Option<bool>,
    mcp_server_url: Option<String>,
    mcp_server_token: Option<String>,
}

impl Launch {
    fn options(&self) -> SpawnOptions<'_> {
        let mut options = SpawnOptions::new(&self.agent_path, &self.cwd);
        if let Some(mode) = &self.permission_mode {
            options.permission_mode = mode.clone();
        }
        SpawnOptions {
            prompt: self.prompt.as_deref(),
            session_id: self.session_id.as_deref(),
            resume: self.resume,
            non_interactive: self.non_interactive,
            shell: self.shell.as_deref(),
            model: self.model.as_deref(),
            events_output_path: self.events_output_path.as_deref(),
            mcp_server_enabled: self.mcp_server_enabled,
            mcp_server_url: self.mcp_server_url.as_deref(),
            mcp_server_token: self.mcp_server_token.as_deref(),
            ..options
        }
    }
}

fn starts_as_the_original_on(platform: Platform, recording: &str) {
    for case in load(recording) {
        let launch: Launch = case.argument(0);
        let environment: Environment = case.argument(1);
        let bench = Bench::new(platform, environment.clone());
        for path in case.files().keys() {
            bench.disk.put(path, "");
        }
        let root = &environment["GOOSE_PATH_ROOT"];
        if let Some(config) = case.argument::<Option<String>>(2) {
            bench
                .disk
                .put(&platform.join(&[root, "config", "config.yaml"]), config);
        }
        let sql: Vec<String> = case.argument(3);
        if !sql.is_empty() {
            bench.disk.put(
                &platform.join(&[root, "data", "sessions", "sessions.db"]),
                "",
            );
        }
        *bench.databases.0.lock().unwrap() = sql;
        let adapter = GooseAdapter::new(bench.services);
        let whole = launch.options();
        let command = adapter.build_command(&SpawnOptions {
            events_output_path: None,
            ..whole.clone()
        });
        let command = command.unwrap();
        // The app's own program is the relay here, and a script for node in the original.
        let ours = "/app/kangentic-hook mcp-relay-bridge";
        case.assert_returns(&json!({
            "command": command.replace(ours, "node /app/mcp-relay-bridge.js"),
            "env": adapter.build_env(&whole),
            "model": GooseAdapter::configured_model_from_command(&command),
        }));
    }
}

#[test]
fn starts_on_linux() {
    starts_as_the_original_on(Platform::Linux, "goose-launch-linux");
}

#[test]
fn starts_on_windows() {
    starts_as_the_original_on(Platform::Windows, "goose-launch-win32");
}

#[test]
fn reads_the_model_from_a_command() {
    for case in load("goose-model-from-command") {
        case.assert_returns(&GooseAdapter::configured_model_from_command(
            &case.argument::<String>(0),
        ));
    }
}

#[test]
fn builds_the_hooks() {
    let hook = AgentHook::new("/app/kangentic-hook", Platform::Linux);
    for case in load("goose-hooks") {
        let hooks = build_goose_hooks(|event, directives| {
            let events_path = format!("env:{GOOSE_EVENTS_PATH_ENV}");
            let command = hook.event_command(
                HookShell::ShOrPowerShell,
                &events_path,
                event.as_str(),
                directives,
            )?;
            let arguments = command.split_once(" event-bridge ").unwrap().1;
            Ok(format!(r#"node "/app/event-bridge.js" {arguments}"#))
        });
        case.assert_returns(&hooks.unwrap());
    }
    for case in load("goose-windows-hook-path") {
        let environment: Environment = case.argument(0);
        let present: Vec<String> = case.argument(1);
        let answer =
            goose_windows_hook_path(&environment, |path| present.iter().any(|file| file == path));
        case.assert_returns(&answer.map(|entry| Environment::from([entry])));
    }
}

#[test]
fn names_the_relay_of_a_resumed_session() {
    for case in load("goose-resumed-relay-name") {
        let saved: Option<Vec<GooseSavedExtension>> = case.argument(0);
        let present: Vec<String> = case.argument(1);
        let configured: Vec<String> = case.argument(2);
        let exists = |path: &str| present.iter().any(|file| file == path);
        case.assert_returns(&resumed_relay_name(saved.as_deref(), exists, &configured));
    }
}

/// The original's relay is known by its script. This app's is its own program, given one argument.
#[test]
fn knows_the_relay_this_app_saved() {
    let saved = |args: &[&str]| {
        [GooseSavedExtension {
            name: "kangentic".to_owned(),
            command: Some("/app/kangentic-hook".to_owned()),
            args: args.iter().map(|&argument| argument.to_owned()).collect(),
        }]
    };
    let name =
        |args: &[&str], exists: bool| resumed_relay_name(Some(&saved(args)), |_| exists, &[]);
    assert_eq!(name(&["mcp-relay-bridge"], true), None);
    for (args, exists) in [
        (&["mcp-relay-bridge"][..], false),
        (&["mcp-relay-bridge", "x"], true),
        (&["serve"], true),
    ] {
        assert_eq!(
            name(args, exists).as_deref(),
            Some("kangentic_2"),
            "{args:?}"
        );
    }
}

const MCP_URL: &str = "http://127.0.0.1:4100/mcp/project/session";
const FOLDER: &str = "/projects/my-app";
const HOOKS: &str = "/projects/my-app/.agents/plugins/kangentic-goose/hooks/hooks.json";

fn with_tools(cwd: &str) -> SpawnOptions<'_> {
    SpawnOptions {
        session_id: Some(NAME),
        mcp_server_url: Some(MCP_URL),
        mcp_server_token: Some("token"),
        ..SpawnOptions::new("goose", cwd)
    }
}

/// `goose-mcp-relay.test.ts`: Goose splits the extension's command line itself.
#[test]
fn quotes_a_relay_with_a_space_for_gooses_own_splitter() {
    let command = |hook: &str, shell: &str| {
        let bench = Bench::with_hook(Platform::Windows, Environment::new(), hook);
        let options = SpawnOptions {
            shell: Some(shell),
            ..with_tools(FOLDER)
        };
        GooseAdapter::new(bench.services)
            .build_command(&options)
            .unwrap()
    };
    let spaced = r"C:\Program Files\Kangentic\hook.exe";
    for shell in ["powershell", "cmd", "pwsh"] {
        let flag = r#"--with-extension "kangentic:'C:/Program Files/Kangentic/hook.exe' mcp-relay-bridge""#;
        assert!(command(spaced, shell).contains(flag), "{shell}");
    }
    let flag = r"--with-extension 'kangentic:'\''C:/Program Files/Kangentic/hook.exe'\'' mcp-relay-bridge'";
    assert!(command(spaced, "bash").contains(flag));
    let apostrophe = "/opt/dev's apps/hook";
    assert!(!command(apostrophe, "powershell").contains("--with-extension"));
    let flag = r#"--with-extension 'kangentic:"/opt/dev'\''s apps/hook" mcp-relay-bridge'"#;
    let command = command(apostrophe, "bash");
    assert!(command.contains(flag), "{command}");
}

/// Goose ends a launch that brings a name its session has, so the relay the session saved is not passed again.
#[test]
fn a_resume_leaves_the_relay_its_session_saved_alone() {
    let bench = Bench::new(Platform::Linux, variables([("GOOSE_PATH_ROOT", "/goose")]));
    bench.disk.put("/goose/data/sessions/sessions.db", "");
    let extension = json!({
        "type": "stdio", "name": "kangentic", "cmd": "/app/kangentic-hook", "args": ["mcp-relay-bridge"],
    });
    let saved = json!({ "enabled_extensions.v0": { "extensions": [extension] } });
    *bench.databases.0.lock().unwrap() = vec![
        "CREATE TABLE sessions (id TEXT PRIMARY KEY, name TEXT, extension_data TEXT)".to_owned(),
        format!("INSERT INTO sessions VALUES ('1', '{NAME}', '{saved}')"),
    ];
    let adapter = GooseAdapter::new(bench.services);
    let resumed = SpawnOptions {
        resume: true,
        shell: Some("bash"),
        ..with_tools(FOLDER)
    };
    // The program it was saved with is gone, so the session gets one it can start.
    let command = adapter.build_command(&resumed).unwrap();
    assert!(
        command.contains("--with-extension 'kangentic_2:"),
        "{command}"
    );
    bench.disk.put("/app/kangentic-hook", "");
    let command = adapter.build_command(&resumed).unwrap();
    assert!(!command.contains("--with-extension"), "{command}");
}

fn session<'a>(pty_session_id: &'a str, name: &'a str) -> SpawnOptions<'a> {
    SpawnOptions {
        shell: Some("bash"),
        pty_session_id: Some(pty_session_id),
        session_id: Some(name),
        events_output_path: Some("/projects/my-app/sessions/s1/events.jsonl"),
        ..SpawnOptions::new("/usr/bin/goose", FOLDER)
    }
}

/// `goose-hook-manager.test.ts`
#[test]
fn keeps_the_plugin_until_the_last_session_of_the_folder_ends() {
    let bench = Bench::new(Platform::Linux, Environment::new());
    let disk = bench.disk;
    disk.put("/projects/my-app/.git/HEAD", "ref: refs/heads/main\n");
    disk.put(
        "/projects/my-app/.agents/plugins/kangentic/plugin.json",
        "{}",
    );
    let adapter = GooseAdapter::new(bench.services);
    let without_events = SpawnOptions {
        events_output_path: None,
        ..session("pty-0", "a")
    };
    adapter.build_command(&without_events).unwrap();
    assert!(!disk.files().contains_key(HOOKS));

    adapter.build_command(&session("pty-1", "a")).unwrap();
    adapter.build_command(&session("pty-2", "b")).unwrap();
    let files = disk.files();
    assert_eq!(
        files["/projects/my-app/.agents/plugins/kangentic-goose/plugin.json"],
        "{\n  \"name\": \"kangentic-goose\",\n  \"version\": \"1.0.0\",\n  \"description\": \"Kangentic activity hooks\"\n}"
    );
    let hooks: Value = serde_json::from_str(&files[HOOKS]).unwrap();
    assert_eq!(hooks["hooks"].as_object().unwrap().len(), 7);
    let stop = hooks["hooks"]["Stop"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert!(stop.contains("event-bridge") && stop.contains("env:KANGENTIC_GOOSE_EVENTS_PATH"));
    let excluded: Vec<&str> = files["/projects/my-app/.git/info/exclude"]
        .lines()
        .collect();
    assert!(excluded.contains(&".agents/plugins/kangentic-goose/"));
    assert!(!excluded.contains(&".kangentic/"));

    adapter.remove_hooks(FOLDER, Some("pty-1"));
    assert!(disk.files().contains_key(HOOKS));
    adapter.remove_hooks(FOLDER, Some("pty-2"));
    assert!(!disk.files().contains_key(HOOKS));
    // Another tool's plugin stays.
    assert!(
        disk.files()
            .contains_key("/projects/my-app/.agents/plugins/kangentic/plugin.json")
    );

    adapter.build_command(&session("pty-1", "a")).unwrap();
    adapter.remove_hooks(FOLDER, None);
    assert!(!disk.files().contains_key(HOOKS));
}

#[test]
fn folds_up_the_folders_only_its_plugin_was_in() {
    let bench = Bench::new(Platform::Linux, Environment::new());
    let hook = AgentHook::new("/app/kangentic-hook", Platform::Linux);
    bench.disk.put_folder(FOLDER);
    write_goose_hooks(&*bench.disk, Platform::Linux, &hook, FOLDER, None);
    assert!(bench.disk.files().contains_key(HOOKS));
    remove_goose_hooks(&*bench.disk, Platform::Linux, FOLDER);
    let left =
        kangentic_agent_common::files::Files::exists(&*bench.disk, "/projects/my-app/.agents");
    assert!(!left);
}

/// The distro cases of `goose-hook-manager.test.ts` and `goose-mcp-relay.test.ts`.
#[test]
fn runs_the_folders_script_for_a_goose_in_a_distro() {
    let bench = Bench::new(Platform::Windows, Environment::new());
    let folder = r"C:\projects\my-app";
    bench
        .disk
        .put(r"C:\projects\my-app\.git\HEAD", "ref: refs/heads/main\n");
    let target = distro_target("/usr/bin/goose");
    let adapter = GooseAdapter::new(bench.services);
    let options = SpawnOptions {
        shell: Some("bash"),
        cli_target: Some(&target),
        events_output_path: Some(r"C:\projects\my-app\sessions\s1\events.jsonl"),
        ..with_tools(folder)
    };
    let script = "/mnt/c/projects/my-app/.kangentic/goose-wsl-hook.sh";
    assert_eq!(
        adapter.build_command(&options).unwrap(),
        format!("/usr/bin/goose session -n {NAME} --with-extension 'kangentic:sh {script} mcp'")
    );
    let env = json!({ "GOOSE_MODE": "smart_approve", "KANGENTIC_MCP_URL": MCP_URL, "KANGENTIC_MCP_TOKEN": "token" });
    assert_eq!(json!(adapter.build_env(&options)), env);
    let files = bench.disk.files();
    let hooks: Value = serde_json::from_str(
        &files["C:/projects/my-app/.agents/plugins/kangentic-goose/hooks/hooks.json"],
    )
    .unwrap();
    for rules in hooks["hooks"].as_object().unwrap().values() {
        let command = rules[0]["hooks"][0]["command"].as_str().unwrap();
        assert!(
            command.starts_with("sh ") && command.contains(script),
            "{command}"
        );
    }
    let stop = hooks["hooks"]["Stop"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert!(stop.contains(" event idle"));
    assert!(files.contains_key("C:/projects/my-app/.kangentic/goose-wsl-hook.sh"));
    assert!(files.contains_key("C:/projects/my-app/sessions/s1/wsl-hooks/wsl-hook.sh"));
    assert!(
        files["C:/projects/my-app/.git/info/exclude"]
            .lines()
            .any(|line| line == ".kangentic/")
    );

    let resumed = SpawnOptions {
        resume: true,
        ..options.clone()
    };
    assert_eq!(
        adapter.build_command(&resumed).unwrap(),
        format!("/usr/bin/goose session -r -n {NAME}")
    );
    let without_folder = SpawnOptions {
        events_output_path: None,
        ..options
    };
    assert!(
        !adapter
            .build_command(&without_folder)
            .unwrap()
            .contains("--with-extension")
    );
    assert_eq!(
        json!(adapter.build_env(&without_folder)),
        json!({ "GOOSE_MODE": "smart_approve" })
    );
}

#[tokio::test]
async fn finds_goose_and_not_another_program_of_that_name() {
    let bench = Bench::new(Platform::Linux, Environment::new());
    bench.disk.put("/custom/goose", "");
    let adapter = GooseAdapter::new(bench.services);
    let answer = |text| {
        bench
            .programs
            .answers
            .lock()
            .unwrap()
            .push_back(printed(text))
    };
    answer(" 1.62.0");
    let found = adapter
        .detect(Some("/custom/goose"), DetectOptions::default())
        .await;
    assert_eq!(
        (found.found, found.version.as_deref()),
        (true, Some("1.62.0"))
    );
    adapter
        .detect(Some("/custom/goose"), DetectOptions::default())
        .await;
    assert_eq!(bench.programs.asked.lock().unwrap().len(), 1);
    adapter.invalidate_detection_cache();
    answer("goose version: v3.24.1");
    let other = adapter
        .detect(Some("/custom/goose"), DetectOptions::default())
        .await;
    assert_eq!((other.found, other.version.as_deref()), (false, None));
}

fn host() -> StoredCliTarget {
    serde_json::from_value(json!({
        "kind": "ssh", "hostId": "host-a", "home": "/home/dev", "shellName": "bash", "localHome": "/mirror",
        "roots": [{ "local": "/shell", "host": "/home/dev/project" }], "linuxCliPath": "goose",
    }))
    .unwrap()
}

/// `goose-ssh-transcript.test.ts`
#[test]
fn reads_the_copy_of_a_hosts_export() {
    let bench = Bench::new(Platform::Linux, Environment::new());
    let adapter = GooseAdapter::new(bench.services);
    let snapshot = |id: &str| adapter.remote_transcript_snapshot(id, "/shell", &host());
    let copy = format!("/mirror/.kangentic/transcripts/goose/{NAME}.json");
    let asked = snapshot(NAME).unwrap();
    assert_eq!(
        json!(asked),
        json!({ "file": "goose", "args": ["session", "export", "--name", NAME, "--format", "json"], "cwd": "/home/dev/project", "localPath": copy })
    );
    for id in ["../../x", "--help", "-n", "; rm -rf ~", ""] {
        assert!(snapshot(id).is_none(), "{id}");
    }
    let distro = serde_json::from_value(json!({ "kind": "wsl", "distro": "Ubuntu" })).unwrap();
    assert!(
        adapter
            .remote_transcript_snapshot(NAME, "/shell", &distro)
            .is_none()
    );

    let place = place_from_stored(&host()).unwrap();
    let input = GooseTranscriptInput {
        agent_session_id: Some(NAME),
        place: Some(&place),
        ..GooseTranscriptInput::default()
    };
    assert_eq!(
        adapter.locate_session_history_file(NAME, Some(&place)),
        None
    );
    assert_eq!(
        adapter.parse_transcript(NAME, Some(&place)),
        ParsedTranscript::default()
    );
    assert!(adapter.transcript_usage(&input).is_none());
    assert!(adapter.transcript_tool_counts(&input).is_none());
    assert!(adapter.transcript_tool_result_tokens(&input).is_none());

    bench.disk.put(&copy, EXPORT);
    assert_eq!(
        adapter
            .locate_session_history_file(NAME, Some(&place))
            .as_deref(),
        Some(copy.as_str())
    );
    assert_eq!(adapter.locate_session_history_file(NAME, None), None);
    let parsed = adapter.parse_transcript(NAME, Some(&place));
    assert_eq!(parsed.source_path.as_deref(), Some(copy.as_str()));
    assert_eq!(parsed.total_position, None);
    let text = json!(parsed.entries).to_string();
    assert!(text.contains("echo probe-tool-output") && !text.contains("turn-context"));
    assert_eq!(
        json!(adapter.transcript_usage(&input)),
        json!({ "inputTokens": 3702, "outputTokens": 168 })
    );
    assert_eq!(
        json!(adapter.transcript_tool_counts(&input))["toolBreakdown"][0]["toolName"],
        "shell"
    );
    assert!(adapter.transcript_tool_result_tokens(&input).unwrap()["shell"] > Number::from(0_u32));
    let later = GooseTranscriptInput {
        window: TimeWindow {
            since_ms: Some(Number::new(9_007_199_254_740_991.0)),
            until_ms: None,
        },
        ..input
    };
    assert!(adapter.transcript_tool_counts(&later).is_none());
}

const SESSIONS: &str =
    "CREATE TABLE sessions (id TEXT PRIMARY KEY, name TEXT, total_tokens INTEGER)";

fn with_sessions(tokens: u32) -> Vec<String> {
    vec![
        SESSIONS.to_owned(),
        format!("INSERT INTO sessions VALUES ('1', 'name-1', {tokens}), ('2', 'name-2', 5)"),
    ]
}

#[test]
fn reads_only_a_goose_on_this_computer_from_its_database() {
    let bench = Bench::new(Platform::Linux, variables([("GOOSE_PATH_ROOT", "/goose")]));
    let database = "/goose/data/sessions/sessions.db";
    bench.disk.put(database, "");
    *bench.databases.0.lock().unwrap() = with_sessions(1000);
    let adapter = GooseAdapter::new(bench.services);
    let parsed = adapter.parse_transcript("name-1", None);
    assert_eq!(parsed.source_path.as_deref(), Some(database));
    let target = distro_target("/usr/bin/goose");
    for (agent_session_id, place) in [
        (Some("name-1"), Some(target.place())),
        (None, None),
        (Some(""), None),
    ] {
        let input = GooseTranscriptInput {
            agent_session_id,
            place,
            ..GooseTranscriptInput::default()
        };
        assert!(adapter.transcript_usage(&input).is_none());
        assert!(adapter.transcript_tool_counts(&input).is_none());
        assert!(adapter.transcript_tool_result_tokens(&input).is_none());
    }
    assert_eq!(
        adapter.parse_transcript("name-1", Some(target.place())),
        ParsedTranscript::default()
    );
    let asked =
        serde_json::from_value::<crate::support::PageRequest>(json!({ "maxBytes": 200 })).unwrap();
    let asked = asked.into();
    let page =
        |place| crate::support::page_answer(adapter.read_transcript_page("name-1", &asked, place));
    assert_eq!(
        page(Some(target.place())),
        json!({ "status": "unavailable", "reason": "unsupported_agent" })
    );
    assert_ne!(page(None)["reason"], "unsupported_agent");
}

#[tokio::test]
async fn answers_and_names_a_task() {
    let bench = Bench::new(Platform::Linux, variables([("PATH", "/usr/bin")]));
    let prints = ["Four.\n", "\"Fix the login\"\n"].map(|text| (text.to_owned(), 0));
    bench.replays.prints.lock().unwrap().extend(prints);
    let adapter = GooseAdapter::new(bench.services);
    let run = adapter.answer_from_context(
        "2 + 2?".to_owned(),
        "/usr/bin/goose",
        "/work",
        Some("gpt-4o"),
    );
    assert_eq!(run.await.unwrap(), "Four.");
    let title = adapter.summarize("The login fails", "/usr/bin/goose", "/work", None);
    assert_eq!(title.await.unwrap(), "Fix the login");
    let started = bench.replays.started.lock().unwrap();
    let [answer, title] = &**started else {
        unreachable!("{} programs", started.len())
    };
    assert_eq!(answer.command, "/usr/bin/goose");
    assert_eq!(
        answer.args.join(" "),
        "run -i - --no-session -q --model gpt-4o"
    );
    assert_eq!(answer.stdin(), "2 + 2?");
    assert_eq!(answer.options.cwd.as_deref(), Some("/work"));
    assert_eq!(answer.options.env["GOOSE_MODE"], "chat");
    assert_eq!(title.args.join(" "), "run -i - --no-session -q");
    assert!(title.stdin().contains("The login fails"));
}

/// The next usage a poll reports, or `None` once a few of them reported none.
async fn next(reported: &mpsc::Receiver<SessionUsagePatch>) -> Option<Value> {
    for _ in 0..4 {
        if let Ok(usage) = reported.try_recv() {
            return Some(json!(usage)["contextWindow"]["usedTokens"].clone());
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
    None
}

/// The launch record of `goose-hook-manager.test.ts`, and the poll of `attachSession`.
#[tokio::test(start_paused = true)]
async fn reports_the_usage_when_it_changes() {
    let bench = Bench::new(Platform::Linux, variables([("GOOSE_PATH_ROOT", "/goose")]));
    let write = |tokens, changed_at_ms| {
        *bench.databases.0.lock().unwrap() = with_sessions(tokens);
        let database = "/goose/data/sessions/sessions.db";
        bench.disk.put_at(database, "", changed_at_ms, 1);
    };
    write(1000, 1);
    let adapter = GooseAdapter::new(bench.services);
    let attach = |id: &str| {
        let (report, reported) = mpsc::channel();
        let attachment = adapter.attach_session(id, move |usage| report.send(usage).unwrap());
        (attachment, reported)
    };
    let start = |id, name, cli_target| {
        let options = SpawnOptions {
            pty_session_id: Some(id),
            session_id: Some(name),
            cli_target,
            ..SpawnOptions::new("goose", FOLDER)
        };
        adapter.build_command(&options).unwrap();
    };
    start("pty-1", "name-1", None);
    let (attachment, reported) = attach("pty-1");
    assert_eq!(next(&reported).await, Some(json!(1000)));
    assert_eq!(next(&reported).await, None);
    // Another session wrote.
    write(1000, 2);
    assert_eq!(next(&reported).await, None);
    write(2000, 3);
    assert_eq!(next(&reported).await, Some(json!(2000)));
    drop(attachment);
    write(3000, 4);
    assert_eq!(next(&reported).await, None);

    // The launch is forgotten with the attachment, with the hooks, and unknown for a Goose elsewhere.
    let (_attachment, reported) = attach("pty-1");
    assert_eq!(next(&reported).await, None);
    start("pty-2", "name-2", None);
    adapter.remove_hooks(FOLDER, Some("pty-2"));
    let (_attachment, reported) = attach("pty-2");
    assert_eq!(next(&reported).await, None);
    let elsewhere = distro_target("goose");
    start("pty-3", "name-2", Some(&elsewhere));
    let (_attachment, reported) = attach("pty-3");
    assert_eq!(next(&reported).await, None);

    // A session that is not in the database yet is looked for again, though the file did not change.
    start("pty-4", "name-4", None);
    let (_attachment, reported) = attach("pty-4");
    assert_eq!(next(&reported).await, None);
    let row = "INSERT INTO sessions VALUES ('4', 'name-4', 70)".to_owned();
    bench.databases.0.lock().unwrap().push(row);
    assert_eq!(next(&reported).await, Some(json!(70)));
}

/// Without its script a Goose in a distro would be told of a relay that is not there, so it does not start.
#[test]
fn starts_no_goose_in_a_distro_whose_script_cannot_be_copied() {
    let bench = Bench::new(Platform::Windows, Environment::new());
    bench.disk.fail(
        "write",
        "C:/projects/my-app/.kangentic/goose-wsl-hook.sh",
        std::io::ErrorKind::PermissionDenied,
    );
    let target = distro_target("/usr/bin/goose");
    let adapter = GooseAdapter::new(bench.services);
    let options = SpawnOptions {
        shell: Some("bash"),
        cli_target: Some(&target),
        events_output_path: Some(r"C:\projects\my-app\sessions\s1\events.jsonl"),
        ..with_tools(r"C:\projects\my-app")
    };
    assert!(adapter.build_command(&options).is_err());
}

/// Hooks that cannot be written or removed are said in the log, and what is there stays.
#[test]
fn says_when_the_hooks_of_a_folder_cannot_be_changed() {
    let plugin = "/projects/my-app/.agents/plugins/kangentic-goose";
    let (log, _listens) = Log::listen();
    let manifest = format!("{plugin}/plugin.json");
    // A program with a `$` and no drive is one that no shell of Windows can be given.
    for (platform, program, refused) in [
        (
            Platform::Linux,
            "/app/kangentic-hook",
            Some(manifest.as_str()),
        ),
        (Platform::Windows, "/a$pp/kangentic-hook", None),
    ] {
        let bench = Bench::new(platform, Environment::new());
        if let Some(path) = refused {
            bench
                .disk
                .fail("write", path, std::io::ErrorKind::PermissionDenied);
        }
        let hook = AgentHook::new(program, platform);
        write_goose_hooks(&*bench.disk, platform, &hook, FOLDER, None);
        assert!(!bench.disk.files().contains_key(HOOKS), "{program}");
    }
    let said = log.heard();
    assert_eq!(
        said.matches("Failed to write hook plugin").count(),
        2,
        "{said}"
    );

    let bench = Bench::new(Platform::Linux, Environment::new());
    let hook = AgentHook::new("/app/kangentic-hook", Platform::Linux);
    write_goose_hooks(&*bench.disk, Platform::Linux, &hook, FOLDER, None);
    bench
        .disk
        .fail("remove", plugin, std::io::ErrorKind::PermissionDenied);
    remove_goose_hooks(&*bench.disk, Platform::Linux, FOLDER);
    assert!(bench.disk.files().contains_key(HOOKS));
    let said = log.heard();
    assert!(said.contains("Failed to remove hook plugin"), "{said}");
}

/// What a conversation on this computer cost and which tools it called are read from Goose's database.
#[test]
fn counts_a_conversation_of_this_computer_from_its_database() {
    let bench = Bench::new(Platform::Linux, variables([("GOOSE_PATH_ROOT", "/goose")]));
    bench.disk.put("/goose/data/sessions/sessions.db", "");
    let request = json!([{
        "type": "toolRequest", "id": "c1",
        "toolCall": { "status": "success", "value": { "name": "shell", "arguments": {} } },
    }]);
    let answer = json!([{
        "type": "toolResponse", "id": "c1",
        "toolResult": { "status": "success", "value": { "content": [{ "type": "text", "text": "probe-tool-output" }] } },
    }]);
    *bench.databases.0.lock().unwrap() = vec![
        "CREATE TABLE sessions (id TEXT PRIMARY KEY, name TEXT, accumulated_input_tokens INTEGER, accumulated_output_tokens INTEGER)".to_owned(),
        "CREATE TABLE messages (id INTEGER PRIMARY KEY, session_id TEXT, role TEXT, content_json TEXT, created_timestamp INTEGER)".to_owned(),
        "INSERT INTO sessions VALUES ('1', 'name-1', 10, 4)".to_owned(),
        format!("INSERT INTO messages VALUES (1, '1', 'assistant', '{request}', 1798113600)"),
        format!("INSERT INTO messages VALUES (2, '1', 'user', '{answer}', 1798113601)"),
    ];
    let adapter = GooseAdapter::new(bench.services);
    for (name, known) in [("name-1", true), ("gone", false)] {
        let input = GooseTranscriptInput {
            agent_session_id: Some(name),
            ..GooseTranscriptInput::default()
        };
        assert_eq!(adapter.transcript_usage(&input).is_some(), known);
        assert_eq!(adapter.transcript_tool_counts(&input).is_some(), known);
        assert_eq!(
            adapter.transcript_tool_result_tokens(&input).is_some(),
            known
        );
    }
    let input = GooseTranscriptInput {
        agent_session_id: Some("name-1"),
        ..GooseTranscriptInput::default()
    };
    assert_eq!(
        json!(adapter.transcript_usage(&input)),
        json!({ "inputTokens": 10, "outputTokens": 4 })
    );
    assert_eq!(
        json!(adapter.transcript_tool_counts(&input))["toolBreakdown"][0]["toolName"],
        "shell"
    );
    assert!(adapter.transcript_tool_result_tokens(&input).unwrap()["shell"] > Number::from(0_u32));

    // Reading on behind the last message gives an empty page and no failure.
    let page = |asked: Value| {
        let asked: crate::support::PageRequest = serde_json::from_value(asked).unwrap();
        crate::support::page_answer(adapter.read_transcript_page("name-1", &asked.into(), None))
    };
    let first = page(json!({ "position": 0, "maxBytes": 65536 }));
    assert_eq!(first["status"], "ok", "{first}");
    let end = first["page"]["endCursor"].clone();
    let next = page(json!({ "direction": "after", "cursor": end, "maxBytes": 65536 }));
    assert_eq!(next["status"], "ok", "{next}");
    assert_eq!(next["page"]["entries"], json!([]), "{next}");
}

/// Only one word in quotes comes through Goose's splitter, so a program with a double quote in its path gets no
/// relay, and the session starts without the app's tools.
#[test]
fn passes_no_relay_whose_program_has_a_double_quote_in_its_path() {
    let bench = Bench::with_hook(Platform::Linux, Environment::new(), "/a\"b/kangentic-hook");
    let adapter = GooseAdapter::new(bench.services);
    let command = adapter.build_command(&with_tools(FOLDER)).unwrap();
    assert!(!command.contains("--with-extension"), "{command}");
}
