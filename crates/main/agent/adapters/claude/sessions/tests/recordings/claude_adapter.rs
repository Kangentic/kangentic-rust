//! What the adapter reads of a session, and its runs without a terminal. The runs are the cases of
//! `claude-answer-retrieval.test.ts`, `answer-run-delivery.test.ts` and `claude-subscription-fallback.test.ts`. The reads
//! are those of `claude-adapter-resumed-reads.test.ts` and `claude-adapter-capabilities.test.ts`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use indexmap::IndexSet;
use kangentic_agent_claude::claude::background::background_sessions::StopBackgroundSession;
use kangentic_agent_claude::claude::transcript::transcript_locator::ClaudeTranscriptQuery;
use kangentic_agent_claude_sessions::claude::answers::*;
use kangentic_agent_claude_sessions::claude::permission_rejection_transcript::report_rejected_prompt_tools;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectOptions;
use kangentic_agent_common::agent::cli::cli_target::{CliTarget, RunVariables};
use kangentic_agent_common::agent::prompt::answer_session::AnswerSession;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::conversation::{CallWindow, RunTranscriptInput};
use kangentic_shared_types::TranscriptEntry;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::bench::{printed, variables};
use crate::claude_bench::ClaudeBench;
use crate::claude_launch::target_of;
use crate::load;

const CLI: &str = "/usr/bin/claude";

/// The folder of Anthropic's own installer, which a window that was not started from a shell has on no path. It comes
/// from `detector.ts`.
#[tokio::test]
async fn finds_claude_where_its_installer_puts_it() {
    let bench = ClaudeBench::linux();
    let installed = "/home/dev/.claude/local/claude";
    for path in [installed, "/usr/local/bin/claude"] {
        bench.bench.disk.put(path, "");
    }
    let version = printed("2.1.90 (Claude Code)\n");
    bench
        .bench
        .programs
        .answers
        .lock()
        .unwrap()
        .push_back(version);
    let found = bench.adapter().detect(None, DetectOptions::default()).await;
    assert_eq!(found.path.as_deref(), Some(installed));
    assert_eq!(found.version.as_deref(), Some("2.1.90"));
}

// ---- the recordings of the runs

fn retrieval() -> Retrieval {
    Retrieval {
        url: "http://127.0.0.1:4100/mcp/p/answer-1".to_owned(),
        token: "token-7d20".to_owned(),
    }
}

/// `Answer` of `fixtures/record/claude-launch.ts`.
#[derive(Deserialize)]
struct Asked {
    #[serde(default)]
    retrieval: Value,
    streaming: bool,
    model: Option<String>,
    effort: Option<String>,
    #[serde(default)]
    place: Value,
}

#[test]
fn asks_with_the_arguments_of_the_original() {
    for (fixture, platform, directory) in [
        ("claude-answer-args-linux", Platform::Linux, "/runs/1"),
        (
            "claude-answer-args-windows",
            Platform::Windows,
            r"C:\Users\dev\site\runs\1",
        ),
    ] {
        for case in load(fixture) {
            let bench = ClaudeBench::of(&case, platform, Environment::default());
            let asked: Asked = case.argument(0);
            let shape = RunShape {
                model: asked.model,
                effort: asked.effort,
                retrieval: (!asked.retrieval.is_null()).then(retrieval),
                streaming: asked.streaming,
            };
            let target = target_of(&asked.place);
            let place = target.as_ref().map(CliTarget::place);
            let (args, _) = answer_args(&bench.computer.machine, directory, &shape, place).unwrap();
            let env = run_environment(shape.effort.as_deref(), &<_>::default(), target.is_some());
            case.assert_returns(&json!({ "args": args, "env": env }));
            case.assert_files(&bench.bench.disk.files());
        }
    }
}

#[test]
fn writes_the_files_of_a_run() {
    for case in load("claude-answer-files") {
        let bench = ClaudeBench::of(&case, Platform::Linux, Environment::default());
        let (machine, directory) = (&bench.computer.machine, case.argument::<String>(0));
        let (config, _) = write_scoped_mcp_config(machine, &retrieval(), &directory, None).unwrap();
        let settings = write_answer_settings(machine, &directory).unwrap();
        case.assert_returns(&[config, settings]);
        case.assert_files(&bench.bench.disk.files());
    }
}

#[test]
fn reads_what_a_run_prints() {
    for case in load("claude-result-lines") {
        case.assert_returns(&is_result_line(&case.argument::<String>(0)));
    }
    for case in load("claude-answer-streams") {
        let events = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&events);
        let mut forward =
            make_stream_forwarder(move |event| heard.lock().unwrap().push(json!(event)));
        for chunk in case.argument::<Vec<String>>(0) {
            forward(&chunk);
        }
        case.assert_returns(&*events.lock().unwrap());
    }
}

// ---- the runs

const RESULT: &str =
    include_str!("../../../../../../../../tests/fixtures/claude-print-result-condition-check.json");
