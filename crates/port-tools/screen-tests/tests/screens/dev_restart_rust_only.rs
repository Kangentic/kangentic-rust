//! A developer's build restarts by a key, for new code that a page cannot take in. A focused terminal turns such a key into input for its
//! agent, and only a real one shows who gets it first. All else of a restart is tested where it lies: what asks, in
//! `crates/renderer/components/conversation/tests/layout/effects.rs`, and the notice, in `crates/renderer/utils/board/tests/recorded/window.rs`.
use crate::app::written_to_session;
use crate::expect::expect;
use crate::locator::Find;
use crate::one_agent::{OneAgent, SESSION};
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "the restart key asks first while an agent works, and a focused terminal sends its agent nothing",
    asks_from_a_terminal,
)]);

fn asks_from_a_terminal() {
    let page = OneAgent {
        lane: Some("Executing"),
        activity: Some("thinking"),
        ..OneAgent::default()
    }
    .launch();
    let keyboard = page
        .get_by_test_id("terminal-session-pane")
        .locator(".xterm-helper-textarea")
        .first();
    keyboard.focus();
    expect(&keyboard).to_be_focused();
    let before = written_to_session(&page, SESSION);

    page.press("ControlOrMeta+Shift+F5");
    let question = page.get_by_test_id("dev-restart-confirm");
    expect(&question).to_contain_text("1 agent is working");
    assert_eq!(written_to_session(&page, SESSION), before);

    page.get_by_test_id("dev-restart-confirm-cancel").click();
    expect(&question).to_have_count(0);
    let restarts = page.evaluate("() => window.__mockAppRestartCalls ?? 0");
    assert_eq!(restarts, 0);
}
