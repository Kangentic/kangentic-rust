//! What each agent's records say through its adapter: whether a conversation is gone, where it is,
//! what it holds, and what it used. A conversation that is taken for gone is started anew, so only a
//! plain yes may say so. Where a file is one that the original read in the recordings of the agent's
//! crate, so is what is expected of it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kangentic_agent_common::agent::cli::cli_target::SshCliPlace;
use kangentic_agent_common::agent::host_files::{
    HostAnswer, HostCommandRequest, HostCommandResult, HostFileContent, HostFileWrite,
    HostFilesChanged, JsonPatchRequest, JsonPatchResult, PathPresence, PlaceFiles, SshPlaceFiles,
};
use kangentic_agent_core::adapter::{
    AgentAdapter, BackgroundSession, Conversation, ConversationProof, GoneConversation,
    GoneConversationOnHost, RunTranscript, SpawnCommandOptions, WindowRequest,
};
use kangentic_agent_launch::conversation::{
    CallWindow, TranscriptPageRead, TranscriptPageReadRequest,
};
use kangentic_shared_types::{
    AgentStartupScreen, ConversationGoneRefusal, PermissionMode, RendererChoiceSource,
    TranscriptPageDirection, TranscriptPageUnavailableReason,
};
use serde_json::{Value, json};

use super::computer::Computer;

pub(super) const ID: &str = "7d21b8e4-5a63-4f0c-b19d-3e8a2c6f4b70";

pub(super) fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
    std::fs::write(path, text).expect("a file");
}

pub(super) fn lines(records: &[Value]) -> String {
    records.iter().map(|record| format!("{record}\n")).collect()
}

/// The cases of a recording of one of the agents' crates.
pub(super) fn cases(agent: &str, name: &str) -> Vec<Value> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../adapters");
    let path = folder.join(agent).join(format!("fixtures/{name}.json"));
    let recording = std::fs::read_to_string(path).expect("a recording");
    let recording: Value = serde_json::from_str(&recording).expect("a recording");
    recording["cases"].as_array().expect("cases").clone()
}

pub(super) fn text(path: &Path) -> String {
    path.display().to_string()
}

fn length(path: &Path) -> u64 {
    std::fs::metadata(path).expect("a file").len()
}

pub(super) fn newest_page() -> TranscriptPageReadRequest {
    TranscriptPageReadRequest {
        direction: TranscriptPageDirection::Around,
        cursor: None,
        position: Some(1_000_000_000),
        until_position: None,
        max_bytes: 1_048_576,
        source_token: None,
        probe: false,
    }
}

fn whole_run() -> CallWindow {
    CallWindow {
        since_ms: None,
        until_ms: None,
    }
}

fn run(file: &Path, id: &str, cwd: &str) -> RunTranscript {
    RunTranscript {
        transcript_path: Some(text(file)),
        agent_session_id: Some(id.to_owned()),
        cwd: Some(cwd.to_owned()),
        place: None,
    }
}

pub(super) async fn used(agent: &dyn AgentAdapter, run: RunTranscript) -> Option<(f64, f64)> {
    let usage = agent.transcript_usage(run).expect("a reader");
    let usage = usage.await.expect("no error");
    usage.map(|usage| (usage.input_tokens.get(), usage.output_tokens.get()))
}

/// How often each tool was called, in the order the agent names them.
pub(super) async fn calls(agent: &dyn AgentAdapter, run: RunTranscript) -> Vec<(String, f64)> {
    let counts = agent.transcript_tool_counts(run, whole_run());
    let counts = counts.expect("a reader").await.expect("no error");
    let counts = counts.expect("calls");
    let each = counts.tool_breakdown.into_iter();
    each.map(|tool| (tool.tool_name, tool.call_count.get()))
        .collect()
}

pub(super) async fn result_tokens(
    agent: &dyn AgentAdapter,
    run: RunTranscript,
) -> Vec<(String, f64)> {
    let tokens = agent.transcript_tool_result_tokens(run, whole_run());
    let tokens = tokens.expect("a reader").await.expect("no error");
    let tokens = tokens.expect("results").into_iter();
    let mut tokens: Vec<(String, f64)> = tokens.map(|(name, count)| (name, count.get())).collect();
    tokens.sort_by(|first, second| first.0.cmp(&second.0));
    tokens
}

