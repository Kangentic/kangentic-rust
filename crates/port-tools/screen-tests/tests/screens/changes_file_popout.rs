//! A double click on a changed file opens its diff in a window of its own. Without these it can open another file or another version
//! than the one clicked, show an old text as if it was read, or keep a hidden window alive for a panel nobody has open. No real
//! window opens here: the mock keeps what the page asked for, and a page can be told that it is such a window.
use serde_json::{Value, json};

use crate::app::{WINDOW, open_app};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::{Open, Page};
use crate::runner::{File, shared};
use crate::terminal::open_command_terminal;

pub const FILE: File = File::sharing(&[
    (
        "Changes panel: per-file diff pop-out > asks main to keep a file window warm while the Changes panel shows, and stops when it closes",
        keeps_a_window_warm,
    ),
    (
        "Changes panel: per-file diff pop-out > double-click opens a changes-file pop-out with scope params; single-click only selects",
        double_click_opens,
    ),
    (
        "Changes panel: per-file diff pop-out > opens without a seed for a file the panel has not read, and for one whose cached read is stale",
        opens_without_a_seed,
    ),
    (
        "Changes panel: per-file diff pop-out > double-click in a commit-scoped file list carries the commitOid instead of a scope",
        file_of_a_commit,
    ),
    (
        "Changes panel: per-file diff pop-out > the context menu offers \"Open in new window\" and it opens the pop-out",
        from_the_menu,
    ),
    (
        "Changes panel: per-file diff pop-out > a cap-refused open (popOut.open resolves false) surfaces the limit toast",
        too_many_windows,
    ),
    (
        "Changes panel: per-file diff pop-out > the command-terminal Changes embed (no task identity) offers no per-file pop-out",
        none_without_a_task,
    ),
    (
        "changes-file window adopted from a warm page > shows an empty frame until it is adopted, then the diff of the file it was adopted for",
        empty_until_adopted,
    ),
    (
        "changes-file window adopted from a warm page > draws the content its open carried before its own read answers, then what the read returns",
        seed_before_the_read,
    ),
    (
        "changes-file window adopted from a warm page > a seed equal to the first read stays on screen with no error, no spinner and no content swap",
        seed_equal_to_the_read,
    ),
    (
        "changes-file window adopted from a warm page > a failed first read drops the seed for the error line, and a later good read replaces the error",
        failed_first_read,
    ),
]);

const SEED: &str = include_str!("seeds/changes_file_popout.js");
/// Makes the page a window that waits for its file.
const WARM: &str = "window.electronAPI.popOut.warmKind = 'changes-file';";
const HELD_READS: &str = include_str!("seeds/changes_file_popout_held_reads.js");
const FAILING_READS: &str = include_str!("seeds/changes_file_popout_failing_reads.js");

const DOC: &str = "docs/database.md";
const CODE: &str = "src/index.ts";
const COMMIT: &str = "c0ffee0000000000000000000000000000000001";

fn window() -> Open {
    Open {
        size: Some(WINDOW),
        ..Open::default()
    }
}

#[track_caller]
fn make_page() -> Page {
    let page = open_app(&window(), &[SEED]);
    page.wait_for_selector("text=Kangentic", 15_000);
    lane(&page).wait_visible(10_000);
    page
}

fn lane(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
}

fn tree(page: &Page) -> Locator {
    page.get_by_test_id("changes-file-tree")
}

fn row(scope: &impl Find, path: &str) -> Locator {
    scope.locator(&format!(
        r#"[data-testid="changes-file-row"][data-path="{path}"]"#
    ))
}

/// The part of a row that takes the clicks.
fn row_button(scope: &impl Find, path: &str) -> Locator {
    let name = path.rsplit('/').next().unwrap_or(path).replace('.', r"\.");
    row(scope, path).get_by_role(&Role::named("button", pattern(&name, "")))
}

