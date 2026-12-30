//! When the folder of a project is gone, the Changes panel says so in one plain sentence. Without this the user reads the name of a
//! message and of an error class around it.
use crate::app::launch_seeded;
use crate::expect::expect;
use crate::locator::Find;
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "ChangesPanel - refused first load > shows main's sentence without Electron's invoke decoration",
    shows_the_sentence,
)]);

const SENTENCE: &str =
    "The project folder is missing. It was moved, deleted, or is on a drive that is not connected.";

fn shows_the_sentence() {
    let page = launch_seeded(include_str!("seeds/changes_missing_folder_message.js"));
    page.locator(r#"[data-swimlane-name="Executing"]"#)
        .wait_visible(10_000);
    // The session stays suspended, so the window shows the changes without a terminal.
    page.evaluate("() => { window.electronAPI.sessions.reconcile = async () => null; }");
    // This is the form in which a refused message comes to the page.
    page.evaluate_with(
        "(message) => {
          window.electronAPI.git.diffFiles = async () => { throw new Error(message); };
        }",
        format!("Error invoking remote method 'git:diffFiles': RefusalError: {SENTENCE}"),
    );

    let card = page.locator(r#"[data-task-id="task-missing-folder"]"#);
    card.wait_visible(8_000);
    card.click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(8_000);
    let toggle = page.get_by_test_id("changes-toggle");
    toggle.wait_visible(8_000);
    toggle.click();

    let error = dialog
        .locator("span.text-red-400")
        .having_text("project folder is missing");
    expect(&error).timeout(8_000).to_be_visible();
    expect(&error).to_have_text(SENTENCE);
    let shown = error.text_content();
    assert!(
        !shown.contains("Error invoking remote method"),
        "it shows {shown}"
    );
    assert!(!shown.contains("git:diffFiles"), "it shows {shown}");
    assert!(!shown.contains("RefusalError"), "it shows {shown}");
}
