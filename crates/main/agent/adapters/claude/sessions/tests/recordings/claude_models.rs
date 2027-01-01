//! Which models a Claude offers. What it prints and draws is held against recordings. The talks with it are the cases of
//! `claude-model-list-handshake.test.ts`, `claude-model-picker-probe.test.ts` and `claude-capability-discovery.test.ts`.

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_claude_sessions::claude::capability_discovery::*;
use kangentic_agent_claude_sessions::claude::model_list_handshake::*;
use kangentic_agent_claude_sessions::claude::model_picker_probe::*;
use kangentic_agent_claude_sessions::claude::trust_manager::ClaudeTrust;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectOptions;
use kangentic_agent_common::process::{ChildEvent, NodeError};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, HostExecRequest};
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::bench::{printed, variables};
use crate::claude_bench::{ClaudeBench, SCAN_FILE, Terminal, logged};
use crate::computer::Computer;
use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};
use crate::load;

const CLI: &str = "/usr/bin/claude";
const STATE: &str = "/home/dev/.claude.json";
const ARROW_DOWN: &str = "\x1b[B";
const MINUTE_MS: i64 = 60 * 1000;

#[test]
fn reads_the_list_claude_gives() {
    for case in load("claude-model-lists") {
        // A list that is missing is no list either.
        let rows = case.raw_argument(0).cloned().unwrap_or_default();
        case.assert_returns(&map_supported_models(&rows));
    }
}

#[test]
fn reads_the_screens_of_claude() {
    for case in load("claude-screens") {
        let screen: String = case.argument(0);
        case.assert_returns(&json!([
            input_box_prompt_line(&screen),
            is_select_dialog_showing(&screen),
            parse_model_picker_screen(&screen),
        ]));
    }
    for case in load("claude-frames") {
        case.assert_returns(&merge_picker_frames(&case.argument::<Vec<String>>(0)));
    }
    for case in load("claude-screen-tails") {
        case.assert_returns(&probe_screen_tail(&case.argument::<String>(0)));
    }
}

#[test]
fn reads_the_models_of_earlier_conversations() {
    for case in load("claude-history-models") {
        let computer = Computer::linux(FakeDisk::of(&case));
        case.assert_returns(&discover_historical_models(&computer.machine, "/home/dev"));
    }
}

fn models_of(bench: &ClaudeBench, timings: ProbeTimings) -> Arc<ClaudeModels> {
    let services = &bench.services;
    let machine = bench.computer.machine.clone();
    let trust = ClaudeTrust::new(
        machine.clone(),
        services.lock.clone(),
        Arc::clone(&services.private_files),
    );
    let parts = ProbeParts {
        off_main: Arc::clone(&services.detection.off_main),
        open_pty_here: Arc::clone(&services.open_pty_here),
        targets: Arc::clone(&services.detection.targets),
        runs: Arc::clone(&services.runs),
        versions: Arc::clone(&services.versions),
        trust,
        last_scan_path: services.last_scan_path.clone(),
        timings,
    };
    Arc::new(ClaudeModels::new(machine, parts))
}

/// A Claude the test plays, and the search for its models.
fn search() -> (ClaudeBench, Arc<ClaudeModels>) {
    let bench = ClaudeBench::linux();
    bench.plays_pipes();
    let models = models_of(&bench, ProbeTimings::default());
    (bench, models)
}

#[tokio::test(start_paused = true)]
async fn takes_only_a_whole_list_from_the_last_run() {
    for case in load("claude-kept-scans") {
        let (bench, models) = search();
        let record = case.raw_argument(0).cloned().unwrap_or_default();
        bench.bench.disk.put(SCAN_FILE, record.to_string());
        let kept = models.cached_models(CLI).await;
        let kept = kept.map(|list| {
            json!({ "cliPath": record["cliPath"], "fetchedAtMs": record["fetchedAtMs"], "scan": list })
        });
        case.assert_returns(&kept);
    }
}

#[test]
fn knows_the_same_claude_by_another_file() {
    for case in load("claude-same-cli") {
        let bench = ClaudeBench::new(Platform::Windows, Environment::default());
        let record = json!({
            "cliPath": case.argument::<String>(0),
            "fetchedAtMs": 0,
            "scan": { "models": ["claude-opus-5-5"], "aliases": [{ "id": "opus" }] },
        });
        bench.bench.disk.put(SCAN_FILE, record.to_string());
        let models = models_of(&bench, ProbeTimings::default());
        let aliases = models.peek_alias_ids(Some(&case.argument::<String>(1)));
        case.assert_returns(&!aliases.is_empty());
    }
}

// ---- the talk over pipes

const FOLDER: &str = "/tmp/kangentic-model-probe";

fn answer(models: &Value) -> String {
    let response = json!({
        "subtype": "success",
        "request_id": "kangentic-model-list",
        "response": { "models": models, "account": { "email": "dev@example.com" } },
    });
    json!({ "type": "control_response", "response": response }).to_string() + "\n"
}

fn opus() -> Value {
    json!([
        { "value": "opus", "resolvedModel": "claude-opus-5-5", "displayName": "Opus" },
        { "value": "claude-haiku-4-5-20251001", "resolvedModel": "claude-haiku-4-5-20251001" },
    ])
}

fn opus_list() -> Value {
    json!({
        "models": ["claude-opus-5-5", "claude-haiku-4-5-20251001"],
        "aliases": [{ "id": "opus", "resolvesTo": "claude-opus-5-5" }],
    })
}

async fn ask(bench: &ClaudeBench) -> Result<ClaudeModelList, String> {
    let runs = &bench.services.runs;
    let wait = Duration::from_secs(1);
    let list = read_claude_model_list(runs, CLI, None, FOLDER, wait, wait * 5).await;
    list.map_err(|error| error.to_string())
}

#[tokio::test(start_paused = true)]
async fn asks_claude_without_a_question() {
    let (bench, _) = search();
    bench.played.over_pipes(|talk| talk.prints(answer(&opus())));
    assert_eq!(json!(ask(&bench).await.unwrap()), opus_list());
    let talk = bench.played.talk();
    assert_eq!(talk.command, CLI);
    let args = "-p --input-format stream-json --output-format stream-json --verbose --no-session-persistence --safe-mode";
    assert_eq!(talk.args.join(" "), args);
    assert_eq!(talk.options.cwd.as_deref(), Some(FOLDER));
    let request = r#"{"type":"control_request","request_id":"kangentic-model-list","request":{"subtype":"initialize"}}"#;
    assert_eq!(talk.stdin(), format!("{request}\n"));
    // It leaves by itself once its input ends.
    assert!(talk.has_ended_stdin.load(Ordering::Relaxed));
    tokio::time::sleep(Duration::from_secs(4)).await;
    talk.exits(0);
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(talk.stops(), 0);
}

