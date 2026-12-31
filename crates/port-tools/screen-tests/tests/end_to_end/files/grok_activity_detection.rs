//! Grok runs the hooks that the program wrote for its folder, and what they say reaches the program. In a folder that Grok does not trust
//! it runs none, and then its silent terminal says that it waits.
//!
//! The mock runs the commands of the hook file as Grok does, so the file, the variable with the path and the reading are tested as one.
use crate::agents::Desk;
use crate::expect::poll;
use crate::runner::File;
use crate::sessions::{all_events, some_session_is, wait_for_scrollback};
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Grok Agent - hook-driven activity detection > spawned Grok session settles idle and its hook events reach the events cache",
        follows_its_hooks,
    ),
    (
        "Grok Agent - PTY fallback when hooks do not fire (MOCK_GROK_NO_HOOKS=1) > session settles to idle through the PTY silence fallback",
        settles_without_hooks,
    ),
]);

fn follows_its_hooks() {
    set_timeout(135_000);
    let desk = Desk::start("grok-activity-detection", &["grok"], "acceptEdits");
    desk.plan("Grok activity", "Verify hook-driven activity detection");
    wait_for_scrollback(&desk.page, "MOCK_GROK_SESSION:", 15_000);
    poll(|| some_session_is(&desk.page, "idle"))
        .timeout(15_000)
        .to_be(true);

    poll(|| all_events(&desk.page))
        .timeout(30_000)
        .until(|events| {
            let has_prompt = events
                .iter()
                .any(|event| event["type"] == "prompt" && event.get("detail").is_none());
            let has_tool = events.iter().any(|event| {
                event["type"] == "tool_start"
                    && event["tool"] == "read_file"
                    && event["toolId"] == "call-mock-1"
                    && event["detail"] == "hello.txt"
            });
            let has_end = events
                .iter()
                .any(|event| event["type"] == "idle" && event["detail"] == "end_turn");
            has_prompt && has_tool && has_end
        });
}

fn settles_without_hooks() {
    set_timeout(135_000);
    let environment = [("MOCK_GROK_NO_HOOKS", "1")];
    let desk = Desk::start_with("grok-pty-fallback", &["grok"], "acceptEdits", &environment);
    desk.plan(
        "Grok fallback",
        "Verify PTY fallback when hooks are gated off",
    );
    wait_for_scrollback(&desk.page, "MOCK_GROK_SESSION:", 15_000);
    poll(|| some_session_is(&desk.page, "idle"))
        .timeout(30_000)
        .to_be(true);
}