const ANSWER: &str = "C1: yes - The agent reply's final line is \"Findings: applied\", which matches the condition exactly.";
/// What a Claude printed whose key was refused.
const REFUSED_STREAM: &str =
    include_str!("../../../../../../../../tests/fixtures/claude-refused-api-key-stream.jsonl");
const REFUSAL: &str = "Invalid API key · Fix external API key";

fn usage() -> Value {
    json!({
        "model": "claude-haiku-5-5",
        "inputTokens": 2,
        "cacheCreationInputTokens": 2402,
        "cacheReadInputTokens": 535,
        "outputTokens": 35,
        "costUsd": 0.000_503_45,
    })
}

fn refused_result() -> String {
    REFUSED_STREAM.lines().last().unwrap().to_owned()
}

/// A line of a stream that says this.
fn says(text: &str) -> String {
    let delta = json!({ "type": "text_delta", "text": text });
    let event = json!({ "type": "content_block_delta", "index": 0, "delta": delta });
    json!({ "type": "stream_event", "event": event }).to_string() + "\n"
}

/// The end of a stream.
fn ends_with(text: &str) -> String {
    json!({ "type": "result", "subtype": "success", "is_error": false, "result": text }).to_string()
        + "\n"
}

fn prints(bench: &ClaudeBench, texts: &[&str]) {
    let prints = texts.iter().map(|&text| (text.to_owned(), 0));
    bench.bench.replays.prints.lock().unwrap().extend(prints);
}

/// The arguments and the variables of each run.
fn runs(bench: &ClaudeBench) -> Vec<(Vec<String>, Environment)> {
    let started = bench.bench.replays.started.lock().unwrap();
    let run = |started: &Arc<crate::bench::Started>| {
        let env = started.options.env.clone();
        (started.args.clone(), env)
    };
    started.iter().map(run).collect()
}

fn after<'a>(args: &'a [String], name: &str) -> &'a str {
    let at = args.iter().position(|argument| argument == name).unwrap();
    &args[at + 1]
}

/// Collects what a run tells.
#[derive(Clone, Default)]
struct Heard(Arc<Mutex<Vec<Value>>>);

impl Heard {
    fn events(&self) -> OnAnswerEvent {
        let heard = Arc::clone(&self.0);
        Arc::new(move |event| heard.lock().unwrap().push(json!(event)))
    }

    fn usage(&self) -> OnUsage {
        let heard = Arc::clone(&self.0);
        Arc::new(move |usage| heard.lock().unwrap().push(json!(usage)))
    }

    fn all(&self) -> Vec<Value> {
        self.0.lock().unwrap().clone()
    }
}

fn with_model(effort: Option<&str>) -> ClaudeRunOptions {
    ClaudeRunOptions {
        model: Some("sonnet".to_owned()),
        effort: effort.map(str::to_owned),
        ..ClaudeRunOptions::default()
    }
}

#[tokio::test]
async fn answers_in_one_piece() {
    let bench = ClaudeBench::linux();
    prints(&bench, &[RESULT; 3]);
    let adapter = bench.adapter();
    let heard = Heard::default();
    let options = ClaudeRunOptions {
        on_usage: Some(heard.usage()),
        ..with_model(Some("low"))
    };
    let answer = adapter
        .answers()
        .answer_from_context("THE PROMPT", CLI, "/scratch", options);
    assert_eq!(answer.await.unwrap(), ANSWER);
    assert_eq!(heard.all(), [usage()]);
    for effort in [None, Some("high")] {
        let options = with_model(effort);
        let answer = adapter
            .answers()
            .answer_from_context("THE PROMPT", CLI, "/scratch", options);
        assert_eq!(answer.await.unwrap(), ANSWER);
    }
    let started = bench.bench.replays.started.lock().unwrap()[0].clone();
    assert_eq!(
        (started.command.as_str(), started.stdin().as_str()),
        (CLI, "THE PROMPT")
    );
    assert_eq!(started.options.cwd.as_deref(), Some("/scratch"));
    let runs = runs(&bench);
    let thinks: Vec<_> = runs
        .iter()
        .map(|(_, env)| env.get("MAX_THINKING_TOKENS").cloned())
        .collect();
    assert_eq!(thinks, [Some("0".to_owned()), Some("0".to_owned()), None]);
    assert_eq!(after(&runs[0].0, "--output-format"), "json");
    assert!(runs[0].0.contains(&"--no-session-persistence".to_owned()));
    // The folder of a run goes with it.
    assert!(bench.bench.disk.files().is_empty());
    assert!(after(&runs[0].0, "--settings").starts_with("/tmp/kangentic-answer-"));
}

