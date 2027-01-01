//! What Qwen's adapter reads from the disk and leaves on it.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectOptions;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget, SshCliPlace};
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::conversation::{CallWindow, TranscriptPageRead};
use kangentic_agent_qwen_code::QwenAdapter;
use kangentic_agent_qwen_code::home::QwenHome;
use kangentic_agent_qwen_code::hooks::*;
use kangentic_agent_qwen_code::metrics::{ToolCalls, transcript_usage};
use kangentic_agent_qwen_code::spawn::SpawnOptions;
use kangentic_agent_qwen_code::subagents::{subagent_signature, subagent_usage};
use kangentic_agent_qwen_code::submission::{QwenSubmissions, is_conversation_gone};
use kangentic_agent_qwen_code::transcript::*;
use kangentic_agent_qwen_code::trust::QwenTrust;
use kangentic_port_fixtures::Case;
use serde_json::{Map, Value, json};

use crate::bench::{Bench, PROGRAM, printed, variables};
use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};
use crate::load;
use crate::log::Log;
use crate::support::{Launch, PageRequest, place_of, target_of};

const LINUX: Platform = Platform::Linux;
const WINDOWS: Platform = Platform::Windows;
const ID: &str = "6f0c1a52-4c1e-4b6e-9d7f-0a1b2c3d4e5f";
/// `now` of the recordings.
const NOW_MS: i64 = 1_798_113_600_000;
const CHAT: &str = "/s/chat.jsonl";

fn home_of(disk: &Arc<FakeDisk>, platform: Platform, environment: Environment) -> QwenHome {
    let user_home = if platform.is_windows() {
        r"C:\Users\dev"
    } else {
        "/home/dev"
    };
    let environment = Arc::new(move || environment.clone());
    QwenHome::new(disk.clone(), platform, environment, user_home)
}

#[test]
fn finds_qwens_folders() {
    for (recording, platform) in [("qwen-home-linux", LINUX), ("qwen-home-win32", WINDOWS)] {
        for case in load(recording) {
            let disk = Arc::new(FakeDisk::of(&case));
            let environment: IndexMap<String, String> = case.argument(0);
            let home = home_of(&disk, platform, environment.into_iter().collect());
            let cwd: String = case.argument(2);
            let mut place = place_of(&case.argument::<String>(3));
            if let Some(CliPlace::Wsl(place)) = &mut place {
                place.facts.env = case.argument(1);
            }
            let place = place.as_ref();
            case.assert_returns(&[
                home.home_dir(place),
                home.runtime_dir(None, place),
                home.runtime_dir(Some(&cwd), place),
                home.transcript(ID, &cwd, place),
                home.subagent_dir(ID, &cwd, place),
            ]);
        }
    }
}

/// On Windows it is at a path with a space, so a folder gets a copy, as it gets one of the original's bridge.
const WINDOWS_PROGRAM: &str = r"C:\my app\kangentic-hook.exe";

/// The files the port left, as the original leaves them.
fn as_the_original(
    case: &Case,
    platform: Platform,
    files: BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let scripts = if platform.is_windows() {
        "C:/app/src/"
    } else {
        "/app/src/"
    };
    let scripts = case
        .files()
        .iter()
        .filter(|(path, _)| path.starts_with(scripts));
    let mut theirs: BTreeMap<String, String> = scripts
        .map(|(path, text)| (path.clone(), text.clone()))
        .collect();
    let offers_hint = files.iter().any(|(path, text)| {
        path.ends_with(".qwen/settings.json") && text.contains(" background-shell-hint-bridge ")
    });
    for (path, text) in files {
        if path.ends_with("/kangentic-hook.exe") || path.ends_with("/kangentic-hook") {
            continue;
        }
        let Some(folder) = path.strip_suffix("qwen-agent-hook.exe") else {
            theirs.insert(path, original_words(&text));
            continue;
        };
        assert_eq!(text, PROGRAM);
        theirs.insert(format!("{folder}qwen-event-bridge.cjs"), text);
        if offers_hint {
            theirs.insert(
                format!("{folder}qwen-background-shell-hint-bridge.cjs"),
                "// background-shell-hint-bridge".to_owned(),
            );
        }
    }
    theirs
}

/// This app's hook program where the original has node and a script.
fn original_words(text: &str) -> String {
    let programs = [
        // Two backslashes, as JSON writes them.
        r".kangentic\\\\qwen-agent-hook.exe",
        "C:/work/app/.kangentic/qwen-agent-hook.exe",
        r#"\"/app/kangentic-hook\""#,
    ];
    let mut text = text.to_owned();
    for program in programs {
        for name in ["event-bridge", "background-shell-hint-bridge"] {
            let script = if program.starts_with('\\') {
                format!(r#"node \"/app/src/main/agent/{name}.js\""#)
            } else {
                format!("node .kangentic/qwen-{name}.cjs")
            };
            text = text.replace(&format!("{program} {name}"), &script);
        }
    }
    text
}

fn starts_as_the_original_on(platform: Platform, recording: &str) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    for case in load(recording) {
        let launch: Launch = case.argument(0);
        let target = target_of(&case.argument::<String>(1), "/usr/bin/qwen");
        let (program, home, temporary) = if platform.is_windows() {
            (WINDOWS_PROGRAM, r"C:\Users\dev", r"C:\Users\dev\Temp")
        } else {
            ("/app/kangentic-hook", "/home/dev", "/tmp")
        };
        let bench = Bench::with_hook(platform, Environment::new(), program, home, temporary);
        let adapter = QwenAdapter::new(bench.services);
        if let Some(version) = case.argument::<Option<String>>(2) {
            bench.disk.put(&launch.agent_path, "");
            bench.programs.answer(printed(&version));
            let detected = adapter.detect(Some(&launch.agent_path), DetectOptions::default());
            assert_eq!(runtime.block_on(detected).version, Some(version));
            bench.disk.remove(&launch.agent_path);
        }
        let files = case.files().iter();
        for (path, text) in files.filter(|(path, _)| !path.contains("/app/src/")) {
            bench.disk.put(path, text);
        }
        let started = adapter.build_command(&launch.options(target.as_ref()));
        case.assert_returns(&started.unwrap_or_else(|_| "throws".to_owned()));
        case.assert_files(&as_the_original(&case, platform, bench.disk.files()));
    }
}

