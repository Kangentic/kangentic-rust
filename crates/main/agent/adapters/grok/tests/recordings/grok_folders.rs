//! What the recorder cannot do: the file of a session's updates, folders that are renamed, links, and a Grok that is
//! talked to. The cases are those of the original's own tests, each named above its test.

use std::io::ErrorKind;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::agent::cli::agent_detector::DetectOptions;
use kangentic_agent_common::process::{
    Child, ChildEvent, ChildHandle, CliStopMode, ExitStatus, NodeError, Signal, SpawnOptions,
};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_cursor::cursor_project_slug;
use kangentic_agent_grok::*;
use kangentic_agent_launch::accounts::{IdleUsageReading, UsageReadError};
use kangentic_shared_types::{Number, TranscriptEntry};
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::time::Instant;

use crate::computer::{Computer, LIMITS, LINUX, WINDOWS};
use crate::fake_disk::FakeDisk;
use crate::finish_paused;
use crate::grok_texts::accounts_on;
use crate::outside::{logged, printed};

const ID: &str = "01a00b63-e666-71b3-8a30-a1829680cfdc";
const CWD: &str = "/home/dev/project";
const OLD: &str = "/work/old-project";
const NEW: &str = "/work/new-project";
const HOME: &str = "/home/dev/.grok";
const TRUSTED: &str = "/home/dev/.grok/trusted_folders.toml";

fn computer() -> Computer {
    Computer::new(LINUX, FakeDisk::default())
}

fn update_line(update: &Value) -> String {
    json!({ "method": "session/update", "params": { "sessionId": ID, "update": update } })
        .to_string()
}

fn completed(input: Value, output: u32) -> String {
    let usage = json!({ "inputTokens": input, "outputTokens": output });
    update_line(&json!({ "sessionUpdate": "turn_completed", "usage": usage }))
}

/// A computer where the session's file holds these lines.
fn with_updates(lines: &[String]) -> Computer {
    let computer = computer();
    let path = grok_updates_path(&computer.machine, CWD, ID, None);
    computer.disk.put(&path, lines.join("\n"));
    computer
}

fn usage_of(computer: &Computer) -> Value {
    json!(grok_transcript_usage(&computer.machine, ID, CWD, None))
}

/// `grokTranscriptUsage / grokTranscriptToolCounts` of `grok-adapter.test.ts`, and `grokTranscriptUsage ledger order`
/// of `grok-agent-host.test.ts`.
#[test]
fn takes_the_tokens_of_the_last_turn() {
    let chunk = update_line(
        &json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "more" } }),
    );
    let tokens = |input: u32, output: u32| json!({ "inputTokens": input, "outputTokens": output });
    let last = with_updates(&[
        completed(json!(100), 20),
        chunk.clone(),
        completed(json!(300), 75),
    ]);
    assert_eq!(usage_of(&last), tokens(300, 75));
    let not_a_number = with_updates(&[completed(json!(100), 20), completed(json!("300"), 75)]);
    assert_eq!(usage_of(&not_a_number), tokens(100, 20));
    let garbled = "not json at all - a partial write mid-flush".to_owned();
    let torn = with_updates(&[completed(json!(10), 1), garbled, completed(json!(200), 30)]);
    assert_eq!(usage_of(&torn), tokens(200, 30));

    // Only the end of a turn counts, whatever else has tokens.
    let other =
        json!({ "sessionUpdate": "retry_state", "usage": { "inputTokens": 9, "outputTokens": 9 } });
    let followed = with_updates(&[completed(json!(100), 20), update_line(&other)]);
    assert_eq!(usage_of(&followed), tokens(100, 20));

    // The file newer versions write counts only when no turn of the older one does.
    let total =
        |input: u32, output: u32| json!({ "totalInputTokens": input, "totalOutputTokens": output });
    let usage_path = |computer: &Computer| grok_agent_host_usage_path(&computer.machine, ID, None);
    let both = with_updates(&[completed(json!(300), 75)]);
    both.disk
        .put(&usage_path(&both), total(9999, 8888).to_string());
    assert_eq!(usage_of(&both), tokens(300, 75));
    let unfinished = with_updates(&[chunk]);
    assert_eq!(usage_of(&unfinished), Value::Null);
    unfinished
        .disk
        .put(&usage_path(&unfinished), total(1200, 340).to_string());
    assert_eq!(usage_of(&unfinished), tokens(1200, 340));
}

