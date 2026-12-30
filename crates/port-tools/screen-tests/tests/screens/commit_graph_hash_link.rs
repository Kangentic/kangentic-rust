//! The hash of a commit in History, in the Changes panel of a task. Where the site of the repository has the commit, the hash is a button
//! that opens it there, and the rest of the row still picks the commit. The hash of a commit that was never pushed is plain text.
use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::OneAgent;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "History row hash link-out > a pushed commit's hash opens it on the host, and does not select the row",
        opens_on_the_site,
    ),
    (
        "History row hash link-out > a commit the remote does not have keeps a plain hash with no link",
        plain_hash,
    ),
]);

const PUSHED_URL: &str =
    "https://github.com/example/example/commit/c0ffee00112233445566778899aabbccddeeff00";
/// One commit that is on the site, and a newer one that is not.
const GIT: &str = "(() => {
  const authorTimestamp = new Date().toISOString();
  const pushed = 'c0ffee00112233445566778899aabbccddeeff00';
  const local = 'deadc0de112233445566778899aabbccddeeff00';
  window.__mockGitDiff = {
    files: [{
      path: 'src/working.ts', status: 'M', insertions: 1, deletions: 1, original: 'a', modified: 'b', language: 'typescript',
    }],
  };
  window.__mockCommitGraph = {
    commits: [
      {
        hash: local, shortHash: 'deadc0d', parents: [pushed], authorName: 'Ada', authorTimestamp, subject: 'not pushed yet',
        webUrl: null,
      },
      {
        hash: pushed, shortHash: 'c0ffee0', parents: [], authorName: 'Ada', authorTimestamp, subject: 'already on the remote',
        webUrl: `https://github.com/example/example/commit/${pushed}`,
      },
    ],
    tipHash: local, baseHash: pushed, mergeBaseHash: pushed, currentBranch: 'feature/hash-link', truncated: false,
    webProviderName: 'GitHub',
  };
})();";

/// The app with History open in the task's window.
#[track_caller]
fn open_history() -> Page {
    let page = OneAgent {
        lane: Some("Code Review"),
        task: json!({
            "worktree_path": "/mock/worktrees/hash-link",
            "branch_name": "feature/hash-link",
            "base_branch": "main",
        }),
        config: json!({ "changesHistoryOpen": true }),
        after: GIT.to_owned(),
        ..OneAgent::default()
    }
    .launch();
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=The one task")
        .first()
        .click();
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(8_000);
    page.get_by_test_id("changes-toggle").click();
    page.get_by_test_id("commit-graph-row")
        .first()
        .wait_visible(10_000);
    page
}

fn row(page: &Page, subject: &str) -> Locator {
    page.get_by_test_id("commit-graph-row").having_text(subject)
}

/// The addresses the app gave to the browser of the computer.
#[track_caller]
fn opened(page: &Page) -> Value {
    page.evaluate("() => window.__openedExternalUrls ?? []")
}

fn opens_on_the_site() {
    let page = open_history();
    let row = row(&page, "already on the remote");
    let link = row.get_by_test_id("commit-hash-link");
    expect(&link).to_have_text("c0ffee0");
    expect(&link).to_have_accessible_name("Open c0ffee0 on GitHub");
    expect(&link).to_have_accessible_description("Open on GitHub");

    link.click();
    poll(|| opened(&page)).to_be(json!([PUSHED_URL]));
    let select = row.get_by_test_id("commit-graph-row-select");
    expect(&select).to_have_attribute("aria-pressed", "false");
    expect(&page.get_by_test_id("commit-selection-bar")).to_have_count(0);

    select.click();
    expect(&page.get_by_test_id("commit-selection-hash"))
        .timeout(10_000)
        .to_have_text("c0ffee0");
    assert_eq!(opened(&page), json!([PUSHED_URL]));
}

fn plain_hash() {
    let page = open_history();
    let local = row(&page, "not pushed yet");
    expect(&local).to_contain_text("deadc0d");
    expect(&local.get_by_test_id("commit-hash-link")).to_have_count(0);
    // The other row of the same list has one, so the look above was at the right place.
    let pushed = row(&page, "already on the remote");
    expect(&pushed.get_by_test_id("commit-hash-link")).to_have_count(1);
}
