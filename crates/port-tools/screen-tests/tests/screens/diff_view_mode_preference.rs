//! Whether a diff is drawn side by side or as one text. It is one choice for all diffs, with two places to make it: the buttons over the
//! diff in the Changes panel, and the Changes page of the settings.
use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, Text, pattern};
use crate::one_agent::OneAgent;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "diffViewMode: in-diff toggle persists across panel reopen > default is split; switching to inline persists after panel reopen",
        stays_after_reopening,
    ),
    (
        "diffViewMode: Changes settings tab reflects and drives the same value > Changes tab Layout control reflects the toggle and can update config",
        settings_have_the_same,
    ),
]);

const WAIT: u64 = 3_000;
const GIT: &str = "window.__mockGitDiff = { files: [{
  path: 'src/renderer/components/Foo.tsx', status: 'M', insertions: 3, deletions: 1, binary: false,
  original: 'const x = 1;\\n', modified: 'const x = 2;\\n', language: 'typescript',
}] };";

/// The Changes panel of a task with one changed file, and its two buttons.
struct Diff {
    page: Page,
    window: Locator,
    panel_button: Locator,
    split: Locator,
    inline: Locator,
}

impl Diff {
    #[track_caller]
    fn open() -> Self {
        let page = OneAgent {
            lane: Some("Code Review"),
            task: json!({
                "worktree_path": "/mock/worktrees/diffviewmode-pref",
                "branch_name": "feature/diffviewmode-pref",
                "base_branch": "main",
            }),
            after: GIT.to_owned(),
            ..OneAgent::default()
        }
        .launch();
        page.locator(r#"[data-swimlane-name="Code Review"]"#)
            .locator("text=The one task")
            .first()
            .click();
        let diff = Self {
            window: page.get_by_test_id("task-detail-dialog"),
            panel_button: page.get_by_test_id("changes-toggle"),
            split: page.get_by_test_id("diff-view-split"),
            inline: page.get_by_test_id("diff-view-inline"),
            page,
        };
        diff.window.wait_visible(5_000);
        expect(&diff.panel_button).to_be_visible();
        diff.panel_button.click();
        expect(&diff.split).timeout(8_000).to_be_visible();
        expect(&diff.inline).to_be_visible();
        diff
    }

    /// Waits until this is what the core has kept.
    #[track_caller]
    fn expect_kept(&self, mode: &str) {
        let kept = || -> Value {
            self.page
                .evaluate("async () => (await window.electronAPI.config.get()).diffViewMode")
        };
        poll(kept).timeout(WAIT).to_be(mode);
    }
}

/// The look of the button that is chosen.
fn chosen() -> Text {
    pattern("bg-surface-raised", "")
}

fn stays_after_reopening() {
    let diff = Diff::open();
    expect(&diff.split).timeout(WAIT).to_have_class(chosen());
    expect(&diff.inline).not().to_have_class(chosen());
    diff.inline.click();
    expect(&diff.inline).timeout(WAIT).to_have_class(chosen());
    expect(&diff.split).not().to_have_class(chosen());
    diff.expect_kept("inline");

    diff.panel_button.click();
    expect(&diff.split).not().timeout(WAIT).to_be_visible();
    diff.panel_button.click();
    expect(&diff.inline).timeout(8_000).to_be_visible();
    expect(&diff.inline).timeout(WAIT).to_have_class(chosen());
    expect(&diff.split).not().to_have_class(chosen());
}

fn settings_have_the_same() {
    let diff = Diff::open();
    let page = &diff.page;
    diff.inline.click();
    diff.expect_kept("inline");
    diff.panel_button.click();
    // A key that is pressed goes to the terminal in the window, which keeps an Escape for its agent.
    page.evaluate(
        "() => { document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); }",
    );
    diff.window.wait_hidden(WAIT);

    page.get_by_test_id("settings-button").click();
    page.get_by_test_id("settings-panel").wait_visible(WAIT);
    page.locator(r#"h2:has-text("Settings")"#)
        .wait_visible(WAIT);
    page.get_by_role(&Role::named("button", "Changes")).click();
    let layout = page.get_by_test_id("diff-view-mode-choice");
    expect(&layout).timeout(WAIT).to_be_visible();
    expect(&layout.get_by_role(&Role::named("radio", "Inline")))
        .timeout(WAIT)
        .to_have_attribute("aria-checked", "true");

    let side_by_side = layout.get_by_role(&Role::named("radio", "Side by side"));
    side_by_side.click();
    diff.expect_kept("split");
    expect(&side_by_side).to_have_attribute("aria-checked", "true");
}