/// `dedupes tool calls by toolCallId, names from _meta with a title fallback, and sorts the breakdown by callCount`
#[test]
fn counts_each_tool_call_once() {
    let call = |id: &str, title: &str| {
        update_line(&json!({ "sessionUpdate": "tool_call", "toolCallId": id, "title": title }))
    };
    let named = json!({
        "sessionUpdate": "tool_call", "toolCallId": "call-2", "title": "ignored",
        "_meta": { "x.ai/tool": { "name": "edit_file" } },
    });
    let computer = with_updates(&[
        call("call-1", "read_file"),
        call("call-1", "read_file"),
        update_line(&named),
        call("call-3", "grep"),
        call("call-4", "grep"),
        call("call-5", "grep"),
    ]);
    let stat = |name: &str, count: u32| json!({ "toolName": name, "callCount": count, "totalDurationMs": 0, "interruptedCount": 0 });
    assert_eq!(
        json!(grok_transcript_tool_counts(
            &computer.machine,
            ID,
            CWD,
            None
        )),
        json!({
            "toolCallCount": 5,
            "toolBreakdown": [stat("grep", 3), stat("read_file", 1), stat("edit_file", 1)],
        })
    );
    // Without an id every call counts. One without a name has that of its title, or is just a tool.
    let unnamed = json!({ "sessionUpdate": "tool_call", "_meta": { "x.ai/tool": { "name": "" } }, "title": "grep" });
    let blank = json!({ "sessionUpdate": "tool_call", "toolCallId": "", "title": "" });
    let lines = [
        &unnamed,
        &unnamed,
        &unnamed,
        &blank,
        &json!({ "sessionUpdate": "tool_call" }),
    ]
    .map(update_line);
    let without_ids = with_updates(&lines);
    let counts = || {
        json!(grok_transcript_tool_counts(
            &without_ids.machine,
            ID,
            CWD,
            None
        ))
    };
    let expected =
        json!({ "toolCallCount": 5, "toolBreakdown": [stat("grep", 3), stat("tool", 2)] });
    assert_eq!(counts(), expected);
    // Half a file gives no answer.
    let path = grok_updates_path(&without_ids.machine, CWD, ID, None);
    without_ids
        .disk
        .fail("read", &path, ErrorKind::PermissionDenied);
    assert_eq!(counts(), Value::Null);

    let without_calls = with_updates(&[completed(json!(1), 1)]);
    let counts = grok_transcript_tool_counts(&without_calls.machine, ID, CWD, None);
    assert_eq!(counts, None);
}

fn sessions_of(project: &str) -> String {
    format!("{HOME}/sessions/{}", project.replace('/', "%2F"))
}

fn trust_table(folder: &str) -> String {
    format!("[folders.'{folder}']\ntrusted = true\ndecided_at = 1786162868\n")
}

/// `answers false, not a throw, when the transcript existence probe throws`
#[test]
fn takes_a_text_as_unsent_when_the_disk_does_not_answer() {
    let line =
        json!({ "type": "user", "content": [{ "type": "text", "text": "Fix it" }] }).to_string();
    for (is_refused, expected) in [(false, true), (true, false)] {
        let computer = computer();
        let path = grok_chat_history_path(&computer.machine, CWD, ID, None);
        computer.disk.put(&path, format!("{line}\n"));
        if is_refused {
            computer
                .disk
                .fail("stat", &path, ErrorKind::PermissionDenied);
        }
        let context = json!({
            "type": "command-injection", "text": "Fix it", "agentSessionId": ID, "cwd": CWD, "sentAt": 0,
        });
        let context = serde_json::from_value(context).unwrap();
        let adapter = GrokAdapter::new(computer.services());
        assert_eq!(adapter.is_command_submitted(&context), expected);
    }
}

/// `memoizes the result` and `forceRefresh bypasses the memo`
#[test]
fn remembers_what_the_cli_can_do_until_it_is_asked_again() {
    let computer = computer();
    let adapter = GrokAdapter::new(computer.services());
    let offer = |model: &str| {
        let models = json!({ "models": { model: { "info": { "id": model } } } });
        computer
            .disk
            .put(&format!("{HOME}/models_cache.json"), models.to_string());
    };
    let models = |is_forced| {
        let asked = adapter.discover_capabilities("/usr/bin/grok", is_forced);
        crate::finish(asked).models.unwrap()
    };
    offer("grok-4.6");
    assert_eq!(models(false), ["grok-4.6"]);
    offer("grok-5");
    assert_eq!(models(false), ["grok-4.6"]);
    assert_eq!(models(true), ["grok-5"]);
}

