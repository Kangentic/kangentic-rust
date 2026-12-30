//! The window large and small again, by its button and by the keys, for a running task, a form and a dialog.
use super::{
    EDIT_TASK, OVERLAY, TITLE, Window, expect_round, expect_square, launch, tile, wait_for_panel,
};
use crate::app::mark_first_output;
use crate::board::{let_any_close_finish, open_also};
use crate::expect::expect;
use crate::locator::{Find, Locator, pattern};
use crate::one_agent::SESSION;

const MAXIMIZE: &str = "Control+Shift+M";
const CLOSE: &str = "Control+Shift+W";
const TITLE_INPUT: &str = r#"input[placeholder="Task title"]"#;

#[track_caller]
fn expect_name(button: &Locator, start: &str) {
    expect(button).to_have_accessible_name(pattern(&format!("^{start}"), ""));
}

impl Window {
    /// It floats, and its button would make it large.
    #[track_caller]
    fn expect_small(&self) {
        expect_name(&self.button(), "Maximize");
        expect_round(&self.frame());
    }

    #[track_caller]
    fn expect_large(&self) {
        expect_name(&self.button(), "Restore");
        expect_square(&self.frame());
    }

    #[track_caller]
    fn expect_not_square(&self) {
        expect(&self.frame())
            .not()
            .to_have_class(pattern("rounded-none", ""));
    }

    #[track_caller]
    fn expect_not_round(&self) {
        expect(&self.frame())
            .not()
            .to_have_class(pattern("rounded-lg", ""));
    }
}