pub(super) fn named(name: &str, count: f64) -> (String, f64) {
    (name.to_owned(), count)
}

async fn proof(
    agent: &dyn AgentAdapter,
    id: &str,
    reported: &[&Path],
    cwd: &str,
) -> ConversationProof {
    let asked = GoneConversation {
        agent_session_id: id.to_owned(),
        reported_paths: reported.iter().map(|path| text(path)).collect(),
        cwd: cwd.to_owned(),
        place: None,
    };
    let proof = agent.prove_conversation_gone(asked).expect("a proof");
    proof.await.expect("no error")
}

/// The conversation is read whole, by page and in one part, each from the file it is in.
pub(super) async fn reads_of(
    agent: &dyn AgentAdapter,
    conversation: Conversation,
    file: &Path,
    holds: &str,
) {
    let found = agent.locate_session_history_file(conversation.clone());
    let found = found.await.expect("no error").expect("a file");
    assert_eq!(Path::new(&found), file);

    let parsed = agent
        .parse_transcript(conversation.clone())
        .expect("a reader");
    let parsed = parsed.await.expect("no error");
    assert!(json!(&parsed.entries[..]).to_string().contains(holds));
    assert_eq!(parsed.source_path.as_deref().map(Path::new), Some(file));

    let page = agent.read_transcript_page(conversation, newest_page());
    let page = page.expect("a reader").await.expect("no error");
    let TranscriptPageRead::Page(page) = page else {
        unreachable!("there is a page")
    };
    assert_eq!(page.total_position, length(file));
    assert!(!page.entries.is_empty());
}

async fn part_of(agent: &dyn AgentAdapter, conversation: Conversation, file: &Path, holds: &str) {
    let window = WindowRequest {
        start_byte: 0,
        max_bytes: 1_048_576,
        ..WindowRequest::default()
    };
    let part = agent.parse_transcript_window(conversation, window);
    let part = part.expect("a reader").await.expect("no error");
    assert!(json!(&part.entries[..]).to_string().contains(holds));
    assert_eq!(part.total_bytes, length(file));
    assert_eq!(part.source_path.as_deref().map(Path::new), Some(file));
}

/// The signature of the subagents' files and the turns that are counted.
async fn subagents(
    agent: &dyn AgentAdapter,
    conversation: Conversation,
    file: &Path,
) -> Vec<String> {
    let signature = agent.stat_subagent_transcripts(&conversation);
    let signature = signature.expect("files of subagents");
    assert_eq!(json!(signature.file_count), json!(1));
    assert_eq!(json!(signature.total_size), json!(length(file)));
    let usage = agent.parse_subagent_usage(conversation).expect("a reader");
    let usage = usage.await.expect("no error");
    assert!(usage.directory_present && usage.complete);
    usage.turns.into_iter().map(|turn| turn.turn_uuid).collect()
}

