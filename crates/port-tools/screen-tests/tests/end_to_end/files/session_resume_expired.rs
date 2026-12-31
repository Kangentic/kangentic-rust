//! Claude deletes its old conversations. A task whose conversation is gone starts a new one, with a recap as its prompt, because
//! `--resume` would only say that there is none and leave a bare shell.
//!
//! The mock has no status line, so the test writes what Claude's would: turns, and a transcript that is no longer in its folder.
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use serde_json::json;

use crate::agents::Desk;
use crate::board::{column_id, done_column, move_task, unarchive};
use crate::counted::present;
use crate::expect::poll;
use crate::runner::{File, shared};
use crate::sessions::{
    scrollback, sessions_of, usage, wait_for_task_session, wait_for_task_to_stop,
};
use crate::steps::set_timeout;
use crate::terminal_text::{conversations, flat};

pub const FILE: File = File::sharing(&[
    (
        "Claude Agent: a resume of a deleted conversation starts fresh from a recap > unarchiving into Planning starts a new session whose prompt is the recap",
        starts_from_a_recap,
    ),
    (
        "Claude Agent: a resume of a deleted conversation starts fresh from a recap > decides from the session row once the session folder is gone, as after a quit",
        needs_no_folder,
    ),
]);

const NEW: &str = "MOCK_CLAUDE_SESSION:";
const PROMPT: &str = "MOCK_CLAUDE_PROMPT:";
const SETTINGS: &str = "MOCK_CLAUDE_SETTINGS:";

fn desk() -> Rc<Desk> {
    shared(|| Desk::start("session-resume-expired", &["claude"], "default"))
}

/// The first run of a task.
struct First {
    task: String,
    session: String,
    conversation: String,
}

fn first_run(desk: &Desk, title: &str, description: &str) -> First {
    let page = &desk.page;
    let task = desk.plan(title, description);
    let session = wait_for_task_session(page, &task, 15_000);
    let shown = poll(|| conversations(&flat(&scrollback(page, &session)), NEW))
        .timeout(30_000)
        .until(|shown| !shown.is_empty());
    First {
        conversation: present(shown.into_iter().next(), "conversation"),
        task,
        session,
    }
}

/// Writes a status that names a transcript nobody has, below a folder of projects that is there. Gives back the transcript's path.
fn write_status(desk: &Desk, first: &First, projects: &str, tokens: u32) -> PathBuf {
    let projects = desk.project.path().join(projects);
    fs::create_dir_all(projects.join("-some-other-project")).expect("a folder of projects");
    let transcript = projects
        .join("-deleted-project")
        .join(format!("{}.jsonl", first.conversation));
    let folder = desk.session_folder(&first.session);
    fs::create_dir_all(&folder).expect("the session's folder");
    let status = json!({
        "session_id": first.conversation,
        "transcript_path": transcript,
        "model": { "id": "claude-opus-4-8", "display_name": "Opus 4.8" },
        "cost": { "total_cost_usd": 1.25, "total_duration_ms": 90_000, "total_api_duration_ms": 60_000 },
        "context_window": {
            "total_input_tokens": tokens,
            "total_output_tokens": 3_100,
            "context_window_size": 200_000,
            "current_usage": {
                "input_tokens": tokens,
                "output_tokens": 3_100,
                "cache_read_input_tokens": 0,
                "cache_creation_input_tokens": 0,
            },
            "used_percentage": 27,
        },
    });
    fs::write(folder.join("status.json"), status.to_string()).expect("a status");
    transcript
}

fn move_to_done(desk: &Desk, first: &First) {
    move_task(&desk.page, &first.task, &done_column(&desk.page));
    wait_for_task_to_stop(&desk.page, &first.task, 15_000);
}

/// What a session's own run said. Its terminal can begin with the words of the run before, and only the line about its settings names
/// the session.
fn own_run<'a>(shown: &'a str, session: &str) -> &'a str {
    let is_own = |place: &usize| {
        let line = &shown[place + SETTINGS.len()..];
        let line = line.split("MOCK_CLAUDE_").next().unwrap_or(line);
        line.replace('\\', "/")
            .contains(&format!("sessions/{session}/settings.json"))
    };
    let mut places = shown.match_indices(SETTINGS).map(|(place, _)| place);
    places.find(is_own).map_or("", |place| &shown[place..])
}

/// What the mock got as its prompt. The shell shows the line that starts it too, so only what the mock says counts.
fn prompt(run: &str) -> &str {
    run.find(PROMPT).map_or("", |place| &run[place..])
}

/// The terminal of the run that began with the recap.
struct Second {
    shown: String,
    session: String,
}

impl Second {
    fn own_run(&self) -> &str {
        own_run(&self.shown, &self.session)
    }
}

fn wait_for_recap(desk: &Desk, first: &First) -> Second {
    let look = || {
        let mut rows = sessions_of(&desk.page, &first.task);
        rows.retain(|row| row.id != first.session);
        let session = rows.pop()?.id;
        let shown = flat(&scrollback(&desk.page, &session));
        Some(Second { shown, session })
    };
    let has_recap = |second: &Second| prompt(second.own_run()).contains(&flat("no longer has it"));
    let mut found = None;
    poll(|| {
        found = look().filter(has_recap);
        found.is_some()
    })
    .timeout(30_000)
    .to_be(true);
    found.expect("the run that the poll saw")
}

/// Claims that the second run has a conversation of its own.
fn expect_a_new_one(second: &Second, first: &First) {
    let own = conversations(second.own_run(), NEW).into_iter().next();
    assert_ne!(
        present(own, "conversation of the new run"),
        first.conversation
    );
    let resumed = format!("MOCK_CLAUDE_RESUMED:{}", first.conversation);
    assert!(!second.shown.contains(&resumed));
}

fn starts_from_a_recap() {
    set_timeout(135_000);
    let desk = desk();
    let first = first_run(&desk, "Expired", "Fix the login redirect");
    move_to_done(&desk, &first);
    write_status(&desk, &first, "claude-projects", 52_000);
    unarchive(&desk.page, &first.task, &column_id(&desk.page, "Planning"));

    let second = wait_for_recap(&desk, &first);
    expect_a_new_one(&second, &first);
    let run = second.own_run();
    assert!(!run.contains(&format!("{NEW}{}", first.conversation)));
    // The recap says where the new agent can read the old conversation.
    let wanted = flat(&format!("passing sessionId {}", first.conversation));
    assert!(prompt(run).contains(&wanted), "{run}");
}

fn needs_no_folder() {
    set_timeout(135_000);
    let desk = desk();
    let first = first_run(&desk, "Row without a folder", "Fix the logout redirect");
    let transcript = write_status(&desk, &first, "claude-projects-row", 30_000);
    // The program has read it.
    poll(|| {
        let usage = usage(&desk.page).remove(&first.session)?;
        Some(PathBuf::from(usage["transcriptPath"].as_str()?))
    })
    .timeout(10_000)
    .to_be(Some(transcript));
    move_to_done(&desk, &first);
    // As a quit does. What the check needs is in the database by now.
    fs::remove_dir_all(desk.session_folder(&first.session)).expect("the folder goes");
    unarchive(&desk.page, &first.task, &column_id(&desk.page, "Planning"));

    let second = wait_for_recap(&desk, &first);
    expect_a_new_one(&second, &first);
}
