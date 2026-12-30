//! What an adapter passes on to its agent's own part: a server, a model's name, a conversation to resume and
//! why a start failed. The expected values are the original's.

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::utility_process::off_main_pty::{
    OffMainPtyOptions, PtyArguments, PtyError,
};
use kangentic_agent_core::adapter::{
    AgentAdapter, AnswerRequest, AnswerSessionInput, Conversation,
};
use kangentic_agent_core::server::McpServerAddress;
use kangentic_shared_types::{
    AgentExecutionServer, AgentExecutionServerAuth, ResolvedExecutionTarget, SubmissionContext,
    SubmissionContextType,
};
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use super::computer::Computer;
use super::records::{lines, text, write};

/// A server on this computer that gives the same answer to each request, and tells the request's first line.
fn server(body: &'static str) -> (String, UnboundedReceiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!("http://{}", listener.local_addr().expect("an address"));
    let (tell, asked) = unbounded_channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.expect("a connection");
            let mut reader = BufReader::new(stream.try_clone().expect("a connection"));
            let mut first = String::new();
            reader.read_line(&mut first).expect("a request");
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).expect("a header");
                if header.trim().is_empty() {
                    break;
                }
            }
            let answer = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(answer.as_bytes()).expect("an answer");
            // Nobody listens once the test is over.
            let _ = tell.send(first.trim_end().to_owned());
        }
    });
    (url, asked)
}

async fn next(asked: &mut UnboundedReceiver<String>) -> String {
    let line = tokio::time::timeout(Duration::from_secs(30), asked.recv()).await;
    line.expect("a request in time").expect("a server")
}