#[tokio::test]
async fn answers_as_it_goes() {
    let bench = ClaudeBench::linux();
    let turn = json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": ANSWER }] } });
    let stream = format!("{}{turn}\n{}\n", says("C1: yes"), RESULT.trim());
    prints(&bench, &[&stream]);
    let (events, usages) = (Heard::default(), Heard::default());
    let options = ClaudeRunOptions {
        on_event: Some(events.events()),
        on_usage: Some(usages.usage()),
        retrieval: Some(retrieval()),
        run_directory: Some("/runs/1".to_owned()),
        ..with_model(None)
    };
    bench.bench.disk.put_folder("/runs/1");
    let adapter = bench.adapter();
    let answer = adapter
        .answers()
        .answer_from_context("THE PROMPT", CLI, "/scratch", options);
    assert_eq!(answer.await.unwrap(), ANSWER);
    assert_eq!(
        events.all()[0],
        json!({ "kind": "text", "text": "C1: yes" })
    );
    assert_eq!(usages.all(), [usage()]);
    // A folder that was given stays, without the server's token.
    assert_eq!(file_names(&bench), ["/runs/1/settings.json"]);
}

fn file_names(bench: &ClaudeBench) -> Vec<String> {
    bench.bench.disk.files().into_keys().collect()
}

fn searching_in(directory: &str) -> ClaudeRunOptions {
    ClaudeRunOptions {
        retrieval: Some(retrieval()),
        run_directory: Some(directory.to_owned()),
        ..with_model(None)
    }
}

/// Claude reads the file with the server's token while it runs, also when nobody waits for it.
#[tokio::test(start_paused = true)]
async fn keeps_the_token_in_a_given_folder_for_as_long_as_claude_runs() {
    for (code, is_waited_for) in [(0, true), (1, true), (0, false)] {
        let bench = ClaudeBench::linux();
        bench.bench.disk.put_folder("/runs/1");
        bench.plays_pipes();
        bench.played.over_pipes(|_| {});
        let answers = bench.adapter().answers().clone();
        let answer = tokio::spawn(async move {
            let options = searching_in("/runs/1");
            answers
                .answer_from_context("?", CLI, "/scratch", options)
                .await
        });
        soon().await;
        let talk = bench.played.talk();
        assert_eq!(after(&talk.args, "--mcp-config"), "/runs/1/mcp.json");
        assert!(bench.bench.disk.files()["/runs/1/mcp.json"].contains("token-7d20"));
        if !is_waited_for {
            answer.abort();
            soon().await;
        }
        assert_eq!(
            file_names(&bench),
            ["/runs/1/mcp.json", "/runs/1/settings.json"]
        );
        talk.prints(if code == 0 { RESULT } else { "" });
        talk.exits(code);
        soon().await;
        assert_eq!(file_names(&bench), ["/runs/1/settings.json"]);
        if is_waited_for {
            assert_eq!(answer.await.unwrap().is_ok(), code == 0);
        }
    }
}

#[tokio::test]
async fn leaves_no_token_when_a_run_cannot_be_prepared() {
    let bench = ClaudeBench::linux();
    let disk = &bench.bench.disk;
    // What a write that fails halfway leaves.
    disk.put("/runs/1/mcp.json", "token-7d20");
    disk.fail("write", "/runs/1/mcp.json", std::io::ErrorKind::StorageFull);
    let adapter = bench.adapter();
    let answer =
        adapter
            .answers()
            .answer_from_context("?", CLI, "/scratch", searching_in("/runs/1"));
    assert!(answer.await.is_err());
    assert_eq!(file_names(&bench), ["/runs/1/settings.json"]);
}

#[tokio::test]
async fn names_a_task() {
    let bench = ClaudeBench::linux();
    prints(&bench, &[&ends_with("\"Audit Unused Feature Flags\"\n")]);
    let adapter = bench.adapter();
    let title =
        adapter
            .answers()
            .summarize("find flags nobody reads", CLI, "/scratch", with_model(None));
    assert_eq!(title.await.unwrap(), "Audit Unused Feature Flags");
    let asked = bench.bench.replays.started.lock().unwrap()[0].stdin();
    assert!(
        asked.contains("find flags nobody reads") && asked.len() > 100,
        "{asked}"
    );
}

/// The user's account counts more than what the app sets. In a distro it does not apply.
#[tokio::test(start_paused = true)]
async fn runs_as_the_account_of_the_user() {
    let account_env: RunVariables = [
        ("CLAUDE_CONFIG_DIR".to_owned(), Some("/account".to_owned())),
        ("MAX_THINKING_TOKENS".to_owned(), Some("7".to_owned())),
    ]
    .into_iter()
    .collect();
    let elsewhere = run_environment(None, &account_env, true);
    assert_eq!(json!(elsewhere), json!({ "MAX_THINKING_TOKENS": "0" }));
    let bench = ClaudeBench::linux();
    prints(&bench, &[&ends_with("Title"), RESULT]);
    let options = || ClaudeRunOptions {
        account_env: account_env.clone(),
        ..with_model(None)
    };
    let adapter = bench.adapter();
    let answers = adapter.answers();
    let title = answers.summarize("text", CLI, "/scratch", options());
    title.await.unwrap();
    let answer = answers.answer_from_context("?", CLI, "/scratch", options());
    answer.await.unwrap();
    let mut environments: Vec<_> = runs(&bench).into_iter().map(|(_, env)| env).collect();
    bench.bench.disk.put_folder("/runs/1");
    bench.plays_pipes();
    bench.played.over_pipes(|_| {});
    let input = AnswerSessionInput {
        account_env: account_env.clone(),
        ..chat()
    };
    let _session = answers.open_session(input).unwrap();
    environments.push(bench.played.talk().options.env.clone());
    assert_eq!(environments.len(), 3);
    for env in environments {
        assert_eq!(env["CLAUDE_CONFIG_DIR"], "/account");
        assert_eq!(env["MAX_THINKING_TOKENS"], "7");
    }
}

