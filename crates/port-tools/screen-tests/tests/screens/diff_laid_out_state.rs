//! What the Changes panel says of its diff in `data-diff-state`. `laid-out` means that the changes of the file are there, and the folds too
//! when they are on. Before that, and from the start of a switch to another file, it says `pending`. The pictures of the docs wait for it.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::diff_editor::first_change_line;
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::one_agent::OneAgent;
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "DiffViewer data-diff-state (collapse off) > opening a Changes diff reaches laid-out for that file, and switching files goes back to pending and reaches laid-out on the new file, never stale",
        without_folds,
    ),
    (
        "DiffViewer data-diff-state (collapse on) > opening a Changes diff reaches laid-out for that file, and switching files goes back to pending and reaches laid-out on the new file, never stale",
        with_folds,
    ),
]);

const LAID_OUT: u64 = 15_000;
/// The one change of each file. No other file has one on that line, so the line tells whose diff is on screen.
const FIRST_CHANGE: i64 = 20;
const SECOND_CHANGE: i64 = 45;

/// A state that the diff had, and where the first change on screen was then.
#[derive(Debug, Deserialize)]
struct Entry {
    state: Option<String>,
    change_line: i64,
}

impl Entry {
    fn is(&self, state: &str) -> bool {
        self.state.as_deref() == Some(state)
    }
}

#[derive(Deserialize)]
struct Fonts {
    editor: Option<String>,
    app: String,
}

fn file(name: &str, label: &str, change: i64) -> Value {
    let text = |is_changed: bool| {
        let lines: Vec<String> = (1..=80)
            .map(|line| {
                if is_changed && line == change {
                    format!("{label} line changed")
                } else {
                    format!("shared {label} line {line}")
                }
            })
            .collect();
        lines.join("\n")
    };
    json!({
        "path": name,
        "status": "M",
        "insertions": 1,
        "deletions": 1,
        "original": text(false),
        "modified": text(true),
        "language": "plaintext",
    })
}

/// Opens the Changes panel of a task, which shows the first of two files.
#[track_caller]
fn open_diff(folds_unchanged: bool) -> Page {
    let files = json!([
        file("first.txt", "first", FIRST_CHANGE),
        file("second.txt", "second", SECOND_CHANGE),
    ]);
    let page = OneAgent {
        lane: Some("Code Review"),
        task: json!({
            "worktree_path": "/mock/worktrees/diff-laid-out",
            "branch_name": "feature/diff-laid-out",
            "base_branch": "main",
        }),
        config: json!({ "diffCollapseUnchanged": folds_unchanged }),
        after: format!(
            "window.__mockGitDiff = {{ files: {files} }};\n{}",
            include_str!("seeds/diff_laid_out_state.js")
        ),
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
    page.get_by_test_id("diff-editor-area").wait_visible(10_000);
    page
}

/// All states that the diff had, without the first ones.
#[track_caller]
fn states_after(page: &Page, count: usize) -> Vec<Entry> {
    page.read("(count) => window.__diffStateLog.slice(count)", count)
}

fn without_folds() {
    says_when_it_is_laid_out(false);
}

fn with_folds() {
    says_when_it_is_laid_out(true);
}

#[track_caller]
fn says_when_it_is_laid_out(folds_unchanged: bool) {
    set_timeout(45_000);
    let page = open_diff(folds_unchanged);
    let area = page.get_by_test_id("diff-editor-area");
    expect(&area)
        .timeout(LAID_OUT)
        .to_have_attribute("data-diff-state", "laid-out");
    assert_eq!(first_change_line(&page), FIRST_CHANGE);
    if folds_unchanged {
        // At once and without a wait, because the folds belong to the layout.
        assert!(page.locator(".diff-hidden-lines").count() > 0);
    }

    // The editor has the font of the app, and not the one its library takes for each system.
    let fonts: Fonts = page.read(
        "() => ({
          editor: window.__monaco?.editor.getDiffEditors()[0]?.getModifiedEditor().getRawOptions().fontFamily ?? null,
          app: getComputedStyle(document.documentElement).getPropertyValue('--font-mono').trim(),
        })",
        Value::Null,
    );
    assert!(!fonts.app.is_empty());
    assert_eq!(fonts.editor, Some(fonts.app));

    let before = states_after(&page, 0).len();
    page.locator("button")
        .having_text("second.txt")
        .first()
        .click();
    // The switch begins only after the click, so the first file can still be the one that is laid out.
    poll(|| {
        states_after(&page, before)
            .iter()
            .any(|entry| entry.is("pending"))
    })
    .timeout(LAID_OUT)
    .to_be(true);
    expect(&area)
        .timeout(LAID_OUT)
        .to_have_attribute("data-diff-state", "laid-out");
    assert_eq!(first_change_line(&page), SECOND_CHANGE);

    let states = states_after(&page, before);
    let was_pending = states.iter().any(|entry| entry.is("pending"));
    assert!(was_pending, "{states:?}");
    assert!(states[states.len() - 1].is("laid-out"), "{states:?}");
    // It never called the diff of the file before the new one.
    for entry in states.iter().filter(|entry| entry.is("laid-out")) {
        assert_eq!(entry.change_line, SECOND_CHANGE, "{states:?}");
    }
}
