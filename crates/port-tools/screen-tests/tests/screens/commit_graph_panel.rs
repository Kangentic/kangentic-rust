//! History, the list of commits at the end of the Changes panel of a task: its rows and marks, the pick of a commit, its height, what it
//! says without commits, and that it follows the repository while it is open.
use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::gestures::{expand_history_section, press_resize_handle};
use crate::locator::{Find, Locator, pattern};
use crate::one_agent::OneAgent;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Task Detail Changes panel - commit-history browser > shows the graph immediately with no commit selected, selecting a commit shows its bar, and the x returns to the scope",
        picks_a_commit,
    ),
    (
        "Task Detail Changes panel - commit-history browser > the History section body is drag-resizable (dragging up grows it)",
        grows,
    ),
    (
        "Task Detail Changes panel - commit-history browser > shows \"No git history available.\" then \"No commits on this branch yet.\" for the two empty-graph fixtures, with the scope still selectable",
        no_commits,
    ),
    (
        "Task Detail Changes panel - commit-history browser > shows the truncated footer from the seeded result",
        only_the_latest,
    ),
    (
        "Task Detail Changes panel - commit-history browser > live-refreshes the commit rows via the diff-changed watcher while browsing a commit",
        follows_the_repository,
    ),
    (
        "Commit graph PR-head ref badge > renders the PR ref dot on the commit matching the task's head_sha",
        pull_request_mark,
    ),
]);

const WAIT: u64 = 10_000;
/// Gives the page the commits that its core would find.
const SET_GRAPH: &str = "(graph) => {
  const usual = { parents: [], authorName: 'Ada', authorTimestamp: new Date().toISOString() };
  graph.commits = graph.commits.map((commit) => ({ ...usual, ...commit }));
  window.__mockCommitGraph = graph;
}";

/// The commits of a branch, the newest first. Each one follows the one below it.
fn graph(commits: &[(&str, &str, &str)], base: Option<&str>) -> Value {
    let list: Vec<Value> = commits
        .iter()
        .enumerate()
        .map(|(place, (hash, short, subject))| {
            let parents: Vec<&str> = commits
                .get(place + 1)
                .map(|next| next.0)
                .into_iter()
                .collect();
            json!({ "hash": hash, "shortHash": short, "subject": subject, "parents": parents })
        })
        .collect();
    json!({
        "commits": list,
        "tipHash": commits.first().map(|tip| tip.0),
        "baseHash": base,
        "mergeBaseHash": base,
        "currentBranch": "feature/commit-graph",
        "truncated": false,
    })
}

/// The first one is where the branch began.
fn three_commits() -> Value {
    let commits = [
        ("commit-aaa", "aaaaaaa", "third commit"),
        ("commit-bbb", "bbbbbbb", "second commit"),
        ("commit-ccc", "ccccccc", "first commit"),
    ];
    graph(&commits, Some("commit-ccc"))
}

/// The window of a task with its Changes panel and History open.
struct History {
    page: Page,
    window: Locator,
}

impl History {
    #[track_caller]
    fn open(graph: &Value) -> Self {
        Self::open_with(graph, json!({}))
    }

