//! A commit picked in History, in the Changes panel of a task. The files and the diff are those of the commit then, a bar with its hash and
//! its subject takes the place of the scope, and the bar's x leads back to the files that are not committed.
use serde_json::{Value, json};

use crate::app::settle_frames;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::one_agent::OneAgent;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Changes panel: commit-detail selection > selecting a commit scopes the detail pane to its diff; the bar's x returns to the working diff",
        scopes_to_the_commit,
    ),
    (
        "Changes panel: restored commit selection > a commit selection restored from detail_view_state names the commit with History collapsed",
        restored,
    ),
    (
        "Changes panel: restored commit selection > a saved commit that a rebase took away says why nothing shows, and the x leads back to the files",
        commit_is_gone,
    ),
    (
        "Changes panel: empty-commit scoped message > a commit with zero changed files shows \"This commit changed no files\", not a scope name or a stuck spinner",
        empty_commit,
    ),
    (
        "Changes panel: file-content cache key isolation across commit selection > re-selecting a file left behind by a commit detour shows its Uncommitted content, not the stale commit content",
        kept_apart_by_commit,
    ),
    (
        "a read that answers late never replaces the file picked after it, and a path is kept apart by scope",
        late_answer,
    ),
]);

/// What a step may take in which the panel opens or changes over.
const PANEL: u64 = 10_000;
const EDITOR: u64 = 8_000;

const COMMIT: &str = "abcdef1234567890";
const ALPHA: &str = "src/alpha.ts";
const BETA: &str = "src/beta.ts";

/// The window of a task that works in a worktree, with its Changes panel.
struct Changes {
    page: Page,
    window: Locator,
    files: Locator,
    bar: Locator,
}

/// A changed file. Its text is one line, so that the line tells which file it is and from where.
fn file(path: &str, counts: [u32; 2], modified: &str) -> Value {
    json!({
        "path": path,
        "status": "M",
        "insertions": counts[0],
        "deletions": counts[1],
        "original": format!("old {path}"),
        "modified": modified,
        "language": "typescript",
    })
}

impl Changes {
    /// Opens the task's window, with the panel still closed. `git` says what the core answers about the repository, whose only commit is
    /// `COMMIT`. `view` is what the task remembers of its window, and History is one choice for all tasks.
    #[track_caller]
    fn open(subject: &str, git: &Value, view: &Value, is_history_open: bool) -> Self {
        let commit = json!({
            "hash": COMMIT, "shortHash": "abcdef1", "parents": [], "authorName": "Ada", "subject": subject,
        });
        let graph = json!({
            "tipHash": COMMIT,
            "baseHash": COMMIT,
            "mergeBaseHash": COMMIT,
            "currentBranch": "feature/commit-detail",
            "truncated": false,
        });
        let page = OneAgent {
            lane: Some("Code Review"),
            task: json!({
                "worktree_path": "/mock/worktrees/commit-detail",
                "branch_name": "feature/commit-detail",
                "base_branch": "main",
                "detail_view_state": if view.is_null() { Value::Null } else { json!(view.to_string()) },
            }),
            config: json!({ "changesHistoryOpen": is_history_open }),
            after: format!(
                "Object.assign(window, {git});
                window.__mockCommitGraph = {graph};
                window.__mockCommitGraph.commits = [{{ ...{commit}, authorTimestamp: new Date().toISOString() }}];"
            ),
            ..OneAgent::default()
        }
        .launch();
        page.locator(r#"[data-swimlane-name="Code Review"]"#)
            .locator("text=The one task")
            .first()
            .click();
        let window = page.get_by_test_id("task-detail-dialog");
        window.wait_visible(8_000);
        Self {
            window,
            files: page.get_by_test_id("changes-file-tree"),
            bar: page.get_by_test_id("commit-selection-bar"),
            page,
        }
    }

    /// Opens the panel, or closes it.
    #[track_caller]
    fn toggle(&self) {
        self.page.get_by_test_id("changes-toggle").click();
    }

    /// Closes the panel, and then the window with its key.
    #[track_caller]
    fn close(&self) {
        self.toggle();
        self.page.press("Control+Shift+W");
        expect(&self.window).not().timeout(8_000).to_be_visible();
    }

    #[track_caller]
    fn pick_commit(&self, subject: &str) {
        self.page
            .get_by_test_id("commit-graph-row")
            .having_text(subject)
            .click();
    }

    /// The x of the bar.
    #[track_caller]
    fn leave_commit(&self) {
        self.bar.get_by_test_id("commit-selection-close").click();
    }

    #[track_caller]
    fn pick_file(&self, path: &str) {
        self.page
            .locator(&format!(
                r#"[data-testid="changes-file-row"][data-path="{path}"]"#
            ))
            .get_by_role(&Role::of("button"))
            .first()
            .click();
    }

    /// The text on the new side of the editor, if there is one.
    #[track_caller]
    fn text(&self) -> Option<String> {
        self.page.read(
            "() => window.__monaco?.editor.getDiffEditors()[0]?.getModifiedEditor()?.getValue() ?? null",
            Value::Null,
        )
    }

    /// Whether the editor has this text right now.
    #[track_caller]
    fn shows(&self, marker: &str) -> bool {
        self.text().is_some_and(|text| text.contains(marker))
    }

    #[track_caller]
    fn expect_text(&self, marker: &str) {
        poll(|| self.text())
            .timeout(EDITOR)
            .until(|text| text.as_ref().is_some_and(|text| text.contains(marker)));
    }

    /// The next read of a file gets no answer until `release_read`.
    #[track_caller]
    fn hold_next_read(&self) {
        self.page.evaluate(
            "() => {
              window.__mockGitFileContentResolve = undefined;
              window.__mockGitFileContentDeferred = true;
            }",
        );
    }