// runs-here: the adapters read a temporary folder, and starting a program fails the test.
#[tokio::test]
async fn gemini_answers_from_its_own_records() {
    let computer = Computer::new();
    let agent = computer.made.gemini.clone();
    let project = computer.beside_home("project");
    let cwd = text(&project);
    let chats = computer.home().join(".gemini/tmp/project/chats");
    let file = chats.join("session-2026-10-01T09-00-7d21b8e4.jsonl");
    let recorded = cases("gemini", "gemini-totals");
    let case = recorded.iter().find(|case| {
        let usage = &case["output"][0]["usage"];
        usage["inputTokens"].as_u64() == Some(905) && usage["outputTokens"].as_u64() == Some(81)
    });
    let case = case.expect("the recorded chat");
    write(&file, case["input"][0].as_str().expect("a chat"));

    // While the chat is there it is not gone, and no more once its file is.
    let there = proof(&*agent, ID, &[&file], &cwd).await;
    assert_eq!(there, ConversationProof::NotProven(None));

    let conversation = Conversation::new(ID, cwd.clone());
    reads_of(&*agent, conversation.clone(), &file, "Fix 漢").await;
    part_of(&*agent, conversation.clone(), &file, "Fix 漢").await;
    let of_run = || run(&file, ID, &cwd);
    assert_eq!(used(&*agent, of_run()).await, Some((905.0, 81.0)));
    let counted = calls(&*agent, of_run()).await;
    assert_eq!(counted, [named("read_file", 8.0), named("tool", 1.0)]);
    let tokens = result_tokens(&*agent, of_run()).await;
    assert_eq!(tokens, [named("read_file", 13.0)]);

    let answer = json!({ "id": "g1", "type": "gemini", "tokens": { "input": 5, "output": 2 } });
    let of_subagent = chats.join(ID).join("one.jsonl");
    write(&of_subagent, &lines(&[answer]));
    let turns = subagents(&*agent, conversation, &of_subagent).await;
    assert_eq!(turns, ["one:g1"]);

    std::fs::remove_file(&file).expect("removed");
    // Where the folder of all chats cannot be listed, nothing is proven.
    let unlisted = computer.home().join("no/tmp/project/chats");
    let unlisted = unlisted.join("session-2026-10-01T09-00-7d21b8e4.jsonl");
    let unknown = proof(&*agent, ID, &[&unlisted], &cwd).await;
    assert_eq!(unknown, ConversationProof::NotProven(None));
    let gone = proof(&*agent, ID, &[&file], &cwd).await;
    assert_eq!(gone, ConversationProof::Gone);
}

/// The folder Qwen keeps a project in: the path, with `-` for all that is no letter and no digit.
pub(super) fn qwen_project(computer: &Computer, cwd: &str) -> PathBuf {
    let cwd = if cfg!(windows) {
        cwd.to_lowercase()
    } else {
        cwd.to_owned()
    };
    let slug: String = cwd
        .chars()
        .map(|letter| {
            if letter.is_ascii_alphanumeric() {
                letter.to_string()
            } else {
                "-".repeat(letter.len_utf16())
            }
        })
        .collect();
    computer.home().join(".qwen/projects").join(slug)
}

// runs-here: the adapters read a temporary folder, and starting a program fails the test.
#[tokio::test]
async fn qwen_answers_from_its_own_records() {
    let computer = Computer::new();
    let agent = computer.made.qwen.clone();
    let cwd = text(&computer.beside_home("project"));
    let folder = qwen_project(&computer, &cwd);
    let file = folder.join(format!("chats/{ID}.jsonl"));
    let elsewhere = computer
        .home()
        .join(format!(".qwen/projects/other/chats/{ID}.jsonl"));
    let conversations = cases("qwen-code", "qwen-transcript");
    let conversation_text = conversations
        .iter()
        .filter_map(|case| case["input"][0].as_str())
        .find(|text| text.contains("Use a subagent to list the files here"))
        .expect("the recorded chat");
    write(&file, conversation_text);
    let holds = "Use a subagent to list the files here";

    let there = proof(&*agent, ID, &[&file], &cwd).await;
    assert_eq!(there, ConversationProof::NotProven(None));

    let conversation = Conversation::new(ID, cwd.clone());
    reads_of(&*agent, conversation.clone(), &file, "Both listings agree").await;
    part_of(&*agent, conversation.clone(), &file, holds).await;

    let metrics = cases("qwen-code", "qwen-transcript-metrics");
    let measured = metrics
        .iter()
        .find(|case| {
            let counts = &case["output"][0];
            counts["tokens"]["agent"].as_u64() == Some(15)
                && counts["tokens"]["glob"].as_u64() == Some(11)
        })
        .expect("the recorded chat");
    let of_calls = computer.beside_home("runs").join("calls.jsonl");
    write(&of_calls, measured["input"][0].as_str().expect("a chat"));
    let counted = calls(&*agent, run(&of_calls, ID, &cwd)).await;
    assert_eq!(counted, [named("agent", 1.0), named("glob", 1.0)]);
    let tokens = result_tokens(&*agent, run(&of_calls, ID, &cwd)).await;
    assert_eq!(tokens, [named("agent", 15.0), named("glob", 11.0)]);

    // What was read from the cache counts as input, as in the original.
    let of_usage = computer.beside_home("runs").join("usage.jsonl");
    let usage = json!({
        "promptTokenCount": 10, "cachedContentTokenCount": 4, "candidatesTokenCount": 5,
    });
    let answer = json!({ "uuid": "r1", "type": "assistant", "usageMetadata": usage });
    write(&of_usage, &lines(std::slice::from_ref(&answer)));
    let spent = used(&*agent, run(&of_usage, ID, &cwd)).await;
    assert_eq!(spent, Some((10.0, 5.0)));

    let of_subagent = folder.join(format!("subagents/{ID}/agent-a1.jsonl"));
    write(&of_subagent, &lines(&[answer]));
    let turns = subagents(&*agent, conversation, &of_subagent).await;
    assert_eq!(turns, ["sub:a1:r1"]);

    // Another project that holds it keeps it from being gone.
    std::fs::remove_file(&file).expect("removed");
    write(&elsewhere, "");
    let held = proof(&*agent, ID, &[&file], &cwd).await;
    assert_eq!(held, ConversationProof::NotProven(None));
    std::fs::remove_file(&elsewhere).expect("removed");
    let gone = proof(&*agent, ID, &[&file], &cwd).await;
    assert_eq!(gone, ConversationProof::Gone);
}

