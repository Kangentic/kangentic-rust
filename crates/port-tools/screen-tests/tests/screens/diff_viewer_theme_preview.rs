//! The diff in the Changes panel has the theme that the app shows. So it changes too while the mouse rests on a theme in the settings, and
//! comes back when the mouse leaves. The editor has only a light and a dark theme, and its name is a class of the editor.
use serde_json::json;

use crate::expect::poll;
use crate::locator::{Find, Role};
use crate::one_agent::OneAgent;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "DiffViewer follows the Theme tab hover preview > paints vs-dark for the committed dark theme before any preview",
        dark_at_first,
    ),
    (
        "DiffViewer follows the Theme tab hover preview > hovering a light-base tile flips the diff pane to vs, and leaving the grid reverts it",
        follows_the_mouse,
    ),
]);

const DARK: &str = "vs-dark";
const LIGHT: &str = "vs";
const GIT: &str = "window.__mockGitDiff = { files: [{
  path: 'src/theme-preview-file.ts', status: 'M', insertions: 1, deletions: 1, binary: false, language: 'typescript',
  original: 'first line\\noriginal second line\\nthird line\\n',
  modified: 'first line\\nmodified second line\\nthird line\\n',
}] };";

/// The app in its usual dark theme, with a diff on screen.
#[track_caller]
fn open_diff() -> Page {
    let page = OneAgent {
        lane: Some("Code Review"),
        task: json!({
            "worktree_path": "/mock/worktrees/diffviewer-theme",
            "branch_name": "feature/diffviewer-theme",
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
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(5_000);
    page.get_by_test_id("changes-toggle").click();
    page.get_by_test_id("diff-editor-area").wait_visible(8_000);
    page.wait_for_function(
        "() => window.__monaco?.editor.getDiffEditors().length === 1",
        (),
        8_000,
    );
    page
}

/// Whether an editor has this theme. A diff has several, and the first one in the page is only its edge, which has none.
#[track_caller]
fn has_theme(page: &Page, theme: &str) -> bool {
    page.read(
        "(theme) => [...document.querySelectorAll('.monaco-editor')].some((editor) => editor.classList.contains(theme))",
        theme,
    )
}

fn dark_at_first() {
    let page = open_diff();
    poll(|| has_theme(&page, DARK)).to_be(true);
    assert!(!has_theme(&page, LIGHT));
}

fn follows_the_mouse() {
    let page = open_diff();
    page.get_by_test_id("settings-button").click();
    page.locator(r#"h2:has-text("Settings")"#)
        .wait_visible(3_000);
    page.get_by_role(&Role::exactly("button", "Theme")).click();
    page.get_by_test_id("theme-grid").wait_visible(3_000);
    // The window with the diff stays behind the settings.
    let count = page.evaluate("() => window.__monaco?.editor.getDiffEditors().length ?? 0");
    assert_eq!(count, 1);

    page.get_by_test_id("theme-tile-clay").hover();
    poll(|| has_theme(&page, LIGHT)).to_be(true);
    assert!(!has_theme(&page, DARK));

    // The name of the setting is outside of the grid.
    page.get_by_test_id("setting-row-theme")
        .locator(":scope > div")
        .first()
        .hover();
    poll(|| has_theme(&page, DARK)).to_be(true);
    assert!(!has_theme(&page, LIGHT));
}