#[tokio::test(start_paused = true)]
async fn stops_a_claude_that_does_not_leave() {
    let (bench, _) = search();
    bench.played.over_pipes(|talk| talk.prints(answer(&opus())));
    ask(&bench).await.unwrap();
    tokio::time::sleep(Duration::from_millis(4900)).await;
    assert_eq!(bench.played.talk().stops(), 0);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(bench.played.talk().stops(), 1);
}

#[tokio::test(start_paused = true)]
async fn puts_an_answer_together() {
    let (bench, _) = search();
    bench.played.over_pipes(|talk| {
        let others = [
            "not json\n".to_owned(),
            json!({ "type": "system", "subtype": "status" }).to_string() + "\n",
            answer(&opus()).replace("kangentic-model-list", "another"),
        ];
        for line in others {
            talk.prints(line);
        }
        let named = json!([{ "value": "my-gateway-model", "displayName": "Prüfung" }]);
        let line = answer(&named).into_bytes();
        // Between the two bytes of the letter.
        let (start, end) = line.split_at(line.iter().position(|&byte| byte == 0xc3).unwrap() + 1);
        talk.prints(start);
        talk.prints(end);
    });
    let list = json!(ask(&bench).await.unwrap());
    assert_eq!(
        list["displayNames"],
        json!({ "my-gateway-model": "Prüfung" })
    );

    bench.played.over_pipes(|talk| {
        talk.prints(answer(&opus()).replace(r#""request_id":"kangentic-model-list","#, ""));
    });
    assert_eq!(json!(ask(&bench).await.unwrap()), opus_list());
}

fn node_error(message: &str) -> NodeError {
    NodeError {
        message: message.to_owned(),
        code: None,
    }
}

#[tokio::test(start_paused = true)]
async fn says_why_claude_gave_no_list() {
    let (bench, _) = search();
    let played = &bench.played;
    played.over_pipes(|talk| talk.prints(answer(&opus()).replace("success", "error")));
    assert_eq!(ask(&bench).await.unwrap_err(), "initialize failed");
    assert_eq!(played.talk().stops(), 1);
    played.over_pipes(|talk| talk.prints(answer(&Value::Null)));
    assert_eq!(ask(&bench).await.unwrap_err(), "answer held no models");
    assert_eq!(played.talk().stops(), 1);
    played.over_pipes(|talk| talk.tells(ChildEvent::Failed(node_error("spawn failed"))));
    assert_eq!(ask(&bench).await.unwrap_err(), "spawn failed");
    assert_eq!(played.talk().stops(), 1);
    played.over_pipes(|talk| {
        talk.tells(ChildEvent::StdinFailed(node_error("write EPIPE")));
        talk.exits(1);
    });
    assert_eq!(ask(&bench).await.unwrap_err(), "exited before answering");
    played.over_pipes(|_| {});
    assert_eq!(ask(&bench).await.unwrap_err(), "timed out");
    assert_eq!(played.talk().stops(), 1);
}

// ---- the picker in a terminal

/// A screen of `claude-screens`, as Claude paints it.
fn captured(index: usize) -> String {
    let cases = load("claude-screens");
    painted(&cases[index].argument::<String>(0))
}

fn painted(screen: &str) -> String {
    format!("\x1b[2J\x1b[H{}", screen.replace('\n', "\r\n"))
}

const PROMPT: usize = 0;
const TYPED: usize = 1;
const PICKER_2_1_290: usize = 2;
const BOXED_PROMPT: usize = 4;
const BOXED_TYPED: usize = 5;
const API_KEY_DIALOG: usize = 6;
const PICKER_2_1_170: usize = 7;

/// A Claude that shows its input box and what is typed there, and then does as the test says.
fn with_input_box(
    does: impl Fn(&str, &Terminal) + Send + Sync + 'static,
) -> impl Fn(&str, &Terminal) {
    let (prompt, typed) = (captured(PROMPT), captured(TYPED));
    move |keys, claude| {
        match keys {
            "" => claude.shows(&prompt),
            "/model" => claude.shows(&typed),
            _ => {}
        }
        does(keys, claude);
    }
}

/// A Claude whose picker shows these screens, one further with each arrow.
fn with_picker(screens: Vec<String>) -> impl Fn(&str, &Terminal) {
    let shown = AtomicUsize::new(0);
    with_input_box(move |keys, claude| {
        let next = match keys {
            "\r" => 0,
            ARROW_DOWN => shown.load(Ordering::Relaxed) + 1,
            _ => return,
        };
        if let Some(screen) = screens.get(next) {
            shown.store(next, Ordering::Relaxed);
            claude.shows(screen);
        }
    })
}

fn picker_2_1_170() -> impl Fn(&str, &Terminal) {
    with_picker(vec![captured(PICKER_2_1_170)])
}

fn ids(list: Option<&ClaudeModelList>) -> Vec<&str> {
    list.map_or(Vec::new(), |list| {
        list.models.iter().map(String::as_str).collect()
    })
}

const MODELS_2_1_170: [&str; 4] = [
    "claude-opus-4-8",
    "claude-fable-5",
    "claude-sonnet-4-6",
    "claude-haiku-4-5",
];

#[tokio::test(start_paused = true)]
async fn reads_the_picker_when_claude_gives_no_list() {
    let (bench, models) = search();
    bench.played.in_terminal(picker_2_1_170());
    let list = models.probe(CLI, false).await;
    assert_eq!(ids(list.as_ref()), MODELS_2_1_170);
    let aliases: Vec<_> = list
        .iter()
        .flat_map(|list| &list.aliases)
        .map(|alias| &alias.id)
        .collect();
    assert_eq!(aliases, ["fable", "sonnet", "haiku", "opus"]);

    let claude = bench.played.terminal();
    // The folder it starts in is trusted before, so no question is in the way.
    assert!(bench.bench.disk.files()[STATE].contains(FOLDER));
    assert_eq!(
        (claude.file.as_str(), claude.args.as_slice()),
        (CLI, &["--safe-mode".to_owned()][..])
    );
    assert_eq!((claude.options.cols, claude.options.rows), (200, 50));
    assert_eq!(claude.options.cwd, FOLDER);
    assert_eq!(
        claude.options.env["CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN"],
        "1"
    );
    // It does not leave by itself here. The Esc and what follows are not read as one key.
    claude.ends_by_kill().await;
    assert_eq!(claude.written(), ["/model", "\r", "\x1b", "/exit\r"]);
    let pause = claude.written_at("/exit\r") - claude.written_at("\x1b");
    assert!(pause >= ProbeTimings::default().type_delay, "{pause:?}");

    let lines = logged();
    let [line] = lines.as_slice() else {
        unreachable!("{lines:?}")
    };
    assert!(
        line.starts_with("[model-picker-probe] handshake failed after "),
        "{line}"
    );
    assert!(
        line.ends_with(" ms (Error: exited before answering), reading the /model picker"),
        "{line}"
    );
}

#[tokio::test(start_paused = true)]
async fn starts_claude_in_a_terminal_as_the_platform_needs() {
    for term in [None, Some("dumb"), Some("cygwin")] {
        let environment =
            term.map_or_else(Environment::default, |term| variables([("TERM", term)]));
        let bench = ClaudeBench::new(Platform::Windows, environment);
        bench.plays_pipes();
        for folder in [r"C:\Temp", r"C:\Users\dev"] {
            bench.bench.disk.put_folder(folder);
        }
        bench.played.in_terminal(|_, claude| claude.exits(0));
        let cli = r"C:\n\claude.cmd";
        assert!(
            models_of(&bench, ProbeTimings::default())
                .probe(cli, false)
                .await
                .is_none()
        );
        let claude = bench.played.terminal();
        assert_eq!(claude.file, "cmd.exe");
        assert_eq!(claude.args, ["/c", cli, "--safe-mode"]);
        assert_eq!(claude.options.cwd, r"C:\Temp\kangentic-model-probe");
        assert_eq!(claude.options.env["TERM"], "xterm-256color");
    }
}

#[tokio::test(start_paused = true)]
async fn does_not_kill_a_claude_that_leaves() {
    let (bench, models) = search();
    let picker = picker_2_1_170();
    bench.played.in_terminal(move |keys, claude| {
        picker(keys, claude);
        if keys == "/exit\r" {
            claude.exits(0);
        }
    });
    assert_eq!(models.probe(CLI, false).await.unwrap().models.len(), 4);
    tokio::time::sleep(Duration::from_secs(10)).await;
    let claude = bench.played.terminal();
    assert_eq!(claude.written().last().unwrap(), "/exit\r");
    assert!(!claude.is_killed());
}

#[tokio::test(start_paused = true)]
async fn reads_the_picker_of_the_newest_claude() {
    let (bench, models) = search();
    bench
        .played
        .in_terminal(with_picker(vec![captured(PICKER_2_1_290)]));
    let list = models.probe(CLI, false).await;
    let expected = [
        "claude-opus-5-5",
        "claude-fable-5-1",
        "claude-sonnet-5-5",
        "claude-haiku-4-5",
        "claude-sonnet-5",
        "claude-opus-5",
        "claude-fable-5",
        "claude-opus-4-8",
        "claude-opus-4-7",
    ];
    assert_eq!(ids(list.as_ref()), expected);
}

#[tokio::test(start_paused = true)]
async fn knows_an_input_box_with_a_frame() {
    let (bench, models) = search();
    let (prompt, typed, picker) = (
        captured(BOXED_PROMPT),
        captured(BOXED_TYPED),
        captured(PICKER_2_1_170),
    );
    bench.played.in_terminal(move |keys, claude| match keys {
        "" => claude.shows(&prompt),
        "/model" => claude.shows(&typed),
        "\r" => claude.shows(&picker),
        _ => {}
    });
    assert_eq!(models.probe(CLI, false).await.unwrap().models.len(), 4);
    assert_eq!(bench.played.terminal().written()[..2], ["/model", "\r"]);
}

/// What a search logged after the line about the talk over pipes, and what it typed.
struct Failure {
    line: String,
    typed: Vec<String>,
    is_killed: bool,
    list: Option<ClaudeModelList>,
}

/// Runs a search that does not find all, and lets it end.
async fn fails(plays: impl Fn(&str, &Terminal) + Send + Sync + 'static) -> Failure {
    let (bench, models) = search();
    bench.played.in_terminal(plays);
    let list = models.probe(CLI, false).await;
    let claude = bench.played.terminal();
    let is_killed = claude.is_killed();
    // A key that must not come would come in this time.
    tokio::time::sleep(Duration::from_secs(10)).await;
    let mut lines = logged();
    assert_eq!(lines.len(), 2, "{lines:?}");
    Failure {
        line: lines.pop().unwrap(),
        typed: claude.written(),
        is_killed,
        list,
    }
}

impl Failure {
    /// The first line, with `N` for its time.
    fn headline(&self) -> String {
        let headline = self.line.lines().next().unwrap();
        let words = headline.split(' ').scan("", |previous, word| {
            let is_time = *previous == "after" && word.parse::<u64>().is_ok();
            *previous = word;
            Some(if is_time { "N" } else { word })
        });
        words.collect::<Vec<_>>().join(" ")
    }

    /// Nothing was typed after this, and Claude was stopped at once.
    fn assert_stopped(&self, headline: &str, typed: &[&str]) {
        assert!(self.list.is_none());
        assert_eq!(
            self.headline(),
            format!("[model-picker-probe] failed at {headline}")
        );
        assert_eq!(self.typed, typed);
        assert!(self.is_killed);
    }
}

const TRUST_DIALOG: &str =
    "\x1b[2J\x1b[HAccessing workspace\r\n❯ 1. Yes, I trust this folder\r\n2. No, exit";
const OTHER_DIALOG: &str = "\x1b[2J\x1b[HSwitch to the new model?\r\n ❯ 1. Yes\r\n   2. No\r\n";

/// A key in a dialog may answer it, so none is typed there.
#[tokio::test(start_paused = true)]
async fn types_nothing_into_a_dialog() {
    let failure = fails(|keys, claude| {
        if keys.is_empty() {
            claude.shows(TRUST_DIALOG);
        }
    });
    failure
        .await
        .assert_stopped("trust-dialog after N ms (no keys sent)", &[]);

    let dialog = captured(API_KEY_DIALOG);
    let failure = fails(move |keys, claude| {
        if keys.is_empty() {
            claude.shows(&dialog);
        }
    });
    let failure = failure.await;
    failure.assert_stopped("select-dialog after N ms (no keys sent)", &[]);
    assert!(failure.line.contains("❯ No (recommended)"));
    assert!(failure.line.contains("ANTHROPIC_API_KEY: <api-key>"));
    assert!(!failure.line.contains("example-key-tail"));

    // One that takes what was typed gets no Enter.
    let failure = fails(with_input_box(|keys, claude| {
        if keys == "/model" {
            claude.shows(OTHER_DIALOG);
        }
    }));
    failure
        .await
        .assert_stopped("select-dialog after N ms (before Enter)", &["/model"]);
}

#[tokio::test(start_paused = true)]
async fn types_nothing_more_when_something_else_answers_the_enter() {
    let answers = |screen: &'static str| {
        with_input_box(move |keys, claude| {
            if keys == "\r" {
                claude.shows(screen);
            }
        })
    };
    let typed = ["/model", "\r"];
    let failure = fails(answers(TRUST_DIALOG)).await;
    failure.assert_stopped("trust-dialog after N ms (after Enter)", &typed);
    // Also when the input box is still there.
    let failure = fails(answers(
        "Accessing workspace\r\n  Yes, I trust this folder\r\n",
    ))
    .await;
    failure.assert_stopped("trust-dialog after N ms (after Enter)", &typed);
    let failure = fails(answers(OTHER_DIALOG)).await;
    failure.assert_stopped("picker-not-rendered after N ms (timed out)", &typed);
}

#[tokio::test(start_paused = true)]
async fn says_where_the_search_stopped() {
    // Claude without the character of its input box.
    let failure = fails(|keys, claude| {
        if keys.is_empty() {
            let screen = "Welcome back dev@example.com\r\n  cwd: C:\\Users\\dev\\project\r\n> Try \"how do I log an error?\"\r\n";
            claude.shows(screen);
        }
    });
    let failure = failure.await;
    failure.assert_stopped("no-prompt after N ms (timed out)", &[]);
    let tail: Vec<_> = failure.line.lines().skip(1).collect();
    let expected = [
        "screen tail:",
        "  | Welcome back <name>",
        "  |   cwd: <path>",
        "  | > Try \"how do I log an error?\"",
    ];
    assert_eq!(tail, expected);

    let failure = fails(|keys, claude| {
        if keys.is_empty() {
            claude.shows("   \r\n   \r\n");
        }
    });
    let failure = failure.await;
    failure.assert_stopped("no-prompt after N ms (timed out)", &[]);
    assert_eq!(failure.line.lines().nth(1), Some("screen was blank"));

    let failure = fails(|keys, claude| {
        if keys.is_empty() {
            claude.exits(3);
        }
    });
    failure
        .await
        .assert_stopped("no-prompt after N ms (cli exited with code 3)", &[]);

    let prompt = captured(PROMPT);
    let failure = fails(move |keys, claude| {
        if keys.is_empty() {
            claude.shows(&prompt);
        }
    });
    failure
        .await
        .assert_stopped("input-not-echoed after N ms (timed out)", &["/model"]);
}

#[tokio::test(start_paused = true)]
async fn says_what_was_wrong_with_the_picker() {
    // Claude took the command, so it is told to leave.
    let leaves = ["/model", "\r", "\x1b", "/exit\r"];
    let failure = fails(with_input_box(|_, _| {})).await;
    assert_eq!(
        failure.headline(),
        "[model-picker-probe] failed at picker-not-rendered after N ms (timed out)"
    );
    assert_eq!(failure.typed, leaves);

    let failure = fails(with_input_box(|keys, claude| {
        if keys == "\r" {
            claude.exits(0);
        }
    }));
    let failure = failure.await;
    assert_eq!(
        failure.headline(),
        "[model-picker-probe] failed at picker-not-rendered after N ms (cli exited with code 0)",
    );
    assert!(failure.is_killed);
    assert!(!failure.typed.contains(&"/exit\r".to_owned()));

    let empty = painted("  Select model\n  Switch between Claude models.\n");
    let failure = fails(with_picker(vec![empty])).await;
    assert_eq!(
        failure.headline(),
        "[model-picker-probe] failed at no-rows after N ms (1 frames read)"
    );
    assert_eq!(failure.typed, leaves);
}

/// Repaints from the top, each line to its end.
fn repainted(lines: &[&str]) -> String {
    let lines: Vec<_> = lines.iter().map(|line| format!("{line}\x1b[K")).collect();
    format!("\x1b[H{}", lines.join("\r\n"))
}

const FIRST_ROWS: [&str; 5] = [
    "  Select model",
    "  ❯ 1.  Default (recommended) ✔  Sonnet 5.5 · Efficient for routine tasks",
    "    2.  Sonnet 5.5               Most efficient for simpler tasks",
    "  ↓ 3.  Sonnet 5                 Efficient for routine tasks",
    "     … +2 models",
];

fn whole_picker() -> String {
    repainted(&[
        "  Select model",
        "  ❯ 1.  Default (recommended) ✔  Fable 5.1 · Best for everyday, complex tasks",
        "    2.  Fable 5.1                For your toughest challenges",
        "    3.  Haiku 4.5                Fastest for quick answers",
        "",
    ])
}

fn whole_list() -> Value {
    json!({
        "models": ["claude-fable-5-1", "claude-haiku-4-5"],
        "aliases": [
            { "id": "fable", "resolvesTo": "claude-fable-5-1" },
            { "id": "haiku", "resolvesTo": "claude-haiku-4-5" },
        ],
    })
}

const HALF_LIST: [&str; 2] = ["claude-sonnet-5-5", "claude-sonnet-5"];

#[tokio::test(start_paused = true)]
async fn scrolls_to_the_last_row() {
    let (bench, models) = search();
    let second = [
        "  Select model",
        "    2.  Sonnet 5.5               Most efficient for simpler tasks",
        "    3.  Sonnet 5                 Efficient for routine tasks",
        "  ↓ 4.  Sonnet 4.6               Legacy",
        "     … +1 models",
    ];
    let third = [
        "  Select model",
        "    3.  Sonnet 5                 Efficient for routine tasks",
        "    4.  Sonnet 4.6               Legacy",
        "  ❯ 5.  Haiku 4.5                Fastest for quick answers",
        "",
    ];
    let screens = [FIRST_ROWS, second, third].map(|screen| repainted(&screen));
    bench.played.in_terminal(with_picker(screens.into()));
    let list = models.probe(CLI, false).await.unwrap();
    let expected = json!({
        "models": ["claude-sonnet-5-5", "claude-sonnet-5", "claude-sonnet-4-6", "claude-haiku-4-5"],
        "aliases": [
            { "id": "sonnet", "resolvesTo": "claude-sonnet-5-5" },
            { "id": "haiku", "resolvesTo": "claude-haiku-4-5" },
        ],
    });
    assert_eq!(json!(list), expected);
    let claude = bench.played.terminal();
    claude.ends_by_kill().await;
    // The one Enter opened the picker. Another would choose a model.
    assert_eq!(
        claude.written(),
        ["/model", "\r", ARROW_DOWN, ARROW_DOWN, "\x1b", "/exit\r"]
    );
}

/// Either of the two signs that there is more is enough.
#[tokio::test(start_paused = true)]
async fn scrolls_for_one_sign_of_more_rows() {
    let last = repainted(&[
        "  Select model",
        "    2.  Sonnet 5.5               Most efficient for simpler tasks",
        "  ❯ 11. Haiku 4.5                Fastest for quick answers",
        "",
        "",
    ]);
    for sign in [
        "     … +1 model",
        "  ↓ 10. Sonnet 5.5               Efficient for routine tasks",
    ] {
        let (bench, models) = search();
        let first = repainted(&[FIRST_ROWS[0], FIRST_ROWS[1], FIRST_ROWS[2], sign]);
        bench
            .played
            .in_terminal(with_picker(vec![first, last.clone()]));
        let list = models.probe(CLI, false).await;
        assert_eq!(
            ids(list.as_ref()),
            ["claude-sonnet-5-5", "claude-haiku-4-5"],
            "{sign}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn stops_scrolling_after_forty_rows() {
    let failure = fails(with_picker(vec![repainted(&FIRST_ROWS)])).await;
    assert_eq!(ids(failure.list.as_ref()), HALF_LIST);
    let headline = "[model-picker-probe] returned a partial scan at scroll-incomplete after N ms (40 presses, 2 models)";
    assert_eq!(failure.headline(), headline);
    let presses = failure.typed.iter().filter(|keys| *keys == ARROW_DOWN);
    assert_eq!(presses.count(), 40);
}

/// Repaints a screen that never stays the same, until Claude is told to close it.
fn keeps_painting(from: &'static str, paint: fn(u32) -> String) -> impl Fn(&str, &Terminal) {
    with_input_box(move |keys, claude| {
        if keys == "\r" {
            claude.shows(&repainted(&FIRST_ROWS));
        }
        if keys == from {
            let paints = claude.painter();
            tokio::spawn(async move {
                for tick in 0..4000 {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                    paints(&paint(tick));
                }
            });
        }
    })
}

#[tokio::test(start_paused = true)]
async fn gives_a_screen_up_that_never_settles() {
    let paint = |tick| {
        let row = format!("    2.  Sonnet 5.5               repaint {tick}");
        repainted(&[FIRST_ROWS[0], &row, FIRST_ROWS[3], FIRST_ROWS[4]])
    };
    let failure = fails(keeps_painting("\r", paint)).await;
    assert!(failure.list.is_none());
    assert_eq!(
        failure.headline(),
        "[model-picker-probe] failed at frame-not-settled after N ms (timed out)"
    );
    assert!(!failure.typed.contains(&ARROW_DOWN.to_owned()));

    // What was read before is still a list, but not a whole one.
    let failure = fails(keeps_painting(ARROW_DOWN, paint)).await;
    assert_eq!(ids(failure.list.as_ref()), HALF_LIST);
    let headline = "[model-picker-probe] returned a partial scan at scroll-incomplete after N ms (timed out, 2 models)";
    assert_eq!(failure.headline(), headline);
}

#[tokio::test(start_paused = true)]
async fn does_not_open_a_claude_it_cannot_prepare() {
    let (bench, models) = search();
    // No Claude can be opened: the test plays none.
    assert!(models.probe(CLI, false).await.is_none());
    let line = logged().pop().unwrap();
    assert!(
        line.starts_with("[model-picker-probe] failed at spawn after "),
        "{line}"
    );
    assert!(line.ends_with(" ms (Error: spawn <path> EACCES)"), "{line}");

    // The system names a program that did not start by a code.
    bench.played.over_pipes(|talk| {
        let code = Some("ENOENT".to_owned());
        let message = "spawn /home/dev/claude ENOENT".to_owned();
        talk.tells(ChildEvent::Failed(NodeError { message, code }));
    });
    assert!(models.probe(CLI, true).await.is_none());
    let lines = logged();
    assert!(
        lines[0].contains(" ms (Error(ENOENT): spawn <path> ENOENT), "),
        "{lines:?}"
    );

    bench
        .bench
        .disk
        .fail("write", FOLDER, std::io::ErrorKind::PermissionDenied);
    bench.played.in_terminal(picker_2_1_170());
    assert!(models.probe(CLI, true).await.is_none());
    let line = logged().pop().unwrap();
    assert!(
        line.starts_with("[model-picker-probe] failed at scratch-setup after "),
        "{line}"
    );
    assert!(!line.contains("screen"));
    assert_eq!(bench.played.terminal_count(), 0);

    // One that is too old for the flag is not started at all.
    bench.services.versions.note(CLI, Some("2.1.168"));
    let talks = bench.played.talk_count();
    assert!(models.probe(CLI, true).await.is_none());
    assert_eq!(bench.played.talk_count(), talks);
    let expected = "[model-picker-probe] not run: --safe-mode needs Claude Code 2.1.169 or later";
    assert_eq!(logged(), [expected]);
}

// ---- how long a list is kept

#[tokio::test(start_paused = true)]
async fn asks_once_for_everybody() {
    let (bench, models) = search();
    bench.played.over_pipes(|talk| talk.prints(answer(&opus())));
    let (first, second) = tokio::join!(models.probe(CLI, false), models.probe(CLI, false));
    assert_eq!(json!(first), opus_list());
    assert_eq!(first, second);
    assert_eq!(bench.played.talk_count(), 1);
    // Nothing was opened, and no folder trusted.
    assert_eq!(bench.played.terminal_count(), 0);
    assert!(!bench.bench.disk.files().contains_key(STATE));
    assert_eq!(
        models.peek_alias_ids(Some(CLI)),
        HashSet::from(["opus".to_owned()])
    );

    let clock = &bench.computer.clock;
    clock.set(RECORDED_AT_MS + 12 * 60 * MINUTE_MS - 1);
    models.probe(CLI, false).await;
    assert_eq!(bench.played.talk_count(), 1);
    models.probe(CLI, true).await;
    assert_eq!(bench.played.talk_count(), 2);
    clock.set(RECORDED_AT_MS + 24 * 60 * MINUTE_MS);
    models.probe(CLI, false).await;
    assert_eq!(bench.played.talk_count(), 3);
}

#[tokio::test(start_paused = true)]
async fn tries_again_ten_minutes_after_a_failure() {
    let (bench, models) = search();
    bench.played.in_terminal(|_, claude| claude.exits(0));
    assert!(models.probe(CLI, false).await.is_none());
    assert!(models.probe(CLI, false).await.is_none());
    // It does not keep a start waiting either.
    let started = Instant::now();
    assert!(models.await_models(CLI).await.is_none());
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(bench.played.terminal_count(), 1);
    bench.computer.clock.set(RECORDED_AT_MS + 11 * MINUTE_MS);
    assert!(models.probe(CLI, false).await.is_none());
    assert_eq!(bench.played.terminal_count(), 2);
}

/// A failure that still holds starts no search, but one the user asked for can run.
#[tokio::test(start_paused = true)]
async fn waits_for_a_search_the_user_asked_for() {
    let (bench, models) = search();
    bench.played.in_terminal(|_, claude| claude.exits(0));
    assert!(models.probe(CLI, false).await.is_none());
    bench.played.over_pipes(|_| {});
    let asked = Arc::clone(&models);
    let asked = tokio::spawn(async move { asked.probe(CLI, true).await });
    let waits = Arc::clone(&models);
    tokio::time::sleep(Duration::from_secs(1)).await;
    let waits = tokio::spawn(async move { waits.await_models(CLI).await });
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!waits.is_finished());
    bench.played.talk().prints(answer(&opus()));
    assert_eq!(json!(waits.await.unwrap()), opus_list());
    assert_eq!(json!(asked.await.unwrap()), opus_list());
    assert_eq!(bench.played.talk_count(), 2);
}

/// Without this the search would count as running until the app ends.
#[tokio::test(start_paused = true)]
async fn a_search_that_breaks_off_is_one_that_failed() {
    let (bench, models) = search();
    bench
        .played
        .in_terminal(|_, _| unreachable!("the terminal broke"));
    assert!(models.probe(CLI, false).await.is_none());
    bench.computer.clock.set(RECORDED_AT_MS + 11 * MINUTE_MS);
    bench.played.over_pipes(|talk| talk.prints(answer(&opus())));
    assert_eq!(json!(models.probe(CLI, false).await), opus_list());
}

#[tokio::test(start_paused = true)]
async fn never_gives_one_claude_the_list_of_another() {
    let (bench, models) = search();
    bench.played.in_terminal(picker_2_1_170());
    assert!(models.probe("/a/claude", false).await.is_some());
    // A list that is new does not keep the other from being searched for.
    bench.played.in_terminal(with_input_box(|_, _| {}));
    assert!(models.peek_alias_ids(Some("/b/claude")).is_empty());
    assert!(models.cached_models("/b/claude").await.is_none());
    assert!(models.probe("/b/claude", false).await.is_none());
    assert_eq!(bench.played.terminal_count(), 2);
    assert!(models.probe("/b/claude", true).await.is_none());
}

#[tokio::test(start_paused = true)]
async fn waits_a_while_for_the_first_list() {
    let (bench, models) = search();
    bench.played.over_pipes(|talk| talk.prints(answer(&opus())));
    let late = Arc::new(AtomicUsize::new(0));
    let listen = |models: &ClaudeModels| {
        let late = Arc::clone(&late);
        models.set_late_listener(Arc::new(move || {
            late.fetch_add(1, Ordering::Relaxed);
        }));
    };
    listen(&models);
    assert_eq!(json!(models.await_models(CLI).await), opus_list());
    // One that is there costs no wait.
    let started = Instant::now();
    assert_eq!(json!(models.await_models(CLI).await), opus_list());
    assert!(started.elapsed() < Duration::from_millis(1));
    assert_eq!(
        (bench.played.talk_count(), late.load(Ordering::Relaxed)),
        (1, 0)
    );

    // The second Claude takes its time.
    let (bench, models) = search();
    listen(&models);
    bench.played.over_pipes(|_| {});
    let started = Instant::now();
    assert!(models.await_models(CLI).await.is_none());
    assert_eq!(started.elapsed().as_secs(), 8);
    assert_eq!(late.load(Ordering::Relaxed), 0);
    bench.played.talk().prints(answer(&opus()));
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(late.load(Ordering::Relaxed), 1);
    assert_eq!(json!(models.cached_models(CLI).await), opus_list());

    // Nobody is told of a search that found nothing.
    let (bench, models) = search();
    listen(&models);
    bench.played.over_pipes(|_| {});
    assert!(models.await_models(CLI).await.is_none());
    bench.played.talk().exits(1);
    assert!(models.probe(CLI, false).await.is_none());
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(late.load(Ordering::Relaxed), 1);
}

#[tokio::test(start_paused = true)]
async fn searches_beside_the_one_who_asks() {
    let (bench, models) = search();
    bench.played.in_terminal(picker_2_1_170());
    assert!(models.cached_models(CLI).await.is_none());
    assert!(models.cached_models(CLI).await.is_none());
    tokio::time::sleep(Duration::from_secs(30)).await;
    assert_eq!(
        ids(models.cached_models(CLI).await.as_ref()),
        MODELS_2_1_170
    );
    assert_eq!(bench.played.terminal_count(), 1);
}

// ---- the file of the last list

fn kept_record(fetched_at_ms: i64) -> String {
    json!({ "cliPath": CLI, "fetchedAtMs": fetched_at_ms, "scan": opus_list() }).to_string()
}

#[tokio::test(start_paused = true)]
async fn keeps_the_list_for_the_next_run_of_the_app() {
    let (bench, models) = search();
    bench.played.over_pipes(|talk| talk.prints(answer(&opus())));
    models.probe(CLI, false).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(
        bench.bench.disk.files()[SCAN_FILE],
        kept_record(RECORDED_AT_MS)
    );
    let restarted = models_of(&bench, ProbeTimings::default());
    assert_eq!(json!(restarted.cached_models(CLI).await), opus_list());
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(bench.played.talk_count(), 1);
    // The first one that asked decided: the file is read once.
    bench.bench.disk.put(SCAN_FILE, "{}");
    assert_eq!(json!(restarted.cached_models(CLI).await), opus_list());
}

#[tokio::test(start_paused = true)]
async fn keeps_nothing_without_a_path_for_the_file() {
    let mut bench = ClaudeBench::linux();
    bench.plays_pipes();
    bench.services.last_scan_path = None;
    let models = models_of(&bench, ProbeTimings::default());
    bench.played.over_pipes(|talk| talk.prints(answer(&opus())));
    let before = bench.bench.disk.files();
    models.probe(CLI, false).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(json!(models.cached_models(CLI).await), opus_list());
    // Only the trust in the probe's folder is written.
    let files = bench.bench.disk.files();
    let mut added = files.keys().filter(|file| !before.contains_key(*file));
    assert!(added.all(|file| file == STATE), "{:?}", files.keys());
}

#[tokio::test(start_paused = true)]
async fn does_not_look_for_the_file_again() {
    let (bench, models) = search();
    bench.played.over_pipes(|_| {});
    assert!(models.cached_models(CLI).await.is_none());
    bench.bench.disk.put(SCAN_FILE, kept_record(RECORDED_AT_MS));
    assert!(models.cached_models(CLI).await.is_none());
}

#[tokio::test(start_paused = true)]
async fn does_not_take_the_list_of_another_claude() {
    let (bench, models) = search();
    bench.bench.disk.put(
        SCAN_FILE,
        kept_record(RECORDED_AT_MS).replace(CLI, "/other/claude"),
    );
    assert!(models.cached_models(CLI).await.is_none());
}

#[tokio::test(start_paused = true)]
async fn a_search_that_fails_leaves_the_last_list() {
    let (bench, models) = search();
    let before = kept_record(RECORDED_AT_MS - 1000);
    bench.bench.disk.put(SCAN_FILE, &before);
    bench.played.in_terminal(with_input_box(|_, _| {}));
    assert_eq!(json!(models.probe(CLI, true).await), opus_list());
    assert_eq!(json!(models.cached_models(CLI).await), opus_list());
    assert_eq!(bench.played.terminal_count(), 1);
    // The list is of an hour ago, but the failure counts.
    bench.computer.clock.set(RECORDED_AT_MS + 11 * MINUTE_MS);
    assert_eq!(json!(models.probe(CLI, false).await), opus_list());
    assert_eq!(bench.played.terminal_count(), 2);
    assert_eq!(bench.bench.disk.files()[SCAN_FILE], before);
}

#[tokio::test(start_paused = true)]
async fn half_a_list_replaces_no_whole_one() {
    let half = || with_picker(vec![repainted(&FIRST_ROWS)]);
    let (bench, models) = search();
    bench.played.in_terminal(half());
    assert_eq!(ids(models.probe(CLI, false).await.as_ref()), HALF_LIST);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!bench.bench.disk.files().contains_key(SCAN_FILE));
    assert_eq!(ids(models.probe(CLI, false).await.as_ref()), HALF_LIST);
    assert_eq!(bench.played.terminal_count(), 1);
    // It is searched for again as after a failure, and then the whole one takes its place.
    bench.computer.clock.set(RECORDED_AT_MS + 11 * MINUTE_MS);
    bench.played.in_terminal(with_picker(vec![whole_picker()]));
    assert_eq!(json!(models.probe(CLI, false).await), whole_list());
    tokio::time::sleep(Duration::from_secs(1)).await;
    let kept = bench.bench.disk.files()[SCAN_FILE].clone();
    bench.played.in_terminal(half());
    assert_eq!(json!(models.probe(CLI, true).await), whole_list());
    assert_eq!(json!(models.cached_models(CLI).await), whole_list());
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(bench.bench.disk.files()[SCAN_FILE], kept);
}

#[tokio::test(start_paused = true)]
async fn an_old_list_helps_until_the_new_one_is_there() {
    let (bench, models) = search();
    bench
        .bench
        .disk
        .put(SCAN_FILE, kept_record(RECORDED_AT_MS - 13 * 60 * MINUTE_MS));
    bench.played.in_terminal(with_picker(vec![whole_picker()]));
    // The command line asks for the names only, and starts nothing.
    let opus = HashSet::from(["opus".to_owned()]);
    assert_eq!(models.peek_alias_ids(Some(CLI)), opus);
    assert_eq!(models.peek_alias_ids(None), opus);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(bench.played.talk_count(), 0);

    assert_eq!(json!(models.cached_models(CLI).await), opus_list());
    assert_eq!(json!(models.probe(CLI, false).await), whole_list());
    assert_eq!(bench.played.terminal_count(), 1);
    tokio::time::sleep(Duration::from_secs(1)).await;
    let record: Value = serde_json::from_str(&bench.bench.disk.files()[SCAN_FILE]).unwrap();
    assert_eq!(
        (&record["scan"], &record["fetchedAtMs"]),
        (&whole_list(), &json!(RECORDED_AT_MS))
    );
}

// ---- what a Claude can do

#[test]
fn reads_the_help() {
    let read = |help: &str| json!(capabilities_in_help(help));
    let efforts = json!({ "effortLevels": ["low", "medium", "high", "xhigh", "max"] });
    let one_line = "
  --debug-file <path>                               Write debug logs to a specific file path
  --effort <level>                                  Effort level for the current session (low, medium, high, xhigh, max)
  --fallback-model <model>                          Enable automatic fallback to specified model
";
    assert_eq!(read(one_line), efforts);
    let wrapped = "
  --effort <level>                      Effort level for the current session
                                        (low, medium, high, xhigh, max)
  --fallback-model <model>              Enable automatic fallback (only works with --print)
";
    assert_eq!(read(wrapped), efforts);
    let model = "
  --include-partial-messages                        Include partial message chunks
  --model <model>                                   Model for the current session.
  -n, --name <name>                                 Set a display name
";
    assert_eq!(read(model), json!({ "supportsModelOverride": true }));
    let both = "
  --effort <level>                                  Effort level for the current session (low, medium, high, max)
  --model <model>                                   Model for the current session.
";
    let expected =
        json!({ "effortLevels": ["low", "medium", "high", "max"], "supportsModelOverride": true });
    assert_eq!(read(both), expected);
    assert_eq!(
        read("Usage: claude [options]\n  -h, --help    Show help\n"),
        json!({})
    );
    let loose = "
  --some-other-flag <value>                         Foo bar (a, b, c)
  --effort <level>                                  Effort level for the current session    (low,  medium , high)

Commands:
  doctor   Health check
";
    assert_eq!(
        read(loose),
        json!({ "effortLevels": ["low", "medium", "high"] })
    );
}

const HELP: &str = "  --model <model>    Model for the current session.\n";

/// What the test plays Claude's `--help` with.
fn helps(bench: &ClaudeBench, help: &str) {
    bench
        .bench
        .programs
        .answers
        .lock()
        .unwrap()
        .push_back(printed(help));
}

fn capabilities_of(bench: &ClaudeBench) -> ClaudeCapabilities {
    let services = &bench.services;
    ClaudeCapabilities::new(
        bench.computer.machine.clone(),
        Arc::clone(&services.cli),
        Arc::clone(&services.detection.targets),
        models_of(bench, ProbeTimings::default()),
    )
}

#[tokio::test(start_paused = true)]
async fn puts_the_models_of_all_sources_together() {
    let (bench, _) = search();
    let entry = json!({ "type": "assistant", "message": { "model": "claude-fable-5" } });
    let file = "/home/dev/.claude/projects/-p/1.jsonl";
    bench.bench.disk.put(file, format!("{entry}\n"));
    bench.played.over_pipes(|talk| {
        let mut rows = opus();
        let gateway = json!({ "value": "my-gateway-model", "displayName": "My Team Gateway" });
        rows.as_array_mut().unwrap().push(gateway);
        talk.prints(answer(&rows));
    });
    helps(&bench, HELP);
    let capabilities = capabilities_of(&bench);
    let found = json!(capabilities.discover(CLI, false).await);
    let models = [
        "claude-fable-5",
        "claude-haiku-4-5-20251001",
        "claude-opus-5-5",
        "my-gateway-model",
    ];
    assert_eq!(found["models"], json!(models));
    assert_eq!(
        found["modelAliases"],
        json!([{ "id": "opus", "resolvesTo": "claude-opus-5-5" }])
    );
    assert_eq!(found["modelDisplayNames"]["opus"], "Opus");
    assert_eq!(
        found["modelDisplayNames"]["my-gateway-model"],
        "My Team Gateway"
    );

    // A list that is asked for is a new one.
    bench.played.over_pipes(|talk| {
        talk.prints(answer(&json!([{ "value": "claude-opus-6" }])));
    });
    helps(&bench, HELP);
    let found = json!(capabilities.discover(CLI, true).await);
    assert_eq!(found["models"], json!(["claude-fable-5", "claude-opus-6"]));
    assert_eq!(found.get("modelAliases"), None);
}

#[tokio::test(start_paused = true)]
async fn asks_for_no_models_that_cannot_be_chosen() {
    let (bench, _) = search();
    helps(&bench, "Usage: claude [options]\n");
    let capabilities = capabilities_of(&bench);
    assert_eq!(json!(capabilities.discover(CLI, true).await), json!({}));
    assert_eq!(bench.played.talk_count(), 0);
    // Nor of a Claude that does not run.
    let refused = Err(ExecError::Other("ENOENT".to_owned()));
    bench
        .bench
        .programs
        .answers
        .lock()
        .unwrap()
        .push_back(refused);
    assert_eq!(
        json!(capabilities.discover("/missing/claude", false).await),
        json!({})
    );
    // With no model anywhere only the help counts.
    helps(&bench, HELP);
    bench.played.in_terminal(|_, claude| claude.exits(0));
    let found = json!(capabilities.discover(CLI, false).await);
    assert_eq!(found, json!({ "supportsModelOverride": true }));
}

/// The cases of `claude-adapter-capabilities.test.ts`.
#[tokio::test(start_paused = true)]
async fn reads_the_help_once_for_each_claude() {
    let (bench, _) = search();
    bench.played.over_pipes(|talk| talk.prints(answer(&opus())));
    let adapter = bench.adapter();
    let late = Arc::new(Mutex::new(0));
    let heard = Arc::clone(&late);
    adapter.on_capabilities_changed(Arc::new(move || *heard.lock().unwrap() += 1));
    let help_count = || bench.bench.programs.asked.lock().unwrap().len();
    helps(&bench, HELP);
    let first = json!(adapter.discover_capabilities(CLI, false).await);
    assert_eq!(first["modelDisplayNames"]["claude-opus-5-5"], "Opus 5.5");
    assert_eq!(
        json!(adapter.discover_capabilities(CLI, false).await),
        first
    );
    assert_eq!(help_count(), 1);
    // The models are asked for each time, when that is wanted.
    adapter.discover_capabilities(CLI, true).await;
    assert_eq!((help_count(), bench.played.talk_count()), (1, 2));
    adapter.invalidate_detection_cache();
    helps(&bench, HELP);
    adapter.discover_capabilities(CLI, false).await;
    assert_eq!(help_count(), 2);
    assert_eq!(*late.lock().unwrap(), 0);
}

#[tokio::test]
async fn reads_the_help_again_of_a_claude_that_was_replaced() {
    let bench = ClaudeBench::linux();
    let adapter = bench.adapter();
    let other = "/opt/claude";
    let detect = async |cli: &'static str| {
        adapter
            .detect(Some(cli), DetectOptions::default())
            .await
            .version
            .clone()
    };
    let is_help = |request: &HostExecRequest| format!("{:?}", request).contains("--help");
    let help_count = || {
        bench
            .bench
            .programs
            .asked
            .lock()
            .unwrap()
            .iter()
            .filter(|asked| is_help(asked))
            .count()
    };
    for cli in [CLI, other] {
        bench.bench.disk.put(cli, "claude 2.1.336");
        helps(&bench, "2.1.336 (Claude Code)\n");
        assert_eq!(detect(cli).await.as_deref(), Some("2.1.336"));
    }
    helps(&bench, "Usage: claude\n");
    adapter.discover_capabilities(CLI, false).await;
    assert_eq!(detect(CLI).await.as_deref(), Some("2.1.336"));
    adapter.discover_capabilities(CLI, false).await;
    assert_eq!(help_count(), 1);
    // Another one that was replaced changes nothing for this one.
    for (cli, helps_read) in [(other, 1), (CLI, 2)] {
        bench.bench.disk.put(cli, "claude 2.1.337, the update");
        helps(&bench, "2.1.337 (Claude Code)\n");
        assert_eq!(detect(cli).await.as_deref(), Some("2.1.337"));
        if helps_read == 2 {
            helps(&bench, "Usage: claude\n");
        }
        adapter.discover_capabilities(CLI, false).await;
        assert_eq!(help_count(), helps_read);
    }
}