// runs-here: the adapters read a temporary folder, and starting a program fails the test.
#[tokio::test]
async fn kimi_answers_from_its_own_records() {
    let computer = Computer::new();
    let agent = computer.made.kimi.clone();
    let cwd = text(&computer.beside_home("project"));
    // Without its list nothing is proven.
    let unknown = proof(&*agent, "c-2", &[], &cwd).await;
    assert_eq!(unknown, ConversationProof::NotProven(None));

    let session = computer.home().join("a-session");
    let index = lines(&[
        json!({ "sessionId": "c-1", "sessionDir": text(&session), "workDir": cwd }),
        json!({ "sessionId": "c-2", "deleted": true }),
    ]);
    write(
        &computer.home().join(".kimi-code/session_index.jsonl"),
        &index,
    );
    let main = session.join("agents/main/wire.jsonl");
    let call = json!({ "type": "tool.call", "toolCallId": "t1", "name": "Shell" });
    let usage = json!({
        "inputOther": 10, "inputCacheRead": 4, "inputCacheCreation": 1, "output": 7,
    });
    let end = json!({ "type": "step.end", "uuid": "s1", "usage": usage });
    let event = |event: &Value| json!({ "type": "context.append_loop_event", "event": event });
    write(&main, &lines(&[event(&call), event(&end)]));

    let kept = proof(&*agent, "c-1", &[], &cwd).await;
    assert_eq!(kept, ConversationProof::NotProven(None));
    let deleted = proof(&*agent, "c-2", &[], &cwd).await;
    assert_eq!(deleted, ConversationProof::Gone);

    let of_run = || run(&main, "c-1", &cwd);
    assert_eq!(used(&*agent, of_run()).await, Some((15.0, 7.0)));
    assert_eq!(calls(&*agent, of_run()).await, [named("Shell", 1.0)]);

    let of_subagent = session.join("agents/sub-1/wire.jsonl");
    write(&of_subagent, &lines(&[event(&end)]));
    let conversation = Conversation::new("c-1", cwd.clone());
    let turns = subagents(&*agent, conversation, &of_subagent).await;
    assert_eq!(turns, ["sub:sub-1:s1"]);

    let page = agent.read_transcript_page(Conversation::new("c-9", cwd), newest_page());
    let page = page.expect("a reader").await.expect("no error");
    let TranscriptPageRead::Unavailable(reason) = page else {
        unreachable!("there is no file")
    };
    assert_eq!(reason, TranscriptPageUnavailableReason::FileMissing);
}

