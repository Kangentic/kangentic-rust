//! How the app finds out which conversation a terminal is in, for each agent that can tell. The files are written as each
//! agent writes them. A search with the wrong folder, time or list of taken ids gives a card another card's conversation.

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use kangentic_activity_tracking::ActivitySource;
use kangentic_agent_antigravity::antigravity::capabilities::HelpFeatures;
use kangentic_agent_bridge::{BridgedAgents, KnownAdapters, SessionSide, agents_of_host};
use kangentic_agent_claude::claude::background::background_task_output::claude_tasks_cwd_slug;
use kangentic_agent_common::clock::{Clock as _, SystemClock};
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecFailure, ExecOutput};
use kangentic_agent_gemini::Machine as HostMachine;
use kangentic_ipc_task_lifecycle::app::ServiceAgent as _;
use kangentic_pty_lifecycle::agent_parser::AgentParser as _;
use kangentic_pty_lifecycle::readers::session_history_reader::{HistoryLookup, HistoryRead};
use kangentic_pty_sessions::agent::{
    BackgroundMove, Conversation, HookLoadQuery, LoginQuery, SessionAgent as _, StoreQuery,
};
use kangentic_shared_types::{
    Number, SessionIdHookLoadEvidence, SessionIdHookLoadPhase, SessionIdLoginEvidence,
    SessionIdStoreEvidence,
};
use serde_json::json;
use tokio::task::LocalSet;

use crate::computer::Computer;
use crate::folder_scan::{Sessions, start};

const ID: &str = "00000000-0000-4000-8000-000000000001";
const HOUR_MS: f64 = 3_600_000.0;

pub struct Bench {
    pub computer: Computer,
    known: KnownAdapters,
    agents: BridgedAgents,
    project: String,
}

impl Bench {
    fn on(computer: Computer) -> Self {
        let made = &computer.made;
        let known = KnownAdapters {
            claude: Arc::clone(made.claude.adapter()),
            claude_machine: made.claude_machine.clone(),
            codex: Arc::clone(made.codex.adapter()),
            codex_machine: made.codex_machine.clone(),
            gemini: Arc::clone(made.gemini.adapter()),
            opencode: Arc::clone(made.opencode.adapter()),
            qwen: Arc::clone(made.qwen.adapter()),
            kimi: Arc::clone(made.kimi.adapter()),
            droid: Arc::clone(made.droid.adapter()),
            grok: Arc::clone(made.grok.adapter()),
            antigravity: Arc::clone(made.antigravity.adapter()),
            kilo: Arc::clone(made.kilo.adapter()),
        };
        let agents = BridgedAgents::new(&computer.agents, |name| known.runtime_of(name));
        let project = computer.beside_home("project").display().to_string();
        Self {
            computer,
            known,
            agents,
            project,
        }
    }

    pub fn new() -> Self {
        Self::on(Computer::new())
    }

    pub fn session(&self, name: &str) -> Rc<SessionSide> {
        Rc::clone(self.agents.find(name).unwrap().session_side())
    }

    /// What this agent leaves on the disk when it begins the conversation [`ID`] in the project.
    fn converses(&self, name: &str) {
        let home = self.computer.home();
        // A little ahead, as a start is always before its conversation.
        let began_ms = SystemClock.now_ms() + 2_000;
        match name {
            "codex" => {
                let began = jiff::Timestamp::from_millisecond(began_ms).unwrap();
                let payload = json!({
                    "id": ID, "cwd": self.project, "timestamp": began.to_string(), "source": "cli",
                });
                let line = json!({
                    "timestamp": began.to_string(), "type": "session_meta", "payload": payload,
                });
                write(&self.rollout(began), &format!("{line}\n"));
            }
            "antigravity" => {
                let folder = home.join(".gemini").join("antigravity-cli");
                write(&folder.join("conversations").join(format!("{ID}.db")), "");
                let project = self.project.as_str();
                let last = json!({ project: ID }).to_string();
                write(&folder.join("cache").join("last_conversations.json"), &last);
            }
            "opencode" | "kilo" => {
                let folder = home.join(".local").join("share").join(name);
                std::fs::create_dir_all(&folder).unwrap();
                let database = rusqlite::Connection::open(folder.join(format!("{name}.db")));
                let database = database.unwrap();
                let table = "CREATE TABLE session (id TEXT, directory TEXT, time_created INTEGER)";
                database.execute(table, ()).unwrap();
                let row = "INSERT INTO session (id, directory, time_created) VALUES (?1, ?2, ?3)";
                database
                    .execute(row, (ID, self.project.as_str(), began_ms))
                    .unwrap();
            }
            "kimi" => {
                let session = home.join("a-session");
                write(&session.join("agents").join("main").join("wire.jsonl"), "");
                let line = json!({
                    "sessionId": ID, "sessionDir": session.display().to_string(),
                    "workDir": self.project,
                });
                let index = home.join(".kimi-code").join("session_index.jsonl");
                write(&index, &format!("{line}\n"));
            }
            _ => unreachable!("{name} has no conversation here"),
        }
    }

