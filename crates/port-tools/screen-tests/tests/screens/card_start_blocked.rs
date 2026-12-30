//! What the card and the window of a task say when its agent never started, and who paused it when it did. Without these a task that
//! never ran looks like one that somebody paused, and the user waits for an agent that is not there.
use crate::app::{fill, open_app};
use crate::board::open_also;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "A start that never reached an agent > says so in place of Paused, with the reason in its tip",
        says_why,
    ),
    (
        "A start that never reached an agent > a compact card, which has no footer, says it under the title",
        compact_card,
    ),
]);

/// Each start that failed, with the label of its card and the tip over it.
const FAILED_STARTS: [(&str, &str, &str); 8] = [
    (
        "task-worktree",
        "Worktree missing",
        "Its worktree folder is gone. Resume makes it again from the branch.",
    ),
    (
        "task-taken",
        "Worktree taken",
        "Its folder on the host isn't this task's. Resume says what to do.",
    ),
    (
        "task-folder",
        "Folder missing",
        "The folder this agent starts in is gone.",
    ),
    (
        "task-never",
        "Didn't start",
        "The agent never reported that it started.",
    ),
    (
        "task-spawn",
        "Didn't start",
        "The terminal could not start. Its window shows why.",
    ),
    (
        "task-prompt",
        "Didn't start",
        "Its prompt is too long for this agent to start with.",
    ),
    (
        "task-shim",
        "Didn't start",
        "Its launcher could not be read, so it could not start safely from this shell.",
    ),
    (
        "task-host-live",
        "Didn't start",
        "A terminal for this task is still running on its host.",
    ),
];

/// A column of tasks whose agents did not start or are paused, each for another reason.
#[track_caller]
fn open(density: &str) -> Page {
    let how = Open {
        size: Some((1600, 1000)),
        ..Open::default()
    };
    let seed = fill(
        include_str!("seeds/card_start_blocked.js"),
        &[("DENSITY", density)],
    );
    let page = open_app(&how, &[&seed]);
    page.locator(r#"[data-swimlane-name="Planning"]"#)
        .wait_visible(15_000);
    page
}

fn card(page: &Page, task: &str) -> Locator {
    page.locator(&format!(r#"[data-task-id="{task}"]"#))
}

fn footer(page: &Page, task: &str) -> Locator {
    card(page, task).get_by_test_id("status-bar")
}

/// The line under Resume that says who paused the task.
fn note(window: &Locator) -> Locator {
    window.get_by_test_id("task-detail-pause-note")
}

fn resume(window: &Locator) -> Locator {
    window.locator(r#"button:has-text("Resume session")"#)
}

/// Opens the window of a task as a click on its card does, and gives back its frame. An open window can cover the card.
#[track_caller]
fn open_window(page: &Page, task: &str) -> Locator {
    open_also(page, task);
    let id = poll(|| {
        page.read::<Option<String>>(
            "(task) => {
              const { windows } = window.__zustandStores.window.getState();
              return Object.values(windows).find((candidate) => candidate.anchor === task)?.id ?? null;
            }",
            task,
        )
    })
    .until(Option::is_some)
    .expect("it has just been there");
    let frame = page.get_by_test_id(&format!("window-frame-{id}"));
    frame
        .get_by_test_id("task-detail-dialog")
        .wait_visible(5_000);
    expect(&resume(&frame)).to_be_visible();
    frame
}

/// All of it is read from one page, part after part.
fn says_why() {
    let page = open("default");
    labels_and_tips(&page);
    quiet_pauses(&page);
    who_paused_it(&page);
    no_note_while_it_resumes(&page);
    no_note_after_a_failed_resume(&page);
    low_memory_and_system(&page);

    // A start that failed keeps its own words, also when it was the idle time that paused it.
    let blocked = open_window(&page, "task-worktree");
    expect(&note(&blocked)).to_have_count(0);
}

#[track_caller]
fn labels_and_tips(page: &Page) {
    let tooltip = page.get_by_role(&Role::of("tooltip"));
    for (task, label, tip) in FAILED_STARTS {
        let footer = footer(page, task);
        expect(&footer).to_have_text(label);
        footer.get_by_text(label).hover();
        expect(&tooltip).to_have_text(tip);
        page.mouse_move(0.0, 0.0);
        expect(&tooltip).to_have_count(0);
    }
}

/// A pause is quiet, and a start that failed is a warning.
#[track_caller]
fn quiet_pauses(page: &Page) {
    let quiet = "span.text-fg-faint";
    let paused = footer(page, "task-paused");
    expect(&paused).to_have_text("Paused");
    expect(&paused.locator(quiet)).to_have_count(1);
    expect(&footer(page, "task-never").locator("span.text-warning")).to_have_count(1);

    let idle = footer(page, "task-idle");
    expect(&idle).to_have_text("Paused while idle");
    expect(&idle.locator(quiet)).to_have_count(1);
}

#[track_caller]
fn who_paused_it(page: &Page) {
    let held = open_window(page, "task-paused");
    expect(&note(&held)).to_have_text("Stays paused until resumed.");
    let idle = open_window(page, "task-idle");
    expect(&note(&idle)).to_have_text("Paused while idle.");
}

#[track_caller]
fn no_note_while_it_resumes(page: &Page) {
    let window = open_window(page, "task-resume-hang");
    expect(&note(&window)).to_have_text("Stays paused until resumed.");
    page.evaluate("() => { window.electronAPI.sessions.resume = () => new Promise(() => {}); }");
    resume(&window).click();
    expect(&window.locator(r#"button:has-text("Resuming agent...")"#)).to_be_visible();
    expect(&note(&window)).to_have_count(0);
}

#[track_caller]
fn no_note_after_a_failed_resume(page: &Page) {
    let window = open_window(page, "task-resume-fail");
    expect(&note(&window)).to_have_text("Stays paused until resumed.");
    page.evaluate(
        "() => {
          window.electronAPI.sessions.resume = () => Promise.reject(new Error('mock resume failed'));
        }",
    );
    resume(&window).click();
    expect(&window.locator(r#"button:has-text("Reset session")"#)).to_be_visible();
    expect(&note(&window)).to_have_count(0);
}

/// A pause for want of memory is held like one of the user. One by the app itself says nothing in the window.
#[track_caller]
fn low_memory_and_system(page: &Page) {
    expect(&footer(page, "task-lowmem")).to_have_text("Paused");
    expect(&footer(page, "task-system")).to_have_text("Paused");
    let low_memory = open_window(page, "task-lowmem");
    expect(&note(&low_memory)).to_have_text("Stays paused until resumed.");
    let system = open_window(page, "task-system");
    expect(&note(&system)).to_have_count(0);
}

fn compact_card() {
    let page = open("compact");
    let line = |task: &str| card(&page, task).get_by_test_id("task-card-start-blocked-line");
    expect(&line("task-worktree")).to_have_text("Worktree missing");
    expect(&line("task-paused")).to_have_count(0);
}
