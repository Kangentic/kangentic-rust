//! A comparison in the Changes panel that ends only after the user has gone on to another file, or has closed the panel. It must put no
//! mark into the file that is on screen now, and throw no error.
//!
//! No real computer is slow at the right moment, so the test holds the answer back. `seeds/diff_swap_stale_view_model.js` says how. All
//! else is read from what is drawn.
use serde_json::{Value, json};

use crate::app::settle_frames;
use crate::diff_editor::scroll_to_bottom;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::one_agent::OneAgent;
use crate::page::{Page, console_errors, unexpected_errors};
use crate::runner::File;
use crate::steps::from_script;

pub const FILE: File = File::free(&[
    (
        "Diff view model across a content swap (Sentry DESKTOP-22) > a diff still computing when a shorter file swaps in throws nothing and marks nothing in it",
        next_file,
    ),
    (
        "Diff view model across a content swap (Sentry DESKTOP-22) > the diff of the file first shown, still computing at the first swap, throws nothing and marks nothing",
        after_the_first_file,
    ),
    (
        "a file whose comparison takes too long is drawn anyway, and leaves nothing of its end in a shorter one",
        takes_too_long,
    ),
    (
        "Diff view model when the task window closes > a close after a file swap, with the answer before it still to come, throws nothing",
        closed_after_a_switch,
    ),
    (
        "Diff view model when the task window closes > a close before the first diff is in throws nothing when it answers, and the next open shows the diff",
        closed_before_the_first,
    ),
]);

const LONG_FILE: &str = "long.txt";
const SHORT_FILE: &str = "short.txt";
const START_MARK: &str = "start line changed";
const LONG_MARK: &str = "yyyyyyyyyyyyyyyyyyyyyyyy";
const SHORT_MARK: &str = "short line changed";

/// A file with these lines changed: the number of the line, and its text before and now.
fn file(name: &str, count: usize, changes: &[(usize, &str, &str)]) -> Value {
    let mut original: Vec<String> = (1..=count)
        .map(|line| format!("shared line {line}"))
        .collect();
    let mut modified = original.clone();
    for (line, before, now) in changes {
        original[line - 1] = (*before).to_owned();
        modified[line - 1] = (*now).to_owned();
    }
    json!({
        "path": name,
        "status": "M",
        "insertions": changes.len(),
        "deletions": changes.len(),
        "original": original.join("\n"),
        "modified": modified.join("\n"),
        "language": "plaintext",
    })
}

fn start_file() -> Value {
    file("start.txt", 30, &[(5, "start line", START_MARK)])
}

/// The new lines have no letter of the old ones. The short file has a line 7 too and did not change it, so an old answer would mark it.
/// Line 300 is far behind its end, where an old answer could throw.
fn long_file() -> Value {
    let old = "xxxxxxxxxxxxxxxxxxxxxxxx";
    file(
        LONG_FILE,
        400,
        &[(7, old, LONG_MARK), (300, old, LONG_MARK)],
    )
}

fn short_file() -> Value {
    file(SHORT_FILE, 10, &[(3, "short line", SHORT_MARK)])
}

struct Diff {
    page: Page,
    area: Locator,
}

impl Diff {
    /// Opens the app with these files changed in the task. The Changes panel shows the first one.
    #[track_caller]
    fn launch(files: &[Value]) -> Self {
        let is_original = from_script("PORT_SPEC_PROGRAM") != "port";
        let gate = include_str!("seeds/diff_swap_stale_view_model.js").trim_end();
        let files = json!({ "files": files });
        let page = OneAgent {
            lane: Some("Code Review"),
            task: json!({
                "worktree_path": "/mock/worktrees/diff-swap",
                "branch_name": "feature/diff-swap",
                "base_branch": "main",
            }),
            after: format!("window.__mockGitDiff = {files};\n({gate})({is_original});"),
            ..OneAgent::default()
        }
        .launch();
        let area = page.get_by_test_id("diff-editor-area");
        Self { page, area }
    }

    #[track_caller]
    fn click_task(&self) {
        self.page
            .locator(r#"[data-swimlane-name="Code Review"]"#)
            .get_by_text("The one task")
            .click();
    }

    #[track_caller]
    fn open_panel(&self) {
        self.click_task();
        expect(&self.page.get_by_test_id("task-detail-dialog")).to_be_visible();
        self.page.get_by_test_id("changes-toggle").click();
        expect(&self.area).to_be_visible();
    }

    /// The panel comes back with its task.
    #[track_caller]
    fn reopen_panel(&self) {
        self.click_task();
        expect(&self.area).to_be_visible();
    }

    #[track_caller]
    fn close_window(&self) {
        // The editor may keep an Escape for itself.
        self.page.press("Control+Shift+W");
        expect(&self.page.get_by_test_id("task-detail-dialog")).to_have_count(0);
    }

    #[track_caller]
    fn pick(&self, file: &str) {
        self.page
            .locator("button")
            .having_text(file)
            .first()
            .click();
    }

    /// The lines that the editor has drawn of the file as it is now.
    fn lines(&self) -> Locator {
        self.area.locator(".editor.modified .view-line")
    }

    fn line(&self, text: &str) -> Locator {
        self.lines().having_text(text).first()
    }

    /// The text of each drawn line that is marked as added.
    #[track_caller]
    fn marked(&self) -> Vec<String> {
        let marked = self.area.locator(".editor.modified").first().evaluate(
            r"(side) => {
              const top = (element) => element.getBoundingClientRect().top;
              const marks = [...side.querySelectorAll('.view-overlays .line-insert')].map(top);
              return [...side.querySelectorAll('.view-line')]
                .filter((line) => marks.some((mark) => Math.abs(mark - top(line)) < 2))
                .map((line) => (line.textContent ?? '').replace(/\u00a0/g, ' '));
            }",
        );
        serde_json::from_value(marked).expect("a list of texts")
    }