/// Claude goes on when nobody waits for its answer. It still needs its folder then.
#[tokio::test(start_paused = true)]
async fn keeps_the_folder_of_a_run_nobody_waits_for() {
    let bench = ClaudeBench::linux();
    bench.plays_pipes();
    bench.played.over_pipes(|_| {});
    let adapter = bench.adapter();
    let options = ClaudeRunOptions {
        retrieval: Some(retrieval()),
        ..with_model(None)
    };
    let answer = adapter
        .answers()
        .answer_from_context("?", CLI, "/scratch", options);
    let waited = tokio::time::timeout(Duration::from_secs(1), answer);
    assert!(waited.await.is_err());
    assert_eq!(bench.bench.disk.files().len(), 2);
    let talk = bench.played.talk();
    talk.prints(RESULT);
    talk.exits(0);
    soon().await;
    assert!(bench.bench.disk.files().is_empty());
}

/// An answer of a Claude in a distro that has no way to this computer's network. Its first run is refused.
#[tokio::test(start_paused = true)]
async fn answers_from_a_distro() {
    let environment = variables([("ANTHROPIC_API_KEY", "sk-ant-stale")]);
    let bench = ClaudeBench::new(Platform::Windows, environment);
    bench.bench.disk.put_folder(r"C:\Temp");
    bench.bench.programs.have_a_distro("");
    bench.plays_pipes();
    let refused = AtomicBool::new(false);
    bench.played.over_pipes(move |talk| {
        let is_first = !refused.swap(true, Ordering::Relaxed);
        talk.prints(if is_first {
            refused_result()
        } else {
            RESULT.to_owned()
        });
        talk.exits(0);
    });
    let options = ClaudeRunOptions {
        retrieval: Some(retrieval()),
        ..with_model(None)
    };
    let adapter = bench.adapter();
    let answer = adapter
        .answers()
        .answer_from_context("?", DISTRO_CLI, r"C:\answers", options);
    assert_eq!(answer.await.unwrap(), ANSWER);
    let relays = &bench.relays;
    assert_eq!(relays.started.lock().unwrap().len(), 1);
    assert_eq!(relays.stopped.load(Ordering::Relaxed), 1);
    assert!(bench.bench.disk.files().is_empty());
    let talks = bench.played.talks.lock().unwrap().clone();
    let [first, second] = talks.as_slice() else {
        unreachable!("{} runs", talks.len())
    };
    for talk in [first, second] {
        assert!(talk.command.ends_with("wsl.exe"), "{}", talk.command);
        assert!(
            talk.args.contains(&"/usr/bin/claude".to_owned()),
            "{:?}",
            talk.args
        );
    }
    let leaves_out = |args: &[String]| args.join(" ").contains("-u ANTHROPIC_API_KEY");
    assert!(
        !leaves_out(&first.args) && leaves_out(&second.args),
        "{:?}",
        second.args
    );
}

fn with_stale_key() -> ClaudeBench {
    let bench = ClaudeBench::new(
        Platform::Linux,
        variables([("ANTHROPIC_API_KEY", "sk-ant-stale")]),
    );
    bench.bench.disk.put_folder("/tmp");
    bench
}

#[tokio::test]
async fn runs_again_without_a_key_that_is_refused() {
    let bench = with_stale_key();
    prints(&bench, &[&refused_result(), &ends_with("Audit Flags")]);
    let adapter = bench.adapter();
    let title = adapter
        .answers()
        .summarize("flags", CLI, "/scratch", with_model(Some("low")));
    assert_eq!(title.await.unwrap(), "Audit Flags");
    let runs = runs(&bench);
    let [(first_args, first), (second_args, second)] = runs.as_slice() else {
        unreachable!("{} runs", runs.len())
    };
    assert_eq!(first_args, second_args);
    assert_eq!(first["ANTHROPIC_API_KEY"], "sk-ant-stale");
    assert!(!second.contains_key("ANTHROPIC_API_KEY"));
    assert_eq!(second["MAX_THINKING_TOKENS"], "0");

    // Without a key there is nothing to leave out.
    let bench = ClaudeBench::linux();
    prints(&bench, &[&refused_result()]);
    let adapter = bench.adapter();
    let title = adapter
        .answers()
        .summarize("flags", CLI, "/scratch", with_model(None));
    assert_eq!(title.await.unwrap_err().to_string(), REFUSAL);
}