    /// `of_task` is put over the usual fields of the task.
    #[track_caller]
    fn open_with(graph: &Value, of_task: Value) -> Self {
        let mut task = json!({
            "worktree_path": "/mock/worktrees/commit-graph",
            "branch_name": "feature/commit-graph",
            "base_branch": "main",
        });
        if let (Value::Object(task), Value::Object(more)) = (&mut task, of_task) {
            task.extend(more);
        }
        let page = OneAgent {
            lane: Some("Code Review"),
            task,
            after: format!("({SET_GRAPH})({graph});"),
            ..OneAgent::default()
        }
        .launch();
        page.locator(r#"[data-swimlane-name="Code Review"]"#)
            .locator("text=The one task")
            .first()
            .click();
        let window = page.get_by_test_id("task-detail-dialog");
        window.wait_visible(5_000);
        page.get_by_test_id("changes-toggle").click();
        expand_history_section(&page);
        page.get_by_test_id("commit-graph-panel").wait_visible(WAIT);
        Self { page, window }
    }

    fn row(&self, subject: &str) -> Locator {
        self.page
            .get_by_test_id("commit-graph-row")
            .having_text(subject)
    }

    /// What changed in the repository, and the message that something did.
    #[track_caller]
    fn change_to(&self, graph: &Value) {
        self.page.evaluate_with(SET_GRAPH, graph);
        self.page
            .evaluate("() => { window.__mockFireDiffChanged?.(); }");
    }

    /// The x of the bar that names the picked commit.
    #[track_caller]
    fn leave_commit(&self) {
        self.page.get_by_test_id("commit-selection-close").click();
    }

    /// Closes the panel, and then the window with its key.
    #[track_caller]
    fn close(&self) {
        self.page.get_by_test_id("changes-toggle").click();
        self.page.press("Control+Shift+W");
        expect(&self.window).not().timeout(8_000).to_be_visible();
    }
}

fn picks_a_commit() {
    let history = History::open(&three_commits());
    let page = &history.page;
    let scope = page.get_by_test_id("changes-scope-select");
    let bar = page.get_by_test_id("commit-selection-bar");
    expect(&page.get_by_test_id("commit-graph-svg"))
        .timeout(WAIT)
        .to_be_visible();
    expect(&page.get_by_test_id("commit-graph-row"))
        .timeout(WAIT)
        .to_have_count(3);

    // What is not committed has no row. The scope leads there.
    expect(&page.get_by_test_id("commit-history-uncommitted")).to_have_count(0);
    expect(&page.locator(r#"[data-testid="commit-graph-row"][data-selected="true"]"#))
        .to_have_count(0);
    expect(&scope).to_be_visible();
    expect(&bar).to_have_count(0);

    // The newest commit has a mark with a word, and the base of the branch a dot.
    let tip = history.row("third commit");
    let head = tip.get_by_test_id("commit-ref-badge").having_text("HEAD");
    expect(&head).to_be_visible();
    let base = history.row("first commit");
    expect(&base.get_by_test_id("commit-ref-dot-base")).to_be_visible();

    let select = tip.get_by_test_id("commit-graph-row-select");
    select.click();
    expect(&bar).timeout(WAIT).to_be_visible();
    expect(&bar.get_by_test_id("commit-selection-hash")).to_have_text("aaaaaaa");
    expect(&bar.get_by_test_id("commit-selection-subject")).to_have_text("third commit");
    expect(&scope).not().to_be_visible();
    expect(&select).to_have_attribute("aria-pressed", "true");
    expect(&tip).to_have_attribute("data-selected", "true");

    history.leave_commit();
    expect(&bar).timeout(WAIT).to_have_count(0);
    expect(&scope).to_be_visible();
    expect(&select).to_have_attribute("aria-pressed", "false");
    history.close();
}

fn grows() {
    let history = History::open(&three_commits());
    let page = &history.page;
    let list = page.get_by_test_id("commit-graph-panel");
    let handle = page.get_by_test_id("changes-history-resize");
    let before = list.bounding_box().height;

    // The handle is above the list, which ends at the end of the panel. So the way up makes it higher.
    let area = press_resize_handle(page, r#"[data-testid="changes-history-resize"]"#);
    page.mouse_move_in(area.x + area.width / 2.0, area.y - 80.0, 6);
    page.mouse_up();
    expect(&handle).to_have_attribute("data-resizing", "false");
    // Not all of the 80 pixels have to arrive, because the height has a limit.
    poll(|| list.bounding_box().height).until(|height| *height > before + 40.0);
    history.close();
}

fn no_commits() {
    let mut nothing = graph(&[], None);
    nothing["currentBranch"] = Value::Null;
    let history = History::open(&nothing);
    let page = &history.page;
    let no_history = page.get_by_text("No git history available.");
    expect(&no_history).timeout(WAIT).to_be_visible();
    expect(&page.get_by_test_id("changes-scope-select")).to_be_visible();

    let mut new_branch = graph(&[], None);
    new_branch["tipHash"] = json!("abc");
    history.change_to(&new_branch);
    expect(&page.get_by_text("No commits on this branch yet."))
        .timeout(WAIT)
        .to_be_visible();
    expect(&no_history).not().to_be_visible();
    history.close();
}

fn only_the_latest() {
    let mut long = graph(&[("c1", "c1", "only commit")], None);
    long["truncated"] = json!(true);
    let history = History::open(&long);
    let words = history
        .page
        .get_by_text(pattern(r"Showing latest \d+ commits?", ""));
    expect(&words).timeout(WAIT).to_be_visible();
    history.close();
}

fn follows_the_repository() {
    let old = ("live-1", "live1", "before refresh");
    let history = History::open(&graph(&[old], None));
    let page = &history.page;
    let rows = page.get_by_test_id("commit-graph-row");
    let bar = page.get_by_test_id("commit-selection-bar");
    expect(&page.get_by_text("before refresh"))
        .timeout(WAIT)
        .to_be_visible();
    expect(&rows).to_have_count(1);
    history
        .row("before refresh")
        .get_by_test_id("commit-graph-row-select")
        .click();
    expect(&bar).timeout(WAIT).to_be_visible();

    // The list changes in its place, and the commit stays picked.
    history.change_to(&graph(&[("live-2", "live2", "after refresh"), old], None));
    expect(&rows).timeout(WAIT).to_have_count(2);
    expect(&page.get_by_text("after refresh")).to_be_visible();
    expect(&history.window).to_be_visible();
    expect(&page.get_by_test_id("commit-graph-svg")).to_be_visible();
    expect(&page.get_by_test_id("commit-selection-hash")).to_have_text("live1");

    history.leave_commit();
    expect(&bar).to_have_count(0);
    history.close();
}

fn pull_request_mark() {
    let commits = [
        ("commit-pr-head", "prhead1", "PR head commit"),
        ("commit-pr-base", "prbase1", "PR base commit"),
    ];
    let history = History::open_with(
        &graph(&commits, Some("commit-pr-base")),
        json!({
            "pr_number": 42,
            "pr_url": "https://github.com/example/example/pull/42",
            "head_sha": "commit-pr-head",
        }),
    );
    history
        .page
        .get_by_test_id("commit-graph-svg")
        .wait_visible(WAIT);
    // The mark is a dot. Its words are in the tip of the button that lies over the whole row.
    let head = history.row("PR head commit");
    expect(&head.get_by_test_id("commit-ref-dot-pr")).to_be_visible();
    expect(&head.get_by_test_id("commit-graph-row-select"))
        .to_have_accessible_description(pattern("PR #42", ""));
    let base = history.row("PR base commit");
    expect(&base.get_by_test_id("commit-ref-dot-pr")).to_have_count(0);
    expect(&base.get_by_test_id("commit-ref-dot-base")).to_be_visible();
    history.close();
}