fn drawn_diff(page: &Page) -> Locator {
    page.locator(r#"[data-testid="diff-editor-area"][data-diff-state="laid-out"]"#)
}

/// The page that the cases share, with the Changes panel of the task open. The case before can have left it open or closed.
#[track_caller]
fn changes_panel() -> Page {
    let page = Page::clone(&shared(make_page));
    let dialog = page.get_by_test_id("task-detail-dialog");
    if !dialog.is_visible() {
        lane(&page).locator("text=File Popout Task").first().click();
        dialog.wait_visible(8_000);
    }
    if !tree(&page).is_visible() {
        page.get_by_test_id("changes-toggle").click();
    }
    tree(&page).wait_visible(8_000);
    // The panel is there before it knows its files.
    row(&page, DOC).wait_visible(8_000);
    page
}

/// Forgets what the page asked for, and lets windows open again.
#[track_caller]
fn forget_calls(page: &Page) {
    page.evaluate("() => { window.__mockPopOut.reset(); }");
}

/// What the page asked to open.
#[track_caller]
fn opened(page: &Page) -> Vec<Value> {
    page.read(
        "() => window.__mockPopOut.getCalls().filter((call) => call.type === 'open')",
        (),
    )
}

/// Waits until the page asked for one window, and gives back what it asked.
#[track_caller]
fn one_opened(page: &Page) -> Value {
    poll(|| opened(page).len()).to_be(1_usize);
    opened(page).swap_remove(0)
}

/// Main keeps one hidden window ready only while a page asks for it. Without the ask a window opens slowly, and without its end
/// a hidden one stays alive for nobody.
fn keeps_a_window_warm() {
    let page = changes_panel();
    let toggle = page.get_by_test_id("changes-toggle");
    toggle.click();
    expect(&tree(&page)).timeout(8_000).to_be_hidden();
    forget_calls(&page);
    // The asks less those that were taken back.
    let asks = || {
        page.evaluate(
            "() => window.__mockPopOut.getPrewarmCalls()
              .filter((call) => call.kind === 'changes-file')
              .reduce((asks, call) => asks + (call.wanted ? 1 : -1), 0)",
        )
    };

    toggle.click();
    tree(&page).wait_visible(8_000);
    poll(asks).to_be(1);

    toggle.click();
    expect(&tree(&page)).timeout(8_000).to_be_hidden();
    poll(asks).to_be(0);
}

fn double_click_opens() {
    let page = changes_panel();
    forget_calls(&page);
    let button = row_button(&page, DOC);
    button.wait_visible(8_000);

    // One click shows the file in the panel, and nothing else.
    button.click();
    expect(&row(&page, DOC)).to_have_attribute("data-selected", "true");
    // The panel has the text of the file once its diff is drawn.
    expect(&drawn_diff(&page).first())
        .timeout(15_000)
        .to_be_visible();

    button.dblclick();
    let call = one_opened(&page);
    let params = &call["params"];
    assert_eq!(call["kind"], "changes-file");
    assert_eq!(params["taskId"], "task-file-popout");
    assert_eq!(params["projectId"], "proj-file-popout");
    assert_eq!(params["filePath"], DOC);
    assert_eq!(params["scope"], "working");
    assert!(params["commitOid"].is_null(), "it names a commit: {params}");
    // With these the window reads its file and has its title without the stores of the board.
    assert_eq!(params["projectPath"], "/mock/file-popout-test");
    assert_eq!(params["worktreePath"], "/mock/worktrees/file-popout");
    assert_eq!(params["baseBranch"], "main");
    assert_eq!(params["status"], "M");
    assert_eq!(params["binary"], false);
    assert_eq!(params["taskDisplayId"], 77);
    assert_eq!(params["taskTitle"], "File Popout Task");
    // The text that the panel shows goes along, so the window draws it before its own read.
    assert_eq!(
        call["seed"],
        json!({ "filePath": DOC, "original": "old doc", "modified": "new doc", "language": "markdown" })
    );
}

/// Holds back every read of a file. One click can read it more than once, and the mock can hold only one.
#[track_caller]
fn hold_reads(page: &Page) {
    page.evaluate(
        "() => {
          const api = window.electronAPI.git;
          const read = api.fileContent;
          let release;
          const released = new Promise((resolve) => { release = resolve; });
          window.__releaseHeldReads = () => {
            release();
            api.fileContent = read;
          };
          api.fileContent = (request) => released.then(() => read(request));
        }",
    );
}