/// `renames the encoded session directory and rewrites trust paths`, `falls back to a scan-and-decode match when the
/// on-disk key carries a stray trailing separator`, and `skips a sessions-root sibling whose name is malformed
/// percent-encoding, without logging a rename failure`
#[test]
fn renames_the_sessions_of_a_project_that_moved() {
    for old_folder in [sessions_of(OLD), format!("{}%2F", sessions_of(OLD))] {
        let computer = computer();
        let disk = &computer.disk;
        disk.put(&format!("{old_folder}/{ID}/updates.jsonl"), "said");
        disk.put_folder(&format!("{HOME}/sessions/%zz-not-percent-encoded"));
        disk.put(TRUSTED, trust_table(OLD));
        let adapter = GrokAdapter::new(computer.services());
        let (_, lines) = logged(|| adapter.on_project_relocated(OLD, NEW));
        assert!(lines.is_empty(), "{lines:?}");

        let files = disk.files();
        let moved = files.get(&format!("{}/{ID}/updates.jsonl", sessions_of(NEW)));
        assert_eq!(moved.map(String::as_str), Some("said"));
        assert!(files.keys().all(|path| !path.starts_with(&old_folder)));
        assert_eq!(files[TRUSTED], trust_table(NEW));
    }
}

/// `logs a per-pair rename failure without aborting migration of the remaining pairs`
#[test]
fn moves_the_worktrees_of_a_project_that_cannot_move() {
    let computer = computer();
    let disk = &computer.disk;
    disk.put(&format!("{}/updates.jsonl", sessions_of(OLD)), "");
    disk.put(&sessions_of(NEW), "not a directory");
    disk.put_folder(&format!("{NEW}/.kangentic/worktrees/task-a"));
    let worktree = |project: &str| sessions_of(&format!("{project}/.kangentic/worktrees/task-a"));
    disk.put(&format!("{}/updates.jsonl", worktree(OLD)), "");
    let (_, lines) = logged(|| migrate_grok_project_data(&computer.machine, OLD, NEW));
    assert_eq!(lines.len(), 1, "{lines:?}");
    let start = format!("[GROK_RELOCATE] Failed to migrate sessions for {OLD}: ");
    assert!(lines[0].starts_with(&start), "{lines:?}");
    let files = disk.files();
    assert!(files.contains_key(&format!("{}/updates.jsonl", worktree(NEW))));
    assert!(!files.contains_key(&format!("{}/updates.jsonl", worktree(OLD))));
}

/// `migrateGrokProjectData agent-host transcripts` of `grok-agent-host.test.ts`
#[test]
fn moves_the_conversations_newer_versions_keep() {
    let project = |path: &str| format!("{HOME}/agent-host/projects/{}", cursor_project_slug(path));
    let said = |text: &str| {
        let content = format!("<user_query>\n{text}\n</user_query>");
        json!({ "role": "user", "message": { "content": [{ "type": "text", "text": content }] } })
            .to_string()
    };

    let free = computer();
    let transcript = |path: &str| grok_agent_host_transcript_path(&free.machine, path, ID, None);
    free.disk
        .put(&transcript(OLD), said("carried across") + "\n");
    migrate_grok_project_data(&free.machine, OLD, NEW);
    let files = free.disk.files();
    assert!(files.keys().all(|path| !path.starts_with(&project(OLD))));
    let read = parse_grok_transcript(&free.machine, ID, NEW, None, LIMITS.parse_window_bytes);
    assert_eq!(read.source_path, Some(transcript(NEW)));
    let is_carried = |entry: &TranscriptEntry| matches!(entry, TranscriptEntry::User { text, .. } if text == "carried across");
    assert!(read.entries.first().is_some_and(is_carried));

    // What the new folder holds stays as it is, and so does what it has the name of.
    let taken = computer();
    let put = |project_path: &str, name: &str, text: &str| {
        taken
            .disk
            .put(&format!("{}/{name}", project(project_path)), text);
    };
    put(OLD, "agent-transcripts/one/one.jsonl", "old session");
    put(OLD, "shared.json", "from old");
    put(OLD, "only-old.json", "only old");
    put(NEW, "agent-transcripts/two/two.jsonl", "new session");
    put(NEW, "shared.json", "from new");
    migrate_grok_project_data(&taken.machine, OLD, NEW);
    let files = taken.disk.files();
    let text = |project_path: &str, name: &str| {
        let path = format!("{}/{name}", project(project_path));
        files.get(&path).map(String::as_str)
    };
    assert_eq!(
        text(NEW, "agent-transcripts/one/one.jsonl"),
        Some("old session")
    );
    assert_eq!(
        text(NEW, "agent-transcripts/two/two.jsonl"),
        Some("new session")
    );
    assert_eq!(text(NEW, "only-old.json"), Some("only old"));
    assert_eq!(text(NEW, "shared.json"), Some("from new"));
    assert_eq!(text(OLD, "shared.json"), Some("from old"));
}

