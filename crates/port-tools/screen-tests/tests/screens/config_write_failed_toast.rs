//! The notice for a change that could not be written to the disk. The core writes the words and decides how often to say it.
use crate::app::{create_project, launch_page, run_id};
use crate::expect::expect;
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "config:writeFailed push > toasts the message verbatim as the body of an error-variant toast",
        words_of_the_core,
    ),
    (
        "config:writeFailed push > a second push renders as its own toast, with a project open (the latch policy lives in main, not the renderer)",
        twice,
    ),
]);

const WORDS: &str = "Kangentic could not save a change to disk because the file is in use or read-only. \
                     It may be lost when Kangentic restarts.";

#[track_caller]
fn fail_a_write(page: &Page) {
    page.evaluate_with(
        "(words) => { window.__mockFireConfigWriteFailed(words); }",
        WORDS,
    );
}

fn toasts(page: &Page) -> Locator {
    page.get_by_test_id("toast").having_text(WORDS)
}

fn words_of_the_core() {
    let page = launch_page();
    fail_a_write(&page);
    let toast = toasts(&page);
    expect(&toast).to_be_visible();
    // The title is the screen's own, and the words go through as they are.
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Change not saved to disk");
    expect(&toast.get_by_test_id("toast-body")).to_have_text(WORDS);
    expect(&toast).to_have_attribute("data-variant", "error");
    expect(&toast).to_have_class(pattern("border-red-500", ""));
}

fn twice() {
    let page = launch_page();
    // The failure belongs to no project, so an open one hides nothing.
    create_project(&page, &format!("config-write-failed-project-{}", run_id()));
    fail_a_write(&page);
    expect(&toasts(&page)).to_have_count(1);
    fail_a_write(&page);
    expect(&toasts(&page)).to_have_count(2);
}
