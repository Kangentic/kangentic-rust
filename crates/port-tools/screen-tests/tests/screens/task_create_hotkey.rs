//! Ctrl+N on the board opens the form for a new task in To Do, and does nothing on another view.
use crate::app::{create_project, launch_page, run_id, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "task.create hotkey (Ctrl+N) > pressing Ctrl+N on the board opens the New Task dialog",
        opens_dialog,
    ),
    (
        "task.create hotkey (Ctrl+N) > the dialog opened by Ctrl+N targets the To Do (role=todo) lane",
        targets_to_do,
    ),
    (
        "task.create hotkey (Ctrl+N) > Ctrl+N does NOT open the dialog when the board view is not active",
        only_on_board,
    ),
]);

/// The shortcut asks for a project that is open.
#[track_caller]
fn open_board() -> Page {
    let page = launch_page();
    create_project(&page, &format!("TaskCreate Hotkey Test {}", run_id()));
    page
}

fn to_do(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="To Do"]"#)
}

fn title_input(page: &Page) -> Locator {
    page.locator(r#"input[placeholder="Task title"]"#)
}

fn opens_dialog() {
    let page = open_board();
    expect(&to_do(&page)).to_be_visible();
    page.press("Control+N");
    let title = title_input(&page);
    expect(&title).timeout(3_000).to_be_visible();

    // The dialog may listen for keys a moment after its field is there, so each look sends the key again.
    poll(|| {
        page.evaluate(
            "() => {
              document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
            }",
        );
        title.is_visible()
    })
    .pauses(&[100, 200, 300])
    .to_be(false);
}

fn targets_to_do() {
    let page = open_board();
    page.press("Control+N");
    let title = title_input(&page);
    expect(&title).timeout(3_000).to_be_visible();

    let name = format!("HotkeyCreated-{}", run_id());
    title.fill(&name);
    page.locator(r#"button[type="submit"]:has-text("Create")"#)
        .click();
    expect(&title).timeout(3_000).to_be_hidden();
    expect(&to_do(&page).locator(&format!("text={name}")))
        .timeout(3_000)
        .to_be_visible();
}

fn only_on_board() {
    let page = open_board();
    page.press("Control+Shift+B");
    expect(&to_do(&page)).timeout(3_000).to_be_hidden();
    page.press("Control+N");

    // The board draws the dialog, so one that was asked for on the backlog would open on the way back.
    page.press("Control+Shift+B");
    expect(&to_do(&page)).timeout(3_000).to_be_visible();
    settle_frames(&page, 2);
    expect(&title_input(&page)).to_have_count(0);
}
