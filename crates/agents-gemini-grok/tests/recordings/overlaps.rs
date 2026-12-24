//! What two threads do to the same files. The original does each of these things in one go, so nothing else happens
//! in the middle of one.

use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use kangentic_agents_gemini_grok::gemini::{GeminiAdapter, GeminiUsageCursors};
use kangentic_agents_gemini_grok::grok::GrokAdapter;
use kangentic_agents_gemini_grok::{AnswerOptions, Retrieval, SpawnCommandOptions};
use kangentic_shared_types::PermissionMode;
use serde_json::{Value, json};

use crate::computer::{Computer, LINUX, Printed};
use crate::fake_disk::FakeDisk;
use crate::finish;

const OLD: &str = "/work/old-project";
const NEW: &str = "/work/new-project";
const WORKTREE: &str = "/work/app/.kangentic/worktrees/task";

fn computer() -> Computer {
    Computer::new(LINUX, FakeDisk::default())
}

/// Starts `meanwhile` on a thread of its own in the middle of `work`: right before the disk answers this call. Says
/// whether it ended before `work` did, and answers once both have.
fn overtakes(
    disk: &FakeDisk,
    (call, path): (&'static str, &str),
    work: impl FnOnce(),
    meanwhile: impl FnOnce() + Send + 'static,
) -> bool {
    let (tell, told) = mpsc::channel();
    disk.before(call, path, move || {
        let (end, ended) = mpsc::channel();
        let thread = thread::spawn(move || {
            meanwhile();
            // Nobody listens any more when it had to wait.
            let _ = end.send(());
        });
        let is_first = ended.recv_timeout(Duration::from_millis(50)).is_ok();
        tell.send((is_first, thread)).unwrap();
    });
    work();
    let (is_first, thread) = told.try_recv().unwrap();
    thread.join().unwrap();
    is_first
}

fn session(id: &str, cwd: &str) -> SpawnCommandOptions {
    let mut options = SpawnCommandOptions::new("/usr/bin/agent", cwd, PermissionMode::Default);
    options.events_output_path = Some(format!("{cwd}/.kangentic/sessions/{id}/events.jsonl"));
    options.pty_session_id = Some(id.to_owned());
    options
}

#[test]
fn keeps_the_gemini_hooks_of_a_starting_session_when_another_ends() {
    let computer = computer();
    let disk = &computer.disk;

    let gemini = Arc::new(GeminiAdapter::new(computer.services()));
    let settings = "/p/.gemini/settings.json";
    gemini.build_command(&session("a", "/p")).unwrap();
    let (starting, ending) = (Arc::clone(&gemini), Arc::clone(&gemini));
    let start = move || drop(starting.build_command(&session("b", "/p")).unwrap());
    let end = move || ending.remove_hooks("/p", Some("a"));
    assert!(!overtakes(disk, ("write", settings), start, end));
    assert!(disk.files()[settings].contains("SessionStart"));
    gemini.remove_hooks("/p", Some("b"));
    assert!(!disk.files().contains_key(settings));
}

#[test]
fn keeps_the_grok_hooks_of_a_starting_session_when_another_ends() {
    let computer = computer();
    let disk = &computer.disk;
    let grok = Arc::new(GrokAdapter::new(computer.services()));
    let hooks = "/p/.grok/hooks/kangentic.json";
    grok.build_command(&session("a", "/p")).unwrap();
    let (starting, ending) = (Arc::clone(&grok), Arc::clone(&grok));
    let start = move || drop(starting.build_command(&session("b", "/p")).unwrap());
    let end = move || ending.remove_hooks("/p", Some("a"));
    assert!(!overtakes(disk, ("write", hooks), start, end));
    assert!(disk.files().contains_key(hooks));
    grok.remove_hooks("/p", Some("b"));
    assert!(!disk.files().contains_key(hooks));
}

/// A question writes the same config a session of the folder does.
#[test]
fn writes_the_config_of_a_question_in_one_go() {
    let computer = computer();
    let _started = computer.print_from_cli(Printed::default());
    let grok = Arc::new(GrokAdapter::new(computer.services()));
    grok.build_command(&session("a", "/answers")).unwrap();
    let (asking, ending) = (Arc::clone(&grok), Arc::clone(&grok));
    let ask = move || {
        let retrieval = Retrieval {
            url: "http://127.0.0.1:4100/mcp/p/answer-1".to_owned(),
            token: "secret".to_owned(),
        };
        let options = AnswerOptions {
            retrieval: Some(retrieval),
            ..AnswerOptions::default()
        };
        // The CLI prints nothing, so there is no answer.
        let answer = asking.answer_from_context("Why?", "/usr/bin/grok", "/answers", options);
        assert!(finish(answer).is_err());
    };
    let end = move || ending.remove_hooks("/answers", Some("a"));
    let config = ("read", "/answers/.grok/config.toml");
    assert!(!overtakes(&computer.disk, config, ask, end));
}

#[test]
fn keeps_the_gemini_trust_of_a_folder_while_a_project_moves() {
    let computer = computer();
    let disk = &computer.disk;

    let trusted = "/home/dev/.gemini/trustedFolders.json";
    disk.put(trusted, json!({ OLD: "TRUST_FOLDER" }).to_string());
    let gemini = Arc::new(GeminiAdapter::new(computer.services()));
    let (starting, moving) = (Arc::clone(&gemini), Arc::clone(&gemini));
    let trust = move || finish(starting.ensure_trust(WORKTREE, None));
    let relocate = move || moving.on_project_relocated(OLD, NEW);
    assert!(!overtakes(disk, ("read", trusted), trust, relocate));
    let entries: Value = serde_json::from_str(&disk.files()[trusted]).unwrap();
    assert_eq!(entries, json!({ NEW: "TRUST_FOLDER", WORKTREE: "TRUST_FOLDER" }));
}

#[test]
fn keeps_the_grok_trust_of_a_folder_while_a_project_moves() {
    let computer = computer();
    let disk = &computer.disk;
    let trusted = "/home/dev/.grok/trusted_folders.toml";
    disk.put(trusted, format!("[folders.'{OLD}']\ntrusted = true\n"));
    let grok = Arc::new(GrokAdapter::new(computer.services()));
    let (starting, moving) = (Arc::clone(&grok), Arc::clone(&grok));
    let trust = move || finish(starting.ensure_trust(WORKTREE, None));
    let relocate = move || moving.on_project_relocated(OLD, NEW);
    assert!(!overtakes(disk, ("read", trusted), trust, relocate));
    let tables = &disk.files()[trusted];
    for folder in [NEW, WORKTREE] {
        assert!(tables.contains(&format!("[folders.'{folder}']")), "{tables}");
    }
    assert!(!tables.contains(OLD), "{tables}");
}

/// `withCursor`: two reads of one chat come after one another, the first two included.
#[test]
fn reads_a_chat_once_for_two_at_a_time() {
    let computer = computer();
    let path = "/s/chat.jsonl";
    let answer = json!({ "type": "gemini", "tokens": { "input": 5, "output": 2, "cached": 0 } });
    computer.disk.put(path, format!("{answer}\n"));
    let cursors = Arc::new(GeminiUsageCursors::new());
    let (first, second) = (Arc::clone(&cursors), Arc::clone(&cursors));
    let (one, other) = (computer.machine.clone(), computer.machine.clone());
    let read = move || assert!(first.usage(&one, path).is_some());
    let read_again = move || assert!(second.usage(&other, path).is_some());
    assert!(!overtakes(&computer.disk, ("read", path), read, read_again));
    let usage = json!(cursors.usage(&computer.machine, path));
    assert_eq!(usage, json!({ "inputTokens": 5, "outputTokens": 2 }));
}