// runs-here: the adapters read a temporary folder, and starting a program fails the test.
#[tokio::test]
async fn codex_counts_what_its_rollout_says() {
    let computer = Computer::new();
    let agent = computer.made.codex.clone();
    let cwd = text(&computer.beside_home("project"));
    let day = computer.home().join(".codex/sessions/2026/01/01");
    let file = day.join(format!("rollout-2026-01-01T00-00-00-{ID}.jsonl"));
    let item = |payload: Value| json!({ "type": "response_item", "payload": payload });
    let usage = json!({ "input_tokens": 300, "output_tokens": 40 });
    let rollout = lines(&[
        json!({ "type": "session_meta", "payload": { "id": ID } }),
        item(json!({
            "type": "function_call", "name": "exec_command", "call_id": "c1", "arguments": "{}",
        })),
        item(json!({ "type": "function_call_output", "call_id": "c1", "output": "12345678" })),
        json!({
            "type": "token_usage_record",
            "payload": { "response_id": "r1", "usage": usage },
        }),
    ]);
    write(&file, &rollout);
    let of_run = || run(&file, ID, &cwd);
    assert_eq!(used(&*agent, of_run()).await, Some((300.0, 40.0)));
    assert_eq!(calls(&*agent, of_run()).await, [named("Bash", 1.0)]);
    // Four letters to a token.
    assert_eq!(result_tokens(&*agent, of_run()).await, [named("Bash", 2.0)]);

    let child = "11111111-2222-4333-8444-555555555555";
    let of_subagent = day.join(format!("rollout-2026-01-01T00-05-00-{child}.jsonl"));
    let spawn = json!({ "parent_thread_id": ID, "agent_role": "explorer", "depth": 1 });
    let head = json!({ "id": child, "source": { "subagent": { "thread_spawn": spawn } } });
    let records = [
        json!({ "type": "session_meta", "payload": head }),
        json!({
            "type": "token_usage_record",
            "payload": { "response_id": "r2", "usage": usage },
        }),
    ];
    write(&of_subagent, &lines(&records));
    let turns = subagents(&*agent, Conversation::new(ID, cwd.clone()), &of_subagent).await;
    assert_eq!(turns, [format!("{child}:r2")]);
}

/// Where Claude keeps a conversation of a project.
fn claude_file(computer: &Computer, project: &str) -> PathBuf {
    computer
        .home()
        .join(".claude/projects")
        .join(project)
        .join(format!("{ID}.jsonl"))
}

// runs-here: the adapters read a temporary folder, and starting a program fails the test.
#[tokio::test]
async fn claude_takes_a_conversation_for_gone_only_when_no_project_has_it() {
    let computer = Computer::new();
    let agent = computer.made.claude.clone();
    let cwd = text(&computer.beside_home("project"));
    let reported = claude_file(&computer, "first");
    let moved = claude_file(&computer, "second");
    write(&reported, "{}\n");

    let running = |agent: Arc<kangentic_agent_core::adapter::claude::ClaudeAgent>| async move {
        let asked = agent.running_home_may_hold_conversation(ID, None);
        asked.expect("a look").await.expect("no error")
    };
    assert!(running(agent.clone()).await);
    let here = proof(&*agent, ID, &[&reported], &cwd).await;
    assert_eq!(
        here,
        ConversationProof::NotProven(Some(ConversationGoneRefusal::RecordedPath))
    );

    write(&moved, "{}\n");
    std::fs::remove_file(&reported).expect("removed");
    let elsewhere = proof(&*agent, ID, &[&reported], &cwd).await;
    assert_eq!(
        elsewhere,
        ConversationProof::NotProven(Some(ConversationGoneRefusal::RunningHome))
    );
    let unreported = proof(&*agent, ID, &[], &cwd).await;
    assert_eq!(
        unreported,
        ConversationProof::NotProven(Some(ConversationGoneRefusal::NoPath))
    );

    std::fs::remove_file(&moved).expect("removed");
    assert!(!running(agent.clone()).await);
    let gone = proof(&*agent, ID, &[&reported], &cwd).await;
    assert_eq!(gone, ConversationProof::Gone);
}

