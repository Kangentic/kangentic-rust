//! A user sees that Copilot waits, and Done ends it.
use crate::agents::Desk;
use crate::board::{done_column, move_task};
use crate::expect::poll;
use crate::runner::File;
use crate::sessions::{
    some_session_is, wait_for_running_session, wait_for_scrollback, wait_for_task_to_stop,
};

pub const FILE: File = File::free(&[(
    "Copilot Agent - Activity Detection > a Copilot session starts in Planning, settles to idle, and stops in Done",
    settles_and_stops,
)]);

fn settles_and_stops() {
    let desk = Desk::start("copilot-activity-detection", &["copilot"], "default");
    // Planning starts it with `--plan`.
    let task = desk.plan("Copilot activity", "Verify hooksAndPty activity detection");
    wait_for_running_session(&desk.page);
    let text = wait_for_scrollback(&desk.page, "MOCK_COPILOT_SESSION:", 15_000);
    assert!(text.contains("MOCK_COPILOT_SESSION:"));
    poll(|| some_session_is(&desk.page, "idle"))
        .timeout(15_000)
        .to_be(true);

    move_task(&desk.page, &task, &done_column(&desk.page));
    wait_for_task_to_stop(&desk.page, &task, 15_000);
}