#[tokio::test]
async fn streams_again_only_when_nothing_was_shown() {
    let bench = with_stale_key();
    let hello = says("Hello") + &ends_with("Hello");
    prints(&bench, &[REFUSED_STREAM, &hello]);
    let heard = Heard::default();
    let options = ClaudeRunOptions {
        on_event: Some(heard.events()),
        ..with_model(None)
    };
    let adapter = bench.adapter();
    let answer = adapter
        .answers()
        .answer_from_context("?", CLI, "/scratch", options.clone());
    assert_eq!(answer.await.unwrap(), "Hello");
    // The notice of the refusal is not output.
    let shown = json!({ "kind": "text", "text": "Hello" });
    assert_eq!(heard.all(), std::slice::from_ref(&shown));

    let bench = with_stale_key();
    prints(&bench, &[&(says("Hello") + &refused_result())]);
    let adapter = bench.adapter();
    let answer = adapter
        .answers()
        .answer_from_context("?", CLI, "/scratch", options);
    assert_eq!(answer.await.unwrap_err().to_string(), REFUSAL);
    assert_eq!(heard.all(), [shown.clone(), shown]);
    assert_eq!(runs(&bench).len(), 1);
}

// ---- a chat

fn chat() -> AnswerSessionInput {
    AnswerSessionInput {
        cli_path: CLI.to_owned(),
        cwd: "/answer-home".to_owned(),
        run_directory: "/runs/1".to_owned(),
        model: Some("sonnet".to_owned()),
        effort: Some("low".to_owned()),
        retrieval: Some(retrieval()),
        ..AnswerSessionInput::default()
    }
}

async fn soon() {
    tokio::time::sleep(Duration::from_millis(5)).await;
}

#[tokio::test(start_paused = true)]
async fn keeps_a_chat_open() {
    let bench = ClaudeBench::linux();
    bench.bench.disk.put_folder("/runs/1");
    bench.plays_pipes();
    bench.played.over_pipes(|talk| {
        talk.tells(kangentic_agent_common::process::ChildEvent::Spawned);
    });
    let session = bench.adapter().answers().open_session(chat()).unwrap();
    let talk = bench.played.talk();
    let args = &talk.args;
    assert_eq!(args[..2], ["--print", "--no-session-persistence"]);
    assert_eq!(after(args, "--tools"), "");
    assert_eq!(after(args, "--permission-prompts"), "none");
    assert_eq!(
        after(args, "--allowedTools"),
        "mcp__kangentic__kangentic_search"
    );
    assert_eq!(after(args, "--input-format"), "stream-json");
    assert_eq!(after(args, "--output-format"), "stream-json");
    assert_eq!(after(args, "--model"), "sonnet");
    for flag in ["--strict-mcp-config", "--include-partial-messages"] {
        assert!(args.contains(&flag.to_owned()), "{flag}");
    }
    assert_eq!(talk.options.cwd.as_deref(), Some("/answer-home"));
    let env = talk.options.env.clone();
    assert_eq!(env["MAX_THINKING_TOKENS"], "0");
    let files: Vec<_> = bench.bench.disk.files().into_keys().collect();
    assert_eq!(files, ["/runs/1/mcp.json", "/runs/1/settings.json"]);

    let asked = tokio::spawn(session.ask("the question", None));
    soon().await;
    let turn: Value = serde_json::from_str(talk.stdin().trim()).unwrap();
    let content = json!([{ "type": "text", "text": "the question" }]);
    assert_eq!(
        turn,
        json!({ "type": "user", "message": { "role": "user", "content": content } })
    );
    talk.prints(says("the ans"));
    soon().await;
    assert!(session.is_busy());
    talk.prints(ends_with("the answer"));
    assert_eq!(asked.await.unwrap().unwrap(), "the answer");
}

/// What answers the bridge of a chat ends with the chat, however that ends.
#[tokio::test(start_paused = true)]
async fn stops_the_relay_of_a_chat_once() {
    for code in [0, 1] {
        let (bench, session) = chat_in_a_distro().await;
        let started = bench.relays.started.lock().unwrap().clone();
        assert_eq!(started.len(), 1);
        assert_eq!(started[0].0, r"C:\runs\1");
        soon().await;
        assert!(session.is_alive());
        assert_eq!(bench.relays.stopped.load(Ordering::Relaxed), 0);
        bench.played.talk().exits(code);
        soon().await;
        assert_eq!(bench.relays.stopped.load(Ordering::Relaxed), 1);
    }
}

const DISTRO_CLI: &str = r"\\wsl.localhost\Ubuntu\usr\bin\claude";