// runs-here: the adapter reads a temporary folder, and starting a program fails the test.
#[test]
fn claude_says_where_its_view_was_chosen() {
    let computer = Computer::new();
    let cwd = text(&computer.beside_home("project"));
    let options = SpawnCommandOptions::new("/cli", "t1", &cwd, PermissionMode::Default);
    let asked = || computer.made.claude.renderer_choice_source(&options);
    assert_eq!(asked(), Some(RendererChoiceSource::Default));
    let settings = computer.home().join(".claude").join("settings.json");
    write(&settings, &json!({ "tui": "fullscreen" }).to_string());
    assert_eq!(asked(), Some(RendererChoiceSource::Settings));
}

/// A host that answers each command with this, and keeps what was asked.
struct Host {
    printed: &'static str,
    timed_out: bool,
    asked: std::sync::Mutex<Vec<HostCommandRequest>>,
}

impl SshPlaceFiles for Host {
    fn read_file<'a>(&'a self, _host_path: &'a str) -> HostAnswer<'a, HostFileContent> {
        unreachable!("a proof reads no file")
    }

    fn json_patch(&self, _request: JsonPatchRequest) -> HostAnswer<'_, JsonPatchResult> {
        unreachable!("a proof changes nothing")
    }

    fn write_files(&self, _files: Vec<HostFileWrite>) -> HostAnswer<'_, HostFilesChanged> {
        unreachable!("a proof writes nothing")
    }

    fn remove_files(
        &self,
        _paths: Vec<String>,
        _expect: Option<indexmap::IndexMap<String, String>>,
    ) -> HostAnswer<'_, HostFilesChanged> {
        unreachable!("a proof removes nothing")
    }

    fn path_presence(&self, _paths: Vec<String>) -> HostAnswer<'_, Vec<PathPresence>> {
        unreachable!("a proof runs one command")
    }

    fn run_command(&self, request: HostCommandRequest) -> HostAnswer<'_, HostCommandResult> {
        self.asked.lock().expect("the list").push(request);
        let answer = HostCommandResult {
            code: Some(0),
            stdout: self.printed.to_owned(),
            timed_out: self.timed_out,
            ..HostCommandResult::default()
        };
        Box::pin(std::future::ready(Ok(answer)))
    }

    fn is_command_not_started(&self, _error: &str) -> bool {
        false
    }
}

#[tokio::test]
async fn a_host_says_itself_whether_a_conversation_is_gone() {
    let computer = Computer::new();
    let agent = computer.made.claude.clone();
    let reported = format!("/home/dev/.claude/projects/-work/{ID}.jsonl");
    for (printed, timed_out, is_gone) in [
        ("KG:absent\n", false, true),
        ("KG:present\n", false, false),
        ("KG:unknown\n", false, false),
        ("KG:absent\n", true, false),
    ] {
        let host = Arc::new(Host {
            printed,
            timed_out,
            asked: std::sync::Mutex::default(),
        });
        let asked = GoneConversationOnHost {
            agent_session_id: ID.to_owned(),
            reported_host_paths: vec![reported.clone()],
            place: SshCliPlace {
                host_id: "h1".to_owned(),
                home: "/home/dev".to_owned(),
                shell_name: "bash".to_owned(),
                local_home: String::new(),
                roots: Vec::new(),
                linux_cli_path: None,
                files: Some(PlaceFiles(host.clone())),
            },
        };
        let answer = agent
            .prove_conversation_gone_on_host(asked)
            .expect("a look");
        assert_eq!(answer.await.expect("no error"), is_gone, "{printed}");
        let commands = host.asked.lock().expect("the list");
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].file, "sh");
        assert_eq!(commands[0].args[3], "/home/dev/.claude/projects");
        assert_eq!(commands[0].args[4], ID);
    }
}

