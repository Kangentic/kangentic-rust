//! Where each agent keeps its conversations on a host.

use std::sync::{Arc, Mutex};

use kangentic_agent_core::transcripts::on_hosts::HostTranscripts;
use kangentic_remote_hosts::error::Result;
use kangentic_remote_hosts::sessions::remote_session_relay::{
    ProgramAnswer, RemoteProgramRunner, TranscriptRequest,
};
use kangentic_remote_link::Later;
use kangentic_shared_types::RemoteTranscriptFile;
use serde_json::json;

use super::computer::Computer;

const CONVERSATION: &str = "11111111-2222-4333-8444-555555555555";
/// An id as OpenCode makes them. It answers for no other.
const OF_OPENCODE: &str = "ses_2349b5c91ffeKd6qajuUTR4clq";

/// The agents, asked for a session in `/srv/work` of a host. The host's home is copied to `/mirror`.
fn asked() -> (Arc<HostTranscripts>, TranscriptRequest) {
    let cli_target = json!({
        "kind": "ssh", "hostId": "host-a", "home": "/home/dev", "shellName": "bash", "localHome": "/mirror",
        "roots": [{ "local": "/shell", "host": "/srv/work" }],
    });
    let request = TranscriptRequest {
        cwd: "/shell".to_owned(),
        cli_target: serde_json::from_value(cli_target).unwrap(),
        session_directory: "/shell/.kangentic/sessions/s".to_owned(),
    };
    (Computer::new().made.on_hosts, request)
}

/// A program runner for the agents that ask the host nothing.
fn runs_nothing() -> RemoteProgramRunner {
    Arc::new(|file, _| panic!("{file} was asked for"))
}

fn slashes(path: &str) -> String {
    path.replace('\\', "/")
}

/// Each name has to lead to that agent's own files. Another one's are read as an empty conversation.
#[tokio::test]
async fn each_agent_names_its_own_conversations_on_a_host() {
    let (known, request) = asked();
    assert_eq!(known.len(), 13);
    assert!(!known.contains_key("ollama"), "it keeps none");

    let of_claude = known["claude"].remote_transcript_files(CONVERSATION, &request);
    let [RemoteTranscriptFile::Path(path)] = &of_claude[..] else {
        panic!("one path, not {of_claude:?}");
    };
    let expected = format!("/mirror/.claude/projects/-srv-work/{CONVERSATION}.jsonl");
    assert_eq!(slashes(path), expected);
    for (name, folder) in [
        ("aider", "/shell/.aider.chat.history."),
        ("antigravity", "/mirror/.gemini/antigravity"),
        (
            "copilot",
            "/shell/.kangentic/sessions/s/copilot-config/session-state/",
        ),
        ("cursor", "/mirror/.cursor/"),
        ("droid", "/mirror/.factory/"),
        ("grok", "/mirror/.grok/"),
        ("qwen", "/mirror/.qwen/"),
    ] {
        let found = known[name].remote_transcript_files(CONVERSATION, &request);
        assert!(!found.is_empty(), "{name}");
        for file in &found {
            let RemoteTranscriptFile::Path(path) = file else {
                panic!("{name} knows its path: {file:?}");
            };
            let path = slashes(path);
            assert!(path.starts_with(folder), "{name}: {path}");
            assert!(path.contains(CONVERSATION), "{name}: {path}");
        }
    }
    // Only the host knows the time in these names.
    for (name, folder) in [("codex", "/mirror/.codex/"), ("gemini", "/mirror/.gemini/")] {
        let found = known[name].remote_transcript_files(CONVERSATION, &request);
        assert!(!found.is_empty(), "{name}");
        for file in &found {
            let RemoteTranscriptFile::RemoteTranscriptSearch(search) = file else {
                panic!("{name} searches: {file:?}");
            };
            let directory = slashes(&search.directory);
            assert!(directory.starts_with(folder), "{name}: {directory}");
        }
    }

    let with_index: Vec<&String> = known
        .iter()
        .filter(|(_, reads)| reads.remote_transcript_index(&request).is_some())
        .map(|(name, _)| name)
        .collect();
    assert_eq!(with_index, ["kimi"]);
    let index = known["kimi"].remote_transcript_index(&request).unwrap();
    assert_eq!(
        slashes(&index.path),
        "/mirror/.kimi-code/session_index.jsonl"
    );
    assert_eq!(index.folder, "/srv/work");
}

/// Two agents keep their conversations in a database, so the host has to write them out first.
#[tokio::test]
async fn an_agent_with_a_database_has_its_conversation_exported_on_the_host() {
    let (known, request) = asked();
    let mut exports: Vec<&String> = known
        .iter()
        .filter(|(_, reads)| reads.exports_transcripts())
        .map(|(name, _)| name)
        .collect();
    exports.sort();
    assert_eq!(exports, ["goose", "opencode"]);

    let export = |name: &str, id: &str, run| {
        known[name].remote_transcript_snapshot(id.to_owned(), &request, run)
    };
    let of_claude = export("claude", CONVERSATION, runs_nothing()).await;
    assert_eq!(of_claude.unwrap(), None);

    let goose = export("goose", CONVERSATION, runs_nothing()).await;
    let goose = goose.unwrap().unwrap();
    let args = [
        "session",
        "export",
        "--name",
        CONVERSATION,
        "--format",
        "json",
    ];
    assert_eq!(
        (goose.file.as_str(), &goose.args[..]),
        ("goose", &args.map(str::to_owned)[..])
    );
    assert_eq!(goose.cwd, "/srv/work");
    let copy = format!("/mirror/.kangentic/transcripts/goose/{CONVERSATION}.json");
    assert_eq!(slashes(&goose.local_path), copy);

    // Its two versions export in two ways, so the host is asked which one it has.
    let programs = Arc::new(Mutex::new(Vec::new()));
    let run: RemoteProgramRunner = Arc::new({
        let programs = Arc::clone(&programs);
        move |file: String, args: Vec<String>| -> Later<Result<ProgramAnswer>> {
            programs.lock().unwrap().push((file, args));
            let answer = ProgramAnswer {
                code: Some(0),
                stdout: "1.19.5".to_owned(),
            };
            Box::pin(std::future::ready(Ok(answer)))
        }
    });
    let opencode = export("opencode", OF_OPENCODE, run).await.unwrap().unwrap();
    let version = ("opencode".to_owned(), vec!["--version".to_owned()]);
    assert_eq!(*programs.lock().unwrap(), [version]);
    assert_eq!(opencode.args, ["export", OF_OPENCODE, "--pure"]);
    let copy = format!("/mirror/.kangentic/transcripts/opencode/{OF_OPENCODE}.json");
    assert_eq!(slashes(&opencode.local_path), copy);
}
