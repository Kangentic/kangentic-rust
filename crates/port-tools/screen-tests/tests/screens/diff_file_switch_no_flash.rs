//! What the Changes panel draws while it goes from one file to another. The editor takes several frames to lay a file out, and a veil lies
//! over it for that time. So a user sees the file from before and then the new one as it stays, and none of the steps between.
//!
//! The veil has a limit in time. A switch that takes longer, on a busy computer, draws its steps and says `timed-out`. So the test goes
//! from file to file until one switch was fast enough, and looks at that one. Without a veil there is none, and the test fails.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::settle_frames;
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::OneAgent;
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "a live refresh of the same file is never veiled, and the same recorder sees the veil on a file switch",
        refresh_has_no_veil,
    ),
    (
        "a file switch draws the outgoing file and then the incoming file laid out, nothing between (collapse on)",
        nothing_between_with_folds,
    ),
    (
        "a file switch draws the outgoing file and then the incoming file laid out, nothing between (collapse off)",
        nothing_between_without_folds,
    ),
]);

const CASE: u64 = 45_000;
const LAID_OUT: u64 = 15_000;
const SWITCHES: usize = 6;
const FILES: [&str; 2] = ["first.txt", "second.txt"];

/// What one frame draws.
#[derive(Debug, Deserialize)]
struct Frame {
    veil: Option<String>,
    state: Option<String>,
    /// The editor can be seen.
    drawn: bool,
    /// How many lines there are, the text of the topmost one, how many folds, and how many marks of a change.
    picture: String,
}

impl Frame {
    fn has_veil(&self, value: &str) -> bool {
        self.veil.as_deref() == Some(value)
    }

    fn is(&self, state: &str) -> bool {
        self.state.as_deref() == Some(state)
    }
}

/// A long file with its one change far from the first line. So its top, its folds and the place where it opens are three pictures.
fn long_file(name: &str, label: &str, change: usize) -> Value {
    let mut lines: Vec<String> = (1..=400)
        .map(|line| format!("{label} line {line}"))
        .collect();
    let original = lines.join("\n");
    lines[change - 1] = format!("{label} line changed");
    json!({
        "path": name,
        "status": "M",
        "insertions": 1,
        "deletions": 1,
        "original": original,
        "modified": lines.join("\n"),
        "language": "plaintext",
    })
}

/// The Changes panel of a task, with the first file open.
struct Diff {
    page: Page,
    area: Locator,
}