/// A chat with a Claude that has no way to this computer's network.
async fn chat_in_a_distro() -> (ClaudeBench, Arc<dyn AnswerSession>) {
    let bench = ClaudeBench::new(Platform::Windows, Environment::default());
    bench.bench.disk.put_folder(r"C:\runs\1");
    bench.plays_pipes();
    bench.played.over_pipes(|_| {});
    let input = AnswerSessionInput {
        cli_path: DISTRO_CLI.to_owned(),
        run_directory: r"C:\runs\1".to_owned(),
        cwd: r"C:\answers".to_owned(),
        ..chat()
    };
    let adapter = bench.adapter();
    let Err(error) = adapter.answers().open_session(input.clone()) else {
        unreachable!("the distro was not read yet")
    };
    let expected = format!("The WSL distro facts for {DISTRO_CLI} are not read yet");
    assert_eq!(error.to_string(), expected);
    bench.bench.programs.have_a_distro("");
    let targets = &bench.services.detection.targets;
    targets
        .resolve_cli_target(Some(DISTRO_CLI), true)
        .await
        .unwrap();
    let session = adapter.answers().open_session(input).unwrap();
    let config: Value =
        serde_json::from_str(&bench.bench.disk.files()["C:/runs/1/mcp.json"]).unwrap();
    let server = &config["mcpServers"]["kangentic"];
    assert_eq!(
        (&server["type"], &server["command"]),
        (&json!("stdio"), &json!("sh"))
    );
    assert_eq!(
        server["env"],
        json!({ "KANGENTIC_MCP_TOKEN": "token-7d20" })
    );
    assert!(!server["args"].to_string().contains("token-7d20"));
    (bench, session)
}

// ---- what a session left

const ROOT: &str = "/p";
const TREE: &str = "/p/.kangentic/worktrees/918";

fn conversation_file(slug: &str, id: &str) -> String {
    format!("/home/dev/.claude/projects/{slug}/{id}.jsonl")
}

/// A conversation with one call of this tool, and one message with these tokens.
fn conversation(id: &str, tool: &str, tokens: [u64; 4]) -> String {
    let entry = |uuid: &str, message: Value| {
        let kind = message["role"].clone();
        json!({ "type": kind, "uuid": uuid, "sessionId": id, "cwd": TREE, "timestamp": "2026-01-01T00:10:00.000Z", "message": message })
    };
    let [input, creation, read, output] = tokens;
    let usage = json!({ "input_tokens": input, "cache_creation_input_tokens": creation, "cache_read_input_tokens": read, "output_tokens": output });
    let call = json!([{ "type": "tool_use", "id": "t-1", "name": tool, "input": {} }]);
    let result = json!([{ "type": "tool_result", "tool_use_id": "t-1", "content": "ok" }]);
    let text = json!([{ "type": "text", "text": "Working on it." }]);
    let entries = [
        entry("u-1", json!({ "role": "user", "content": "Do the work." })),
        entry(
            "a-1",
            json!({ "id": "m-1", "role": "assistant", "model": "claude-test", "content": call }),
        ),
        entry("r-1", json!({ "role": "user", "content": result })),
        entry(
            "a-2",
            json!({ "id": "m-2", "role": "assistant", "model": "claude-test", "content": text, "usage": usage }),
        ),
    ];
    entries.map(|entry| entry.to_string() + "\n").concat()
}

#[tokio::test]
async fn reads_the_run_of_a_resumed_conversation() {
    let bench = ClaudeBench::linux();
    let disk = &bench.bench.disk;
    disk.put_folder(ROOT);
    let (root_file, fork_file) = (
        conversation_file("-p", "c-1"),
        conversation_file("-p", "c-2"),
    );
    disk.put(&root_file, conversation("c-1", "Bash", [12, 300, 4000, 90]));
    disk.put(&fork_file, conversation("c-2", "Read", [7, 50, 900, 25]));
    let adapter = bench.adapter();
    let of_tree = RunTranscriptInput {
        transcript_path: None,
        agent_session_id: Some("c-1"),
        cwd: Some(TREE),
        place: None,
    };
    let only_file = RunTranscriptInput {
        transcript_path: Some(&root_file),
        agent_session_id: None,
        cwd: None,
        place: None,
    };
    let is_gone = RunTranscriptInput {
        transcript_path: Some("/old-home/.claude/projects/-old/c-1.jsonl"),
        ..of_tree
    };
    let is_fork = RunTranscriptInput {
        transcript_path: Some(&fork_file),
        ..of_tree
    };
    let root = json!({ "inputTokens": 4312, "outputTokens": 90 });
    let fork = json!({ "inputTokens": 957, "outputTokens": 25 });
    for (input, usage, tool) in [
        (of_tree, &root, "Bash"),
        (only_file, &root, "Bash"),
        (is_gone, &root, "Bash"),
        (is_fork, &fork, "Read"),
    ] {
        assert_eq!(&json!(adapter.transcript_usage(input).await), usage);
        let window = CallWindow {
            since_ms: None,
            until_ms: None,
        };
        let counts = json!(adapter.transcript_tool_counts(input, window).await);
        assert_eq!(counts["toolCallCount"], 1);
        assert_eq!(counts["toolBreakdown"][0]["toolName"], tool);
        let sizes = adapter
            .transcript_tool_result_tokens(input, window)
            .await
            .unwrap();
        assert!(sizes.contains_key(tool), "{sizes:?}");
        assert_eq!(
            adapter.transcript_tool_results_written(input, "t-1").await,
            Some(true)
        );
    }
}

