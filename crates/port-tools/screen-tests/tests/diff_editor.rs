//! What the diff editor of the Changes panel shows, asked of the editor itself.
use serde_json::Value;

use crate::expect::poll;
use crate::page::Page;

/// The line on the new side where the first change of the first editor begins, or -1 while there is none.
///
/// A test waits for the very line. The editor works the changes out later than it gets the text, and has those of the file before
/// until then. So each file of a test has its first change on a line of its own.
#[must_use]
#[track_caller]
pub fn first_change_line(page: &Page) -> i64 {
    page.read(
        "() => window.__monaco?.editor.getDiffEditors()[0]?.getLineChanges()?.[0]?.modifiedStartLineNumber ?? -1",
        (),
    )
}

/// Waits until the first editor has no more changes to work out. `first_change_line` says that one answer came, and a second can be
/// on its way. Call it before the test leaves a file, and before it says that the page had no error.
///
/// The editor says when it is up to date with what it has begun. It does not know of what begins later, so it also has to be quiet
/// for longer than its own wait of 200 ms.
#[track_caller]
pub fn wait_for_diff_to_settle(page: &Page) {
    let is_settled = || -> Value {
        page.evaluate(
            "async () => {
              const editor = window.__monaco?.editor.getDiffEditors()[0];
              if (!editor) return false;
              if (window.__diffSettleTracker?.editor !== editor) {
                const fresh = { editor, lastActivityAt: performance.now() };
                editor.onDidUpdateDiff(() => { fresh.lastActivityAt = performance.now(); });
                window.__diffSettleTracker = fresh;
              }
              const tracker = window.__diffSettleTracker;
              const isUpToDate = await Promise.race([
                editor.waitForDiff().then(() => true),
                new Promise((resolve) => setTimeout(() => resolve(false), 2000)),
              ]);
              return isUpToDate && performance.now() - tracker.lastActivityAt >= 500;
            }",
        )
    };
    poll(is_settled)
        .timeout(15_000)
        .pauses(&[100, 200, 400])
        .to_be(true);
}

/// Scrolls the new side of the first editor to its end. The old side follows.
#[track_caller]
pub fn scroll_to_bottom(page: &Page) {
    page.evaluate(
        "() => {
          const side = window.__monaco?.editor.getDiffEditors()[0]?.getModifiedEditor();
          side?.setScrollTop(side.getScrollHeight());
        }",
    );
}