/// `reads a project opened through a link as trusted when Grok trusted its real path`, and the two tests after it.
#[test]
fn asks_about_the_real_folder_behind_a_link_first() {
    let (real, link) = ("/work/real-project", "/work/linked-project");
    let distrusted = |folder: &str| trust_table(folder).replace("true", "false");
    for (trusted, expected) in [
        (trust_table(real), true),
        (trust_table(link) + &distrusted(real), false),
        (trust_table(link), true),
    ] {
        let computer = computer();
        computer.disk.put_folder(real);
        computer.disk.put_link(link, real);
        computer.disk.put(TRUSTED, trusted);
        assert_eq!(
            GrokTrust::new(computer.machine.clone()).is_trusted(link, None),
            expected
        );
        let reason = GrokAdapter::new(computer.services()).kangentic_mcp_blocked_reason(link, None);
        assert_eq!(reason.is_none(), expected);
        assert!(reason.is_none_or(|reason| reason.contains(link)));
    }
}

/// `logs and does not throw when the trust store write fails`
#[test]
fn only_logs_that_a_folder_cannot_be_trusted() {
    let computer = computer();
    computer
        .disk
        .fail("write", TRUSTED, ErrorKind::PermissionDenied);
    let trust = GrokTrust::new(computer.machine.clone());
    let (_, lines) = logged(|| trust.ensure_worktree("/work/app/.kangentic/worktrees/task", None));
    assert_eq!(lines.len(), 1);
    assert!(
        lines[0].starts_with("[grok] Failed to pre-approve folder trust "),
        "{lines:?}"
    );
}

type Reply = Arc<dyn Fn(&Value) -> Vec<Value> + Send + Sync>;

/// One `grok agent stdio` that a test plays. It runs until it is stopped.
struct AgentRun {
    args: Vec<String>,
    options: SpawnOptions,
    reply: Reply,
    messages: Mutex<Vec<Value>>,
    events: UnboundedSender<ChildEvent>,
    stops: Mutex<u32>,
}

impl ChildHandle for AgentRun {
    fn pid(&self) -> Option<u32> {
        None
    }

    fn exit_status(&self) -> ExitStatus {
        ExitStatus::default()
    }

    fn write_stdin(&self, chunk: &[u8]) {
        let message: Value = serde_json::from_slice(chunk).unwrap();
        self.messages.lock().unwrap().push(message.clone());
        for reply in (self.reply)(&message) {
            let event = match &reply {
                Value::Number(code) => ChildEvent::Exit(ExitStatus {
                    code: code.as_i64(),
                    signal: None,
                }),
                Value::Bool(_) => ChildEvent::Spawned,
                Value::Null => ChildEvent::Failed(NodeError {
                    message: "spawn /usr/bin/grok ENOENT".to_owned(),
                    code: Some("ENOENT".to_owned()),
                }),
                Value::String(part) => ChildEvent::Stdout(part.clone().into_bytes()),
                reply => ChildEvent::Stdout(format!("{reply}\n").into_bytes()),
            };
            self.events.send(event).unwrap();
        }
    }

    fn end_stdin(&self) {}

    fn kill(&self, _signal: Signal) -> bool {
        unreachable!("a hosted run is stopped with what it started")
    }

    fn is_hosted(&self) -> bool {
        true
    }

