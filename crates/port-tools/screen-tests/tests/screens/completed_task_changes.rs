//! What a completed task changed, read from the commits in git and never from a folder somebody works in. The Changes tab lists the files
//! of the whole change, and a commit chosen in its History narrows that to one. The Summary and the strip show the same change, a window
//! of its own can too, and a task with nothing to show says why.
use serde_json::{Value, json};

use crate::app::{WINDOW, fill, open_app_after, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;
use crate::values::assert_matches;

pub const FILE: File = File::free(&[
    (
        "Completed task: Changes tab over a landed range > at rest it lists the range's files and reads none of the checkout",
        reads_no_checkout,
    ),
    (
        "Completed task: Changes tab over a landed range > a History row narrows the list to its commit; the x and Escape go back to all changes",
        narrows_to_a_commit,
    ),
    (
        "Completed task: Changes tab over a landed range > the strip shows the range's totals, not the figure stored while the run worked",
        totals_in_the_strip,
    ),
    (
        "Completed task: Changes tab over a landed range > the Summary lists git's files with status and lines, and its rows open the Changes tab",
        from_the_summary,
    ),
    (
        "Completed task: a selected History commit inside a landed range > a commit's file list that lands after the selection bar close button lets go of it is dropped",
        late_after_the_button,
    ),
    (
        "Completed task: a selected History commit inside a landed range > a commit's file list that lands after Escape lets go of it is dropped",
        late_after_escape,
    ),
    (
        "Completed task: a selected History commit inside a landed range > a selected commit's file content request drops the range, and at rest it carries it",
        asks_for_the_commit,
    ),
    (
        "Completed task: detached Changes windows > a detached Changes window of a completed task lists the range's files and watches nothing",
        window_of_its_own,
    ),
    (
        "Completed task: detached Changes windows > a file window opened from a completed task reads the range and never subscribes to a working tree",
        window_of_a_file,
    ),
    (
        "Completed task: Changes tab with no single range > the commits are listed on their own, and a file opens in the newest commit that touched it",
        without_a_range,
    ),
    (
        "Completed task: Changes tab with nothing to show > no-commits reads as one line under an icon",
        no_commits,
    ),
    (
        "Completed task: Changes tab with nothing to show > indexing-off reads as one line under an icon",
        indexing_off,
    ),
    (
        "Completed task: Changes tab with nothing to show > not-in-clone reads as one line under an icon",
        not_in_clone,
    ),
    (
        "Completed task: Changes tab with nothing to show > a failed read says so, and Retry reads again",
        failed_read,
    ),
    (
        "Completed task: Changes tab with nothing to show > while its Changes window is detached the tab points there instead of showing a second copy",
        while_detached,
    ),
]);

const PROJECT: &str = "proj-completed-changes";
const TASK: &str = "task-completed-changes";
const FOLDER: &str = "/mock/completed-changes";

// The commits, and the one before them.
const NEWEST: &str = "f4657fdaa1b2c3d4e5f60718293a4b5c6d7e8f90";
const MIDDLE: &str = "4f6fb55aa1b2c3d4e5f60718293a4b5c6d7e8f90";
const OLDEST: &str = "0c1d2e3aa1b2c3d4e5f60718293a4b5c6d7e8f90";
const BASE: &str = "47df392aa1b2c3d4e5f60718293a4b5c6d7e8f90";
/// What the middle one says. It changed only the panel.
const MIDDLE_SUBJECT: &str = "feat: read a completed task from git";

const RESOLVER: &str = "src/main/git/task-changes.ts";
const PANEL: &str = "src/renderer/changes/ChangesPanel.tsx";
const DOCS: &str = "docs/architecture.md";
const TEST: &str = "tests/unit/task-changes.test.ts";

/// Longer than usual, because the panel loads with its editor.
const WAIT: u64 = 10_000;
/// History starts closed. The user of these cases has opened it before.
const HISTORY_OPEN: &str = "window.__mockConfigOverrides = { changesHistoryOpen: true };";
/// Writes down from now on what the page asks git by these methods.
const RECORD: &str = "(names) => {
  const git = window.electronAPI.git;
  window.__asked ??= [];
  for (const name of names) {
    const original = git[name];
    git[name] = (...values) => {
      window.__asked.push({ name, values });
      return original.apply(git, values);
    };
  }
}";