    #[track_caller]
    fn expect_held_read(&self) {
        poll(|| {
            self.page
                .evaluate("() => typeof window.__mockGitFileContentResolve")
        })
        .to_be("function");
    }

    /// Holds reads no longer, lets a held one answer, and gives the page two frames to draw what it makes of it.
    #[track_caller]
    fn release_read(&self) {
        self.page.evaluate(
            "() => {
              window.__mockGitFileContentDeferred = false;
              window.__mockGitFileContentResolve?.();
            }",
        );
        settle_frames(&self.page, 2);
    }
}

fn scopes_to_the_commit() {
    let git = json!({
        "__mockGitDiff": { "files": [file("src/working.ts", [1, 1], "new working")] },
        "__mockGitDiffByCommit": {
            COMMIT: { "files": [file("src/committed.ts", [3, 1], "new committed")] },
        },
    });
    let changes = Changes::open("fix parser", &git, &Value::Null, true);
    let page = &changes.page;
    let working = changes.files.locator("text=working.ts");
    let committed = changes.files.locator("text=committed.ts");
    let scope = page.get_by_test_id("changes-scope-select");
    changes.toggle();
    expect(&working).timeout(PANEL).to_be_visible();
    expect(&scope).to_be_visible();
    expect(&page.get_by_test_id("changes-history-toggle"))
        .timeout(PANEL)
        .to_have_attribute("aria-expanded", "true");

    changes.pick_commit("fix parser");
    expect(&committed).timeout(PANEL).to_be_visible();
    expect(&working).not().to_be_visible();
    expect(&scope).not().to_be_visible();
    expect(&changes.bar).to_be_visible();
    expect(&changes.bar.get_by_test_id("commit-selection-hash")).to_have_text("abcdef1");
    expect(&changes.bar.get_by_test_id("commit-selection-subject")).to_have_text("fix parser");
    committed.click();
    expect(&page.get_by_test_id("diff-editor-area")).to_be_visible();

    changes.leave_commit();
    expect(&working).timeout(PANEL).to_be_visible();
    expect(&committed).not().to_be_visible();
    expect(&scope).to_be_visible();
    expect(&changes.bar).not().to_be_visible();
    changes.close();
}

fn restored() {
    let git = json!({
        "__mockGitDiffByCommit": {
            COMMIT: { "files": [file("src/restored.ts", [1, 1], "new restored")] },
        },
    });
    let view = json!({ "changesSelectedCommit": COMMIT, "changesHistoryCollapsed": true });
    let changes = Changes::open("restored subject line", &git, &view, false);
    let page = &changes.page;
    changes.toggle();
    page.get_by_test_id("changes-history-section")
        .wait_visible(PANEL);
    expect(&page.get_by_test_id("changes-history-toggle"))
        .to_have_attribute("aria-expanded", "false");
    expect(&page.get_by_test_id("commit-graph-panel"))
        .not()
        .to_be_visible();

    // The task remembers only the hash. The subject comes from History, which loads its commits while it is closed too.
    let bar = &changes.bar;
    expect(bar).timeout(PANEL).to_be_visible();
    expect(&bar.get_by_test_id("commit-selection-hash")).to_have_text("abcdef1");
    expect(&bar.get_by_test_id("commit-selection-subject"))
        .timeout(PANEL)
        .to_have_text("restored subject line");
    expect(&changes.files.locator("text=restored.ts"))
        .timeout(PANEL)
        .to_be_visible();
    changes.close();
}

fn commit_is_gone() {
    let gone = "0123456789abcdef";
    let git = json!({
        "__mockGitDiff": { "files": [file("src/working.ts", [1, 0], "a")] },
    });
    let view = json!({ "changesSelectedCommit": gone, "changesHistoryCollapsed": true });
    let changes = Changes::open("restored subject line", &git, &view, true);
    changes.page.evaluate_with(
        "(gone) => {
          const { git } = window.electronAPI;
          const { diffFiles } = git;
          git.diffFiles = async (input) => {
            if (input.commitOid === gone) throw new Error('fatal: bad object');
            return diffFiles(input);
          };
        }",
        gone,
    );
    changes.toggle();
    let bar = changes.window.get_by_test_id("commit-selection-bar");
    let reason = changes.window.get_by_text("fatal: bad object");
    expect(&bar.get_by_test_id("commit-selection-hash")).to_have_text("0123456");
    expect(&reason).to_be_visible();

    changes.leave_commit();
    expect(&bar).to_have_count(0);
    expect(&changes.window.get_by_test_id("changes-file-tree")).to_contain_text("working.ts");
    expect(&reason).to_have_count(0);
}

