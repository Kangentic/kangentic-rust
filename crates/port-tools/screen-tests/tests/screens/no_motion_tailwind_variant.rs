//! With the Animations setting off, what slides and grows stands still.
//!
//! The setting gives the page the class `no-motion`, and the app never sees the wish of the system. So this class alone has to stop a
//! transition, and win against the class that starts it. The bar of the viewed files is always there to look at. The two others have
//! their classes only while something opens, so an element with the same classes stands for each.
//!
//! That the two parts have just these classes is held by the recordings of their markup, which their own crates play:
//! `opens_and_closes_a_section` and `the_body_of_the_window_is_that_of_the_original`.
use kangentic_browser_page::Media;

use crate::app::launch_seeded;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        ".no-motion Tailwind variant > FileTreePanel viewed progress bar stops transitioning",
        progress_bar,
    ),
    (
        ".no-motion Tailwind variant > ChangesRailSection height transition stops under .no-motion",
        section_height,
    ),
    (
        ".no-motion Tailwind variant > TaskDetailBody flex-basis transition stops under .no-motion",
        body_width,
    ),
]);

const SEED: &str = include_str!("seeds/no_motion_tailwind_variant.js");

/// The classes of a section beside the changes while it opens, such as the history.
const SECTION_CLASSES: &str = "transition-[height] duration-200 ease-out motion-reduce:transition-none \
    [.no-motion_&]:transition-none";
/// The classes of the two halves of a task's window while one of them grows.
const BODY_CLASSES: &str = "transition-[flex-basis] duration-200 ease-out \
    motion-reduce:transition-none [.no-motion_&]:transition-none";

#[track_caller]
fn launch() -> Page {
    let page = launch_seeded(SEED);
    // As in the app. Else a computer that asks for less motion would stop the transition, whatever the class does.
    page.emulate_media(&Media {
        reduced_motion: "no-preference".to_owned(),
        ..Media::default()
    });
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .wait_visible(10_000);
    page
}

/// It moves without the class, and stands still with it.
#[track_caller]
fn expect_no_motion_stops_transition(target: &Locator) {
    let page = target.page();
    expect(&page.locator("html"))
        .not()
        .to_have_class(pattern(r"(^|\s)no-motion(\s|$)", ""));
    let transition = || target.evaluate("(node) => getComputedStyle(node).transitionProperty");
    poll(transition).until(|property| property != "none");

    page.evaluate("() => { document.documentElement.classList.add('no-motion'); }");
    poll(transition).to_be("none");
    page.evaluate("() => { document.documentElement.classList.remove('no-motion'); }");
}

/// The same for an element with these classes.
#[track_caller]
fn expect_no_motion_stops_classes(classes: &str) {
    let page = launch();
    page.evaluate_with(
        "(classes) => {
          const probe = document.createElement('span');
          probe.setAttribute('data-testid', 'no-motion-variant-probe');
          probe.className = classes;
          document.body.appendChild(probe);
        }",
        classes,
    );
    let probe = page.locator(r#"[data-testid="no-motion-variant-probe"]"#);
    expect_no_motion_stops_transition(&probe);
}

fn progress_bar() {
    let page = launch();
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=No Motion Task")
        .first()
        .click();
    let dialog = page.locator(r#"[data-testid="task-detail-dialog"]"#);
    dialog.wait_visible(8_000);
    let file_tree = page.locator(r#"[data-testid="changes-file-tree"]"#);
    if !file_tree.is_visible() {
        page.locator(r#"[data-testid="changes-toggle"]"#).click();
    }

    // The bar is there only while at least one file is viewed.
    let viewed =
        file_tree.locator(r#"[data-testid="changes-viewed-toggle"][data-path="src/a.ts"]"#);
    viewed.wait_visible(8_000);
    viewed.click();
    expect(&viewed)
        .timeout(3_000)
        .to_have_attribute("aria-pressed", "true");
    let bar = file_tree.locator(r#"[data-testid="changes-viewed-progress"]"#);
    bar.wait_attached(3_000);
    expect_no_motion_stops_transition(&bar);

    page.locator(r#"[data-testid="changes-toggle"]"#).click();
    page.press("Control+Shift+W");
    expect(&dialog).not().timeout(8_000).to_be_visible();
}

fn section_height() {
    expect_no_motion_stops_classes(SECTION_CLASSES);
}

fn body_width() {
    expect_no_motion_stops_classes(BODY_CLASSES);
}