fn range() -> Value {
    json!({ "base": BASE, "head": NEWEST })
}

fn commit(hash: &str, parent: &str, subject: &str) -> Value {
    json!({
        "hash": hash,
        "shortHash": &hash[..7],
        "parents": [parent],
        "authorName": "Ada",
        "authorTimestamp": "2026-10-13T05:00:00.000Z",
        "subject": subject,
        "webUrl": format!("https://github.com/example/example/commit/{hash}"),
    })
}

fn newest() -> Value {
    commit(NEWEST, MIDDLE, "docs: describe the range read")
}

/// Three commits that came one after the other, so all of them are one range.
fn landed() -> Value {
    json!({
        "range": range(),
        "commits": [
            newest(),
            commit(MIDDLE, OLDEST, MIDDLE_SUBJECT),
            commit(OLDEST, BASE, "test: pin the resolver"),
        ],
        "files": [
            { "path": RESOLVER, "status": "A", "insertions": 410, "deletions": 0 },
            { "path": PANEL, "status": "M", "insertions": 120, "deletions": 80 },
            { "path": DOCS, "status": "M", "insertions": 36, "deletions": 24 },
        ],
        "totals": { "insertions": 566, "deletions": 104, "filesChanged": 3 },
        "webProviderName": "GitHub",
    })
}

/// Two commits with one of another task between them, so there is no single range.
fn scattered() -> Value {
    json!({
        "range": null,
        "commits": [newest(), commit(OLDEST, BASE, "test: pin the resolver")],
        "files": [
            {
                "path": DOCS,
                "status": "M",
                "insertions": 30,
                "deletions": 2,
                "newestCommitSha": NEWEST,
            },
            {
                "path": TEST,
                "status": "A",
                "insertions": 12,
                "deletions": 0,
                "newestCommitSha": OLDEST,
            },
        ],
        "totals": null,
    })
}

struct App {
    page: Page,
}

impl Find for App {
    fn locator(&self, selector: &str) -> Locator {
        self.page.locator(selector)
    }
}

/// The row of a file in the list of the panel.
fn file_row(around: &impl Find, path: &str) -> Locator {
    around.locator(&format!(
        r#"[data-testid="changes-file-row"][data-path="{path}"]"#
    ))
}

impl App {
    /// Opens a page on which git answers this about the task. `more` runs after the seed.
    #[track_caller]
    fn load(changes: &Value, size: (u32, u32), more: &str) -> Self {
        let seed = fill(
            include_str!("seeds/completed_task_changes.js"),
            &[
                ("NEWEST", NEWEST),
                ("MIDDLE", MIDDLE),
                ("OLDEST", OLDEST),
                ("BASE", BASE),
                ("CHANGES", &changes.to_string()),
            ],
        );
        let how = Open {
            size: Some(size),
            ..Open::default()
        };
        let page = open_app_after(&how, &[HISTORY_OPEN], &[&seed, more]);
        Self { page }
    }

    #[track_caller]
    fn launch(changes: &Value) -> Self {
        let app = Self::load(changes, WINDOW, "");
        app.page.wait_for_selector("text=Kangentic", 15_000);
        app
    }

    /// A window of its own, which knows what it shows before it draws. It asks git at once, so all it asks is written down from the
    /// start.
    #[track_caller]
    fn launch_window(kind: &str, params: &Value) -> Self {
        let descriptor = json!({ "kind": kind, "params": params });
        let methods = json!(["subscribeDiff", "diffFiles", "fileContent", "branchSummary"]);
        let more = format!(
            "window.electronAPI.popOut.descriptor = {descriptor};
             ({RECORD})({methods});"
        );
        Self::load(&landed(), (1200, 800), &more)
    }