    fn stop_tree(&self, _mode: CliStopMode) {
        *self.stops.lock().unwrap() += 1;
    }
}

/// Plays each CLI that is started. `reply` gives what it writes for a message: a line, a text as it is, a number,
/// which is the code it ends with, a boolean for the news that it started, or null when it did not start.
fn play(
    off_main: &OffMain,
    reply: impl Fn(&Value) -> Vec<Value> + Send + Sync + 'static,
) -> Arc<Mutex<Vec<Arc<AgentRun>>>> {
    let started: Arc<Mutex<Vec<Arc<AgentRun>>>> = Arc::default();
    let (runs, reply) = (Arc::clone(&started), Arc::new(reply) as Reply);
    off_main.set_cli_spawner(Some(Arc::new(move |_command, args, options| {
        let (events, received) = unbounded_channel();
        let run = Arc::new(AgentRun {
            args: args.to_vec(),
            options: options.clone(),
            reply: Arc::clone(&reply),
            messages: Mutex::default(),
            events,
            stops: Mutex::default(),
        });
        runs.lock().unwrap().push(Arc::clone(&run));
        Child {
            handle: run,
            events: received,
        }
    })));
    started
}

/// What an account has left, as a played Grok answers, with the ids it was sent and how long that took. It has to be
/// stopped once, however it went.
fn ask_for_usage(
    home: Option<&str>,
    reply: impl Fn(&Value) -> Vec<Value> + Send + Sync + 'static,
) -> (
    Result<Option<IdleUsageReading>, UsageReadError>,
    Arc<AgentRun>,
    Duration,
) {
    let computer = computer();
    let started = play(&computer.off_main, reply);
    let accounts = accounts_on(&computer, "/tmp");
    let (answer, waited) = finish_paused(async {
        let started = Instant::now();
        let answer = accounts.read_idle_usage("/usr/bin/grok", home).await;
        (answer, started.elapsed())
    });
    let runs = std::mem::take(&mut *started.lock().unwrap());
    let [run] = runs.try_into().ok().unwrap();
    assert_eq!(*run.stops.lock().unwrap(), 1);
    (answer, run, waited)
}

fn sent_ids(run: &AgentRun) -> Vec<u64> {
    let messages = run.messages.lock().unwrap();
    messages
        .iter()
        .map(|message| message["id"].as_u64().unwrap())
        .collect()
}

/// A Grok that greets, and answers the question about the plan with `billing`.
fn answers_billing(billing: Value) -> impl Fn(&Value) -> Vec<Value> + Send + Sync + 'static {
    move |message| match message["id"].as_u64() {
        Some(1) => vec![json!({ "jsonrpc": "2.0", "id": 1, "result": {} })],
        _ => vec![billing.clone()],
    }
}

/// `grok-account-billing.test.ts`: `sends the billing request only after the answer to initialize, and returns the
/// windows`
#[test]
fn asks_what_an_account_has_left() {
    let result = json!({ "config": { "creditUsagePercent": 12 } });
    let billing = json!({ "jsonrpc": "2.0", "id": 2, "result": result });
    let (answer, run, _) = ask_for_usage(Some("/accounts/2"), answers_billing(billing));
    let reading = answer.unwrap().unwrap();
    assert_eq!(json!(reading.windows)[0]["usedPercentage"], 12);
    // A percentage that Grok leaves out is read as 0, which must not pass for an early reset.
    assert_eq!(reading.fetched_at_ms, None);
    assert_eq!(sent_ids(&run), [1, 2]);
    let methods = run
        .messages
        .lock()
        .unwrap()
        .iter()
        .map(|message| message["method"].clone())
        .collect::<Vec<_>>();
    assert_eq!(methods, ["initialize", "_x.ai/billing"]);
    assert_eq!(run.args, ["agent", "--no-leader", "stdio"]);
    assert_eq!(run.options.cwd.as_deref(), Some("/tmp"));
    let login = run.options.env.get("GROK_AUTH_PATH").map(String::as_str);
    assert_eq!(login, Some("/accounts/2/auth.json"));
}

