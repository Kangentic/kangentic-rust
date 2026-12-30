//! How the Changes panel reads its list while an agent writes many files. Without this each written file starts a git of its own, and
//! an answer for the scope before can land last and show the wrong files.
use crate::app::{launch_seeded, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "ChangesPanel - fetchFiles overlapping-fetch guard > coalesces bursts of triggers in flight and reruns with the latest scope",
    one_read_at_a_time,
)]);

/// The scope of each question for changed files so far. The Working view asks twice for one read: for `working` and for `staged`.
#[track_caller]
fn asked(page: &Page) -> Vec<String> {
    page.read(
        "() => (window.__mockGitDiffFilesCalls ?? []).map((call) => call.scope)",
        (),
    )
}

/// One scope for each read, without the second question of the Working view.
#[track_caller]
fn reads(page: &Page) -> Vec<String> {
    let mut scopes = asked(page);
    scopes.retain(|scope| scope != "staged");
    scopes
}

/// Lets the core answer a question, counted from 0 in the order they were asked.
#[track_caller]
fn answer(page: &Page, place: usize) {
    page.evaluate_with(
        "(place) => {
          const resolve = window.__mockGitDiffFilesResolvers?.[place];
          if (!resolve) throw new Error(`nobody waits for answer ${place}`);
          resolve();
        }",
        place,
    );
}

/// The app with one task whose agent is paused, so that its window shows the changes and needs no terminal.
#[track_caller]
fn launch() -> Page {
    let page = launch_seeded(include_str!("seeds/changes_panel_fetch_guard.js"));
    page.locator(r#"[data-swimlane-name="Executing"]"#)
        .wait_visible(10_000);
    // The window asks as it opens whether the agent runs after all. A yes would show a terminal.
    page.evaluate("() => { window.electronAPI.sessions.reconcile = async () => null; }");
    page
}

fn one_read_at_a_time() {
    let page = launch();
    // From now on each question waits until the test answers it.
    page.evaluate("() => { window.__mockGitDiffFilesDeferred = true; }");

    let card = page.locator(r#"[data-task-id="task-fetch-guard"]"#);
    card.wait_visible(8_000);
    card.click();
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(8_000);
    let toggle = page.get_by_test_id("changes-toggle");
    toggle.wait_visible(8_000);
    toggle.click();

    // The first read, which is two questions.
    poll(|| asked(&page).len()).timeout(8_000).to_be(2);
    assert_eq!(reads(&page), ["working"]);
    let mut scopes = asked(&page);
    scopes.sort();
    assert_eq!(scopes, ["staged", "working"]);

    // Two changes of files while that read runs. Both only leave a mark that one more read is due.
    page.evaluate(
        "() => {
          window.__mockFireDiffChanged?.();
          window.__mockFireDiffChanged?.();
        }",
    );
    // One question too many would be there by the time the page has drawn.
    settle_frames(&page, 2);
    assert_eq!(asked(&page).len(), 2, "a change during a read asked again");

    // Half of the answer shows nothing yet. A file that was staged between the two halves would be in neither.
    let working = asked(&page).iter().position(|scope| scope == "working");
    let working = working.expect("the panel asked for the working files");
    answer(&page, working);
    settle_frames(&page, 2);
    expect(&page.get_by_test_id("changes-file-row")).to_have_count(0);
    assert_eq!(asked(&page).len(), 2, "half of an answer asked again");

    // Another scope while the first read still runs is a third reason for the same one more read.
    page.get_by_test_id("changes-scope-select")
        .wait_visible(8_000);
    let branch = page.get_by_test_id("changes-scope-branch");
    branch.click();
    expect(&branch).to_have_attribute("aria-checked", "true");
    settle_frames(&page, 2);
    assert_eq!(asked(&page).len(), 2, "another scope asked at once");

    // With the other half the read is over. Exactly one follows, for the scope that is chosen now. It is one question.
    answer(&page, 1 - working);
    poll(|| asked(&page).len()).timeout(8_000).to_be(3);
    assert_eq!(reads(&page), ["working", "branch"]);
    answer(&page, 2);

    // The files are those of the chosen scope.
    let tree = page.get_by_test_id("changes-file-tree");
    expect(&tree)
        .timeout(8_000)
        .to_contain_text("branch-only.ts");
    expect(&tree).to_contain_text("branch-second.ts");
    let text = tree.text_content();
    assert!(!text.contains("working-only.ts"), "the list has {text}");
    assert!(!text.contains("staged-only.ts"), "the list has {text}");

    // Four reasons to read, and two reads.
    assert_eq!(reads(&page).len(), 2);
    assert_eq!(asked(&page).len(), 3);
}