    /// The app with the task's window open.
    #[track_caller]
    fn open(changes: &Value) -> Self {
        let app = Self::launch(changes);
        app.open_task();
        app
    }

    /// The same with the Changes tab chosen.
    #[track_caller]
    fn open_changes(changes: &Value) -> Self {
        let app = Self::open(changes);
        app.open_tab();
        app
    }

    #[track_caller]
    fn open_task(&self) {
        self.locator(r#"[data-swimlane-name="Done"]"#)
            .wait_visible(10_000);
        self.locator("text=Completed Changes Task").click();
        expect(&self.get_by_test_id("completed-task-view")).to_be_visible();
    }

    fn tab(&self, name: &str) -> Locator {
        self.get_by_role(&Role::named("tab", name))
    }

    #[track_caller]
    fn open_tab(&self) {
        self.tab("Changes").click();
        expect(&self.panel()).to_be_visible();
    }

    fn panel(&self) -> Locator {
        self.get_by_test_id("completed-panel-changes")
    }

    fn file(&self, path: &str) -> Locator {
        file_row(&self.panel(), path)
    }

    #[track_caller]
    fn expect_file(&self, path: &str) {
        expect(&self.file(path)).timeout(WAIT).to_be_visible();
    }

    #[track_caller]
    fn open_file(&self, path: &str) {
        self.file(path)
            .get_by_role(&Role::of("button"))
            .first()
            .click();
    }

    /// Chooses the commit with these words in the History.
    #[track_caller]
    fn choose_commit(&self, subject: &str) {
        self.panel()
            .get_by_test_id("commit-graph-row")
            .having_text(subject)
            .get_by_test_id("commit-graph-row-select")
            .click();
    }

    /// The bar that names the chosen commit.
    fn commit_bar(&self) -> Locator {
        self.panel().get_by_test_id("commit-selection-bar")
    }

    fn close_commit(&self) -> Locator {
        self.panel().get_by_test_id("commit-selection-close")
    }

    #[track_caller]
    fn expect_commit(&self, short_hash: &str) {
        expect(&self.panel().get_by_test_id("commit-selection-hash"))
            .timeout(WAIT)
            .to_have_text(short_hash);
    }

    #[track_caller]
    fn record(&self, methods: &[&str]) {
        self.page.evaluate_with(RECORD, methods);
    }

    /// What each question by this method asked for, the oldest first.
    #[track_caller]
    fn asked(&self, method: &str) -> Vec<Value> {
        self.page.read(
            "(name) => window.__asked.filter((one) => one.name === name).map((one) => one.values[0] ?? null)",
            method,
        )
    }

    #[track_caller]
    fn expect_never_asked(&self, methods: &[&str]) {
        for method in methods {
            let asked = self.asked(method);
            assert!(asked.is_empty(), "{method}: {asked:?}");
        }
    }

    /// Waits until the page has asked for the text of a file more often than this.
    #[track_caller]
    fn wait_for_text_asked(&self, more_than: usize, limit: u64) {
        poll(|| self.asked("fileContent").len())
            .timeout(limit)
            .until(|count| *count > more_than);
    }

    /// Makes the answers about the files of one commit wait until `release_answers`. All others go through.
    #[track_caller]
    fn hold_answers(&self) {
        self.page.evaluate(
            "() => {
              const git = window.electronAPI.git;
              const original = git.diffFiles;
              window.__held = [];
              git.diffFiles = async (request) => {
                if (!request?.commitOid) return original.call(git, request);
                const held = { commit: request.commitOid, delivered: false };
                const gate = new Promise((resolve) => { held.release = resolve; });
                window.__held.push(held);
                const answer = await original.call(git, request);
                await gate;
                held.delivered = true;
                return answer;
              };
            }",
        );
    }

    /// Gives all of them out, and lets the page draw what they change.
    #[track_caller]
    fn release_answers(&self) {
        self.page
            .evaluate("() => { for (const held of window.__held) held.release(); }");
        let all_delivered = || {
            self.page
                .evaluate("() => window.__held.every((held) => held.delivered)")
        };
        poll(all_delivered).to_be(true);
        settle_frames(&self.page, 2);
    }