// runs-here: the adapters read a temporary folder, and starting a program fails the test.
#[tokio::test]
async fn claude_reads_what_a_run_and_a_resume_ask_of_its_files() {
    let computer = Computer::new();
    let agent = computer.made.claude.clone();
    let cwd = text(&computer.beside_home("project"));
    let file = claude_file(&computer, "elsewhere");

    let tools = cases("claude/sessions", "claude-tool-results");
    let answered = &tools[11];
    let records = answered["input"][0].as_array().expect("lines");
    let records: Vec<&str> = records.iter().filter_map(Value::as_str).collect();
    write(&file, &format!("{}\n", records.join("\n")));
    let tool = answered["input"][1].as_str().expect("a tool");
    for (tool, expected) in [(tool, Some(true)), ("toolu_none", None)] {
        let written = agent.transcript_tool_results_written(run(&file, ID, &cwd), tool);
        let written = written.expect("a reader").await.expect("no error");
        assert_eq!(written, expected, "{tool}");
    }
    let tokens = result_tokens(&*agent, run(&file, ID, &cwd)).await;
    assert!(
        tokens
            .iter()
            .any(|(name, count)| name == "Bash" && *count > 0.0)
    );

    let facts = agent.describe_resume_transcript(&text(&file), &cwd, None);
    let facts = facts.expect("a reader").await.expect("no error");
    assert_eq!(
        json!(facts),
        json!({ "folder": "other", "messages": "yes" })
    );

    let queued = cases("claude/sessions", "claude-queued-messages");
    let queued: Vec<&Value> = queued
        .iter()
        .filter(|case| case["output"]["text"].is_string())
        .take(2)
        .collect();
    let records: Vec<Value> = queued.iter().map(|case| case["input"][0].clone()).collect();
    write(&file, &lines(&records));
    let mut conversation = Conversation::new(ID, cwd);
    conversation.reported_path = Some(text(&file));
    let read = agent.read_queued_user_messages(conversation, 0);
    let read = read.expect("a reader").await.expect("no error");
    let read: Vec<Value> = read
        .expect("messages")
        .into_iter()
        .map(|message| json!({ "text": message.text, "ts": message.ts }))
        .collect();
    let expected: Vec<Value> = queued.iter().map(|case| case["output"].clone()).collect();
    assert_eq!(read, expected);
}

/// What Claude prints about its sessions, and what a stop of one then changes.
fn claude_cli(line: &str, stopped: &std::sync::atomic::AtomicBool) -> String {
    use std::sync::atomic::Ordering::SeqCst;
    if line.ends_with("stop b1") {
        stopped.store(true, SeqCst);
    }
    if !line.ends_with("agents --json") {
        return String::new();
    }
    let session = |kind: &str, id: &str, conversation: &str, pid: Value| json!({ "kind": kind, "id": id, "sessionId": conversation, "pid": pid });
    let pid = if stopped.load(SeqCst) {
        Value::Null
    } else {
        json!(7)
    };
    // A terminal of the same conversation and a session of another one stay.
    json!([
        session("interactive", "t1", ID, json!(5)),
        session("background", "b2", "another", json!(6)),
        session("background", "b1", ID, pid),
    ])
    .to_string()
}

// runs-here: the programs are played by a function, and none is started.
#[tokio::test]
async fn only_the_background_session_of_a_conversation_is_stopped() {
    for (conversation, expected) in [(ID, true), ("nobody", false)] {
        let stopped = std::sync::atomic::AtomicBool::new(false);
        let computer = Computer::with_programs(move |line| {
            Ok(
                kangentic_agent_common::utility_process::off_main_exec::ExecOutput {
                    stdout: claude_cli(line, &stopped),
                    stderr: String::new(),
                },
            )
        });
        let session = BackgroundSession {
            agent_session_id: conversation.to_owned(),
            cli_path: "/cli".to_owned(),
            env: None,
        };
        let asked = computer.made.claude.stop_background_session(session);
        let did_stop = asked.expect("a stop").await.expect("no error");
        assert_eq!(did_stop, expected, "{conversation}");
        let runs = computer.runs();
        let stops: Vec<&str> = runs
            .iter()
            .map(|run| run.line.as_str())
            .filter(|line| line.contains(" stop "))
            .collect();
        assert_eq!(stops.len(), usize::from(expected), "{stops:?}");
        assert!(stops.iter().all(|line| line.ends_with("stop b1")));
    }
}

