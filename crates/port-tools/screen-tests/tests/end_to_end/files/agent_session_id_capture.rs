//! An agent that names its conversation itself gets that name again when its task comes back, wherever the agent wrote it: Codex and
//! Droid in a file of theirs, OpenCode in the terminal, and Kimi in its index of sessions when its welcome box does not say it.
//!
//! Each mock leaves out the other places where its agent would say the name. Agents that say it in the usual way are in
//! `agent_session_resume`, and those that take a name from the program are there and in `agents_resume_whole`.
use std::fs;
use std::rc::Rc;

use serde_json::{Value, json};

use crate::agents::Desk;
use crate::board::{column_id, done_column, move_task, set_default_agent, unarchive};
use crate::expect::poll;
use crate::runner::{File, shared};
use crate::sessions::{
    wait_for_conversation, wait_for_task_scrollback, wait_for_task_session, wait_for_task_to_stop,
    words_of_task,
};
use crate::terminal_text::id_after;

pub const FILE: File = File::sharing(&[
    (
        "Agent session-ID capture pipeline > Codex: planted rollout JSONL is captured and used on resume",
        codex,
    ),
    (
        "Agent session-ID capture pipeline > Droid: filesystem scanner picks up the session ID for resume",
        droid,
    ),
    (
        "Agent session-ID capture pipeline > OpenCode: PTY-emitted session ID is captured and used on resume",
        opencode,
    ),
    (
        "Agent session-ID capture pipeline > Kimi: filesystem fallback captures the session ID when the banner is suppressed",
        kimi,
    ),
]);

const CODEX_ID: &str = "aaaa1111-bbbb-cccc-dddd-eeeeeeeeeeee";
const OPENCODE_ID: &str = "ses_2349b5c91ffeKd6qajuUTR4clq";

fn desk() -> Rc<Desk> {
    shared(|| {
        let environment = [
            ("MOCK_CODEX_NO_HEADER", "1"),
            ("MOCK_CODEX_NO_ROLLOUT", "1"),
            ("MOCK_KIMI_NO_BANNER", "1"),
        ];
        let agents = ["codex", "droid", "kimi", "opencode"];
        Desk::start_with(
            "agent-session-id-capture",
            &agents,
            "acceptEdits",
            &environment,
        )
    })
}

/// Writes the file that Codex would, below the home that this program gave it.
fn write_rollout(desk: &Desk) {
    let now: String = desk
        .page
        .read("() => new Date().toISOString()", Value::Null);
    let folder = desk
        .data
        .path()
        .join("codex-home/sessions")
        .join(now[..10].replace('-', "/"));
    fs::create_dir_all(&folder).expect("the folder of today");
    let time = now.replace([':', '.'], "-").replace('Z', "");
    let first = json!({
        "timestamp": now,
        "type": "session_meta",
        "payload": {
            "id": CODEX_ID,
            "cli_version": "0.118.0",
            "cwd": desk.project.path(),
            "timestamp": now,
        },
    });
    let file = folder.join(format!("rollout-{time}-{CODEX_ID}.jsonl"));
    fs::write(file, format!("{first}\n")).expect("a rollout");
}

/// Has a task go to Done and back, and claims that its agent goes on with the conversation it had. `named` finds that in the first run.
fn comes_back(agent: &str, named: impl FnOnce(&Desk, &str) -> String) {
    let desk = desk();
    let page = &desk.page;
    let mock = format!("MOCK_{}", agent.to_uppercase());
    set_default_agent(page, agent);
    let task = desk.plan(
        &format!("Capture of {agent}"),
        &format!("Capture pipeline for {agent}"),
    );
    let marker = format!("{mock}_SESSION:");
    let text = wait_for_task_scrollback(page, &task, &marker, 15_000).text;
    let conversation = named(&desk, &text);
    // The program has read it by then.
    wait_for_conversation(page, &task, &conversation, 15_000);

    let done = done_column(page);
    move_task(page, &task, &done);
    wait_for_task_to_stop(page, &task, 15_000);
    unarchive(page, &task, &column_id(page, "Planning"));
    wait_for_task_session(page, &task, 15_000);
    let resumed = format!("{mock}_RESUMED:{conversation}");
    poll(|| words_of_task(page, &task))
        .timeout(15_000)
        .until(|text| text.contains(&resumed));

    // Its agent would else run beside those of the next cases.
    move_task(page, &task, &done);
    wait_for_task_to_stop(page, &task, 15_000);
}

fn codex() {
    comes_back("codex", |desk, _| {
        write_rollout(desk);
        CODEX_ID.to_owned()
    });
}

fn droid() {
    comes_back("droid", |_, text| {
        id_after(text, "MOCK_DROID_SESSION:").expect("a conversation")
    });
}

fn opencode() {
    comes_back("opencode", |_, _| OPENCODE_ID.to_owned());
}

fn kimi() {
    comes_back("kimi", |_, text| {
        id_after(text, "MOCK_KIMI_SESSION:").expect("a conversation")
    });
}