// runs-here: the server listens on this computer only.
#[tokio::test]
async fn test_connection_asks_the_server_of_the_agent_for_its_version() {
    let computer = Computer::new();
    for name in ["kilo", "opencode"] {
        let (url, mut asked) = server(r#"{"healthy":true,"version":"1.2.3"}"#);
        let agent = computer.agents.get(name).expect("an agent");
        let remote = agent.remote_execution().expect("a server of its own");

        let status = remote
            .probe_server(AgentExecutionServer {
                url: Some(url),
                auth: AgentExecutionServerAuth::None,
            })
            .await
            .expect("no error");

        let status = serde_json::to_value(status).expect("a status");
        assert_eq!(
            status,
            json!({"reachable": true, "version": "1.2.3"}),
            "{name}"
        );
        assert_eq!(
            next(&mut asked).await,
            "GET /global/health HTTP/1.1",
            "{name}"
        );
    }
}

// runs-here: the server listens on this computer only.
#[tokio::test]
async fn a_session_made_for_a_start_that_never_happened_is_taken_off_the_server() {
    let computer = Computer::new();
    let (url, mut asked) = server("true");
    let target = ResolvedExecutionTarget {
        url,
        auth: AgentExecutionServerAuth::None,
        working_directory: Some("/work/my app".to_owned()),
    };

    computer.made.kilo.abandon_fresh_session("ses_1", &target);

    assert_eq!(
        next(&mut asked).await,
        "POST /session/ses_1/abort?directory=%2Fwork%2Fmy%20app HTTP/1.1"
    );
    assert_eq!(
        next(&mut asked).await,
        "DELETE /session/ses_1?directory=%2Fwork%2Fmy%20app HTTP/1.1"
    );

    // OpenCode takes nothing off its server: the next request is the one Kilo makes after it.
    let opencode = computer.agents.get("opencode").expect("an agent");
    opencode.abandon_fresh_session("ses_2", &target);
    computer.made.kilo.abandon_fresh_session("ses_3", &target);
    assert_eq!(
        next(&mut asked).await,
        "POST /session/ses_3/abort?directory=%2Fwork%2Fmy%20app HTTP/1.1"
    );
}

#[test]
fn a_start_that_failed_says_why_in_the_words_of_its_agent() {
    let computer = Computer::new();
    let kilo = &computer.made.kilo;
    let id = "ses_2349b5c91ffeKd6qajuUTR4clq";
    let gone = format!("Kilo\r\nError: Session not found: {id}\r\n");

    assert!(kilo.names_missing_conversation(&gone, id));
    assert!(!kilo.names_missing_conversation(&gone, "ses_other"));
    assert_eq!(
        kilo.describe_startup_failure(&gone).as_deref(),
        Some(
            "Kilo CLI found no session to resume (ses_2349b5c9). Its database was cleared or moved. \
             Move the task to To Do and back to start fresh."
        )
    );

    let help = "opencode [project]  start opencode tui\r\n\
                --agent  agent to use\r\n\
                Unknown argument: --standalone\r\n";
    assert_eq!(
        computer
            .made
            .opencode
            .describe_startup_failure(help)
            .as_deref(),
        Some(
            "This OpenCode is OpenCode 1, which does not take --standalone. Kangentic could not read \
             its version, so it started it as OpenCode 2."
        )
    );
}

// runs-here: the adapters read a temporary folder.
#[tokio::test]
async fn a_model_is_shown_by_the_name_its_agent_gives_it() {
    let computer = Computer::new();
    let home = computer.home();
    write(
        &home.join(".kimi-code").join("config.toml"),
        "[models.\"kimi-code/k3\"]\ndisplay_name = \"K3\"\n",
    );
    write(
        &home.join(".grok").join("models_cache.json"),
        r#"{"models":{"grok-4":{"info":{"name":"Grok 4"}}}}"#,
    );

    let kimi = computer.made.kimi.model_display_name("kimi-code/k3");
    let grok = computer.made.grok.model_display_name("grok-4");

    assert_eq!(kimi.as_deref(), Some("K3"));
    assert_eq!(grok.as_deref(), Some("Grok 4"));
}

// runs-here: the programs are played by a function.
#[tokio::test]
async fn codex_shows_a_model_by_the_name_its_list_gives() {
    let computer = Computer::with_programs(|line| {
        let stdout = if line.contains("app-server") {
            "{\"id\":1,\"result\":{}}\n\
             {\"id\":2,\"result\":{\"data\":[{\"model\":\"gpt-x\",\"displayName\":\"GPT X\"}]}}\n"
        } else {
            "--model <MODEL>"
        };
        Ok(
            kangentic_agent_common::utility_process::off_main_exec::ExecOutput {
                stdout: stdout.to_owned(),
                stderr: String::new(),
            },
        )
    });
    let codex = &computer.made.codex;
    assert_eq!(codex.model_display_name("gpt-x"), None);

    let found = codex.discover_capabilities("codex", false).await;
    found.expect("no error");

    assert_eq!(codex.model_display_name("gpt-x").as_deref(), Some("GPT X"));
}

// runs-here: the programs are played by a function.
#[tokio::test]
async fn an_antigravity_answer_session_starts_with_the_chosen_model_and_effort() {
    let computer = Computer::with_programs(|_| {
        Ok(
            kangentic_agent_common::utility_process::off_main_exec::ExecOutput {
                stdout: String::new(),
                stderr: String::new(),
            },
        )
    });
    let cwd = text(&computer.beside_home("project"));

    let session = computer
        .made
        .antigravity
        .open_answer_session(AnswerSessionInput {
            cli_path: "agy".to_owned(),
            cwd: cwd.clone(),
            run_directory: cwd.clone(),
            model: Some("gemini-x".to_owned()),
            effort: Some("high".to_owned()),
            retrieval: None,
            account_env: indexmap::IndexMap::new(),
        });

    assert!(session.expect("antigravity answers").is_ok());
    let runs = computer.runs();
    let line = &runs.first().expect("a program").line;
    assert!(
        line.ends_with(
            "--mode plan --input-format stream-json --output-format stream-json \
             --model gemini-x --effort high --print="
        ),
        "{line}"
    );
    assert_eq!(runs[0].cwd.as_deref(), Some(cwd.as_str()));
}

// runs-here: the adapter reads a temporary folder.
#[tokio::test]
async fn a_fork_that_took_no_turn_is_resumed_by_the_conversation_it_continued() {
    let computer = Computer::new();
    let projects = computer.home().join(".claude").join("projects");
    let folder = projects.join("elsewhere");
    let moved = "8c4cb30b-352c-4d33-ba24-3c53324bfd49";
    let original = "6e21471d-887a-42d3-97d3-fcfedac9dd51";
    write(
        &folder.join(format!("{moved}.jsonl")),
        &lines(&[
            json!({"type": "ai-title", "aiTitle": "Background resume rig", "sessionId": moved}),
            json!({"type": "agent-name", "agentName": "Background resume rig", "sessionId": moved}),
        ]),
    );
    write(
        &folder.join(format!("{original}.jsonl")),
        &lines(&[
            json!({"type": "user", "sessionId": original,
                   "message": {"role": "user", "content": "Reply with the single word ok."}}),
            json!({"type": "assistant", "sessionId": original,
                   "message": {"role": "assistant", "content": [{"type": "text", "text": "ok"}]}}),
            json!({"type": "continued-in", "continuedInSessionId": moved,
                   "timestamp": "2026-10-31T22:45:31.000Z"}),
        ]),
    );
    let cwd = text(&computer.beside_home("project"));

    let asked = computer
        .made
        .claude
        .resolve_resumable_session_id(Conversation::new(moved, cwd));
    let resumed = asked.expect("claude names one").await.expect("no error");

    assert_eq!(resumed, original);
}

// runs-here: the adapter reads a temporary folder.
#[tokio::test]
async fn claude_takes_a_typed_setting_as_read_only_from_its_own_record_of_the_command() {
    /// 2026-01-01T00:00:00.000Z
    const SENT_AT: i64 = 1_767_225_600_000;
    let computer = Computer::new();
    let cwd = text(&computer.beside_home("project"));
    // The path Claude reports counts only when it is this conversation's own file in a folder of projects.
    let projects = computer.beside_home("claude").join("projects");
    let file = projects.join("a-project").join("c-1.jsonl");
    write(
        &file,
        &lines(&[
            json!({"type": "queue-operation", "operation": "enqueue", "content": "/effort xhigh",
                   "timestamp": "2026-01-01T00:00:00.010Z"}),
            json!({"type": "system", "timestamp": "2026-01-01T00:00:00.010Z",
                   "content": "<command-name>/model</command-name>\n<command-args>opus</command-args>"}),
        ]),
    );
    let verifier = computer
        .made
        .claude
        .submission_verifier(SubmissionContextType::CommandInjection)
        .expect("a verifier");
    let typed = |command: &str| -> SubmissionContext {
        let context: Value = json!({
            "type": "command-injection", "text": command, "agentSessionId": "c-1", "cwd": cwd,
            "transcriptPath": text(&file), "sentAt": SENT_AT, "mode": "command-match",
        });
        serde_json::from_value(context).expect("a context")
    };

    assert!(verifier(typed("/model opus")).await.expect("no error"));
    // Claude took the text, which does not say that it read it as the command.
    assert!(!verifier(typed("/effort xhigh")).await.expect("no error"));
    // A paste is told by the prompt hook, so no record is looked for.
    assert!(!verifier(SubmissionContext::Paste).await.expect("no error"));
}

#[test]
fn the_token_of_the_apps_server_stays_out_of_a_log() {
    let address = McpServerAddress {
        base_url: "http://127.0.0.1:5000/mcp".to_owned(),
        token: "made-up-token".to_owned(),
    };

    let shown = format!("{address:?}");

    assert!(shown.contains("http://127.0.0.1:5000/mcp"), "{shown}");
    assert!(!shown.contains("made-up-token"), "{shown}");
}

// runs-here: a function plays the terminal, and none opens.
#[tokio::test]
async fn antigravity_names_a_task_with_the_chosen_model_and_effort() {
    let computer = Computer::new();
    let asked = Arc::<Mutex<Vec<PtyArguments>>>::default();
    let told = Arc::clone(&asked);
    computer.off_main.set_pty_spawner(Some(Arc::new(
        move |_: &str, arguments: &PtyArguments, _: &OffMainPtyOptions| {
            told.lock().expect("the list").push(arguments.clone());
            Box::pin(async { Err(PtyError::Failed("no terminal".to_owned())) })
        },
    )));
    let agent = computer.agents.get("antigravity").expect("an agent");

    let answer = agent
        .summarize(AnswerRequest {
            prompt: "What is blue?".to_owned(),
            cli_path: "/cli/agent".to_owned(),
            model: Some("gemini-x".to_owned()),
            effort: Some("high".to_owned()),
            ..AnswerRequest::default()
        })
        .expect("it names tasks")
        .await;

    assert!(answer.is_err());
    let asked = asked.lock().expect("the list");
    let [PtyArguments::List(arguments)] = asked.as_slice() else {
        panic!("{asked:?}");
    };
    assert_eq!(arguments[0], "-p");
    assert!(arguments[1].contains("What is blue?"), "{arguments:?}");
    assert_eq!(
        arguments[2..],
        [
            "--output-format",
            "json",
            "--model",
            "gemini-x",
            "--effort",
            "high"
        ]
    );
}