// runs-here: the adapters write into a temporary folder.
#[tokio::test]
async fn claude_keeps_the_no_to_imports_from_outside_the_project() {
    let computer = Computer::new();
    let agent = computer.made.claude.clone();
    let project = computer.beside_home("project");
    let file = computer.home().join(".claude.json");
    write(&file, r#"{"numStartups":3}"#);
    let asked = agent.decline_external_instruction_imports(&text(&project));
    asked.expect("an answer").await.expect("no error");
    let kept = std::fs::read_to_string(&file).expect("the file");
    let kept: Value = serde_json::from_str(&kept).expect("JSON");
    assert_eq!(kept["numStartups"], 3);
    let projects = kept["projects"].as_object().expect("projects");
    assert_eq!(projects.len(), 1);
    let (folder, entry) = projects.iter().next().expect("one");
    assert!(folder.ends_with("/project"), "{folder}");
    assert_eq!(
        entry,
        &json!({
            "hasClaudeMdExternalIncludesApproved": false,
            "hasClaudeMdExternalIncludesWarningShown": true,
        })
    );
}

#[test]
fn claude_reads_its_screen_and_names_its_tools() {
    let computer = Computer::new();
    let agent = computer.made.claude.clone();
    let failed = "No conversation found with session ID: c-1";
    assert!(agent.names_missing_conversation(failed, "c-1"));
    assert!(!agent.names_missing_conversation(failed, "c-2"));
    let warning = [
        "WARNING: Claude Code running in Bypass Permissions mode",
        "No, exit",
        "Yes, I accept",
        "Enter to confirm · Esc to cancel",
    ]
    .join("\n");
    assert_eq!(
        agent.names_startup_screen(&warning),
        Some(AgentStartupScreen::BypassWarning)
    );
    assert!(agent.may_approve_plan_tool("mcp__github__create_issue"));
    assert!(!agent.may_approve_plan_tool("mcp__kangentic__kangentic_delete_task"));
}

// runs-here: the adapters read a temporary folder.
#[tokio::test]
async fn an_agent_that_keeps_no_conversation_finds_none_and_asks_for_no_trust() {
    let computer = Computer::new();
    let cwd = text(&computer.beside_home("project"));
    for name in ["warp", "ollama"] {
        let agent = computer.agents.get(name).expect("an agent");
        let found = agent.locate_session_history_file(Conversation::new(ID, cwd.clone()));
        assert_eq!(found.await.expect("no error"), None, "{name}");
    }
    for name in ["warp", "kimi"] {
        let agent = computer.agents.get(name).expect("an agent");
        agent.ensure_trust(&cwd, None).await.expect("no error");
    }
    let home = std::fs::read_dir(computer.home()).expect("the home");
    assert_eq!(home.count(), 0);
}

#[test]
fn an_agent_that_cannot_load_the_tools_says_which_file_or_folder() {
    let computer = Computer::new();
    let project = computer.beside_home("project");
    let cwd = text(&project);
    write(&project.join(".kimi-code/mcp.json"), "not JSON");
    write(&project.join(".cursor/mcp.json"), "not JSON");
    for (name, names) in [
        ("kimi", ".kimi-code"),
        ("cursor", ".cursor"),
        ("grok", "project"),
    ] {
        let agent = computer.agents.get(name).expect("an agent");
        let reason = agent.kangentic_mcp_blocked_reason(&cwd, None);
        let reason = reason.expect("a reason");
        assert!(reason.contains(names), "{name}: {reason}");
    }
}

#[test]
fn what_an_agent_prints_says_what_model_it_runs() {
    let computer = Computer::new();
    let cursor = computer.agents.get("cursor").expect("an agent");
    let init = "{\"type\":\"system\",\"subtype\":\"init\",\"model\":\"Claude 4 Sonnet\"}\n";
    let usage = cursor.usage_from_output(init).expect("usage");
    assert_eq!(json!(usage)["model"]["id"], "Claude 4 Sonnet");
    let grok = computer.agents.get("grok").expect("an agent");
    let usage = grok.usage_from_output("Grok 4.6 · 7.8%\n").expect("usage");
    let usage = json!(usage);
    assert_eq!(usage["model"]["displayName"], "Grok 4.6");
    assert_eq!(usage["contextWindow"]["usedPercentage"], 7.8);
}