/// The other tests of that file.
#[test]
fn has_no_answer_when_grok_gives_none() {
    let own_request =
        json!({ "jsonrpc": "2.0", "id": 1, "method": "session/request_permission", "params": {} });
    let (answer, run, _) = ask_for_usage(None, move |_| vec![own_request.clone(), json!(0)]);
    assert!(answer.unwrap().is_none());
    assert_eq!(sent_ids(&run), [1]);
    assert!(!run.options.env.contains_key("GROK_AUTH_PATH"));

    let error = json!({ "code": -32000, "message": "not signed in" });
    let refused = json!({ "jsonrpc": "2.0", "id": 2, "error": error });
    assert!(
        ask_for_usage(None, answers_billing(refused))
            .0
            .unwrap()
            .is_none()
    );
    for end in [json!(1), Value::Null] {
        assert!(
            ask_for_usage(None, move |_| vec![end.clone()])
                .0
                .unwrap()
                .is_none()
        );
    }

    let (answer, _, waited) = ask_for_usage(None, |_| Vec::new());
    assert!(answer.unwrap().is_none());
    assert_eq!(waited, Duration::from_secs(20));

    let other = json!({ "jsonrpc": "2.0", "id": 2, "result": { "somethingElse": true } });
    let answer = ask_for_usage(None, answers_billing(other)).0;
    assert!(matches!(answer, Err(UsageReadError::Unreadable(_))));
}

/// `readGrokBilling`: a line may come in parts, two may come at once, and what is not an answer is passed over.
#[test]
fn reads_the_answer_of_grok_from_its_lines() {
    let config = json!({ "config": { "creditUsagePercent": 12 } });
    let last = format!(
        "garbage\n\n[2]\n{}\n{}\n",
        json!({ "id": "2", "result": 5 }),
        json!({ "id": 2, "error": 0, "result": config }),
    );
    let (answer, run, _) = ask_for_usage(None, move |message| match message["id"].as_u64() {
        Some(1) => vec![json!(true), json!("{\"id\":"), json!("1,\"error\":\"\"}\n")],
        _ => vec![json!(last)],
    });
    assert_eq!(
        json!(answer.unwrap().unwrap().windows)[0]["usedPercentage"],
        12
    );
    assert_eq!(sent_ids(&run), [1, 2]);

    for nothing in [json!({ "id": 2 }), json!({ "id": 2, "result": null })] {
        assert!(
            ask_for_usage(None, answers_billing(nothing))
                .0
                .unwrap()
                .is_none()
        );
    }
    for (result, kind) in [
        (json!(5), "number"),
        (json!("x"), "string"),
        (json!(true), "boolean"),
        (json!([1]), "object"),
    ] {
        let answer = ask_for_usage(None, answers_billing(json!({ "id": 2, "result": result }))).0;
        assert!(matches!(answer, Err(UsageReadError::Unreadable(error)) if error.keys == kind));
    }
}

/// `loadModelsCacheMemo`: the file is read again once its time is another.
#[test]
fn reads_the_models_again_when_their_file_changed() {
    let computer = computer();
    let models = GrokModels::new(computer.machine.clone());
    let write = |text: &str, changed_at_ms| {
        let path = format!("{HOME}/models_cache.json");
        computer.disk.put_at(&path, text, changed_at_ms, 1);
    };
    let offer = |name: &str| json!({ "models": { "g": { "info": { "name": name } } } }).to_string();
    write(&offer("First"), 1_000);
    assert_eq!(models.display_name("g"), "First");
    write(&offer("Second"), 1_000);
    assert_eq!(models.display_name("g"), "First");
    write(&offer("Second"), 2_000);
    assert_eq!(models.display_name("g"), "Second");
    write("{", 3_000);
    assert_eq!(models.display_name("g"), "g");
    assert_eq!(models.context_window("g").map(Number::new), None);
}

/// The two places a login can be: `GROK_AUTH_PATH`, or the file in Grok's own folder. An account has its own.
#[test]
fn reads_the_login_of_a_home() {
    let login =
        |email: &str| json!({ "xai::login": { "key": "opaque", "email": email } }).to_string();
    let disk = FakeDisk::default();
    disk.put("/home/dev/.grok/auth.json", login("own@example.com"));
    disk.put("/data/auth.json", login("set@example.com"));
    disk.put("/accounts/2/auth.json", login("second@example.com"));
    let computer = Computer::new(LINUX, disk);
    let email_of = |computer: &Computer, home| accounts_on(computer, "/tmp").identify(home).email;
    assert_eq!(
        email_of(&computer, None).as_deref(),
        Some("own@example.com")
    );
    let second = email_of(&computer, Some("/accounts/2"));
    assert_eq!(second.as_deref(), Some("second@example.com"));
    let support = accounts_on(&computer, "/tmp").support();
    let identity = crate::finish((support.identify)("/usr/bin/grok", Some("/accounts/2")));
    assert_eq!(identity.unwrap().email, second);
    let computer = computer.with_variable("GROK_AUTH_PATH", " /data/auth.json ");
    assert_eq!(
        email_of(&computer, None).as_deref(),
        Some("set@example.com")
    );
}

