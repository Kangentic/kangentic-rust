//! What Antigravity's adapter reads from the disk and leaves on it.

use kangentic_agent_antigravity::antigravity::AntigravityAdapter;
use kangentic_agent_antigravity::antigravity::StoreQuestion;
use kangentic_agent_antigravity::antigravity::capabilities::HelpFeatures;
use kangentic_agent_antigravity::antigravity::hooks::*;
use kangentic_agent_antigravity::antigravity::trust::AntigravityTrust;
use kangentic_agent_antigravity::spawn::SpawnOptions;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_port_fixtures::Case;
use kangentic_shared_types::SessionIdHookLoadPhase;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::bench::Bench;
use crate::fake_disk::FakeDisk;
use crate::load;
use crate::log::Log;
use crate::support::{Launch, as_the_original, place_of, target_of};

const LINUX: Platform = Platform::Linux;
const WINDOWS: Platform = Platform::Windows;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Features {
    session_settings: bool,
    modes: Vec<String>,
}

/// This app's hook program where the original has node and a script.
fn original_words(text: &str) -> String {
    [
        (
            r"..\\.kangentic\\agy-agent-hook.exe event-bridge",
            "node ../.kangentic/agy-event-bridge.cjs",
        ),
        (
            "../.kangentic/agy-agent-hook event-bridge",
            "node ../.kangentic/agy-event-bridge.cjs",
        ),
        (
            ".kangentic/agy-agent-hook.exe",
            ".kangentic/agy-event-bridge.cjs",
        ),
        (
            ".kangentic/agy-agent-hook",
            ".kangentic/agy-event-bridge.cjs",
        ),
        (
            "C:/app/kangentic-hook.exe status-bridge",
            "node C:/app/src/main/agent/status-bridge.js",
        ),
        (
            r#"\"/app/kangentic-hook\" status-bridge"#,
            r#"node \"/app/src/main/agent/status-bridge.js\""#,
        ),
        (
            r#""command": "C:/app/kangentic-hook.exe""#,
            r#""command": "node""#,
        ),
        (
            r#""command": "/app/kangentic-hook""#,
            r#""command": "node""#,
        ),
    ]
    .into_iter()
    .fold(text.to_owned(), |text, (ours, theirs)| {
        text.replace(ours, theirs)
    })
}

