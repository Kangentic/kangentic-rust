//! A resume whose conversation never existed heals by itself: the program sees that the agent has gone, pauses the task, and starts it
//! afresh once, with the prompt that it still owed. Before, the task tried the same line again and stayed paused.
//!
//! The parts have tests of their own. Here they meet: a shell that outlives its agent, the sweep over real processes, and the new start.
use crate::agents::Desk;
use crate::expect::poll;
use crate::runner::File;
use crate::sessions::{
    resume, scrollback, sessions_of, suspend, wait_for_task_session, wait_for_task_to_stop,
};
use crate::steps::set_timeout;
use crate::terminal_text::{conversations, flat};

pub const FILE: File = File::free(&[(
    "a resume of a conversation that never existed starts fresh once, with the prompt it owed",
    heals_once,
)]);

const NEW: &str = "MOCK_CLAUDE_SESSION:";
const OWED: &str = "RESUMEMISSPROMPT";
/// The program looks after the agent only now and then.
const SWEEP: u64 = 240_000;

fn heals_once() {
    set_timeout(SWEEP + 60_000);
    let environment = [("MOCK_CLAUDE_RESUME_MISS", "1")];
    let desk = Desk::start_with("resume-miss-heal", &["claude"], "default", &environment);
    let page = &desk.page;
    let task = desk.plan("Owed prompt", &format!("Fix the redirect {OWED}"));
    let first = wait_for_task_session(page, &task, 15_000);
    let conversation = poll(|| conversations(&flat(&scrollback(page, &first)), NEW))
        .timeout(30_000)
        .until(|shown| !shown.is_empty())
        .remove(0);

    suspend(page, &task);
    wait_for_task_to_stop(page, &task, 15_000);
    resume(page, &task);

    // Only a new start names another conversation.
    let mut healed = String::new();
    poll(|| {
        let mut rows = sessions_of(page, &task);
        rows.retain(|row| row.id != first);
        let Some(latest) = rows.pop() else {
            return false;
        };
        let shown = flat(&scrollback(page, &latest.id));
        let mut others = conversations(&shown, NEW);
        others.retain(|other| *other != conversation);
        let Some(place) = others.pop().and_then(|other| shown.rfind(&other)) else {
            return false;
        };
        healed = shown[place..].to_owned();
        healed.contains(OWED)
    })
    .timeout(SWEEP)
    .pauses(&[1_000, 2_000])
    .to_be(true);
    assert!(healed.contains("MOCK_CLAUDE_PROMPT:"), "{healed}");
    assert!(!healed.contains("MOCK_CLAUDE_RESUMED:"), "{healed}");
}
