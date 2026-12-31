//! Kimi gets its first prompt typed in, and all else about it comes out of the file that it writes about its conversation.
//!
//! The mock makes no session before the first message, so its marker says that the prompt arrived.
use crate::agents::Desk;
use crate::counted::present;
use crate::expect::poll;
use crate::runner::File;
use crate::sessions::{all_events, some_session_is, wait_for_scrollback};
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Kimi Agent - Activity Detection > spawned Kimi session reports activity and settles to idle",
        gets_its_prompt_and_settles,
    ),
    (
        "Kimi Agent - an approved plan exit (MOCK_KIMI_PLAN_EXIT=1) > an approved ExitPlanMode result reaches the events cache as the plan exit",
        tells_that_its_plan_was_approved,
    ),
    (
        "Kimi Agent - subagent lifecycle (MOCK_KIMI_SUBAGENT=1) > subagent records from wire.jsonl appear as subagent_start and subagent_stop in the events cache",
        tells_of_its_subagents,
    ),
]);

fn gets_its_prompt_and_settles() {
    let desk = Desk::start("kimi-activity-detection", &["kimi"], "acceptEdits");
    desk.plan(
        "Kimi activity",
        "Verify wire.jsonl driven activity detection",
    );
    let text = wait_for_scrollback(&desk.page, "MOCK_KIMI_PROMPT:", 15_000);
    assert!(text.contains("MOCK_KIMI_SESSION:session_"));
    assert!(text.contains("Kimi activity"));
    poll(|| some_session_is(&desk.page, "idle"))
        .timeout(15_000)
        .to_be(true);
}

fn tells_that_its_plan_was_approved() {
    set_timeout(135_000);
    let environment = [("MOCK_KIMI_PLAN_EXIT", "1")];
    let desk = Desk::start_with("kimi-plan-exit", &["kimi"], "acceptEdits", &environment);
    desk.plan("Kimi plan exit", "Verify the plan exit round-trip");
    wait_for_scrollback(&desk.page, "MOCK_KIMI_SESSION:", 15_000);
    poll(|| all_events(&desk.page))
        .timeout(30_000)
        .until(|events| {
            events
                .iter()
                .any(|event| event["type"] == "tool_end" && event["tool"] == "ExitPlanMode")
        });
}

fn tells_of_its_subagents() {
    set_timeout(135_000);
    let environment = [("MOCK_KIMI_SUBAGENT", "1")];
    let desk = Desk::start_with(
        "kimi-subagent-detection",
        &["kimi"],
        "acceptEdits",
        &environment,
    );
    desk.plan("Kimi subagent", "Verify subagent decoding");
    wait_for_scrollback(&desk.page, "MOCK_KIMI_SESSION:", 15_000);
    let events = poll(|| all_events(&desk.page))
        .timeout(30_000)
        .until(|events| {
            let has = |kind: &str| events.iter().any(|event| event["type"] == kind);
            has("subagent_start") && has("subagent_stop")
        });
    let first = |kind: &str| events.iter().find(|event| event["type"] == kind);
    let start = present(first("subagent_start"), "start of a subagent");
    let stop = present(first("subagent_stop"), "end of a subagent");
    assert_eq!(start["detail"], "explore");
    assert_eq!(stop["subagentId"], start["subagentId"]);
}
