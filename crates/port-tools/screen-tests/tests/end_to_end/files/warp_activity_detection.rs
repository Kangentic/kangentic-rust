//! Warp gets the task's text, folder and name on its command line, and a user sees that it waits.
use crate::agents::Desk;
use crate::expect::poll;
use crate::runner::File;
use crate::sessions::{some_session_is, wait_for_scrollback};

pub const FILE: File = File::free(&[(
    "Warp Agent - Activity Detection > a Warp session gets its prompt and folder, and settles to idle",
    gets_its_prompt_and_settles,
)]);

fn gets_its_prompt_and_settles() {
    let desk = Desk::start("warp-activity-detection", &["warp"], "default");
    let task = desk.plan("Warp command shape", "Verify oz agent run flags");
    // A shell can show the command line itself. This stands only in what the mock says.
    let text = wait_for_scrollback(&desk.page, &format!("MOCK_WARP_NAME:{task}"), 15_000);
    let folder = desk.project.path().display();
    assert!(text.contains(&format!("MOCK_WARP_CWD:{folder}")));
    assert!(text.contains("MOCK_WARP_PROMPT:"));
    assert!(text.contains("<title>Warp command shape</title>"));
    assert!(text.contains("MOCK_WARP_SESSION:"));
    poll(|| some_session_is(&desk.page, "idle"))
        .timeout(15_000)
        .to_be(true);
}