#[track_caller]
fn release_reads(page: &Page) {
    page.evaluate("() => { window.__releaseHeldReads(); }");
}

/// Only a text that the panel has, and that is still right, goes along.
fn opens_without_a_seed() {
    let page = changes_panel();
    let doc = row_button(&page, DOC);
    let shown = drawn_diff(&page).first();

    // Not read yet: the read of the first click is held back, so the panel has no text when the second click opens the window.
    doc.click();
    expect(&shown).timeout(15_000).to_be_visible();
    forget_calls(&page);
    hold_reads(&page);
    row_button(&page, CODE).dblclick();
    let unread = one_opened(&page);
    release_reads(&page);
    assert_eq!(unread["params"]["filePath"], CODE);
    assert!(unread.get("seed").is_none(), "it took along {unread}");

    // Old: the panel has the text, then the file changes, and the read that would bring the new text is held back.
    doc.click();
    expect(&row(&page, DOC)).to_have_attribute("data-selected", "true");
    expect(&shown).timeout(15_000).to_be_visible();
    forget_calls(&page);
    hold_reads(&page);
    page.evaluate("() => { window.__mockFireDiffChanged('/mock/worktrees/file-popout'); }");
    doc.dblclick();
    let old = one_opened(&page);
    assert_eq!(old["params"]["filePath"], DOC);
    assert!(old.get("seed").is_none(), "it took along {old}");
    release_reads(&page);
}

fn file_of_a_commit() {
    let page = changes_panel();
    forget_calls(&page);

    // With a commit chosen in History, the list has the files of that commit.
    let history = page.get_by_test_id("changes-history-toggle");
    if history.get_attribute("aria-expanded").as_deref() != Some("true") {
        history.click();
    }
    page.get_by_test_id("commit-graph-row")
        .having_text("commit-scoped fixture")
        .get_by_test_id("commit-graph-row-select")
        .click();
    let button = row_button(&page, "docs/commit-file.md");
    button.wait_visible(8_000);
    button.dblclick();

    let call = one_opened(&page);
    let params = &call["params"];
    assert_eq!(call["kind"], "changes-file");
    assert_eq!(params["filePath"], "docs/commit-file.md");
    assert_eq!(params["commitOid"], COMMIT);
    assert!(params["scope"].is_null(), "it names a scope: {params}");

    // The next case needs the files of the work tree.
    page.get_by_test_id("commit-selection-close").click();
    row(&page, DOC).wait_visible(8_000);
}

fn from_the_menu() {
    let page = changes_panel();
    forget_calls(&page);
    let button = row_button(&page, CODE);
    button.wait_visible(8_000);
    button.right_click();

    let menu = page.get_by_test_id("changes-file-context-menu");
    expect(&menu).timeout(8_000).to_be_visible();
    let item = menu.get_by_test_id("context-open-new-window");
    expect(&item).timeout(3_000).to_be_visible();
    item.click();
    expect(&menu).to_be_hidden();

    let call = one_opened(&page);
    assert_eq!(call["kind"], "changes-file");
    assert_eq!(call["params"]["filePath"], CODE);
}

fn too_many_windows() {
    let page = changes_panel();
    forget_calls(&page);
    page.evaluate("() => { window.__mockPopOut.setOpenResult(false); }");
    row_button(&page, DOC).dblclick();

    let toast = page
        .get_by_test_id("toast")
        .having_text("Window limit reached");
    expect(&toast).timeout(8_000).to_be_visible();
    expect(&toast.get_by_test_id("toast-body"))
        .to_have_text("8 file diff windows are open. Close one to open another.");
    page.evaluate("() => { window.__mockPopOut.setOpenResult(true); }");
}