fn starts_as_the_original_on(platform: Platform, recording: &str) {
    let relay = if platform.is_windows() {
        r#""C:/app/src/main/agent/mcp-relay-bridge.js""#
    } else {
        r#""/app/src/main/agent/mcp-relay-bridge.js""#
    };
    for case in load(recording) {
        let launch: Launch = case.argument(0);
        let target = target_of(&case.argument::<String>(1), "/usr/bin/agy");
        let bench = Bench::new(platform, Environment::new());
        for (path, text) in case
            .files()
            .iter()
            .filter(|(path, _)| !path.contains("/app/src/"))
        {
            bench.disk.put(path, text);
        }
        let adapter = AntigravityAdapter::new(bench.services);
        if let Some(features) = case.argument::<Option<Features>>(2) {
            let features = HelpFeatures {
                session_settings: features.session_settings,
                modes: features.modes,
                login_command: false,
            };
            adapter
                .capabilities()
                .note_help_features(&launch.agent_path, features);
        }
        let options = launch.options(target.as_ref());
        let started = adapter.build_command(&options).map_or_else(
            |_| json!("throws"),
            |command| json!({ "command": command, "env": AntigravityAdapter::build_env(&options) }),
        );
        case.assert_returns(&started);
        let words = |text: &str| original_words(text).replace(r#""mcp-relay-bridge""#, relay);
        case.assert_files(&as_the_original(&case, platform, bench.disk.files(), words));
    }
}

#[test]
fn starts_on_linux() {
    starts_as_the_original_on(LINUX, "agy-launch-linux");
}

#[test]
fn starts_on_windows() {
    starts_as_the_original_on(WINDOWS, "agy-launch-win32");
}

fn trusts_as_the_original_on(platform: Platform, home: &str, recording: &str) {
    for case in load(recording) {
        let disk = std::sync::Arc::new(FakeDisk::of(&case));
        let trust = AntigravityTrust::new(disk.clone(), platform, home.to_owned());
        let [action, folder, other, place]: [String; 4] =
            [0, 1, 2, 3].map(|index| case.argument(index));
        let place = place_of(&place);
        match action.as_str() {
            "ensure" => trust.ensure(&folder, place.as_ref()),
            "remove" => trust.remove(&folder, place.as_ref()),
            _ => trust.migrate_project(&folder, &other),
        }
        case.assert_files(&disk.files());
    }
}

#[test]
fn trusts_folders() {
    trusts_as_the_original_on(LINUX, "/home/dev", "agy-trust-linux");
    trusts_as_the_original_on(WINDOWS, r"C:\Users\dev", "agy-trust-win32");
}

fn hook() -> AgentHook {
    AgentHook::new("/app/kangentic-hook", LINUX)
}

fn or_throws(hooks: Result<Map<String, Value>, HooksError>) -> Value {
    hooks.map_or_else(|_| json!("throws"), Value::Object)
}

#[test]
fn keeps_the_users_hooks() {
    for case in load("agy-hooks-filter") {
        case.assert_returns(&or_throws(filter_our_hooks(&hook(), &case.argument(0))));
    }
    for case in load("agy-hooks-build") {
        let call = if case.argument(1) {
            HookCall::Script("S".to_owned())
        } else {
            HookCall::Program("node B".to_owned())
        };
        let hooks = or_throws(build_hooks(&hook(), &call, &case.argument(0)));
        // The original is handed the events file of a session by name.
        let ours = "node B event-bridge env:KANGENTIC_EVENTS_PATH ";
        let hooks = hooks.to_string().replace(ours, "node B E ");
        case.assert_returns(&serde_json::from_str::<Value>(&hooks).unwrap());
    }
    for case in load("agy-hooks-remove") {
        let disk = FakeDisk::of(&case);
        remove_hooks(&disk, LINUX, &hook(), "/work");
        case.assert_files(&disk.files());
    }
}

/// The hooks this app writes are its own to remove, and a second launch does not add them twice.
#[test]
fn removes_what_it_wrote() {
    for (platform, folder) in [(LINUX, "/work/my app"), (WINDOWS, r"C:\work\my app")] {
        let bench = Bench::new(platform, Environment::new());
        let adapter = AntigravityAdapter::new(bench.services);
        let events = platform.join(&[folder, ".kangentic", "events.jsonl"]);
        let options = SpawnOptions {
            events_output_path: Some(&events),
            pty_session_id: Some("pty-1"),
            ..SpawnOptions::new("agy", folder)
        };
        let path = format!("{}/.agents/hooks.json", folder.replace('\\', "/"));
        bench.disk.put(
            &path,
            r#"{"mine":{"Stop":[{"type":"command","command":"./notify.sh"}]}}"#,
        );
        adapter.build_command(&options).unwrap();
        let first = bench.disk.files()[&path].clone();
        adapter.build_command(&options).unwrap();
        assert_eq!(bench.disk.files()[&path], first);
        adapter.remove_hooks(folder, Some("pty-1"));
        let left: Value = serde_json::from_str(&bench.disk.files()[&path]).unwrap();
        let names: Vec<&String> = left.as_object().unwrap().keys().collect();
        assert_eq!(names, ["mine"]);

        // Under another name they are known by their command.
        let renamed = first.replace(KANGENTIC_HOOK_NAME, "renamed");
        let renamed: Map<String, Value> = serde_json::from_str(&renamed).unwrap();
        let kept = filter_our_hooks(&hook(), &renamed).unwrap();
        assert_eq!(kept.keys().collect::<Vec<_>>(), ["mine"]);
    }
}

/// `antigravity-hooks-and-trust.test.ts`: the folder's files go with the last session that needs them.
#[test]
fn keeps_the_hooks_until_the_last_session_of_the_folder_ends() {
    let bench = Bench::new(LINUX, Environment::new());
    let adapter = AntigravityAdapter::new(bench.services);
    let session = |id| SpawnOptions {
        pty_session_id: Some(id),
        events_output_path: Some("/work/.kangentic/sessions/s1/events.jsonl"),
        ..SpawnOptions::new("/usr/bin/agy", "/work")
    };
    let has = |path: &str| bench.disk.files().contains_key(path);
    adapter.build_command(&session("a")).unwrap();
    let with_tools_only = SpawnOptions {
        events_output_path: None,
        mcp_server_url: Some("http://127.0.0.1:4100/mcp"),
        mcp_server_token: Some("token"),
        ..session("b")
    };
    adapter.build_command(&with_tools_only).unwrap();
    adapter.remove_hooks("/work", Some("a"));
    assert!(
        has("/work/.agents/hooks.json") && has("/work/.agents/plugins/kangentic/mcp_config.json")
    );
    adapter.remove_hooks("/work", Some("b"));
    assert!(
        !has("/work/.agents/hooks.json") && !has("/work/.agents/plugins/kangentic/mcp_config.json")
    );
}

/// The original starts and ends a session in one go each, so a session never finds the folder's hooks gone.
#[test]
fn keeps_the_hooks_when_sessions_overlap() {
    let bench = Bench::new(LINUX, Environment::new());
    let adapter = AntigravityAdapter::new(bench.services);
    let path = "/work/.agents/hooks.json";
    let mine = r#"{"mine":{"Stop":[{"type":"command","command":"./notify.sh"}]}}"#;
    bench.disk.put(path, mine);
    let start = |id: &str| {
        let options = SpawnOptions {
            events_output_path: Some("/work/.kangentic/events.jsonl"),
            pty_session_id: Some(id),
            ..SpawnOptions::new("agy", "/work")
        };
        adapter.build_command(&options).unwrap();
        let hooks = &bench.disk.files()[path];
        hooks.contains("notify.sh") && hooks.contains(KANGENTIC_HOOK_NAME)
    };
    std::thread::scope(|scope| {
        for session in ["a", "b"] {
            let (start, adapter) = (&start, &adapter);
            scope.spawn(move || {
                for round in 0..300 {
                    assert!(start(session), "session {session}, round {round}");
                    adapter.remove_hooks("/work", Some(session));
                }
            });
        }
    });
    let left: Value = serde_json::from_str(&bench.disk.files()[path]).unwrap();
    assert_eq!(left, serde_json::from_str::<Value>(mine).unwrap());
}

/// The original asks whether the folder is truthy.
#[test]
fn cleans_no_folder_without_a_name() {
    let bench = Bench::new(LINUX, Environment::new());
    let ours = r#"{"kangentic-events":{}}"#;
    bench.disk.put(".agents/hooks.json", ours);
    AntigravityAdapter::new(bench.services).remove_hooks("", None);
    assert_eq!(bench.disk.files()[".agents/hooks.json"], ours);
}

/// A disk that refuses the copy, or a user's folder no bare word names, leaves a session without hooks.
#[test]
fn starts_without_hooks_when_they_cannot_be_written() {
    let bench = Bench::new(LINUX, Environment::new());
    let adapter = AntigravityAdapter::new(bench.services);
    bench.disk.fail(
        "read",
        "/app/kangentic-hook",
        std::io::ErrorKind::PermissionDenied,
    );
    let options = SpawnOptions {
        events_output_path: Some("/work/events.jsonl"),
        ..SpawnOptions::new("/usr/bin/agy", "/work")
    };
    assert_eq!(adapter.build_command(&options).unwrap(), "/usr/bin/agy");
    assert!(!bench.disk.files().contains_key("/work/.agents/hooks.json"));
}

#[test]
fn names_a_path_as_one_word() {
    for (recording, platform) in [
        ("agy-space-free-linux", LINUX),
        ("agy-space-free-win32", WINDOWS),
    ] {
        for case in load(recording) {
            let [folder, target]: [String; 2] = [case.argument(0), case.argument(1)];
            case.assert_returns(&space_free_agents_token(platform, &folder, &target));
        }
    }
}

fn adapter_with_the_files_of(case: &Case, platform: Platform) -> AntigravityAdapter {
    let bench = Bench::new(platform, Environment::new());
    for (path, text) in case.files() {
        bench.disk.put(path, text);
    }
    AntigravityAdapter::new(bench.services)
}

#[test]
fn says_whether_agy_saved_a_conversation() {
    for case in load("agy-store") {
        let target: Option<_> = case.argument(2);
        let question = StoreQuestion {
            cwd: r"C:\Shop\App",
            cli_target: target.as_ref(),
            spawned_at_ms: case.argument(3),
            claimed_session_ids: case.argument(4),
        };
        case.assert_returns(&adapter_with_the_files_of(&case, WINDOWS).store_evidence(&question));
    }
}

/// A file made before the session started is not its conversation, whenever it changed. A disk that does not know
/// when says 0.
#[test]
fn takes_no_conversation_that_is_older_than_the_session() {
    use kangentic_shared_types::SessionIdStoreEvidence::{Absent, Present};
    const ID: &str = "6f0c1a52-4c1e-4b6e-9d7f-0a1b2c3d4e5f";
    #[expect(clippy::cast_precision_loss, reason = "a time in milliseconds fits")]
    let now = crate::fake_disk::RECORDED_AT_MS as f64;
    for (made, evidence) in [
        (now - 1_001.0, Absent),
        (now - 1_000.0, Present),
        (0.0, Present),
    ] {
        let mut bench = Bench::new(LINUX, Environment::new());
        let data = "/home/dev/.gemini/antigravity-cli";
        bench.disk.put(&format!("{data}/conversations/{ID}.db"), "");
        let map = json!({ "/work": ID }).to_string();
        bench
            .disk
            .put(&format!("{data}/cache/last_conversations.json"), map);
        bench.services.birth_time = std::sync::Arc::new(move |_| Some(made));
        let question = StoreQuestion {
            cwd: "/work",
            cli_target: None,
            spawned_at_ms: Some(now),
            claimed_session_ids: Default::default(),
        };
        let found = AntigravityAdapter::new(bench.services).store_evidence(&question);
        assert_eq!(json!(found), json!(evidence), "{made}");
    }
}

#[test]
fn says_whether_agy_ran_the_hooks() {
    for case in load("agy-hook-load") {
        let target = case.argument::<Option<String>>(2).map(|kind| {
            let target = if kind == "wsl" {
                json!({ "kind": "wsl", "distro": "Ubuntu" })
            } else {
                json!({ "kind": "ssh", "hostId": "h", "home": "/home/dev", "shellName": "bash", "localHome": "/m", "roots": [], "linuxCliPath": "agy" })
            };
            serde_json::from_value(target).unwrap()
        });
        let events_path: Option<String> = case.argument(4);
        let question = HookLoadQuestion {
            cwd: "/work",
            events_output_path: events_path.as_deref(),
            cli_target: target.as_ref(),
            phase: case
                .argument::<Option<_>>(3)
                .unwrap_or(SessionIdHookLoadPhase::Window),
        };
        case.assert_returns(&adapter_with_the_files_of(&case, LINUX).hook_load_evidence(&question));
    }
}

const EVENTS: &str = "/p/.kangentic/sessions/a/events.jsonl";
const STATUS: &str = "/p/.kangentic/sessions/a/status.json";

/// A launch in `/p` that reports events and a status, and has the app's server.
fn full_options<'a>() -> SpawnOptions<'a> {
    let mut options = SpawnOptions::new("/usr/bin/agy", "/p");
    options.events_output_path = Some(EVENTS);
    options.status_output_path = Some(STATUS);
    options.mcp_server_enabled = Some(true);
    options.mcp_server_url = Some("http://127.0.0.1:4100/mcp/p/s");
    options.mcp_server_token = Some("secret");
    options
}

/// The command of a launch on a disk that refuses to write `refused`, and everything the log said.
fn starts_without_writing(
    target: &str,
    refused: &str,
) -> (Result<String, String>, Vec<String>, String) {
    let bench = Bench::new(LINUX, Environment::new());
    bench
        .disk
        .fail("write", refused, std::io::ErrorKind::PermissionDenied);
    let disk = std::sync::Arc::clone(&bench.disk);
    let adapter = AntigravityAdapter::new(bench.services);
    let features = HelpFeatures {
        session_settings: true,
        ..HelpFeatures::default()
    };
    adapter
        .capabilities()
        .note_help_features("/usr/bin/agy", features);
    let target = target_of(target, "/usr/bin/agy");
    let mut options = full_options();
    options.cli_target = target.as_ref();
    let (log, _listens) = Log::listen();
    let command = adapter
        .build_command(&options)
        .map_err(|error| error.to_string());
    (command, disk.files().into_keys().collect(), log.heard())
}

#[test]
fn starts_agy_without_what_cannot_be_written_into_its_folder() {
    for (refused, said) in [
        ("/p/.agents/hooks.json", "Failed to write hooks file"),
        (
            "/p/.agents/plugins/kangentic/plugin.json",
            "Failed to write MCP plugin",
        ),
        (
            "/p/.kangentic/sessions/a/antigravity-settings.json",
            "No per-session status line",
        ),
    ] {
        let (command, files, log) = starts_without_writing("here", refused);
        let command = command.unwrap();
        assert!(!files.iter().any(|path| path == refused), "{files:?}");
        assert!(log.contains(said), "{refused}: {log}");
        assert_eq!(
            command.contains("--settings"),
            !refused.ends_with("antigravity-settings.json"),
            "{command}"
        );
    }
}

/// In a distro the relay is a script in the folder. Without it the session has no tools, and no plugin names one.
#[test]
fn starts_agy_in_a_distro_without_tools_when_the_relay_cannot_be_copied() {
    let (command, files, log) = starts_without_writing("distro", "/p/.kangentic/agy-wsl-hook.sh");
    assert!(command.is_ok(), "{command:?}");
    assert!(
        !files.iter().any(|path| path.contains("plugins")),
        "{files:?}"
    );
    assert!(
        !files.iter().any(|path| path.ends_with("hooks.json")),
        "{files:?}"
    );
    assert!(log.contains("without Kangentic tools"), "{log}");
}

/// Without the folder its hooks report into, a session in a distro would never be heard of.
#[test]
fn starts_no_agy_in_a_distro_whose_session_folder_cannot_be_prepared() {
    let signal = "/p/.kangentic/sessions/a/wsl-hooks/signal";
    let (command, files, _) = starts_without_writing("distro", signal);
    assert!(command.is_err(), "{command:?}");
    assert!(
        !files.iter().any(|path| path.ends_with("hooks.json")),
        "{files:?}"
    );
}

#[test]
fn warns_once_of_a_launch_before_the_help_of_agy_was_read() {
    let bench = Bench::new(LINUX, Environment::new());
    let adapter = AntigravityAdapter::new(bench.services);
    let (log, _listens) = Log::listen();
    for _ in 0..2 {
        adapter.build_command(&full_options()).unwrap();
    }
    let heard = log.heard();
    assert_eq!(
        heard.matches("before its --help was read").count(),
        1,
        "{heard}"
    );
}

/// A store that cannot be looked into proves nothing. A file that went away meanwhile is no conversation.
#[test]
fn proves_nothing_from_a_store_it_cannot_look_into() {
    use kangentic_shared_types::SessionIdStoreEvidence::{Absent, Unknown};
    let folder = "/home/dev/.gemini/antigravity-cli/conversations";
    let file = format!("{folder}/00000000-0000-4000-8000-000000000001.db");
    for (call, path, kind, expected) in [
        (
            "list",
            folder,
            std::io::ErrorKind::PermissionDenied,
            Unknown,
        ),
        (
            "stat",
            &*file,
            std::io::ErrorKind::PermissionDenied,
            Unknown,
        ),
        ("stat", &*file, std::io::ErrorKind::NotFound, Absent),
    ] {
        let bench = Bench::new(LINUX, Environment::new());
        bench.disk.put(&file, "");
        bench.disk.fail(call, path, kind);
        let adapter = AntigravityAdapter::new(bench.services);
        #[expect(clippy::cast_precision_loss, reason = "a time in milliseconds fits")]
        let spawned_at = crate::fake_disk::RECORDED_AT_MS as f64;
        let question = StoreQuestion {
            cwd: "/p",
            cli_target: None,
            spawned_at_ms: Some(spawned_at),
            claimed_session_ids: std::collections::HashSet::new(),
        };
        assert_eq!(
            adapter.store_evidence(&question),
            expected,
            "{call} {kind:?}"
        );
    }
}

#[test]
fn knows_nothing_of_hooks_whose_files_cannot_be_read() {
    use kangentic_shared_types::SessionIdHookLoadEvidence::{None as NoHooks, Unknown};
    for (refused, expected) in [
        (None, NoHooks),
        (Some(EVENTS), Unknown),
        (Some("/p/.agents/hooks.json"), Unknown),
    ] {
        let bench = Bench::new(LINUX, Environment::new());
        bench.disk.put_folder("/p/.kangentic/sessions/a");
        if let Some(path) = refused {
            bench
                .disk
                .fail("read", path, std::io::ErrorKind::PermissionDenied);
        }
        let adapter = AntigravityAdapter::new(bench.services);
        let question = HookLoadQuestion {
            cwd: "/p",
            events_output_path: Some(EVENTS),
            cli_target: None,
            phase: SessionIdHookLoadPhase::Window,
        };
        assert_eq!(
            adapter.hook_load_evidence(&question),
            expected,
            "{refused:?}"
        );
    }
}

#[test]
fn says_that_the_plugin_of_a_folder_stayed() {
    let disk = FakeDisk::default();
    let plugin = "/p/.agents/plugins/kangentic/plugin.json";
    disk.put(plugin, "{}");
    disk.fail(
        "remove",
        "/p/.agents/plugins/kangentic",
        std::io::ErrorKind::PermissionDenied,
    );
    let (log, _listens) = Log::listen();
    remove_hooks(&disk, LINUX, &hook(), "/p");
    assert!(disk.files().contains_key(plugin));
    let heard = log.heard();
    assert!(heard.contains("Failed to remove MCP plugin dir"), "{heard}");
}

/// The trust in folders is in agy's settings. What cannot be changed there is left as it was, and said.
#[test]
fn says_when_the_trusted_folders_cannot_be_changed() {
    let settings = "/home/dev/.gemini/antigravity-cli/settings.json";
    let trusted = r#"{"trustedWorkspaces":["/p"]}"#;
    for (call, said) in [
        ("write", "Failed to drop workspace trust"),
        ("read", "Failed to migrate trustedWorkspaces"),
    ] {
        let disk = std::sync::Arc::new(FakeDisk::default());
        disk.put(settings, trusted);
        disk.fail(call, settings, std::io::ErrorKind::PermissionDenied);
        let trust = AntigravityTrust::new(disk.clone(), LINUX, "/home/dev".to_owned());
        let (log, _listens) = Log::listen();
        if call == "write" {
            trust.remove("/p", None);
        } else {
            trust.migrate_project("/p", "/q");
        }
        assert_eq!(disk.files()[settings], trusted);
        let heard = log.heard();
        assert!(heard.contains(said), "{call}: {heard}");
    }
}