/// Cursor installs a program `agent` too, so that name is never asked for, whatever it would say.
#[test]
fn takes_no_program_named_agent() {
    let disk = FakeDisk::default();
    disk.put("/home/dev/.grok/bin/agent", "#!");
    disk.put("/usr/bin/agent", "#!");
    let computer = Computer::with_programs(LINUX, disk, |_| printed("grok 1.0.45\n"));
    let mut services = computer.services();
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let asks = Arc::clone(&asked);
    let detection = Arc::get_mut(&mut services.detection).unwrap();
    detection.look_up = Arc::new(move |name| {
        let found = (name == "agent").then(|| "/usr/bin/agent".to_owned());
        asks.lock().unwrap().push(name);
        Box::pin(std::future::ready(Vec::from_iter(found)))
    });
    let adapter = GrokAdapter::new(services);
    let info = crate::finish(adapter.detect(None, DetectOptions::default()));
    assert_eq!((info.found, info.path.as_deref()), (false, None));
    assert_eq!(*asked.lock().unwrap(), ["grok"]);
}

/// `cursor-grok-binary-collision.test.ts` and `detector.ts`: another program with the name `grok` is not Grok Build,
/// and Grok's own folder is looked in when `PATH` has none.
#[test]
fn finds_the_cli() {
    for (platform, path, given, version) in [
        (LINUX, "/opt/grok", Some("/opt/grok"), "grok 1.0.45 (abc)\n"),
        (LINUX, "/home/dev/.grok/bin/grok", None, "grok 1.0.45\n"),
        (
            WINDOWS,
            r"C:\Users\dev\.grok\bin\grok.exe",
            None,
            "grok 1.0.45\n",
        ),
        (
            LINUX,
            "/opt/grok",
            Some("/opt/grok"),
            "2026.08.01-5f3e2d1\n",
        ),
    ] {
        let disk = FakeDisk::default();
        disk.put(path, "#!");
        let computer = Computer::with_programs(platform, disk, move |_| printed(version));
        let adapter = GrokAdapter::new(computer.services());
        let info = crate::finish(adapter.detect(given, DetectOptions::default()));
        let expected = version.starts_with("grok").then_some("1.0.45");
        assert_eq!(info.version.as_deref(), expected, "{path} says {version}");
        if expected.is_some() {
            assert_eq!((info.found, info.path.as_deref()), (true, Some(path)));
        }
    }
}

/// The accounts of the app ask Grok through the same conversation. A Grok that refuses to greet is not asked about
/// the plan, and what it writes beside its answers is passed over.
#[test]
fn asks_nothing_about_the_plan_of_a_grok_that_refuses_to_greet() {
    let error = json!({ "code": -32000, "message": "no" });
    let refused = json!({ "jsonrpc": "2.0", "id": 1, "error": error });
    // Grok counts its own questions, so one can have the number of ours. It is no answer to it.
    let question = json!({ "jsonrpc": "2.0", "id": 1, "method": "session/request_permission" });
    let computer = computer();
    let started = play(&computer.off_main, move |_| {
        vec![question.clone(), refused.clone()]
    });
    let support = accounts_on(&computer, "/tmp").support();
    let read = support.read_idle_usage.unwrap();
    let (answer, waited) = finish_paused(async {
        let started = Instant::now();
        let answer = read("/usr/bin/grok", Some("/accounts/2")).await;
        (answer, started.elapsed())
    });
    assert!(answer.unwrap().is_none());
    assert!(waited < Duration::from_secs(20), "{waited:?}");
    let runs = std::mem::take(&mut *started.lock().unwrap());
    let [run] = runs.try_into().ok().unwrap();
    assert_eq!(sent_ids(&run), [1]);
}