/// The reads that run every two seconds do not wait for a search. The path a hook reported goes before an old copy of the
/// conversation in the folder of the worktree.
#[test]
fn finds_a_resumed_conversation_without_waiting() {
    let ended = "<task-notification>\n<task-id>shell-1</task-id>\n<status>completed</status>\n</task-notification>";
    let ended = json!({ "type": "user", "message": { "role": "user", "content": ended } });
    let refusal = json!([{ "type": "tool_result", "tool_use_id": "t-9", "is_error": true, "content": "Refused." }]);
    let refused = json!({ "type": "user", "timestamp": "2025-12-31T23:59:00.000Z", "message": { "role": "user", "content": refusal } });
    let usage = json!({ "input_tokens": 3, "output_tokens": 40, "cache_creation_input_tokens": 500, "cache_read_input_tokens": 6000 });
    let agents = json!({ "type": "assistant", "uuid": "s-1", "message": { "id": "m-9", "role": "assistant", "model": "claude-test", "usage": usage } });
    let agents = format!("{agents}\n");
    let root_file = conversation_file("-p", "c-1");
    for is_reported in [false, true] {
        let bench = ClaudeBench::linux();
        let disk = &bench.bench.disk;
        let before = conversation("c-1", "Bash", [1, 1, 1, 1]) + &format!("{refused}\n");
        disk.put(&root_file, &before);
        disk.put(
            "/home/dev/.claude/projects/-p/c-1/subagents/agent-1.jsonl",
            &agents,
        );
        let described = r#"{"agentType":"review-finder","spawnDepth":1,"toolUseId":"t-1"}"#;
        disk.put(
            "/home/dev/.claude/projects/-p/c-1/subagents/agent-1.meta.json",
            described,
        );
        let adapter = bench.adapter();
        let by_folder = ClaudeTranscriptQuery::new("c-1", TREE);
        let query = by_folder
            .clone()
            .reported(is_reported.then(|| root_file.clone()));
        if is_reported {
            let old_copy = conversation_file("-p--kangentic-worktrees-918", "c-1");
            disk.put(&old_copy, conversation("c-1", "Read", [1, 1, 1, 1]));
            assert!(!adapter.subagent_usage(&by_folder).directory_present);
        }
        assert_eq!(adapter.subagent_signature(&by_folder), None);
        if !is_reported {
            assert_eq!(
                adapter.locator().find(&query).as_deref(),
                Some(root_file.as_str())
            );
        }

        let signature = json!(adapter.subagent_signature(&query));
        assert_eq!(
            (&signature["fileCount"], &signature["totalSize"]),
            (&json!(1), &json!(agents.len()))
        );
        let used = json!(adapter.subagent_usage(&query));
        assert_eq!(
            (&used["directoryPresent"], &used["complete"]),
            (&json!(true), &json!(true))
        );
        assert_eq!(used["turns"].as_array().unwrap().len(), 1);
        assert_eq!(used["turns"][0]["agentType"], "review-finder");
        assert_eq!(
            used["turns"][0]["usage"],
            json!({ "inputTokens": 3, "outputTokens": 40, "cacheCreationInputTokens": 500, "cacheReadInputTokens": 6000 })
        );

        let shells = ["shell-1".to_owned()];
        assert_eq!(adapter.report_terminated_shells(&query, &shells), [""; 0]);
        disk.put(&root_file, format!("{before}{ended}\n"));
        assert_eq!(adapter.report_terminated_shells(&query, &shells), shells);

        let calls = ["t-9".to_owned()];
        let machine = &bench.computer.machine;
        assert_eq!(
            report_rejected_prompt_tools(machine, adapter.locator(), &query, &calls, 0),
            calls
        );
    }
}