impl Diff {
    #[track_caller]
    fn open(folds_unchanged: bool) -> Self {
        let files = json!([
            long_file(FILES[0], "first", 150),
            long_file(FILES[1], "second", 260),
        ]);
        let page = OneAgent {
            lane: Some("Code Review"),
            task: json!({
                "worktree_path": "/mock/worktrees/diff-no-flash",
                "branch_name": "feature/diff-no-flash",
                "base_branch": "main",
            }),
            config: json!({ "diffCollapseUnchanged": folds_unchanged }),
            after: format!(
                "window.__mockGitDiff = {{ files: {files} }};\n{}",
                include_str!("seeds/diff_file_switch_no_flash.js")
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
        let area = page.get_by_test_id("diff-editor-area");
        area.wait_visible(10_000);
        Self { page, area }
    }

    #[track_caller]
    fn expect_laid_out(&self) {
        expect(&self.area)
            .timeout(LAID_OUT)
            .to_have_attribute("data-diff-state", "laid-out");
    }

    #[track_caller]
    fn pick(&self, file: &str) {
        self.page
            .locator("button")
            .having_text(file)
            .first()
            .click();
    }

    #[track_caller]
    fn start_frames(&self) {
        self.page
            .evaluate("() => { window.__diffFrames = []; window.__diffFramesOn = true; }");
    }

    #[track_caller]
    fn frames(&self) -> Vec<Frame> {
        self.page.read("() => window.__diffFrames", Value::Null)
    }

    /// Goes to a file, and gives back each frame from before the click until two frames after the new file is laid out.
    #[track_caller]
    fn record_switch(&self, file: &str) -> Vec<Frame> {
        self.start_frames();
        poll(|| self.frames().len()).until(|count| *count > 0);
        self.pick(file);
        // The switch begins only after the click, so the file from before can still be the one that is laid out.
        poll(|| self.frames().iter().any(|frame| frame.is("pending")))
            .timeout(LAID_OUT)
            .to_be(true);
        self.expect_laid_out();
        settle_frames(&self.page, 2);
        self.page
            .evaluate("() => { window.__diffFramesOn = false; }");
        self.frames()
    }

    /// Every value the veil had since the page began to write them down.
    #[track_caller]
    fn veils(&self) -> Vec<String> {
        self.page.read("() => window.__veilSeen", Value::Null)
    }

    /// The text of the new side. The editor draws a space as one that does not break.
    #[track_caller]
    fn text(&self) -> String {
        self.page.read(
            r#"() => {
              const side = document.querySelector('[data-testid="diff-editor-area"] .monaco-diff-editor .editor.modified');
              return (side?.textContent ?? '').replace(/\u00a0/g, ' ');
            }"#,
            Value::Null,
        )
    }
}

/// A file that changes while somebody reads it must not vanish for a moment each time.
fn refresh_has_no_veil() {
    set_timeout(CASE);
    let diff = Diff::open(true);
    diff.expect_laid_out();
    diff.page
        .evaluate(include_str!("seeds/diff_file_switch_no_flash_veil.js").trim_end());
    diff.start_frames();
    poll(|| diff.text())
        .timeout(10_000)
        .until(|text| text.contains("first line changed"));
    diff.page.evaluate(
        "() => {
          const [first] = window.__mockGitDiff.files;
          first.modified = first.modified.replace('first line changed', 'first line refreshed by a live push');
          window.__mockFireDiffChanged();
        }",
    );
    poll(|| diff.text())
        .timeout(10_000)
        .until(|text| text.contains("refreshed by a live push"));
    diff.expect_laid_out();
    // The editor did take the new text in, so there was something to veil.
    let is_pending = diff.frames().iter().any(|frame| frame.is("pending"));
    assert!(is_pending, "the editor was never without its layout");
    let veils = diff.veils();
    assert!(!veils.iter().any(|veil| veil == "on"), "{veils:?}");
    let veils = diff.veils();
    assert!(!veils.iter().any(|veil| veil == "timed-out"), "{veils:?}");

    // What wrote nothing down does see the veil when there is one.
    diff.pick(FILES[1]);
    poll(|| diff.veils())
        .timeout(LAID_OUT)
        .until(|veils| veils.iter().any(|veil| veil == "on"));
}

fn nothing_between_with_folds() {
    draws_nothing_between(true);
}

fn nothing_between_without_folds() {
    draws_nothing_between(false);
}

#[track_caller]
fn draws_nothing_between(folds_unchanged: bool) {
    set_timeout(CASE);
    let diff = Diff::open(folds_unchanged);
    diff.expect_laid_out();
    let mut judged = None;
    for turn in 1..=SWITCHES {
        let frames = diff.record_switch(FILES[turn % FILES.len()]);
        let has = |veil: &str| frames.iter().any(|frame| frame.has_veil(veil));
        if has("on") && !has("timed-out") {
            judged = Some(frames);
            break;
        }
    }
    let frames = present(judged, "switch that was veiled and fast enough");

    let before = &frames[0];
    let after = &frames[frames.len() - 1];
    assert!(before.drawn, "{before:?}");
    assert!(after.drawn, "{after:?}");
    assert_eq!(after.state.as_deref(), Some("laid-out"));
    assert_eq!(after.veil.as_deref(), Some("off"));
    // Else a frame of the one could not be told from a frame of the other.
    assert_ne!(after.picture, before.picture);

    let stray: Vec<&str> = frames
        .iter()
        .filter(|frame| frame.drawn)
        .map(|frame| frame.picture.as_str())
        .filter(|picture| *picture != before.picture && *picture != after.picture)
        .collect();
    assert_eq!(stray, [""; 0], "neither the file before nor the new one");
}