fn empty_commit() {
    let git = json!({ "__mockGitDiffByCommit": { COMMIT: { "files": [] } } });
    let view = json!({ "changesSelectedCommit": COMMIT });
    let changes = Changes::open("empty merge commit", &git, &view, true);
    changes.toggle();
    // The bar names the commit and not its files, so it is there without any.
    expect(&changes.bar).timeout(PANEL).to_be_visible();
    expect(&changes.bar.get_by_test_id("commit-selection-hash")).to_have_text("abcdef1");

    let message = changes.page.get_by_test_id("diff-no-changes");
    expect(&message).timeout(PANEL).to_be_visible();
    expect(&message).to_contain_text("This commit changed no files");
    // Those are the words for the scopes.
    expect(&message)
        .not()
        .to_contain_text("No uncommitted changes");
    expect(&message).not().to_contain_text("No staged changes");
    expect(&message).not().to_contain_text("No changes vs");
    // Without a file there is no editor that could go on loading.
    expect(&changes.page.get_by_test_id("diff-editor-area")).to_have_count(0);
    changes.close();
}

/// Two files that are changed in the worktree, in the commit and in the branch, each time with another text.
fn two_files() -> Value {
    let files = |from: &str, count: u32| {
        json!({ "files": [
            file(ALPHA, [count, count], &format!("export const marker = \"ALPHA_{from}_MARKER\";")),
            file(BETA, [count, count], &format!("export const marker = \"BETA_{from}_MARKER\";")),
        ] })
    };
    json!({
        "__mockGitDiff": files("UNCOMMITTED", 1),
        "__mockGitDiffByCommit": { COMMIT: files("COMMITTED", 2) },
        "__mockGitDiffByScope": { "branch": files("BRANCH", 3) },
    })
}

fn kept_apart_by_commit() {
    let subject = "cache isolation commit";
    let changes = Changes::open(subject, &two_files(), &Value::Null, true);
    let page = &changes.page;
    changes.toggle();
    page.get_by_test_id("commit-graph-panel")
        .wait_visible(PANEL);
    changes.pick_file(ALPHA);
    expect(&page.get_by_test_id("diff-editor-area"))
        .timeout(EDITOR)
        .to_be_visible();
    changes.expect_text("ALPHA_UNCOMMITTED_MARKER");

    // The file stays picked when the commit is, and when it is left again.
    changes.pick_commit(subject);
    expect(&changes.bar).timeout(PANEL).to_be_visible();
    changes.expect_text("ALPHA_COMMITTED_MARKER");
    changes.pick_file(BETA);
    changes.expect_text("BETA_COMMITTED_MARKER");
    changes.leave_commit();
    changes.expect_text("BETA_UNCOMMITTED_MARKER");

    // The panel shows the text it kept, and reads the file again behind it. The new read is held, so what shows is what was kept. With
    // one place for both, that would be the text of the commit.
    changes.hold_next_read();
    changes.pick_file(ALPHA);
    changes.expect_text("ALPHA_UNCOMMITTED_MARKER");
    let kept = changes.text();
    assert!(
        kept.as_ref()
            .is_some_and(|text| !text.contains("ALPHA_COMMITTED_MARKER")),
        "{kept:?}"
    );
    changes.release_read();
    changes.expect_text("ALPHA_UNCOMMITTED_MARKER");
    changes.close();
}

fn late_answer() {
    let changes = Changes::open("cache isolation commit", &two_files(), &Value::Null, true);

    // The first file of the list opens by itself, and it answers after the second was picked.
    changes.hold_next_read();
    changes.toggle();
    changes.expect_held_read();
    changes.pick_file(BETA);
    changes.expect_text("BETA_UNCOMMITTED_MARKER");
    changes.release_read();
    assert!(changes.shows("BETA_UNCOMMITTED_MARKER"));
    // The late answer was kept: the first file shows it, though a new read of it would get no answer.
    changes.hold_next_read();
    changes.pick_file(ALPHA);
    changes.expect_text("ALPHA_UNCOMMITTED_MARKER");
    changes.release_read();

    // A file that was seen in Branch still shows as Working once it is picked there.
    let scope = |name: &str| {
        changes
            .page
            .get_by_test_id(&format!("changes-scope-{name}"))
            .click();
    };
    scope("branch");
    changes.expect_text("ALPHA_BRANCH_MARKER");
    changes.pick_file(BETA);
    changes.expect_text("BETA_BRANCH_MARKER");
    scope("working");
    changes.expect_text("BETA_UNCOMMITTED_MARKER");

    // The new read is held, so what shows is what was kept.
    changes.hold_next_read();
    changes.pick_file(ALPHA);
    changes.expect_held_read();
    poll(|| changes.text()).timeout(EDITOR).until(|text| {
        text.as_ref()
            .is_some_and(|text| !text.contains("BETA_UNCOMMITTED_MARKER"))
    });
    assert!(changes.shows("ALPHA_UNCOMMITTED_MARKER"));
    changes.release_read();
}