#[test]
fn starts_on_linux() {
    starts_as_the_original_on(LINUX, "qwen-launch-linux");
}

#[test]
fn starts_on_windows() {
    starts_as_the_original_on(WINDOWS, "qwen-launch-win32");
}

/// Qwen gives a hook to cmd or to Git Bash, and only bare words go through both. Git Bash reads one of two
/// backslashes, and cmd starts a program with two of them in its path.
#[test]
fn names_its_program_in_bare_words_on_windows() {
    let command_in = |program: &str, folder: &str| {
        let bench = Bench::with_hook(
            WINDOWS,
            Environment::new(),
            program,
            r"C:\Users\dev",
            r"C:\Users\dev\Temp",
        );
        let options = SpawnOptions {
            events_output_path: Some(r"C:\sessions\events.jsonl"),
            ..SpawnOptions::new("qwen", folder)
        };
        QwenAdapter::new(bench.services)
            .build_command(&options)
            .unwrap();
        let files = bench.disk.files();
        let folder = folder.replace('\\', "/");
        let settings: Value =
            serde_json::from_str(&files[&format!("{folder}/.qwen/settings.json")]).unwrap();
        let command = settings["hooks"]["Stop"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        let program = command.split(' ').next().unwrap().to_owned();
        let has_copy = files.contains_key(&format!("{folder}/.kangentic/qwen-agent-hook.exe"));
        // However it is written, the app knows it for its own.
        let hook = AgentHook::new("/app/kangentic-hook", WINDOWS);
        remove_hooks(&*bench.disk, WINDOWS, &hook, &folder);
        let left = bench
            .disk
            .files()
            .remove(&format!("{folder}/.qwen/settings.json"));
        assert!(!left.is_some_and(|settings| settings.contains("event-bridge")));
        (program, has_copy)
    };
    let (bare, spaced) = (r"C:\app\kangentic-hook.exe", WINDOWS_PROGRAM);
    assert_eq!(
        command_in(bare, r"C:\my work"),
        ("C:/app/kangentic-hook.exe".to_owned(), false)
    );
    assert_eq!(
        command_in(spaced, r"C:\work"),
        ("C:/work/.kangentic/qwen-agent-hook.exe".to_owned(), true)
    );
    assert_eq!(
        command_in(spaced, r"C:\my work"),
        (r".kangentic\\qwen-agent-hook.exe".to_owned(), true)
    );
}

/// A hint that stays in the settings of a folder runs a program of an app that may be gone.
#[test]
fn takes_the_hint_out_of_the_settings_on_windows() {
    const SETTINGS: &str = "C:/my work/.qwen/settings.json";
    const HINT: &str = "background-shell-hint-bridge";
    let mut bench = Bench::with_hook(
        WINDOWS,
        Environment::new(),
        WINDOWS_PROGRAM,
        r"C:\Users\dev",
        r"C:\Users\dev\Temp",
    );
    bench.services.names_task_session = Arc::new(|_: &str| true);
    let options = SpawnOptions {
        events_output_path: Some(r"C:\sessions\events.jsonl"),
        mcp_server_url: Some("http://127.0.0.1:4100/mcp/project/a"),
        mcp_server_token: Some("token"),
        ..SpawnOptions::new("qwen", r"C:\my work")
    };
    QwenAdapter::new(bench.services)
        .build_command(&options)
        .unwrap();
    assert!(bench.disk.files()[SETTINGS].contains(HINT));
    let hook = AgentHook::new("/app/kangentic-hook", WINDOWS);
    remove_hooks(&*bench.disk, WINDOWS, &hook, "C:/my work");
    let left = bench.disk.files().remove(SETTINGS).unwrap_or_default();
    assert!(!left.contains(HINT), "{left}");
}

fn trusts_as_the_original_on(platform: Platform, recording: &str) {
    for case in load(recording) {
        let disk = Arc::new(FakeDisk::of(&case));
        let trust = QwenTrust::new(
            disk.clone(),
            platform,
            home_of(&disk, platform, Environment::new()),
        );
        let [action, folder, place]: [String; 3] = [0, 1, 2].map(|index| case.argument(index));
        let place = place_of(&place);
        if action == "ensure" {
            trust.ensure(&folder, place.as_ref()).unwrap();
        } else {
            trust.remove(&folder, place.as_ref());
        }
        case.assert_files(&disk.files());
    }
}

#[test]
fn trusts_folders() {
    trusts_as_the_original_on(LINUX, "qwen-trust-linux");
    trusts_as_the_original_on(WINDOWS, "qwen-trust-win32");
}

#[test]
fn follows_a_project_to_its_new_place() {
    for (recording, platform) in [
        ("qwen-relocate-linux", LINUX),
        ("qwen-relocate-win32", WINDOWS),
    ] {
        for case in load(recording) {
            let disk = Arc::new(FakeDisk::of(&case));
            let trust = QwenTrust::new(
                disk.clone(),
                platform,
                home_of(&disk, platform, Environment::new()),
            );
            trust.migrate_project(&case.argument::<String>(0), &case.argument::<String>(1));
            case.assert_files(&disk.files());
        }
    }
}

/// `qwen-project-relocation.test.ts`: whole folders, which the recorder cannot rename.
#[test]
fn moves_the_folders_of_a_project() {
    let sha_of = |path: &str| {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(path);
        digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let (old_tmp, new_tmp) = (sha_of("/shop/old"), sha_of("/shop/new"));
    let user = "/home/dev/.qwen";
    let files = |disk: &FakeDisk| disk.files().into_keys().collect::<Vec<_>>();
    let migrate = |disk: &Arc<FakeDisk>, environment| {
        let trust = QwenTrust::new(disk.clone(), LINUX, home_of(disk, LINUX, environment));
        trust.migrate_project("/shop/old", "/shop/new");
    };
    let put_project = |disk: &FakeDisk, root: &str| {
        disk.put(&format!("{root}/projects/-shop-old/chats/a.jsonl"), "a");
        disk.put(&format!("{root}/tmp/{old_tmp}/logs.json"), "log");
    };

    let disk = Arc::new(FakeDisk::default());
    put_project(&disk, user);
    let worktree = "-kangentic-worktrees-one";
    disk.put(
        &format!("{user}/projects/-shop-old-{worktree}/chats/w.jsonl"),
        "w",
    );
    disk.put("/shop/new/.kangentic/worktrees/one/.git", "gitdir: x");
    migrate(&disk, Environment::new());
    assert_eq!(
        files(&disk),
        [
            format!("{user}/projects/-shop-new-{worktree}/chats/w.jsonl"),
            format!("{user}/projects/-shop-new/chats/a.jsonl"),
            format!("{user}/tmp/{new_tmp}/logs.json"),
            "/shop/new/.kangentic/worktrees/one/.git".to_owned(),
        ]
    );

    // The project's own settings, in its new folder, say where its conversations are.
    let disk = Arc::new(FakeDisk::default());
    let settings = "/shop/new/.qwen/settings.json";
    disk.put(settings, r#"{"advanced":{"runtimeOutputDir":"/away"}}"#);
    put_project(&disk, "/away");
    put_project(&disk, user);
    migrate(&disk, Environment::new());
    let moved = [
        "/away/projects/-shop-new/chats/a.jsonl".to_owned(),
        format!("/away/tmp/{new_tmp}/logs.json"),
        format!("{user}/projects/-shop-old/chats/a.jsonl"),
        format!("{user}/tmp/{old_tmp}/logs.json"),
    ];
    assert_eq!(files(&disk)[..4], moved);
    disk.remove(settings);

    let disk = Arc::new(FakeDisk::default());
    put_project(&disk, "/away");
    migrate(&disk, variables([("QWEN_RUNTIME_DIR", "/away")]));
    assert_eq!(files(&disk), moved[..2]);
}

/// Qwen names a project's folder for its logs by the hash of the path, on Windows in small letters.
#[test]
fn moves_the_logs_of_a_project_on_windows() {
    // The SHA-256 of `c:\shop\app` and of `c:\shop\new app`.
    let [old, new] = [r"c:\shop\app", r"c:\shop\new app"].map(|path| {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(path);
        digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    });
    let bench = Bench::new(WINDOWS, Environment::new());
    bench
        .disk
        .put(&format!("C:/Users/dev/.qwen/tmp/{old}/logs.json"), "log");
    QwenAdapter::new(bench.services).on_project_relocated(r"C:\Shop\App", r"C:\Shop\New App");
    assert_eq!(
        bench.disk.files()[&format!("C:/Users/dev/.qwen/tmp/{new}/logs.json")],
        "log"
    );
}

fn hook() -> AgentHook {
    AgentHook::new("/app/kangentic-hook", LINUX)
}

#[test]
fn keeps_the_users_hooks() {
    for case in load("qwen-hooks-build") {
        let call = HookCall::Program {
            hook: AgentHook::new("/b", LINUX),
            events_path: "/e".to_owned(),
        };
        let hint: Option<String> = case.argument(1);
        let hooks = build_hooks(
            &hook(),
            &call,
            &case.argument(0),
            hint.as_deref(),
            case.argument(2),
        );
        let hooks = hooks.map_or_else(|_| json!("throws"), Value::Object);
        // The original starts node with its script.
        let hooks = hooks
            .to_string()
            .replace(r#"\"/b\" event-bridge "#, r#"node \"/b\" "#);
        case.assert_returns(&serde_json::from_str::<Value>(&hooks).unwrap());
    }
    for case in load("qwen-hooks-remove") {
        let disk = FakeDisk::of(&case);
        remove_hooks(&disk, LINUX, &hook(), "/work");
        case.assert_files(&disk.files());
    }
}

/// `qwen-adapter.test.ts`: the hooks go with the last session of the folder, and the user's own stay.
#[test]
fn keeps_the_hooks_until_the_last_session_of_the_folder_ends() {
    for (platform, folder) in [(LINUX, "/work/my app"), (WINDOWS, r"C:\work\my app")] {
        let bench = Bench::new(platform, Environment::new());
        let adapter = QwenAdapter::new(bench.services);
        let path = format!("{}/.qwen/settings.json", folder.replace('\\', "/"));
        let mine = json!({ "hooks": { "Stop": [{ "matcher": "*", "hooks": [{ "command": "./notify.sh" }] }] } });
        bench.disk.put(&path, mine.to_string());
        let events = platform.join(&[folder, "events.jsonl"]);
        let session = |id| SpawnOptions {
            events_output_path: Some(&events),
            pty_session_id: Some(id),
            ..SpawnOptions::new("qwen", folder)
        };
        let settings = || serde_json::from_str::<Value>(&bench.disk.files()[&path]).unwrap();
        adapter.build_command(&session("a")).unwrap();
        let first = settings();
        adapter.build_command(&session("b")).unwrap();
        assert_eq!(settings(), first);
        adapter.remove_hooks(folder, Some("a"));
        adapter.remove_hooks(folder, Some("a"));
        assert_eq!(settings(), first);
        adapter.remove_hooks(folder, Some("b"));
        assert_eq!(settings(), mine);
    }
}

/// Session `a` runs in `/work`, and `act` is called on another thread while session `b` starts there. Whether it
/// came to its end before the start did, and the folder's settings after both.
fn act_during_a_start(act: fn(&QwenAdapter)) -> (bool, String) {
    let ended = Arc::new(Mutex::new(None));
    let adapter: Arc<OnceLock<Arc<QwenAdapter>>> = Arc::default();
    let mut bench = Bench::new(LINUX, Environment::new());
    // A start asks this on its way.
    bench.services.names_task_session = Arc::new({
        let (adapter, ended) = (Arc::clone(&adapter), Arc::clone(&ended));
        move |url| {
            if url.ends_with("/b") {
                let adapter = Arc::clone(adapter.get().unwrap());
                let (done, is_done) = std::sync::mpsc::channel();
                let ending = std::thread::spawn(move || {
                    act(&adapter);
                    done.send(()).ok();
                });
                let is_early = is_done.recv_timeout(Duration::from_millis(50)).is_ok();
                *ended.lock().unwrap() = Some((is_early, ending));
            }
            false
        }
    });
    let adapter = adapter.get_or_init(|| Arc::new(QwenAdapter::new(bench.services)));
    let start = |id: &str| {
        let url = format!("http://127.0.0.1:4100/mcp/project/{id}");
        let options = SpawnOptions {
            events_output_path: Some("/work/events.jsonl"),
            pty_session_id: Some(id),
            mcp_server_url: Some(&url),
            mcp_server_token: Some("token"),
            ..SpawnOptions::new("qwen", "/work")
        };
        adapter.build_command(&options).unwrap();
    };
    start("a");
    start("b");
    let (is_early, ending) = ended.lock().unwrap().take().unwrap();
    ending.join().unwrap();
    (
        is_early,
        bench.disk.files()["/work/.qwen/settings.json"].clone(),
    )
}

/// The original starts a session in one go, so the end of another never falls between its read of the settings, its
/// write and its hold on the folder.
#[test]
fn ends_no_session_while_another_starts() {
    let (is_early, settings) =
        act_during_a_start(|adapter| adapter.remove_hooks("/work", Some("a")));
    assert!(!is_early && settings.contains("event-bridge"));
}

/// The settings say where the conversations are, and a start writes them in place.
#[test]
fn reads_no_settings_that_are_half_written() {
    let (is_early, _) = act_during_a_start(|adapter| {
        let _ = adapter.home().transcript(ID, "/work", None);
    });
    assert!(!is_early);
}

/// A session with its servers in a file of its own holds nothing of the folder.
#[test]
fn leaves_the_folder_to_a_session_that_wrote_no_settings() {
    let bench = Bench::new(LINUX, Environment::new());
    let adapter = QwenAdapter::new(bench.services);
    let options = SpawnOptions {
        status_output_path: Some("/work/.kangentic/sessions/a/status.json"),
        pty_session_id: Some("a"),
        mcp_server_url: Some("http://127.0.0.1:4100/mcp/p"),
        mcp_server_token: Some("token"),
        ..SpawnOptions::new("qwen", "/work")
    };
    let command = adapter.build_command(&options).unwrap();
    assert!(
        command.contains("--mcp-config") && !command.contains("token"),
        "{command}"
    );
    let settings = "/work/.qwen/settings.json";
    assert!(!bench.disk.files().contains_key(settings));
    bench
        .disk
        .put(settings, r#"{"mcpServers":{"kangentic":{},"mine":{}}}"#);
    adapter.remove_hooks("/work", Some("a"));
    let left: Value = serde_json::from_str(&bench.disk.files()[settings]).unwrap();
    assert_eq!(left, json!({ "mcpServers": { "mine": {} } }));
}

/// A folder's hooks go in only when they can run: the original throws where the copy of its bridge fails.
#[test]
fn starts_nothing_without_the_program_its_hooks_start() {
    let bench = Bench::with_hook(
        WINDOWS,
        Environment::new(),
        WINDOWS_PROGRAM,
        r"C:\Users\dev",
        r"C:\Users\dev\Temp",
    );
    bench.disk.fail(
        "read",
        WINDOWS_PROGRAM,
        std::io::ErrorKind::PermissionDenied,
    );
    let options = SpawnOptions {
        events_output_path: Some(r"C:\work\events.jsonl"),
        ..SpawnOptions::new("qwen", r"C:\work")
    };
    assert!(
        QwenAdapter::new(bench.services)
            .build_command(&options)
            .is_err()
    );
    assert!(
        !bench
            .disk
            .files()
            .contains_key("C:/work/.qwen/settings.json")
    );
}

/// The app's type writes the members of an entry in one order, and each of the original's parsers in its own.
/// The app compares two entries as JSON (`sameEntry`), but both are always of this one type.
fn in_qwens_order(mut read: Value) -> Value {
    const FIRST: [&str; 8] = [
        "kind",
        "subtype",
        "uuid",
        "ts",
        "model",
        "blocks",
        "usage",
        "earlierHistory",
    ];
    let entries = match &mut read {
        Value::Array(entries) => Some(entries),
        read => read.get_mut("entries").and_then(Value::as_array_mut),
    };
    for entry in entries
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
    {
        let mut ordered = Map::new();
        for name in FIRST {
            ordered.extend(
                entry
                    .shift_remove(name)
                    .map(|member| (name.to_owned(), member)),
            );
        }
        ordered.append(entry);
        *entry = ordered;
    }
    read
}

#[test]
fn reads_a_conversation() {
    for case in load("qwen-transcript") {
        let disk = FakeDisk::of(&case);
        let entries = parse_transcript(&disk, &|| NOW_MS, ID, CHAT, case.argument(1));
        case.assert_returns(&in_qwens_order(json!(entries)));
    }
    for case in load("qwen-transcript-window") {
        let disk = FakeDisk::of(&case);
        let (start, bytes) = (case.argument(1), case.argument(2));
        let window = parse_transcript_window(&disk, &|| NOW_MS, ID, CHAT, start, bytes);
        let mut window = in_qwens_order(json!(window));
        // The original's adapter adds it to what the parser gave.
        assert_eq!(
            window.as_object_mut().unwrap().shift_remove("sourcePath"),
            Some(json!(CHAT))
        );
        case.assert_returns(&window);
    }
}

#[test]
fn reads_a_page_of_a_conversation() {
    for case in load("qwen-transcript-page") {
        let disk = FakeDisk::of(&case);
        let request = case.argument::<PageRequest>(1).into();
        let read = read_transcript_page(&disk, &|| NOW_MS, ID, CHAT, &request);
        let TranscriptPageRead::Page(page) = read else {
            panic!("no page: {read:?}")
        };
        let mut page = serde_json::to_value(page.of_conversation(ID.to_owned())).unwrap();
        page.as_object_mut().unwrap().shift_remove("conversationId");
        case.assert_returns(&json!({ "status": "ok", "page": in_qwens_order(page) }));
    }
}

const SESSION: &str = include_str!(
    "../../../../../../../tests/fixtures/qwen-0.25.2-session/chats/00000000-0000-4000-8000-000000000001.jsonl"
);

/// `qwen-transcript-metrics.test.ts`. The recorder has no streams, so what a conversation cost is from the test.
#[test]
fn adds_up_a_conversation() {
    for case in load("qwen-transcript-metrics") {
        let disk = FakeDisk::of(&case);
        let calls = ToolCalls::default();
        let windows: Vec<[Option<f64>; 2]> = case.argument(1);
        let answers = windows.into_iter().map(|[since_ms, until_ms]| {
            let window = CallWindow { since_ms, until_ms };
            json!({ "counts": calls.counts(&disk, CHAT, window), "tokens": calls.result_tokens(&disk, CHAT, window) })
        });
        case.assert_returns(&answers.collect::<Vec<_>>());
    }

    let usage_of = |text: &str| {
        let disk = FakeDisk::default();
        disk.put(CHAT, text);
        json!(transcript_usage(&disk, CHAT))
    };
    let answer = |id: &str, usage: Value| {
        json!({ "type": "assistant", "uuid": id, "usageMetadata": usage }).to_string()
    };
    let first = answer(
        "a1",
        json!({ "promptTokenCount": 100, "cachedContentTokenCount": 40, "candidatesTokenCount": 20, "totalTokenCount": 120 }),
    );
    let second = answer(
        "a2",
        json!({ "promptTokenCount": 150, "candidatesTokenCount": 30, "totalTokenCount": 180 }),
    );
    let telemetry =
        json!({ "type": "system", "systemPayload": { "uiEvent": { "input_token_count": 999 } } })
            .to_string();
    let text = [first, telemetry.clone(), second.clone(), second].join("\n");
    assert_eq!(
        usage_of(&text),
        json!({ "inputTokens": 250, "outputTokens": 50 })
    );
    assert_eq!(usage_of(&telemetry), Value::Null);
    // Of a record written twice the later line counts. One without a name is a record of its own.
    let cost = |prompt: u32| json!({ "promptTokenCount": prompt, "candidatesTokenCount": 1 });
    let nameless = json!({ "type": "assistant", "usageMetadata": cost(7) }).to_string();
    let text = [
        answer("a1", cost(100)),
        answer("a1", cost(30)),
        nameless.clone(),
        nameless,
    ]
    .join("\n");
    assert_eq!(
        usage_of(&text),
        json!({ "inputTokens": 44, "outputTokens": 3 })
    );
    assert!(transcript_usage(&FakeDisk::default(), CHAT).is_none());
    // Nothing is told of a file that cannot be read any more, not even what was read before.
    let disk = FakeDisk::default();
    let calls = ToolCalls::default();
    let read = || {
        let window = CallWindow::default();
        [
            transcript_usage(&disk, CHAT).is_some(),
            calls.counts(&disk, CHAT, window).is_some(),
            calls.result_tokens(&disk, CHAT, window).is_some(),
        ]
    };
    disk.put(CHAT, SESSION);
    assert_eq!(read(), [true; 3]);
    disk.put_at(CHAT, format!("{SESSION}\n"), RECORDED_AT_MS + 1, 1);
    disk.fail("read", CHAT, std::io::ErrorKind::PermissionDenied);
    assert_eq!(read(), [false; 3]);
    let real = include_str!("../../../../../../../tests/fixtures/qwen-real-session.jsonl");
    assert_eq!(
        usage_of(real),
        json!({ "inputTokens": 10, "outputTokens": 43 })
    );
    let tools = include_str!("../../../../../../../tests/fixtures/qwen-real-session-tools.jsonl");
    assert_eq!(usage_of(tools), Value::Null);
    assert_eq!(
        usage_of(SESSION),
        json!({ "inputTokens": 37000, "outputTokens": 320 })
    );
}

const SUBAGENTS: &str =
    "/home/dev/.qwen/projects/-work/subagents/6f0c1a52-4c1e-4b6e-9d7f-0a1b2c3d4e5f";

/// `qwen-subagent-usage.test.ts`: the subagents of a conversation, each with its sidecar and its records.
fn usage_of_subagents(subagents: &[(&str, Value, &[Value])]) -> Value {
    let disk = FakeDisk::default();
    for (id, meta, records) in subagents {
        let records: Vec<String> = records.iter().map(Value::to_string).collect();
        disk.put(
            &format!("{SUBAGENTS}/agent-{id}.jsonl"),
            records.join("\n") + "\n",
        );
        if !meta.is_null() {
            disk.put(
                &format!("{SUBAGENTS}/agent-{id}.meta.json"),
                meta.to_string(),
            );
        }
    }
    json!(subagent_usage(&disk, LINUX, SUBAGENTS))
}

fn record(id: Option<&str>, members: Value) -> Value {
    let mut record = json!({ "type": "assistant", "timestamp": "2026-11-01T10:00:00.000Z", "message": { "role": "model", "parts": [{ "text": "working" }] } });
    let entries = record.as_object_mut().unwrap();
    if let Some(id) = id {
        entries.insert("uuid".to_owned(), json!(id));
    }
    let members: Map<String, Value> = serde_json::from_value(members).unwrap();
    entries.extend(members);
    record
}

fn answered(id: &str) -> Value {
    let usage = json!({ "promptTokenCount": 10, "candidatesTokenCount": 2, "totalTokenCount": 12 });
    record(Some(id), json!({ "usageMetadata": usage }))
}

fn started(tool: &str, call: &str) -> Value {
    json!({ "message": { "role": "model", "parts": [{ "functionCall": { "id": call, "name": tool, "args": {} } }] } })
}

fn depths(usage: &Value) -> Vec<(&str, u64)> {
    let turns = usage["turns"].as_array().unwrap().iter();
    let turn = |turn: &'_ Value| turn["spawnDepth"].as_u64().unwrap();
    turns
        .map(|value| (value["turnUuid"].as_str().unwrap(), turn(value)))
        .collect()
}

#[test]
fn adds_up_the_subagents() {
    for case in load("qwen-subagent-signature") {
        let signature = subagent_signature(&FakeDisk::of(&case), LINUX, SUBAGENTS);
        case.assert_returns(&signature);
    }
    let usage = usage_of_subagents(&[
        (
            "top",
            json!({ "agentId": "top", "agentType": "general-purpose", "toolUseId": "call-agent-1", "parentAgentId": null, "model": "qwen3-coder-plus" }),
            &[
                record(Some("r1"), started("agent", "call-agent-2")),
                record(
                    Some("r2"),
                    json!({ "usageMetadata": { "promptTokenCount": 100, "cachedContentTokenCount": 60, "candidatesTokenCount": 20, "totalTokenCount": 120 } }),
                ),
                json!({ "type": "tool_result", "uuid": "r3", "message": { "role": "user", "parts": [] } }),
            ],
        ),
        (
            "nested",
            json!({ "agentId": "nested", "agentType": "Explore", "toolUseId": "call-agent-2", "parentAgentId": "top", "depth": 9 }),
            &[answered("n1")],
        ),
    ]);
    assert_eq!(
        usage["turns"][1],
        json!({
            "turnUuid": "sub:top:r2", "subagentId": "top", "agentType": "general-purpose", "spawnDepth": 1,
            "parentToolUseId": "call-agent-1", "ts": 1_793_527_200_000_i64, "model": "qwen3-coder-plus",
            "usage": { "inputTokens": 40, "outputTokens": 20, "cacheCreationInputTokens": 0, "cacheReadInputTokens": 60 },
        })
    );
    let nested = &usage["turns"][0];
    assert_eq!(
        [
            &nested["parentToolUseId"],
            &nested["spawnDepth"],
            &nested["model"]
        ],
        [&json!("call-agent-2"), &json!(2), &Value::Null]
    );
    assert_eq!(usage["turns"].as_array().unwrap().len(), 2);
    assert_eq!(
        usage["spawnLinks"],
        json!([{ "toolUseId": "call-agent-2", "turnUuid": "sub:top:r1" }])
    );

    let lonely = usage_of_subagents(&[("lonely", Value::Null, &[answered("x1"), answered("x1")])]);
    assert_eq!(depths(&lonely), [("sub:lonely:x1", 1)]);
    assert_eq!(lonely["turns"][0]["agentType"], Value::Null);

    // A record's own model wins, and a time nobody can read is none.
    let members = json!({ "model": "own", "timestamp": "soon", "usageMetadata": { "promptTokenCount": 1, "candidatesTokenCount": 1 } });
    let named = usage_of_subagents(&[(
        "named",
        json!({ "agentId": "named", "model": "of the sidecar" }),
        &[record(Some("m1"), members)],
    )]);
    let turn = &named["turns"][0];
    assert_eq!([&turn["model"], &turn["ts"]], [&json!("own"), &Value::Null]);

    let cost = json!({ "usageMetadata": { "promptTokenCount": 10 } });
    let bare = usage_of_subagents(&[(
        "bare",
        json!({ "agentId": "bare" }),
        &[
            record(None, started("task", "call-legacy-1")),
            record(None, cost),
        ],
    )]);
    assert_eq!(depths(&bare), [("sub:bare:line-1", 1)]);
    assert_eq!(
        bare["spawnLinks"],
        json!([{ "toolUseId": "call-legacy-1", "turnUuid": "sub:bare:line-0" }])
    );
}

/// `readdirSync` and `statSync`: a change is seen in any `.jsonl`, and only a subagent's own file has a cost.
/// Qwen writes an answer into a file of its own first, and then into the subagent's.
#[test]
fn counts_no_answer_that_is_still_written() {
    let disk = FakeDisk::default();
    for (file, id) in [("agent-a.jsonl", "a1"), ("agent-a.jsonl.stream", "a2")] {
        disk.put(
            &format!("{SUBAGENTS}/{file}"),
            format!("{}\n", answered(id)),
        );
    }
    let usage = json!(subagent_usage(&disk, LINUX, SUBAGENTS));
    let turns = usage["turns"].as_array().unwrap().iter();
    let turns: Vec<_> = turns.map(|turn| &turn["turnUuid"]).collect();
    assert_eq!(turns, ["sub:a:a1"]);
}

#[test]
fn reads_the_files_of_the_subagents() {
    let disk = FakeDisk::default();
    let put = |name: &str, bytes: String, after_ms| {
        disk.put_at(
            &format!("{SUBAGENTS}/{name}"),
            bytes,
            RECORDED_AT_MS + after_ms,
            1,
        );
    };
    let sizes = ["a", "b"].map(|id| answered(id).to_string().len());
    put("agent-a.jsonl", answered("a").to_string(), 5);
    put("agent-b.jsonl", answered("b").to_string(), 2);
    put("agent-b.meta.json", "{}".to_owned(), 9);
    let signature = || json!(subagent_signature(&disk, LINUX, SUBAGENTS));
    let size: usize = sizes.iter().sum();
    let newest = RECORDED_AT_MS + 5;
    assert_eq!(
        signature(),
        json!({ "fileCount": 2, "totalSize": size, "maxMtimeMs": newest })
    );
    put("other.jsonl", answered("other").to_string(), 7);
    assert_eq!(signature()["fileCount"], 3);
    assert_eq!(signature()["maxMtimeMs"], RECORDED_AT_MS + 7);

    // Node sorts the names of a folder, but not on Windows.
    disk.list_backwards();
    let turns = |platform| {
        let usage = subagent_usage(&disk, platform, SUBAGENTS);
        usage
            .turns
            .into_iter()
            .map(|turn| turn.turn_uuid)
            .collect::<Vec<_>>()
    };
    assert_eq!(turns(LINUX), ["sub:a:a", "sub:b:b"]);
    assert_eq!(turns(WINDOWS), ["sub:b:b", "sub:a:a"]);
}

#[test]
fn counts_how_deep_a_subagent_is() {
    let subagent = |id: &str, parent: Option<&str>, depth: u32| json!({ "agentId": id, "parentAgentId": parent, "depth": depth });
    let broken = usage_of_subagents(&[
        ("a", subagent("a", Some("b"), 2), &[answered("a1")]),
        ("b", subagent("b", Some("a"), 4), &[answered("b1")]),
        (
            "orphan",
            subagent("orphan", Some("gone"), 1),
            &[answered("o1")],
        ),
        ("self", subagent("self", Some("self"), 6), &[answered("s1")]),
    ]);
    assert_eq!(
        depths(&broken),
        [
            ("sub:a:a1", 3),
            ("sub:b:b1", 5),
            ("sub:orphan:o1", 2),
            ("sub:self:s1", 7)
        ]
    );
    let chain = usage_of_subagents(&[
        ("leaf", subagent("leaf", Some("mid"), 0), &[answered("l1")]),
        ("mid", subagent("mid", Some("top"), 0), &[answered("m1")]),
        ("top", subagent("top", None, 0), &[answered("t1")]),
    ]);
    assert_eq!(
        depths(&chain),
        [("sub:leaf:l1", 3), ("sub:mid:m1", 2), ("sub:top:t1", 1)]
    );
}

#[test]
fn says_when_a_subagent_was_not_read_whole() {
    let disk = FakeDisk::default();
    let missing = subagent_usage(&disk, LINUX, SUBAGENTS);
    assert!(!missing.directory_present && missing.complete);
    disk.put(
        &format!("{SUBAGENTS}/agent-good.jsonl"),
        answered("g1").to_string(),
    );
    disk.put_folder(&format!("{SUBAGENTS}/agent-x.jsonl"));
    let usage = subagent_usage(&disk, LINUX, SUBAGENTS);
    assert!(usage.directory_present && !usage.complete);
    assert_eq!(usage.turns.len(), 1);
}

#[test]
fn proves_a_conversation_gone() {
    for case in load("qwen-gone") {
        let disk = Arc::new(FakeDisk::of(&case));
        let home = home_of(&disk, LINUX, Environment::new());
        let reported: Vec<String> = case.argument(0);
        let reported: Vec<&str> = reported.iter().map(String::as_str).collect();
        case.assert_returns(&is_conversation_gone(
            &*disk, LINUX, &home, ID, &reported, "/work", None,
        ));
    }
    for case in load("qwen-gone-win32") {
        let disk = Arc::new(FakeDisk::of(&case));
        let home = home_of(&disk, WINDOWS, Environment::new());
        let reported: Vec<String> = case.argument(0);
        let reported: Vec<&str> = reported.iter().map(String::as_str).collect();
        let distro = place_of("distro");
        case.assert_returns(&is_conversation_gone(
            &*disk,
            WINDOWS,
            &home,
            ID,
            &reported,
            r"C:\work",
            distro.as_ref(),
        ));
    }
    // A folder that cannot be read may hold it.
    let disk = Arc::new(FakeDisk::default());
    disk.put("/home/dev/.qwen/projects/-other/chats/x.jsonl", "");
    disk.fail(
        "list",
        "/home/dev/.qwen/projects",
        std::io::ErrorKind::PermissionDenied,
    );
    let home = home_of(&disk, LINUX, Environment::new());
    let reported = format!("/home/dev/.qwen/projects/-work/chats/{ID}.jsonl");
    assert!(!is_conversation_gone(
        &*disk,
        LINUX,
        &home,
        ID,
        &[&reported],
        "/work",
        None
    ));
}

/// `qwen-command-injection-verifier.test.ts`: the settings that say where the file is are not read at every look.
#[test]
fn remembers_where_a_conversation_is() {
    let disk = Arc::new(FakeDisk::default());
    let settings = "/work/.qwen/settings.json";
    disk.put(settings, r#"{"advanced":{"runtimeOutputDir":"/first"}}"#);
    let home = home_of(&disk, LINUX, Environment::new());
    let submissions = QwenSubmissions::default();
    let path_at =
        |id: &str, cwd: &str, now_ms| submissions.session_path(&home, id, cwd, None, now_ms);
    let first = format!("/first/projects/-work/chats/{ID}.jsonl");
    assert_eq!(path_at(ID, "/work", 0), first);
    let reads = disk.count("read");
    disk.put(settings, r#"{"advanced":{"runtimeOutputDir":"/moved"}}"#);
    assert_eq!(path_at(ID, "/work", 4_999), first);
    assert_eq!(disk.count("read"), reads);
    assert_ne!(path_at(ID, "/other", 4_999), first);
    assert_eq!(
        path_at("other", "/work", 4_999),
        "/moved/projects/-work/chats/other.jsonl"
    );
    let moved = format!("/moved/projects/-work/chats/{ID}.jsonl");
    assert_eq!(path_at(ID, "/work", 5_000), moved);

    // The oldest goes once there are more than 32.
    for index in 0..32 {
        path_at(&index.to_string(), "/work", 5_000);
    }
    let reads = disk.count("read");
    path_at("0", "/work", 5_000);
    assert_eq!(disk.count("read"), reads);
    path_at(ID, "/work", 5_000);
    assert!(disk.count("read") > reads);
}

fn in_a_distro(target: &CliTarget) -> SpawnOptions<'_> {
    SpawnOptions {
        events_output_path: Some(r"C:\work\.kangentic\sessions\a\events.jsonl"),
        cli_target: Some(target),
        ..SpawnOptions::new("qwen", r"C:\work")
    }
}

/// Without its script a Qwen in a distro would call a file that is not there, so it does not start.
#[test]
fn starts_no_qwen_in_a_distro_whose_hook_script_cannot_be_copied() {
    let bench = Bench::new(WINDOWS, Environment::new());
    bench.disk.fail(
        "write",
        "C:/work/.kangentic/qwen-wsl-hook.sh",
        std::io::ErrorKind::PermissionDenied,
    );
    let target = target_of("distro", "/usr/bin/qwen").unwrap();
    let adapter = QwenAdapter::new(bench.services);
    assert!(adapter.build_command(&in_a_distro(&target)).is_err());
    let settings = "C:/work/.qwen/settings.json";
    assert!(!bench.disk.files().contains_key(settings));
}

/// A settings folder that cannot be made leaves Qwen without hooks. A settings file that cannot be written stops
/// the start.
#[test]
fn tells_a_settings_folder_that_cannot_be_made_from_a_file_that_cannot_be_written() {
    for (path, starts) in [("/work/.qwen", true), ("/work/.qwen/settings.json", false)] {
        let bench = Bench::new(LINUX, Environment::new());
        bench
            .disk
            .fail("write", path, std::io::ErrorKind::PermissionDenied);
        let adapter = QwenAdapter::new(bench.services);
        let options = SpawnOptions {
            events_output_path: Some("/work/.kangentic/sessions/a/events.jsonl"),
            ..SpawnOptions::new("qwen", "/work")
        };
        let (log, _listens) = Log::listen();
        assert_eq!(adapter.build_command(&options).is_ok(), starts, "{path}");
        let said = log.heard();
        assert_eq!(
            said.contains("Failed to create .qwen directory"),
            starts,
            "{said}"
        );
        let settings = "/work/.qwen/settings.json";
        assert!(!bench.disk.files().contains_key(settings));
    }
}

/// A torn line, and a record that is neither an answer nor a result, hold no call.
#[test]
fn counts_no_tool_call_in_a_torn_line_or_another_record() {
    let record = |kind: &str, id: &str| {
        let part = json!({ "functionCall": { "id": id, "name": "read_file", "args": {} } });
        json!({
            "type": kind,
            "timestamp": "2026-11-01T10:00:00.000Z",
            "message": { "parts": [part] },
        })
        .to_string()
    };
    let counted = |text: String| {
        let disk = FakeDisk::default();
        disk.put(CHAT, text);
        json!(ToolCalls::default().counts(&disk, CHAT, CallWindow::default()))
    };
    let call = record("assistant", "c1");
    let other = record("system", "c2");
    let whole = record("assistant", "c3");
    let torn = &whole[..whole.len() - 3];
    assert_eq!(
        counted(format!("{call}\n{other}\n{torn}\n")),
        counted(format!("{call}\n"))
    );
    assert_ne!(counted(format!("{call}\n")), counted(String::new()));
}

#[test]
fn gives_a_message_without_a_time_the_time_it_was_read() {
    let bench = Bench::new(LINUX, Environment::new());
    let disk = Arc::clone(&bench.disk);
    let adapter = QwenAdapter::new(bench.services);
    let path = adapter.home().transcript(ID, "/work", None);
    let record =
        json!({ "type": "user", "uuid": "u1", "message": { "parts": [{ "text": "hi" }] } });
    disk.put(&path, format!("{record}\n"));
    let now = || {
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        since.unwrap().as_millis()
    };
    let before = now();
    let parsed = adapter.parse_transcript(ID, "/work", None);
    let after = now();
    let read = serde_json::to_value(&parsed.entries).unwrap();
    let time = read[0]["ts"].as_f64().unwrap();
    #[expect(
        clippy::cast_precision_loss,
        reason = "a time of this century is exact"
    )]
    let asked_between = before as f64..=after as f64;
    assert!(asked_between.contains(&time), "{read}");
}

/// A host has variables of its own, so this computer's say nothing about where its conversations are.
#[test]
fn looks_for_a_conversation_of_a_host_past_this_computers_variables() {
    let disk = Arc::new(FakeDisk::default());
    let home = home_of(&disk, LINUX, variables([("QWEN_RUNTIME_DIR", "/away")]));
    let place = CliPlace::Ssh(SshCliPlace {
        host_id: "host-a".to_owned(),
        home: "/home/kim".to_owned(),
        shell_name: "bash".to_owned(),
        local_home: "/home/dev/hosts/host-a".to_owned(),
        roots: Vec::new(),
        linux_cli_path: None,
        files: None,
    });
    assert!(home.transcript(ID, "/work", None).starts_with("/away/"));
    let there = home.transcript(ID, "/work", Some(&place));
    assert!(!there.starts_with("/away/"), "{there}");
}

#[test]
fn says_which_folder_of_a_moved_project_stayed_behind() {
    let disk = Arc::new(FakeDisk::default());
    let old = "/home/dev/.qwen/projects/-shop-old";
    disk.put(&format!("{old}/chats/a.jsonl"), "a");
    disk.fail("rename", old, std::io::ErrorKind::PermissionDenied);
    let trust = QwenTrust::new(
        disk.clone(),
        LINUX,
        home_of(&disk, LINUX, Environment::new()),
    );
    let (log, _listens) = Log::listen();
    trust.migrate_project("/shop/old", "/shop/new");
    assert!(disk.files().contains_key(&format!("{old}/chats/a.jsonl")));
    let said = log.heard();
    assert!(
        said.contains("[QWEN_RELOCATE] Failed to migrate project dir for /shop/old:"),
        "{said}"
    );
}

/// A CLI in a distro that cannot be read is not asked what it can do.
#[tokio::test]
async fn says_that_a_qwen_of_an_unreadable_distro_takes_no_model() {
    let bench = Bench::new(WINDOWS, Environment::new());
    let adapter = QwenAdapter::new(bench.services);
    let path = r"\\wsl.localhost\Gone\usr\bin\qwen";
    let capabilities = adapter.discover_capabilities(path).await;
    assert_eq!(capabilities.supports_model_override, Some(false));
    assert_eq!(bench.programs.asked(), Vec::<String>::new());
}

/// An entry that is not in Qwen's shape stops the start, also under a list that the settings have for their hooks.
/// The file stays as the user wrote it.
#[test]
fn starts_nothing_over_an_entry_that_is_not_in_qwens_shape() {
    let bench = Bench::new(LINUX, Environment::new());
    let settings = "/work/.qwen/settings.json";
    let written = r#"{"hooks":[[{"hooks":1}]]}"#;
    bench.disk.put(settings, written);
    let adapter = QwenAdapter::new(bench.services);
    let options = SpawnOptions {
        events_output_path: Some("/work/.kangentic/sessions/a/events.jsonl"),
        ..SpawnOptions::new("qwen", "/work")
    };
    assert!(adapter.build_command(&options).is_err());
    assert_eq!(bench.disk.files()[settings], written);
}
