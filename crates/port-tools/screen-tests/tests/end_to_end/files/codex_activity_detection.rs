//! What a user sees of Codex: that it waits, and how full its context is.
//!
//! Codex runs none of our hooks here, so a silent terminal says that it waits. Model and tokens come out of the file that it writes about
//! its conversation.
use serde_json::Value;

use crate::agents::Desk;
use crate::counted::present;
use crate::expect::poll;
use crate::runner::File;
use crate::sessions::{all_events, some_session_is, usage, wait_for_scrollback};
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "Codex Agent - Activity Detection > a Codex session settles to idle, and its rollout gives the usage",
    settles_and_tells_its_usage,
)]);

fn settles_and_tells_its_usage() {
    set_timeout(135_000);
    let desk = Desk::start("codex-activity-detection", &["codex"], "acceptEdits");
    desk.plan(
        "Codex usage",
        "Verify session history pipeline delivers usage",
    );
    wait_for_scrollback(&desk.page, "MOCK_CODEX_SESSION:", 15_000);
    poll(|| some_session_is(&desk.page, "idle"))
        .timeout(15_000)
        .to_be(true);

    let size = |usage: &Value| usage["contextWindow"]["contextWindowSize"].as_f64();
    let find = || {
        let mut all = usage(&desk.page).into_values();
        all.find(|usage| size(usage).is_some_and(|size| size > 0.0))
    };
    poll(|| find().is_some()).timeout(30_000).to_be(true);
    let usage = present(find(), "usage");
    assert_eq!(usage["model"]["id"], "mock-codex-model");
    assert_eq!(size(&usage), Some(258_400.0));
    assert_eq!(
        usage["contextWindow"]["totalInputTokens"].as_f64(),
        Some(11_214.0)
    );
    assert!(usage["contextWindow"]["usedPercentage"].as_f64() > Some(0.0));

    // Only a hook tells of a tool, and the mock runs none. The calls in the file are no events.
    let events = all_events(&desk.page);
    assert!(!events.iter().any(|event| event["type"] == "tool_start"));
}
