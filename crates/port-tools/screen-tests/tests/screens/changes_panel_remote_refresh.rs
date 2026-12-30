//! The Changes panel asks the remote once, as it opens. Without this test the panel can say 0 behind after others have pushed, or
//! each file that is written in the work tree can go to the network.
use crate::app::launch_seeded;
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "Changes panel: mount-only remote-refresh opt-in > fires refreshRemote only at mount, never on an fs.watch refetch",
    asks_the_remote_once,
)]);

/// Each time the page asked for the state of the branch: whether it asked the remote too.
#[track_caller]
fn calls(page: &Page) -> Vec<bool> {
    page.read(
        "() => (window.__mockBranchSummaryCalls ?? []).map((call) => call.refreshRemote)",
        (),
    )
}

fn count_remote(calls: &[bool]) -> usize {
    calls.iter().filter(|asks_remote| **asks_remote).count()
}

/// Waits until two looks in a row see as many calls, and gives back how many.
#[track_caller]
fn settled_call_count(page: &Page) -> usize {
    let mut last = 0;
    let is_stable = || {
        let count = calls(page).len();
        let is_stable = count > 0 && count == last;
        last = count;
        is_stable
    };
    poll(is_stable).pauses(&[150]).to_be(true);
    last
}

fn asks_the_remote_once() {
    let page = launch_seeded(include_str!("seeds/changes_panel_remote_refresh.js"));
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=Branch Summary Refresh Task")
        .first()
        .click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(8_000);
    page.get_by_test_id("changes-toggle").click();
    page.get_by_test_id("changes-file-tree").wait_visible(8_000);

    // How often it asks as it opens is not fixed, so the test compares with what it saw then.
    let count_at_first = settled_call_count(&page);
    let at_first = calls(&page);
    assert_eq!(at_first.len(), count_at_first);
    let remote_at_first = count_remote(&at_first);
    assert!(remote_at_first >= 1, "it did not ask the remote");
    assert!(
        at_first.len() > remote_at_first,
        "it has to ask without the remote too: {at_first:?}"
    );

    // As when several files are written at once.
    page.evaluate(
        "() => {
          window.__mockFireDiffChanged();
          window.__mockFireDiffChanged();
          window.__mockFireDiffChanged();
        }",
    );
    // Without a new call the next look would say nothing.
    poll(|| calls(&page).len()).until(|count| *count > count_at_first);
    assert_eq!(
        count_remote(&calls(&page)),
        remote_at_first,
        "a written file made it ask the remote"
    );

    page.get_by_test_id("changes-toggle").click();
    page.press("Control+Shift+W");
    expect(&dialog).timeout(8_000).not().to_be_visible();
}