fn none_without_a_task() {
    let page = Page::clone(&shared(make_page));
    // The panel of the terminal has to be the only one.
    let dialog = page.get_by_test_id("task-detail-dialog");
    if dialog.is_visible() {
        page.press("Control+Shift+W");
        expect(&dialog).not().timeout(8_000).to_be_visible();
    }
    forget_calls(&page);

    open_command_terminal(&page);
    let toggle = page.get_by_test_id("command-bar-changes-toggle");
    toggle.wait_visible(8_000);
    toggle.click();
    tree(&page).wait_visible(8_000);
    let button = row_button(&tree(&page), DOC);
    button.wait_visible(8_000);

    // The double click does nothing. The menu that opens after it shows that it is over.
    button.dblclick();
    button.right_click();
    let menu = page.get_by_test_id("changes-file-context-menu");
    expect(&menu).timeout(8_000).to_be_visible();
    expect(&menu.get_by_test_id("context-copy-path"))
        .timeout(3_000)
        .to_be_visible();
    expect(&menu.get_by_test_id("context-open-new-window")).to_have_count(0);
    page.press("Escape");
    expect(&menu).to_be_hidden();

    let mut files = opened(&page);
    files.retain(|call| call["kind"] == "changes-file");
    assert_eq!(files, Vec::<Value>::new());
    // Where no window can open, none is kept ready.
    let wanted: Vec<Value> = page.read(
        "() => window.__mockPopOut.getPrewarmCalls().filter((call) => call.wanted)",
        (),
    );
    assert_eq!(wanted, Vec::<Value>::new());
}

/// The hidden window that main keeps ready, before anybody has chosen a file. It knows only what kind of window it is.
#[track_caller]
fn warm_window(reads: &str) -> Page {
    let page = open_app(&window(), &[SEED, &format!("{WARM}\n{reads}")]);
    expect(&warm_shell(&page)).timeout(15_000).to_be_visible();
    page
}

fn warm_shell(page: &Page) -> Locator {
    page.get_by_test_id("popout-warm-shell")
}

fn diff_area(page: &Page) -> Locator {
    page.get_by_test_id("diff-editor-area")
}

/// Makes the warm window that of `src/index.ts`. `seed` is the text its open took along, or null.
#[track_caller]
fn adopt(page: &Page, seed: &Value) {
    page.evaluate_with(
        "({ params, seed }) => {
          window.__mockPopOut.adopt({ kind: 'changes-file', params }, seed ?? undefined);
        }",
        json!({
            "params": {
                "taskId": "task-file-popout", "projectId": "proj-file-popout", "filePath": CODE,
                "scope": "working", "projectPath": "/mock/file-popout-test",
                "worktreePath": "/mock/worktrees/file-popout", "baseBranch": "main", "status": "M",
                "binary": false, "taskDisplayId": 77, "taskTitle": "File Popout Task",
            },
            "seed": seed,
        }),
    );
}

/// A text for `src/index.ts` that no read gives.
fn other_text() -> Value {
    json!({
        "filePath": CODE, "original": "seededOriginal", "modified": "seededModified",
        "language": "typescript",
    })
}

/// Loads the code of the diff, as a warm window has done long before it gets its file.
#[track_caller]
fn load_diff_code(page: &Page) {
    page.evaluate(
        "async () => { await window.__kangenticTestModules.changesFileDiffPaneLoader.load(); }",
    );
}

fn empty_until_adopted() {
    let page = warm_window("");
    // A frame with nothing in it: no board, because it is not the main window, and no diff.
    expect(&page.get_by_test_id("popout-close")).to_be_visible();
    expect(&page.locator("[data-swimlane-name]")).to_have_count(0);
    expect(&diff_area(&page)).to_have_count(0);

    adopt(&page, &Value::Null);
    expect(&warm_shell(&page)).timeout(8_000).to_have_count(0);
    expect(&drawn_diff(&page)).timeout(15_000).to_be_visible();
    expect(&page.get_by_test_id("changes-file-popout-empty")).to_have_count(0);
}

