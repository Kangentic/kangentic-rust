//! Agents whose terminal never looks finished: two that draw their screen again and again, one with a line at the foot, and one that
//! writes for a while.
//!
//! Codex and Cursor clear the screen as they draw, and that takes their first words out of what the program keeps. So a test of these two
//! waits for the session and not for a word.
use std::rc::Rc;

use crate::agents::Desk;
use crate::board::set_default_agent;
use crate::expect::poll;
use crate::runner::{File, shared};
use crate::sessions::{activity, wait_for_task_scrollback, wait_for_task_session};
use crate::steps::set_timeout;

pub const FILE: File = File::sharing(&[
    (
        "Agent activity detection - special TUI / output modes > Codex: settles to idle despite continuous TUI redraws",
        codex_settles_while_it_draws,
    ),
    (
        "Agent activity detection - special TUI / output modes > Cursor: settles to idle despite continuous TUI redraws",
        cursor_settles_while_it_draws,
    ),
    (
        "Agent activity detection - special TUI / output modes > Copilot: PTY status bar containing GPT-5 mini appears in scrollback",
        shows_the_line_at_the_foot,
    ),
    (
        "Agent activity detection - special TUI / output modes > Warp: settles to idle after active output stops",
        settles_after_it_wrote,
    ),
]);

fn codex_settles_while_it_draws() {
    settles_while_it_draws("codex");
}

fn cursor_settles_while_it_draws() {
    settles_while_it_draws("cursor");
}

/// Starts this agent for a task of its own, and gives back the task.
fn start(agent: &str) -> (Rc<Desk>, String) {
    set_timeout(60_000);
    let desk = shared(|| {
        let environment = [
            ("MOCK_CODEX_TUI_REDRAWS", "1"),
            ("MOCK_CURSOR_TUI_REDRAWS", "1"),
            ("MOCK_COPILOT_TUI_STATUS", "1"),
            ("MOCK_WARP_ACTIVE_OUTPUT", "1"),
        ];
        let agents = ["codex", "cursor", "copilot", "warp"];
        Desk::start_with(
            "agent-activity-special-modes",
            &agents,
            "acceptEdits",
            &environment,
        )
    });
    set_default_agent(&desk.page, agent);
    let task = desk.plan(&format!("{agent} special"), "Special-mode activity check");
    (desk, task)
}

#[track_caller]
fn settles(desk: &Desk, session: &str) {
    poll(|| activity(&desk.page).remove(session))
        .timeout(20_000)
        .to_be(Some("idle".to_owned()));
}

fn settles_while_it_draws(agent: &str) {
    let (desk, task) = start(agent);
    let session = wait_for_task_session(&desk.page, &task, 30_000);
    settles(&desk, &session);
}

fn shows_the_line_at_the_foot() {
    let (desk, task) = start("copilot");
    wait_for_task_scrollback(&desk.page, &task, "MOCK_COPILOT_SESSION:", 30_000);
    let shown = wait_for_task_scrollback(&desk.page, &task, "GPT-5 mini", 15_000);
    assert!(shown.text.contains("GPT-5 mini"));
}

fn settles_after_it_wrote() {
    let (desk, task) = start("warp");
    let shown = wait_for_task_scrollback(&desk.page, &task, "MOCK_WARP_SESSION:", 30_000);
    settles(&desk, &shown.session);
}