    /// Tells the page which windows of their own are open now.
    #[track_caller]
    fn set_windows(&self, keys: &[String]) {
        self.page
            .evaluate_with("(keys) => { window.__mockFirePopOutChanged(keys); }", keys);
    }
}

fn reads_no_checkout() {
    let app = App::launch(&landed());
    let of_the_checkout = [
        "subscribeDiff",
        "branchSummary",
        "blame",
        "fileHistory",
        "commitGraph",
        "diffFiles",
    ];
    app.record(&of_the_checkout);
    app.record(&["fileContent"]);
    app.open_task();
    app.open_tab();
    for path in [RESOLVER, PANEL, DOCS] {
        app.expect_file(path);
    }
    let panel = app.panel();
    // No folder is behind it, so there is no choice between its changes, and nothing says that this is the folder of the project.
    expect(&panel.get_by_test_id("changes-scope-select")).to_have_count(0);
    expect(&panel.get_by_test_id("changes-project-folder")).to_have_count(0);

    let history = panel.get_by_test_id("changes-history-toggle");
    expect(&history).to_have_attribute("aria-expanded", "true");
    expect(&panel.get_by_test_id("commit-graph-row")).to_have_count(3);
    let count = history.get_by_test_id("changes-history-count");
    expect(&count).to_have_text("3");
    expect(&count.locator("xpath=..")).to_have_accessible_description("3 commits for this task");
    expect(&panel.get_by_test_id("commit-hash-link")).to_have_count(3);

    // Both sides of a file come from commits.
    app.open_file(RESOLVER);
    expect(&app.get_by_test_id("diff-editor-area"))
        .timeout(WAIT)
        .to_be_visible();
    app.wait_for_text_asked(0, 5_000);
    for request in app.asked("fileContent") {
        assert_matches(
            &request,
            &json!({ "range": range(), "projectPath": FOLDER }),
        );
        assert!(request["worktreePath"].is_null(), "{request}");
    }
    app.expect_never_asked(&of_the_checkout);
}

fn narrows_to_a_commit() {
    // The app opens, and then five steps may take ten seconds each.
    set_timeout(45_000);
    let app = App::open_changes(&landed());
    app.expect_file(DOCS);

    app.choose_commit(MIDDLE_SUBJECT);
    app.expect_commit("4f6fb55");
    expect(&app.close_commit()).to_have_accessible_description("Back to all changes");
    app.expect_file(PANEL);
    expect(&app.file(DOCS)).to_have_count(0);

    app.close_commit().click();
    expect(&app.commit_bar()).to_have_count(0);
    expect(&app.file(DOCS)).to_be_visible();

    // The first Escape lets go of the commit, and only the next one closes the window.
    app.choose_commit("test: pin the resolver");
    expect(&app.commit_bar()).timeout(WAIT).to_be_visible();
    app.page.press("Escape");
    expect(&app.commit_bar()).to_have_count(0);
    let window = app.get_by_test_id("completed-task-view");
    expect(&window).to_be_visible();
    app.page.press("Escape");
    expect(&window).timeout(8_000).to_have_count(0);
}

fn totals_in_the_strip() {
    let app = App::open(&landed());
    let changes = app.get_by_test_id("completed-metric-changes");
    expect(&changes).timeout(WAIT).to_contain_text("+566");
    expect(&changes).to_contain_text("-104");
    expect(&changes).to_contain_text("3 files");
    expect(&changes).not().to_contain_text("+469");
}