/// The window draws the text it got at once, and its own read decides what it shows in the end. The read is held back, so the
/// first diff can only be that text.
fn seed_before_the_read() {
    let page = warm_window(HELD_READS);
    load_diff_code(&page);
    page.evaluate(
        r#"() => {
          window.__loadingSpinnerSeen = false;
          new MutationObserver(() => {
            if (document.querySelector('[data-testid="changes-file-popout-loading"]')) window.__loadingSpinnerSeen = true;
          }).observe(document, { subtree: true, childList: true });
        }"#,
    );
    adopt(&page, &other_text());

    let area = diff_area(&page);
    expect(&area)
        .timeout(15_000)
        .to_contain_text("seededModified");
    assert_eq!(
        page.evaluate("() => window.__loadingSpinnerSeen"),
        false,
        "the diff waited behind a spinner"
    );
    // The window did ask for the file, and still waits. So the text is the one it got, and that did not take the place of the read.
    poll(|| page.evaluate("() => window.__heldFileContentReads"))
        .timeout(8_000)
        .until(|reads| reads.as_u64().is_some_and(|reads| reads > 0));

    page.evaluate("() => { window.__releaseFileContentReads(); }");
    expect(&area)
        .not()
        .timeout(15_000)
        .to_contain_text("seededModified");
    expect(&drawn_diff(&page)).timeout(15_000).to_be_visible();
}

/// Most often the read says what the window already shows. It must not put its text in again: the mark of a drawn diff goes back to
/// `pending` when it does.
fn seed_equal_to_the_read() {
    let page = warm_window(HELD_READS);
    load_diff_code(&page);
    adopt(
        &page,
        &json!({
            "filePath": CODE, "original": "old", "modified": "new", "language": "typescript",
        }),
    );
    let area = diff_area(&page);
    expect(&drawn_diff(&page)).timeout(15_000).to_be_visible();
    expect(&area).to_contain_text("new");

    page.evaluate(
        r#"() => {
          const unwanted = [
            '[data-testid="changes-file-popout-loading"]',
            '[data-testid="diff-editor-area"][data-diff-state="pending"]',
            '[data-testid="changes-file-popout-empty"]',
          ].join(', ');
          window.__swapOrSpinnerSeen = false;
          new MutationObserver(() => {
            if (document.querySelector(unwanted)) window.__swapOrSpinnerSeen = true;
          }).observe(document, { subtree: true, childList: true, attributes: true });
        }"#,
    );
    page.evaluate("() => { window.__releaseFileContentReads(); }");
    poll(|| page.evaluate("() => window.__fileContentReadsDone"))
        .timeout(8_000)
        .until(|reads| reads.as_u64().is_some_and(|reads| reads > 0));
    // One more question to the page, so that it has drawn what the read said.
    expect(&area).to_contain_text("new");
    assert_eq!(
        page.evaluate("() => window.__swapOrSpinnerSeen"),
        false,
        "the window put its text in again"
    );
    expect(&drawn_diff(&page)).to_be_visible();
    expect(&page.get_by_text("read-failed")).to_have_count(0);
}

/// A text that no read has confirmed is not the file. When the first read fails, the window says so and does not show that text.
fn failed_first_read() {
    let page = warm_window(FAILING_READS);
    adopt(&page, &other_text());
    let error = page.get_by_text("worktree unavailable");
    expect(&error).timeout(15_000).to_be_visible();
    expect(&diff_area(&page)).to_have_count(0);
    expect(&page.get_by_text("seededModified")).to_have_count(0);

    // Now the file can be read, and the window hears that it changed.
    page.evaluate(
        "() => {
          window.__failFileContentReads = false;
          window.__mockFireDiffChanged('/mock/worktrees/file-popout');
        }",
    );
    expect(&drawn_diff(&page)).timeout(15_000).to_be_visible();
    expect(&diff_area(&page)).to_contain_text("new");
    expect(&error).to_have_count(0);
}