/// A message that stands in two windows has its tokens in one of them, when the caller hands on what it saw.
#[test]
fn counts_a_message_in_two_windows_once() {
    let bench = ClaudeBench::linux();
    let usage = json!({ "input_tokens": 4, "output_tokens": 1249, "cache_creation_input_tokens": 11882, "cache_read_input_tokens": 136_206 });
    let assistant = |uuid: &str, content: Value| {
        let message = json!({ "id": "msg_seam", "role": "assistant", "model": "claude-opus-4-8", "content": [content], "usage": usage });
        json!({ "type": "assistant", "uuid": uuid, "timestamp": "2026-06-01T01:18:09.516Z", "message": message })
    };
    let text = format!("edit it {}", "x".repeat(2000));
    let lines = [
        json!({ "type": "user", "uuid": "u0", "timestamp": "2026-06-01T01:00:00.000Z", "message": { "role": "user", "content": text } }),
        assistant("a-thinking", json!({ "type": "thinking", "thinking": "weighing the edit", "signature": "sig" })),
        assistant("a-tool-use", json!({ "type": "tool_use", "id": "t", "name": "Edit", "input": { "file_path": "a.ts" } })),
    ]
    .map(|line| line.to_string() + "\n");
    bench
        .bench
        .disk
        .put(&conversation_file("-p", "c-1"), lines.concat());
    let seam = (lines[0].len() + lines[1].len() + 5) as u64;
    let query = ClaudeTranscriptQuery::new("c-1", ROOT);
    let adapter = bench.adapter();
    let uuid_and_usage = |entries: &[TranscriptEntry]| -> Vec<(Value, bool)> {
        let entries = entries.iter().map(|entry| json!(entry));
        entries
            .map(|entry| (entry["uuid"].clone(), !entry["usage"].is_null()))
            .collect()
    };
    for hands_on in [true, false] {
        let mut seen = IndexSet::new();
        let first = adapter.parse_transcript_window(&query, 0, seam, &mut seen);
        if !hands_on {
            seen.clear();
        }
        let second =
            adapter.parse_transcript_window(&query, first.next_byte_offset, 100_000, &mut seen);
        let expected = [(json!("u0"), false), (json!("a-thinking"), true)];
        assert_eq!(uuid_and_usage(&first.entries), expected);
        assert_eq!(
            uuid_and_usage(&second.entries),
            [(json!("a-tool-use"), !hands_on)]
        );
    }
    assert_eq!(adapter.parse_transcript(&query).entries.len(), 3);
}

/// The one who asks hears which tool Claude uses while it answers.
#[tokio::test(start_paused = true)]
async fn tells_which_tool_a_chat_uses() {
    let bench = ClaudeBench::linux();
    bench.bench.disk.put_folder("/runs/1");
    bench.plays_pipes();
    bench.played.over_pipes(|talk| {
        talk.tells(kangentic_agent_common::process::ChildEvent::Spawned);
    });
    let session = bench.adapter().answers().open_session(chat()).unwrap();
    let talk = bench.played.talk();
    let heard = Arc::new(Mutex::new(Vec::new()));
    let events = Arc::clone(&heard);
    let asked = tokio::spawn(session.ask(
        "the question",
        Some(Box::new(move |event| {
            events.lock().unwrap().push(json!(event))
        })),
    ));
    soon().await;
    let tool = json!([{ "type": "tool_use", "id": "t-1", "name": "mcp__kangentic__kangentic_search", "input": {} }]);
    let message =
        json!({ "type": "assistant", "message": { "role": "assistant", "content": tool } });
    talk.prints(message.to_string() + "\n");
    talk.prints(ends_with("the answer"));
    assert_eq!(asked.await.unwrap().unwrap(), "the answer");
    assert_eq!(
        *heard.lock().unwrap(),
        [json!({ "kind": "tool", "name": "mcp__kangentic__kangentic_search" })]
    );
}

/// A session that Claude keeps of the conversation is stopped, and listed again to see that it ended.
#[tokio::test(start_paused = true)]
async fn stops_a_background_session_of_a_conversation() {
    const CONVERSATION: &str = "8c4cb30b-352c-4d33-ba24-3c53324bfd49";
    let bench = ClaudeBench::linux();
    let session = |is_alive: bool| {
        let mut session =
            json!({ "id": "8c4cb30b", "kind": "background", "sessionId": CONVERSATION });
        if is_alive {
            session["pid"] = json!(101);
        }
        printed(&json!([session]).to_string())
    };
    let answers = [session(true), printed("stopped\n"), session(false)];
    bench.bench.programs.answers.lock().unwrap().extend(answers);
    let stop = StopBackgroundSession {
        agent_session_id: CONVERSATION,
        cli_path: CLI,
        env: None,
    };
    assert!(bench.adapter().stop_background_session(stop).await);
    assert_eq!(bench.bench.programs.asked.lock().unwrap().len(), 3);
}

/// What the user typed while Claude was busy is read from the conversation.
#[test]
fn reads_what_was_typed_during_a_turn_of_a_conversation() {
    let bench = ClaudeBench::linux();
    let attachment = json!({
        "type": "queued_command",
        "prompt": "include the payload as well",
        "commandMode": "prompt",
        "origin": { "kind": "human" },
    });
    let line = json!({ "type": "attachment", "timestamp": "2026-11-12T19:25:31.758Z", "attachment": attachment });
    bench
        .bench
        .disk
        .put(&conversation_file("-p", "c-1"), format!("{line}\n"));
    let query = ClaudeTranscriptQuery::new("c-1", ROOT);
    let read = bench.adapter().read_queued_user_messages(&query, 0);
    let read: Vec<_> = read
        .unwrap()
        .into_iter()
        .map(|message| (message.text, message.ts))
        .collect();
    let expected = ("include the payload as well".to_owned(), 1_794_511_531_758);
    assert_eq!(read, [expected]);
}