fn from_the_summary() {
    let app = App::open(&landed());
    let files = app
        .get_by_test_id("completed-files-changed")
        .get_by_test_id("completed-changed-file");
    // In the order of git, the biggest change first. The index knows only one of them.
    expect(&files).timeout(WAIT).to_have_count(3);
    expect(&files.nth(0)).to_contain_text(RESOLVER);
    expect(&files.nth(0)).to_contain_text("+410");
    expect(&files.nth(1)).to_contain_text("+120");
    expect(&files.nth(1)).to_contain_text("-80");
    // The row cuts the path short, so its tip has the whole one and nothing else.
    expect(&files.nth(0)).to_have_accessible_description(RESOLVER);

    // A file opens in the whole change.
    files.nth(1).click();
    expect(&app.tab("Changes")).to_have_attribute("aria-selected", "true");
    expect(&app.file(PANEL))
        .timeout(WAIT)
        .to_have_attribute("data-selected", "true");
    expect(&app.get_by_test_id("commit-selection-bar")).to_have_count(0);

    // A commit opens as the chosen one.
    app.tab("Summary").click();
    let row = app
        .get_by_test_id("completed-commits")
        .get_by_test_id("completed-commit-row")
        .having_text(MIDDLE_SUBJECT);
    expect(&row).to_have_accessible_description(pattern(&format!(r"^{MIDDLE_SUBJECT}\b"), ""));
    expect(&row)
        .not()
        .to_have_accessible_description(pattern("in Changes", ""));
    row.click();
    expect(&app.tab("Changes")).to_have_attribute("aria-selected", "true");
    app.expect_commit("4f6fb55");
}

/// The page asks for the files of a commit, and the user lets go of the commit before the answer comes.
#[track_caller]
fn drops_a_late_answer(let_go: impl Fn(&App)) {
    let app = App::open_changes(&landed());
    let rows = app.panel().get_by_test_id("changes-file-row");
    let bar = app.commit_bar();
    app.expect_file(DOCS);
    expect(&rows).to_have_count(3);

    app.hold_answers();
    app.choose_commit(MIDDLE_SUBJECT);
    expect(&bar).timeout(WAIT).to_be_visible();
    let held = || {
        app.page
            .evaluate("() => window.__held.map(({ commit, delivered }) => ({ commit, delivered }))")
    };
    poll(held).to_be(json!([{ "commit": MIDDLE, "delivered": false }]));

    let_go(&app);
    expect(&bar).to_have_count(0);
    expect(&rows).to_have_count(3);
    expect(&app.file(DOCS)).to_be_visible();

    // The answer has the one file of the commit, and may not take the place of the three.
    app.release_answers();
    expect(&rows).to_have_count(3);
    expect(&app.file(DOCS)).to_be_visible();
    expect(&app.file(RESOLVER)).to_be_visible();
    expect(&bar).to_have_count(0);
}

fn late_after_the_button() {
    drops_a_late_answer(|app| app.close_commit().click());
}

fn late_after_escape() {
    drops_a_late_answer(|app| app.page.press("Escape"));
}

fn asks_for_the_commit() {
    let app = App::launch(&landed());
    app.record(&["fileContent"]);
    app.open_task();
    app.open_tab();
    app.expect_file(DOCS);

    // The panel opens its first file by itself, and reads it in the range.
    app.wait_for_text_asked(0, WAIT);
    let at_rest = app.asked("fileContent");
    for request in &at_rest {
        assert_matches(request, &json!({ "range": range(), "projectPath": FOLDER }));
        assert!(request["commitOid"].is_null(), "{request}");
    }

    // With a range beside the commit, git would answer with the whole change.
    app.choose_commit(MIDDLE_SUBJECT);
    app.expect_commit("4f6fb55");
    app.expect_file(PANEL);
    app.open_file(PANEL);
    app.wait_for_text_asked(at_rest.len(), WAIT);
    for request in app.asked("fileContent").iter().skip(at_rest.len()) {
        assert_matches(
            request,
            &json!({ "commitOid": MIDDLE, "projectPath": FOLDER }),
        );
        assert!(request["range"].is_null(), "{request}");
    }
}

fn window_of_its_own() {
    let app = App::launch_window("changes", &json!({ "taskId": TASK, "projectId": PROJECT }));
    // The board does not have the task any more, so the window asks its project and git.
    for path in [RESOLVER, PANEL, DOCS] {
        expect(&file_row(&app, path))
            .timeout(15_000)
            .to_be_visible();
    }
    expect(&app.get_by_test_id("commit-graph-row"))
        .timeout(WAIT)
        .to_have_count(3);
    expect(&app.get_by_test_id("changes-scope-select")).to_have_count(0);
    app.expect_never_asked(&["subscribeDiff", "diffFiles", "branchSummary"]);
}