/// The box of a dialog, around something in it.
fn dialog_around(inside: &Locator) -> Locator {
    inside.locator(r#"xpath=ancestor::div[contains(@class,"shadow-2xl")][1]"#)
}

/// The classes of what lies behind the box, which say how much of the page it covers.
#[track_caller]
fn backdrop_of(dialog: &Locator) -> String {
    let classes = dialog.evaluate("(box) => box.parentElement.className");
    classes.as_str().unwrap_or_default().to_owned()
}

pub fn fills_the_screen() {
    let window = Window::open();
    let page = &window.page;
    window.dialog().wait_visible(5_000);
    expect(&window.button()).to_be_visible();
    window.expect_small();
    window.expect_not_square();

    window.button().click();
    window.expect_large();
    window.expect_not_round();
    // All between the title bar and the bar at the bottom.
    let overlay = page.locator(OVERLAY);
    expect(&overlay).to_have_class(pattern("top-10", ""));
    expect(&overlay).to_have_class(pattern("bottom-9", ""));

    window.button().click();
    window.expect_small();
    window.expect_not_square();

    page.press(MAXIMIZE);
    window.expect_large();
    page.press(MAXIMIZE);
    window.expect_small();
    page.press(CLOSE);
    expect(&window.dialog()).not().to_be_visible();
}

pub fn browser_by_keys() {
    let window = Window::open();
    let page = &window.page;
    window.dialog().wait_visible(5_000);
    let toggle = window.dialog().get_by_test_id("browser-toggle");
    expect(&toggle).to_be_visible();
    // There is no page yet that the closed browser could keep.
    let expect_offer = |start: &str| {
        expect(&toggle).to_have_accessible_description(pattern(&format!("^{start}"), ""));
        expect(&toggle)
            .not()
            .to_have_accessible_description(pattern("Page kept", ""));
    };
    expect_offer("Show browser");
    page.press("Control+Shift+B");
    expect_offer("Hide browser");
    page.press("Control+Shift+B");
    expect_offer("Show browser");

    // A window with a page in its browser is only hidden when it closes, and a hidden one counts as visible here. Without a page it goes.
    page.press(CLOSE);
    expect(&window.dialog()).not().to_be_visible();
}

pub fn form() {
    let window = Window::open_form();
    let page = &window.page;
    expect(&page.locator(TITLE_INPUT)).to_be_visible();
    expect(&window.button()).to_be_visible();
    window.expect_small();
    window.expect_not_square();
    page.press(MAXIMIZE);
    window.expect_large();
    window.expect_not_round();
    page.press(MAXIMIZE);
    window.expect_small();
    window.expect_not_square();
    page.press(CLOSE);
    expect(&window.dialog())
        .timeout(8_000)
        .not()
        .to_be_visible();
}

pub fn asks_before_it_discards() {
    let window = Window::open_form();
    let page = &window.page;
    let title = page.locator(TITLE_INPUT);
    title.fill("Edit Mode Task (changed)");

    page.press("Escape");
    let question = page.get_by_test_id("task-detail-unsaved-confirm");
    expect(&question).to_be_visible();
    let_any_close_finish(page);
    expect(&window.dialog()).to_be_visible();
    page.locator(r#"button:has-text("Keep editing")"#).click();
    expect(&question).not().to_be_visible();
    expect(&title).to_have_value("Edit Mode Task (changed)");

    page.press("Escape");
    expect(&question).to_be_visible();
    page.locator(r#"button:has-text("Discard")"#).click();
    expect(&window.dialog()).not().to_be_visible();
}

pub fn new_task() {
    let page = launch();
    wait_for_panel(&page);
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .locator("text=Add task")
        .click();
    let title = page.locator(TITLE_INPUT);
    title.wait_visible(5_000);
    let dialog = dialog_around(&title);
    let expect_class = |class: &str| expect(&dialog).to_have_class(pattern(class, ""));
    let small = r"w-\[840px\]";
    expect_class(small);
    expect_class("rounded-lg");
    let backdrop = backdrop_of(&dialog);
    assert!(backdrop.contains("inset-0"), "{backdrop}");
    assert!(!backdrop.contains("top-10"), "{backdrop}");
    // The tip of the button repeats its name, so what it adds is the shortcut alone.
    expect(&page.locator(r#"[aria-label="Close dialog"]"#))
        .to_have_accessible_description(pattern(r"\S", ""));

    let button = page.get_by_test_id("dialog-maximize");
    expect(&button).to_be_visible();
    button.click();
    expect_name(&button, "Restore");
    expect_class("w-full");
    expect_class("h-full");
    expect_class("rounded-none");
    let backdrop = backdrop_of(&dialog);
    assert!(backdrop.contains("top-10"), "{backdrop}");
    assert!(backdrop.contains("bottom-9"), "{backdrop}");

    page.press(MAXIMIZE);
    expect_name(&button, "Maximize");
    expect_class(small);
    page.press("Escape");
    expect(&title).not().to_be_visible();
}

/// A dialog that cannot be made large keeps its round corners and covers the whole page.
pub fn plain_dialog() {
    let window = Window::open_form();
    let page = &window.page;
    page.locator(r#"button:has-text("Delete")"#).first().click();
    let heading = page.locator(r#"h3:has-text("Delete task")"#);
    heading.wait_visible(5_000);
    let dialog = dialog_around(&heading);
    expect_round(&dialog);
    expect(&dialog)
        .not()
        .to_have_class(pattern("rounded-none", ""));
    let backdrop = backdrop_of(&dialog);
    assert!(backdrop.contains("inset-0"), "{backdrop}");
    assert!(!backdrop.contains("top-10"), "{backdrop}");

    page.press("Escape");
    let_any_close_finish(page);
    page.press(CLOSE);
    expect(&window.dialog())
        .timeout(8_000)
        .not()
        .to_be_visible();
}

pub fn pops_out() {
    let window = Window::open();
    let page = &window.page;
    let pane = window.dialog().having_text(TITLE);
    let pop_out = pane.get_by_test_id("task-detail-undock");
    expect(&pane).to_be_visible();
    expect(&pop_out).to_have_count(0);

    // The first window covers the card of the second task.
    open_also(page, EDIT_TASK);
    expect(&window.dialog()).to_have_count(2);
    tile(page);
    expect(&pop_out).to_have_count(1);
    expect(&pop_out).to_have_accessible_name("Pop out of tiling");
    // The tip is the name, so a screen reader does not say it twice.
    expect(&pop_out).to_have_accessible_description("");
    pop_out.hover();
    expect(&page.locator("[data-tooltip]")).to_have_text("Pop out of tiling");
    // The tip lies over the button and does not take the click.
    pop_out.click();
    expect(&pop_out).to_have_count(0);
}

/// Else the next key would press the button again, and not reach the agent.
pub fn gives_the_focus_back() {
    let window = Window::open();
    window.dialog().wait_visible(5_000);
    mark_first_output(&window.page, SESSION);
    let terminal = window.frame().locator(".xterm-helper-textarea").first();
    terminal.wait_attached(8_000);
    let button = window.button();
    expect(&button).to_be_visible();
    expect_name(&button, "Maximize");
    for name in ["Restore", "Maximize"] {
        button.click();
        expect_name(&button, name);
        expect(&terminal).timeout(3_000).to_be_focused();
    }
}