    fn rollout(&self, began: jiff::Timestamp) -> std::path::PathBuf {
        let day = began.strftime("%Y/%m/%d").to_string();
        let sessions = self.computer.home().join(".codex").join("sessions");
        let folder = day
            .split('/')
            .fold(sessions, |folder, part| folder.join(part));
        folder.join(format!("rollout-a-{ID}.jsonl"))
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[expect(clippy::cast_precision_loss, reason = "a time fits a double")]
fn now() -> f64 {
    SystemClock.now_ms() as f64
}

/// A part that an agent lacks would be waited for, and a status that means nothing would show as numbers.
#[test]
fn each_agent_has_the_parts_of_the_original() {
    let recorded = include_str!("../../core/fixtures/runtime-parts.json");
    let recorded: serde_json::Value = serde_json::from_str(recorded).unwrap();
    let cases = recorded["cases"].as_array().unwrap();
    let bench = Bench::new();
    assert_eq!(cases.len(), bench.computer.agents.adapters().count());
    for case in cases {
        let [name, status] = [0_usize, 1].map(|index| case["input"][index].as_str().unwrap());
        let session = bench.session(name);
        let status_file = session.status_file();
        let reads_status = status_file.as_ref().is_some_and(|status_file| {
            let usage = status_file.parse_status(status);
            usage.is_ok_and(|usage| usage.is_some())
        });
        let session_id = session.session_id();
        let parts = json!({
            "statusFile": status_file.is_some(),
            "readsStatus": reads_status,
            "fromHook": session_id.is_some_and(|id| id.reads_hook()),
            "fromOutput": session_id.is_some_and(|id| id.reads_output()),
            "fromFilesystem": session_id.is_some_and(|id| id.scans_folder()),
            "sessionHistory": session.session_history().is_some(),
        });
        assert_eq!(parts, case["output"], "{name}");
    }
}

/// Without hooks the silence of the terminal ends a turn. An agent that is left out of this works for ever, and one whose
/// prompt sign is on the screen all the time would wait for the user in the middle of its work.
#[test]
fn each_agent_is_watched_by_what_it_has() {
    let bench = Bench::new();
    let of_host = agents_of_host(HostMachine::system(
        bench.computer.home().display().to_string(),
    ));
    let mut names: Vec<_> = bench
        .computer
        .agents
        .adapters()
        .map(|agent| agent.name())
        .collect();
    names.sort_unstable();
    let source = |name: &str| {
        let told = bench.session(name).session_parser().unwrap();
        told.activity_source().unwrap()
    };
    let with = |asked: &dyn Fn(&str) -> bool| {
        let names = names.iter().copied();
        names.filter(|name| asked(name)).collect::<Vec<_>>()
    };
    assert_eq!(
        with(&|name| source(name) == ActivitySource::Hooks),
        ["claude"]
    );
    assert_eq!(
        with(&|name| source(name) == ActivitySource::Pty),
        ["aider", "ollama", "warp"]
    );
    // What these paint beside their hooks does not say that a hook ran.
    assert_eq!(
        with(&|name| !bench.session(name).stream_suppresses_output_guess()),
        ["codex", "goose", "grok"]
    );
    // These have a sign that stays while they work, so none of the signs of the others counts.
    for name in [
        "codex", "copilot", "cursor", "goose", "grok", "kilo", "opencode", "warp",
    ] {
        let output = of_host(name).unwrap().output_activity().unwrap();
        for sign in ["> ", ">>> ", "\u{276f} ", "\u{203a} ", "Type your message"] {
            assert!(!output.detects_idle(sign), "{name} waits at {sign}");
        }
    }
    let box_end = "\u{2570}\u{2500}\u{2500}\u{256f}";
    for (name, sign) in [
        ("aider", "> "),
        ("ollama", ">>> "),
        ("kimi", "> "),
        ("kimi", "\u{276f} "),
        ("gemini", box_end),
        ("gemini", "I'm ready."),
        ("qwen", box_end),
        ("qwen", "I'm ready."),
        ("antigravity", "? for shortcuts"),
        ("droid", "> \u{1b}[0m\u{1b}[7m \u{1b}[27m"),
    ] {
        let output = of_host(name).unwrap().output_activity().unwrap();
        assert!(output.detects_idle(sign), "{name} waits at {sign}");
        assert!(!output.detects_idle("Thinking"), "{name} works");
    }
}

/// Kimi's own log tells of its commands, and the port needs no other program to read it.
#[test]
fn an_agent_tells_of_its_commands_in_the_background_or_not() {
    let bench = Bench::new();
    let names = bench.computer.agents.adapters().map(|agent| agent.name());
    let mut told: Vec<_> = names
        .filter(|name| bench.session(name).reports_background_commands())
        .collect();
    told.sort_unstable();
    assert_eq!(
        told,
        [
            "claude", "codex", "copilot", "gemini", "grok", "kimi", "qwen"
        ]
    );
}

#[test]
fn only_an_agent_of_the_app_has_a_runtime() {
    let bench = Bench::new();
    for agent in bench.computer.agents.adapters() {
        assert!(bench.known.runtime_of(agent.name()).is_some());
    }
    assert!(bench.known.runtime_of("nobody").is_none());
}

/// An agent that takes a task over is told to ask a tool for the earlier work. One without tools gets the text instead.
#[test]
fn an_agent_has_the_tools_on_its_first_turn_or_not() {
    let bench = Bench::new();
    let names = bench.computer.agents.adapters().map(|agent| agent.name());
    let without = names.filter(|name| !bench.agents.find(name).unwrap().has_tools_on_first_turn());
    let mut without: Vec<_> = without.collect();
    without.sort_unstable();
    assert_eq!(without, ["aider", "antigravity", "ollama"]);
}

/// The app starts an agent anew when its store has no conversation. One of another card is no proof of its own.
#[tokio::test]
async fn a_store_shows_only_a_conversation_of_this_start() {
    use SessionIdStoreEvidence::{Absent, Present};
    for name in ["codex", "antigravity", "opencode", "kilo", "kimi"] {
        let bench = Bench::new();
        let look = bench.session(name).session_id_store().unwrap();
        let of = |cwd: &str, spawned_at: f64, claimed: &[&str]| {
            look(StoreQuery {
                cwd: cwd.to_owned(),
                cli_target: None,
                spawned_at: Some(spawned_at),
                claimed_session_ids: claimed.iter().map(|id| (*id).to_owned()).collect(),
            })
        };
        let started = now();
        bench.converses(name);
        assert_eq!(of(&bench.project, started, &[]).await, Present, "{name}");
        assert_eq!(of(&bench.project, started, &[ID]).await, Absent, "{name}");
        let later = started + HOUR_MS;
        assert_eq!(of(&bench.project, later, &[]).await, Absent, "{name}");
        let other = bench.computer.beside_home("other").display().to_string();
        assert_ne!(of(&other, started, &[]).await, Present, "{name}");
    }
}

/// Without a login no agent makes a conversation, and the card says so.
#[tokio::test]
async fn a_login_is_looked_for_where_the_session_ran() {
    use SessionIdLoginEvidence::{SignedIn, SignedOut, Unknown};
    // Only Antigravity is signed in.
    let bench = Bench::on(Computer::with_programs(|line| {
        if line.contains("login --status") {
            return Ok(ExecOutput {
                stdout: "signed in".to_owned(),
                stderr: String::new(),
            });
        }
        Err(ExecError::Failed(Box::new(ExecFailure {
            message: "exit 1".to_owned(),
            code: None,
            exit_code: Some(1),
            killed: false,
            signal: None,
            stdout: String::new(),
            stderr: String::new(),
            cmd: None,
        })))
    }));
    let query = |cli_path: &str, account_home: Option<String>| LoginQuery {
        cli_path: Some(cli_path.to_owned()),
        cli_target: None,
        account_home,
    };
    let account = bench.computer.beside_home("account");
    write(
        &account.join("auth.json"),
        r#"{"OPENAI_API_KEY":"made up"}"#,
    );
    let codex = bench.session("codex").session_id_login().unwrap();
    let account = Some(account.display().to_string());
    assert_eq!(codex(query("/codex", account)).await, SignedIn);
    assert_eq!(codex(query("/codex", None)).await, SignedOut);

    let features = HelpFeatures {
        login_command: true,
        ..HelpFeatures::default()
    };
    let adapter = bench.computer.made.antigravity.adapter();
    adapter.capabilities().note_help_features("/agy", features);
    let antigravity = bench.session("antigravity").session_id_login().unwrap();
    assert_eq!(antigravity(query("/agy", None)).await, SignedIn);
    // One whose help nobody read is not asked.
    assert_eq!(antigravity(query("/other", None)).await, Unknown);

    let kimi = bench.session("kimi").session_id_login().unwrap();
    assert_eq!(kimi(query("/kimi", None)).await, Unknown);
    let home = bench.computer.home().join(".kimi-code");
    std::fs::create_dir_all(&home).unwrap();
    assert_eq!(kimi(query("/kimi", None)).await, SignedOut);
    write(&home.join("credentials").join("a-login.json"), "{}");
    assert_eq!(kimi(query("/kimi", None)).await, SignedIn);
}

#[tokio::test]
async fn the_hooks_of_a_session_show_whether_they_ran() {
    use SessionIdHookLoadEvidence::{Events, None as NoHooks, Unknown};
    use SessionIdHookLoadPhase::{Outcome, Window};
    for name in ["codex", "antigravity", "opencode", "kilo"] {
        let bench = Bench::new();
        let look = bench.session(name).session_id_hook_load().unwrap();
        let folder = Path::new(&bench.project).join("a-session");
        let events = folder.join("events.jsonl");
        let told = |events: Option<&Path>, spawned_at: f64, phase: SessionIdHookLoadPhase| {
            look(HookLoadQuery {
                cwd: bench.project.clone(),
                events_output_path: events.map(|path| path.display().to_string()),
                cli_target: None,
                spawned_at: Some(spawned_at),
                phase,
            })
        };
        let started = now();
        write(&events, "{}\n");
        let marker = json!({ "setupAt": started, "firstEventAt": started }).to_string();
        write(&folder.join("opencode-plugin.json"), &marker);
        assert_eq!(told(Some(&events), started, Window).await, Events, "{name}");
        assert_eq!(told(None, started, Window).await, Unknown, "{name}");
        if matches!(name, "opencode" | "kilo") {
            // An earlier run left the file.
            let later = started + HOUR_MS;
            assert_eq!(told(Some(&events), later, Window).await, NoHooks, "{name}");
        } else {
            write(&events, "");
            assert_eq!(
                told(Some(&events), started, Window).await,
                NoHooks,
                "{name}"
            );
            // When the session is over, its hooks may be gone already.
            assert_eq!(
                told(Some(&events), started, Outcome).await,
                Unknown,
                "{name}"
            );
        }
    }
}

// runs-here: the searches read a temporary folder, and starting a program fails the test.
#[tokio::test]
async fn a_new_conversation_is_found_in_the_files_of_its_agent() {
    for name in ["codex", "opencode", "kilo", "kimi"] {
        let bench = Bench::new();
        bench.converses(name);
        let (sessions, session) = (Rc::<Sessions>::default(), bench.session(name));
        LocalSet::new()
            .run_until(async {
                let _manager = start(&sessions, &*session, &bench.project);
                let told = async {
                    while sessions.0.borrow().is_empty() {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                };
                let in_time = tokio::time::timeout(Duration::from_secs(20), told).await;
                assert!(in_time.is_ok(), "the search of {name} did not end");
            })
            .await;
        assert_eq!(*sessions.0.borrow(), [format!("one is {ID}")], "{name}");
    }
}

#[tokio::test]
async fn the_file_of_a_running_conversation_is_found_by_its_id() {
    let bench = Bench::new();
    bench.converses("kimi");
    let project = Path::new(&bench.project);
    let aider = project.join(format!(".aider.chat.history.{ID}.md"));
    write(&aider, "x");
    write(&project.join(".aider.chat.history.md"), "x");
    let kimi = bench.computer.home().join("a-session");
    let kimi = kimi.join("agents").join("main").join("wire.jsonl");
    for (name, file) in [("aider", aider), ("kimi", kimi)] {
        let history = bench.session(name).session_history().unwrap();
        let found = history.locate(HistoryLookup {
            agent_session_id: ID.to_owned(),
            cwd: bench.project.clone(),
            cli_target: None,
        });
        let found = found.await.unwrap().unwrap();
        assert_eq!(Path::new(&found), file, "{name}");
    }

    // The words are those of the recording of Kimi's own crate.
    let history = bench.session("kimi").session_history().unwrap();
    let mut parse = history.parser(false);
    let line = "{\"type\":\"turn.ended\",\"time\":1792000001000}\n";
    let events = parse(line, HistoryRead::Full).unwrap().events;
    assert_eq!(
        json!(events),
        json!([{ "ts": 1_792_000_001_000_i64, "type": "idle" }])
    );
}

/// The status of Antigravity says what changed. The words are those of the recording of its own crate.
#[test]
fn a_change_of_the_status_becomes_an_event() {
    let bench = Bench::new();
    let status = r#"{"agent_state":"working","tool_confirmation_pending":true}"#;
    let events_of = |name: &str| {
        let file = bench.session(name).status_file().unwrap();
        file.parse_status_events(status, None, 9.0).unwrap()
    };
    let waits =
        json!([{ "ts": 9, "type": "idle", "detail": "permission", "waitKind": "approval" }]);
    assert_eq!(json!(events_of("antigravity")), waits);
    assert!(events_of("codex").is_none());
    let told = bench.session("codex").session_parser().unwrap();
    assert!(!told.confirms_background_moves());
}

/// Only Claude moves a conversation to the background and writes down what a shell or the user did there. For any other
/// agent a guess would end a shell that still runs.
#[tokio::test]
async fn only_claude_tells_of_moves_shells_and_refusals() {
    let bench = Bench::new();
    let folder = claude_tasks_cwd_slug(&bench.project);
    let temp = bench.computer.beside_home("temp").join("claude");
    let tasks = temp.join(folder).join("a-conversation").join("tasks");
    let output = tasks.join("shell-1.output");
    write(&output, "ready");
    let told = "<task-notification><task-id>shell-1</task-id><status>completed</status></task-notification>";
    let refusal = json!({ "type": "tool_result", "tool_use_id": "tool-1", "is_error": true });
    let lines = [
        json!({ "type": "user", "message": { "content": told } }),
        json!({
            "type": "user", "timestamp": "1970-01-01T00:00:05.000Z",
            "message": { "content": [refusal] },
        }),
    ];
    let transcript = bench.computer.beside_home("account").join("projects");
    let transcript = transcript.join("a-folder").join(format!("{ID}.jsonl"));
    write(&transcript, &lines.map(|line| format!("{line}\n")).concat());
    let transcript = transcript.display().to_string();
    // Claude finds all of it, so the others are asked where there is something to find.
    for agent in bench.computer.agents.adapters() {
        let name = agent.name();
        let is_claude = name == "claude";
        let session = bench.session(name);
        let moved = session.confirm_background_move(BackgroundMove {
            cwd: bench.project.clone(),
            from_agent_session_id: "old".to_owned(),
            to_agent_session_id: ID.to_owned(),
            cli_target: None,
            transcript_path: Some(transcript.clone()),
        });
        assert_eq!(moved.is_some(), is_claude, "{name}");
        let shell = session.background_shell_output_file(&bench.project, "shell-1", None, None);
        assert_eq!(shell, is_claude.then(|| output.clone()), "{name}");
        let conversation = Conversation {
            cwd: &bench.project,
            agent_session_id: ID,
            cli_target: None,
            transcript_path: Some(&transcript),
        };
        let ended = session.terminated_shells(conversation, &["shell-1".to_owned()]);
        let found = |one: &str| Vec::from_iter(is_claude.then(|| one.to_owned()));
        assert_eq!(ended, found("shell-1"), "{name}");
        assert_eq!(session.reports_shell_ends(), is_claude, "{name}");
        let since = Number::new(0.0);
        let refused = session.rejected_prompt_tools(conversation, &["tool-1"], since);
        assert_eq!(refused, found("tool-1"), "{name}");
    }
}

/// What Aider writes of itself is where its model comes from. The answer is the recorded one of its parser.
#[test]
fn reads_the_model_from_the_history_of_aider() {
    let bench = Bench::new();
    let history = bench.session("aider").session_history().unwrap();
    let mut parse = history.parser(false);
    let content = "> Main model: anthropic/claude-opus-4-1 with diff edit format";
    let reading = parse(content, HistoryRead::Full).unwrap();
    assert_eq!(
        json!(reading.usage)["model"]["id"],
        json!("anthropic/claude-opus-4-1")
    );
}