    #[track_caller]
    fn expect_marked(&self, line: &str) {
        poll(|| self.marked()).to_be(vec![line]);
    }

    /// Holds each answer from now on.
    #[track_caller]
    fn hold(&self) {
        self.page
            .evaluate("() => { window.__gate.holding = true; }");
    }

    /// What comes from now on passes. What is held stays held.
    #[track_caller]
    fn let_new_through(&self) {
        self.page
            .evaluate("() => { window.__gate.holding = false; }");
    }

    /// Lets the old answer come, and gives the page two frames to draw what it makes of it.
    #[track_caller]
    fn release_old(&self) {
        self.page.evaluate("() => { window.__gate.release(); }");
        settle_frames(&self.page, 2);
    }

    /// The long file is drawn and its comparison is held, so it has no mark.
    #[track_caller]
    fn wait_for_held_long_file(&self) {
        expect(&self.line(LONG_MARK)).to_be_visible();
        poll(|| -> usize { self.page.read("() => window.__gate.count()", Value::Null) })
            .until(|count| *count > 0);
        settle_frames(&self.page, 2);
        assert_eq!(self.marked(), [""; 0]);
    }

    /// From the held long file to the short one, and then the old answer.
    #[track_caller]
    fn switch_under_a_held_answer(&self) {
        self.wait_for_held_long_file();
        self.let_new_through();
        self.pick(SHORT_FILE);
        expect(&self.line(SHORT_MARK)).to_be_visible();
        self.expect_marked(SHORT_MARK);

        self.release_old();
        expect(&self.line(SHORT_MARK)).to_be_visible();
        assert_eq!(self.marked(), [SHORT_MARK]);
    }

    #[track_caller]
    fn expect_no_error(&self) {
        let mut errors = unexpected_errors();
        // The port writes a panic to the console.
        errors.extend(
            console_errors()
                .into_iter()
                .filter(|error| error.contains("panicked")),
        );
        let rejections: Vec<String> = self.page.read("() => window.__rejections", Value::Null);
        errors.extend(rejections);
        assert_eq!(errors, [""; 0]);
    }
}

fn next_file() {
    let diff = Diff::launch(&[start_file(), long_file(), short_file()]);
    diff.open_panel();
    diff.expect_marked(START_MARK);
    diff.hold();
    diff.pick(LONG_FILE);
    diff.switch_under_a_held_answer();
    diff.expect_no_error();
}

/// 0.74.0 compares the first file by another road than the ones after it.
fn after_the_first_file() {
    let diff = Diff::launch(&[long_file(), short_file()]);
    diff.hold();
    diff.open_panel();
    diff.switch_under_a_held_answer();
    diff.expect_no_error();
}

fn takes_too_long() {
    let diff = Diff::launch(&[start_file(), long_file(), short_file()]);
    diff.open_panel();
    diff.expect_marked(START_MARK);

    // A veil lies over the editor until the comparison is there, but not for ever.
    diff.hold();
    diff.pick(LONG_FILE);
    diff.wait_for_held_long_file();
    expect(&diff.area.locator("[data-diff-veil]")).to_have_attribute("data-diff-veil", "timed-out");
    expect(&diff.area.locator(".monaco-diff-editor").first()).to_have_css("opacity", "1");
    assert_eq!(diff.marked(), [""; 0]);

    // From its last line to a file of ten lines.
    scroll_to_bottom(&diff.page);
    expect(&diff.line("shared line 400")).to_be_in_viewport();
    diff.let_new_through();
    diff.pick(SHORT_FILE);
    diff.expect_marked(SHORT_MARK);
    expect(&diff.line(SHORT_MARK)).to_be_in_viewport();
    // The short file has no line with a number of three digits.
    expect(&diff.lines().having_text(pattern(r"line.\d{3}", ""))).to_have_count(0);
    diff.release_old();
    assert_eq!(diff.marked(), [SHORT_MARK]);
    diff.expect_no_error();
}

fn closed_after_a_switch() {
    let diff = Diff::launch(&[start_file(), long_file(), short_file()]);
    diff.open_panel();
    diff.expect_marked(START_MARK);
    diff.hold();
    diff.pick(LONG_FILE);
    diff.wait_for_held_long_file();
    diff.let_new_through();
    diff.pick(SHORT_FILE);
    diff.expect_marked(SHORT_MARK);
    diff.close_window();
    diff.release_old();

    diff.reopen_panel();
    diff.pick(SHORT_FILE);
    diff.expect_marked(SHORT_MARK);
    diff.expect_no_error();
}

fn closed_before_the_first() {
    let diff = Diff::launch(&[long_file(), short_file()]);
    diff.hold();
    diff.open_panel();
    diff.wait_for_held_long_file();
    diff.let_new_through();
    diff.close_window();
    diff.release_old();

    // This one compares after the old answer came, so whatever that threw has been thrown by now.
    diff.reopen_panel();
    diff.expect_marked(LONG_MARK);
    diff.expect_no_error();
}