fn window_of_a_file() {
    let app = App::launch_window(
        "changes-file",
        &json!({
            "taskId": TASK,
            "projectId": PROJECT,
            "filePath": RESOLVER,
            "range": range(),
            "projectPath": FOLDER,
            "baseBranch": "main",
            "status": "A",
            "binary": false,
            "taskDisplayId": 7,
            "taskTitle": "Completed Changes Task",
        }),
    );
    expect(&app.get_by_test_id("diff-editor-area"))
        .timeout(15_000)
        .to_be_visible();
    app.wait_for_text_asked(0, 5_000);
    for request in app.asked("fileContent") {
        assert_matches(&request, &json!({ "range": range(), "filePath": RESOLVER }));
    }
    for request in app.asked("diffFiles") {
        assert_matches(&request, &json!({ "range": range() }));
    }
    // Commits never change, so there is nothing to watch.
    app.expect_never_asked(&["subscribeDiff"]);
}

fn without_a_range() {
    let app = App::open(&scattered());
    // Git has no totals then, so the stored ones stay.
    expect(&app.get_by_test_id("completed-metric-changes")).to_contain_text("+469");
    app.open_tab();
    app.expect_file(DOCS);
    expect(&app.file(TEST)).to_be_visible();
    expect(&app.panel().get_by_test_id("diff-select-commit"))
        .to_have_text("Select a commit to see its changes");

    app.open_file(TEST);
    app.expect_commit("0c1d2e3");
    expect(&app.get_by_test_id("diff-editor-area"))
        .timeout(WAIT)
        .to_be_visible();
}

#[track_caller]
fn expect_reason(reason: &str, line: &str) {
    let mut changes = landed();
    changes["range"] = Value::Null;
    changes["commits"] = json!([]);
    changes["files"] = json!([]);
    changes["totals"] = Value::Null;
    changes["emptyReason"] = json!(reason);
    let app = App::open_changes(&changes);
    expect(&app.get_by_test_id(&format!("completed-changes-empty-{reason}")))
        .timeout(WAIT)
        .to_have_text(line);
    expect(&app.panel().get_by_test_id("changes-file-tree")).to_have_count(0);
}

fn no_commits() {
    expect_reason("no-commits", "No commits for this task");
}

fn indexing_off() {
    expect_reason("indexing-off", "Indexing is off, so no commits are linked");
}

fn not_in_clone() {
    expect_reason("not-in-clone", "This task's commits are not in this clone");
}

fn failed_read() {
    let app = App::open_changes(&json!({
        "reject": "Error invoking remote method 'git:taskChanges': Error: The index is restarting",
    }));
    let error = app.get_by_test_id("completed-changes-error");
    // The words about the way to the core are left out.
    expect(&error)
        .timeout(WAIT)
        .to_contain_text("The index is restarting.");
    expect(&error).not().to_contain_text("remote method");

    app.page.evaluate_with(
        "(task) => { window.__mockTaskChanges[task] = { emptyReason: 'no-commits' }; }",
        TASK,
    );
    error.get_by_role(&Role::named("button", "Retry")).click();
    expect(&app.get_by_test_id("completed-changes-empty-no-commits"))
        .timeout(WAIT)
        .to_be_visible();
}

fn while_detached() {
    let app = App::open_changes(&landed());
    app.expect_file(DOCS);

    app.set_windows(&[format!("changes:{PROJECT}:{TASK}")]);
    expect(&app.get_by_test_id("completed-changes-popped-out"))
        .to_have_text("Changes are open in their own window");
    expect(&app.panel().get_by_test_id("changes-file-tree")).to_have_count(0);

    // The window closes, and the tab has the panel again.
    app.set_windows(&[]);
    app.expect_file(DOCS);
}