const CLI_IN_DISTRO: &str = r"\\wsl.localhost\Ubuntu\usr\bin\claude";

/// A Claude of a distro has its picker opened there, through `wsl.exe`.
#[tokio::test(start_paused = true)]
async fn opens_the_claude_of_a_distro_through_wsl() {
    let bench = ClaudeBench::new(Platform::Windows, Environment::default());
    bench.bench.disk.put_folder(r"C:\Temp");
    bench
        .bench
        .disk
        .put_folder(r"\\wsl.localhost\Ubuntu\home\dev");
    bench.bench.programs.have_a_distro("");
    bench.plays_pipes();
    bench.played.in_terminal(|_, claude| claude.exits(0));
    let models = models_of(&bench, ProbeTimings::default());
    assert!(models.probe(CLI_IN_DISTRO, false).await.is_none());
    let claude = bench.played.terminal();
    assert!(claude.file.ends_with("wsl.exe"), "{}", claude.file);
    for argument in ["Ubuntu", "/usr/bin/claude", "--safe-mode"] {
        assert!(
            claude.args.iter().any(|known| known == argument),
            "{:?}",
            claude.args
        );
    }
}

/// A terminal whose output ends before Claude says it left is still killed after the grace.
#[tokio::test(start_paused = true)]
async fn kills_a_claude_whose_terminal_went_quiet() {
    let (bench, models) = search();
    let picker = picker_2_1_170();
    bench.played.in_terminal(move |keys, claude| {
        picker(keys, claude);
        if keys == "\x1b" {
            claude.hangs_up();
        }
    });
    assert!(models.probe(CLI, false).await.is_some());
    let claude = bench.played.terminal();
    let closed_at = Instant::now();
    claude.ends_by_kill().await;
    assert!(closed_at.elapsed() >= ProbeTimings::default().exit_grace);
}

