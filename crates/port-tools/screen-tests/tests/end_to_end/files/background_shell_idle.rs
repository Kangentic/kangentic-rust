//! An agent that waits for a command in the background still works. A person who sees its card as idle takes it for done, and the
//! program can pause it for that and end the command with it.
//!
//! Claude ends its turn as soon as such a command runs, so the end of a turn alone says nothing. The mock writes what the hooks of
//! Claude would, and starts a real shell that lives beside it.
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::agents::{Desk, write_event};
use crate::expect::poll;
use crate::page::Page;
use crate::processes::{end_group, is_running, leads_a_group};
use crate::runner::{File, shared};
use crate::sessions::{activity, wait_for_task_scrollback};
use crate::steps::{pause, set_timeout};

pub const FILE: File = File::sharing(&[
    (
        "Background-shell idle bug -- positive control (bg Bash + live detached child) > activity stays thinking (not idle) while detached bg shell is alive",
        works_while_its_shell_lives,
    ),
    (
        "Background-shell idle bug -- positive control (bg Bash + live detached child) > deferred idle emits after a background_shell_end drops the counter to zero",
        is_idle_after_the_shell_was_ended,
    ),
    (
        "Background-shell idle bug -- negative control (no detached child) > well-formed cycle with no detached child reaches idle (must pass both before and after fix)",
        is_idle_without_a_shell,
    ),
]);

/// How long a session is watched that has to go on working. The program looks at the shells every two seconds, and a wrong answer
/// would come within two looks.
const WATCHED: Duration = Duration::from_secs(5);
/// The time between two looks. One look at the end would miss a mark that changed and came back.
const BETWEEN_LOOKS: u64 = 250;
/// How long the shell lives, in milliseconds: longer than any case, because its real end would be a real idle.
const LIFE_OF_THE_SHELL: &str = "60000";

/// A program whose agents each leave a shell in the background.
struct WithShells(Desk);

impl Drop for WithShells {
    /// The shells can outlive their agents. The folders that name them go when the program closes, so they end before it does.
    fn drop(&mut self) {
        let Ok(folders) = fs::read_dir(self.0.project.path().join(".kangentic/sessions")) else {
            return;
        };
        for folder in folders.flatten() {
            // The mock starts each shell as the first of a group. Another process that got the number of one that ended is rarely that.
            if let Some(shell) = shell_in(&folder.path()).filter(|shell| leads_a_group(*shell)) {
                end_group(shell);
            }
        }
    }
}

/// The shell whose number the mock wrote down. It writes -1 when none started, and that is no number of a process.
fn shell_in(folder: &Path) -> Option<u32> {
    let text = fs::read_to_string(folder.join("bg-shell.pid")).ok()?;
    text.trim().parse().ok().filter(|process| *process > 1)
}

/// Waits until the mock has started its shell, and gives back its number.
fn wait_for_shell(folder: &Path) -> u32 {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(shell) = shell_in(folder) {
            return shell;
        }
        if Instant::now() > end {
            let said = fs::read_to_string(folder.join("bg-shell.diag"));
            panic!("the mock started no shell. It says: {said:?}");
        }
        pause(100);
    }
}

fn with_shells() -> Rc<WithShells> {
    shared(|| {
        WithShells(Desk::start_with(
            "background-shell-idle",
            &["claude"],
            "default",
            &[
                ("MOCK_CLAUDE_BACKGROUND_BASH", "1"),
                ("MOCK_CLAUDE_BG_SHELL_LIFETIME_MS", LIFE_OF_THE_SHELL),
            ],
        ))
    })
}

/// Starts the agent of a new task, and gives back its session once the agent has said its first words.
fn start(desk: &Desk, title: &str, description: &str) -> String {
    let task = desk.plan(title, description);
    wait_for_task_scrollback(&desk.page, &task, "MOCK_CLAUDE_SESSION:", 15_000).session
}

/// What this session does. Others of the same program can do something else.
fn activity_of(page: &Page, session: &str) -> Option<String> {
    activity(page).remove(session)
}

/// Looks again and again, and gives back the first answer that is not `thinking`. Without one it gives back `thinking`.
fn activity_while_watched(page: &Page, session: &str) -> Option<String> {
    let end = Instant::now() + WATCHED;
    while Instant::now() < end {
        let now = activity_of(page, session);
        if now.as_deref() != Some("thinking") {
            return now;
        }
        pause(BETWEEN_LOOKS);
    }
    Some("thinking".to_owned())
}

/// Without these events in the file a case has looked at nothing.
fn require_events(file: &Path, kinds: &[&str]) {
    let text = fs::read_to_string(file).expect("the file of events");
    let events: Vec<Value> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("an event in JSON"))
        .collect();
    for kind in kinds {
        if !events.iter().any(|event| event["type"] == *kind) {
            panic!("no {kind} in {}", file.display());
        }
    }
}

fn works_while_its_shell_lives() {
    let running = with_shells();
    let desk = &running.0;
    let page = &desk.page;
    let session = start(
        desk,
        "Shell that lives",
        "Starts a command in the background",
    );
    let folder = desk.session_folder(&session);
    let shell = wait_for_shell(&folder);

    // The turn of the agent has ended by now.
    poll(|| activity_of(page, &session))
        .timeout(10_000)
        .to_be(Some("thinking".to_owned()));
    assert_eq!(
        activity_while_watched(page, &session).as_deref(),
        Some("thinking"),
        "the session stopped working while its shell lived"
    );
    // Without this the shell could have ended early, and nothing was shown.
    assert!(is_running(shell));
    require_events(
        &folder.join("events.jsonl"),
        &["background_shell_start", "tool_end", "idle"],
    );
}

fn is_idle_after_the_shell_was_ended() {
    let running = with_shells();
    let desk = &running.0;
    let page = &desk.page;
    let session = start(desk, "Shell that is ended", "Ends its command again");

    poll(|| activity_of(page, &session))
        .timeout(10_000)
        .to_be(Some("thinking".to_owned()));
    // What the hook writes when the agent ends the command itself.
    write_event(
        &desk.session_folder(&session).join("events.jsonl"),
        json!({ "type": "background_shell_end", "tool": "KillBash" }),
    );
    poll(|| activity_of(page, &session))
        .timeout(5_000)
        .to_be(Some("idle".to_owned()));
}

fn is_idle_without_a_shell() {
    set_timeout(90_000);
    let desk = Desk::start("background-shell-idle-without", &["claude"], "default");
    let page = &desk.page;
    let session = start(&desk, "Turn without a shell", "Ends as each turn does");
    let events = desk.session_folder(&session).join("events.jsonl");

    write_event(&events, json!({ "type": "tool_start", "tool": "Bash" }));
    write_event(&events, json!({ "type": "tool_end", "tool": "Bash" }));
    write_event(&events, json!({ "type": "idle" }));
    poll(|| activity_of(page, &session))
        .timeout(5_000)
        .to_be(Some("idle".to_owned()));
    require_events(&events, &["tool_start", "tool_end", "idle"]);
}