/// Output of a Claude that answered is not its end. It is stopped all the same when it stays.
#[tokio::test(start_paused = true)]
async fn stops_a_claude_that_talks_on_and_does_not_leave() {
    let (bench, _) = search();
    bench.played.over_pipes(|talk| talk.prints(answer(&opus())));
    ask(&bench).await.unwrap();
    bench.played.talk().prints("more\n");
    tokio::time::sleep(Duration::from_millis(5100)).await;
    assert_eq!(bench.played.talk().stops(), 1);
}

/// The history of a conversation is in the home of the Claude. A distro that cannot be read has none to give, and the
/// history of this computer does not stand for it.
#[tokio::test(start_paused = true)]
async fn takes_no_history_of_this_computer_for_a_claude_it_cannot_reach() {
    let bench = ClaudeBench::new(Platform::Windows, Environment::default());
    bench
        .bench
        .programs
        .no_distro
        .store(true, Ordering::Relaxed);
    bench.plays_pipes();
    let line = json!({ "type": "assistant", "message": { "model": "claude-opus-4-8" } });
    bench.bench.disk.put(
        "C:/Users/dev/.claude/projects/-p/c-1.jsonl",
        format!("{line}\n"),
    );
    let found = capabilities_of(&bench)
        .rescan_models(CLI_IN_DISTRO, false)
        .await;
    assert!(found.is_none(), "{found:?}");
}
