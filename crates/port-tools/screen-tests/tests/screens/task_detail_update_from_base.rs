//! "Pull from" in the menu of a task window. Without these tests a user could pull under a running agent, find the item on a task that
//! has nothing to pull into, or get no true word on what the pull did.
use serde_json::{Value, json};

use crate::app::open_app;
use crate::board::open_also;
use crate::counted::uncounted;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Task detail kebab: Pull from the base > shows the item only for a non-archived worktree task, disabled while its session is active",
        where_it_shows,
    ),
    (
        "Task detail kebab: Pull from the base > a task based on a tag has the item disabled, with the reason as its description",
        base_is_a_tag,
    ),
    (
        "Task detail kebab: Pull from the base > a task based on a commit has the item disabled, naming the 7-character short SHA",
        base_is_a_commit,
    ),
    (
        "Task detail kebab: Pull from the base > a tag named with 14 hex characters is shown whole in the disabled reason",
        base_is_a_hex_tag,
    ),
    (
        "Task detail kebab: Pull from the base > the passive base lookup never asks main to fetch a tag",
        lookup_stays_here,
    ),
    (
        "Task detail kebab: Pull from the base > maps each TaskUpdateFromBaseResult status to its own toast",
        a_toast_for_each_end,
    ),
]);

/// The commit that one task is based on.
const COMMIT: &str = "3f9c2a1e8b04d7c6a5f1e2d3c4b5a69788d0e1f2";

#[track_caller]
fn launch() -> Page {
    let how = Open {
        size: Some((1600, 1000)),
        ..Open::default()
    };
    let page = open_app(
        &how,
        &[include_str!("seeds/task_detail_update_from_base.js")],
    );
    page.wait_for_selector("text=Kangentic", 15_000);
    page.locator(r#"[data-swimlane-name="Executing"]"#)
        .wait_visible(15_000);
    page
}

/// The item of the menu. The menu lies beside the windows and not in one.
fn item(page: &Page) -> Locator {
    page.get_by_test_id("update-from-base-btn")
}

/// An item that every task has, so it shows that the menu is open.
fn any_item(page: &Page) -> Locator {
    page.get_by_test_id("view-conversation-btn")
}

/// The window of a task, and the page it is on.
struct Detail<'a> {
    page: &'a Page,
    frame: Locator,
}

impl<'a> Detail<'a> {
    /// Opens it without a card, because an archived task has none on the board.
    #[track_caller]
    fn open(page: &'a Page, task: &str) -> Self {
        open_also(page, task);
        let window = poll(|| -> Option<String> {
            page.read(
                "(task) => Object.values(window.__zustandStores.window.getState().windows)
                  .find((one) => one.anchor === task)?.id ?? null",
                task,
            )
        })
        .until(Option::is_some)
        .expect("the poll waited for it");
        Self {
            page,
            frame: page.get_by_test_id(&format!("window-frame-{window}")),
        }
    }

    #[track_caller]
    fn press_actions(&self) {
        self.frame
            .locator(r#"button[aria-label="Actions"]"#)
            .click();
    }

    #[track_caller]
    fn open_menu(&self) {
        self.press_actions();
        expect(&any_item(self.page)).to_be_visible();
    }

    /// Closes the menu and then the window. A window that stays open lies beside the next one, whose menu button can then be under
    /// its edge.
    #[track_caller]
    fn close(&self) {
        self.press_actions();
        expect(&any_item(self.page)).to_have_count(0);
        self.frame.get_by_test_id("task-detail-close").click();
        expect(&self.frame).to_have_count(0);
    }
}

fn where_it_shows() {
    // It opens four windows, one after the other.
    set_timeout(45_000);
    let page = launch();
    let item = item(&page);

    // A work tree and a paused agent.
    let detail = Detail::open(&page, "task-worktree");
    detail.open_menu();
    expect(&item).to_be_visible();
    expect(&item).to_be_enabled();
    detail.close();

    // A work tree and an agent that works in it.
    let detail = Detail::open(&page, "task-running");
    detail.open_menu();
    expect(&item).to_be_visible();
    expect(&item).to_be_disabled();
    detail.close();

    for task in ["task-no-worktree", "task-archived"] {
        let detail = Detail::open(&page, task);
        detail.open_menu();
        expect(&item).to_have_count(0);
        detail.close();
    }
}

/// The item of a task whose base never moves can do nothing, and says why.
#[track_caller]
fn expect_nothing_to_pull(task: &str, reason: &str) {
    let page = launch();
    let detail = Detail::open(&page, task);
    detail.open_menu();
    expect(&item(&page)).to_be_disabled();
    expect(&item(&page)).to_have_accessible_description(reason);
    detail.close();
}

fn base_is_a_tag() {
    expect_nothing_to_pull(
        "task-tag",
        "The base is the tag v2.4.0, which does not move",
    );
}

fn base_is_a_commit() {
    expect_nothing_to_pull(
        "task-commit",
        "The base is the commit 3f9c2a1, which does not move",
    );
}

fn base_is_a_hex_tag() {
    expect_nothing_to_pull(
        "task-hex-tag",
        "The base is the tag 202401011200ab, which does not move",
    );
}

/// Nobody asked for the network by opening a window.
fn lookup_stays_here() {
    set_timeout(45_000);
    let page = launch();
    uncounted(|| {
        for task in ["task-tag", "task-commit", "task-hex-tag"] {
            let detail = Detail::open(&page, task);
            detail.open_menu();
            // It is off only once the core has said what the base is.
            expect(&item(&page)).to_be_disabled();
            detail.close();
        }
    });
    let lookups: Vec<Value> = page.read("() => window.__mockGitResolveRefCalls ?? []", Value::Null);
    assert!(!lookups.is_empty(), "nobody asked what the base is");
    assert!(
        !lookups.iter().any(|lookup| lookup["fetchTag"] == true),
        "{lookups:?}"
    );
}

fn a_toast_for_each_end() {
    // Nine pulls, one after the other.
    set_timeout(45_000);
    // Each body is there only once, so it picks its toast out of those that are still on the screen.
    let ends = [
        (
            json!({ "status": "updated", "baseBranch": "main", "commitCount": 3 }),
            "Pulled from main",
            "Fast-forwarded 3 commits.",
        ),
        (
            json!({ "status": "updated", "baseBranch": "main", "commitCount": 1 }),
            "Pulled from main",
            "Fast-forwarded 1 commit.",
        ),
        (
            json!({ "status": "already-up-to-date", "baseBranch": "main" }),
            "Already up to date",
            "Nothing new on main.",
        ),
        (
            json!({ "status": "cannot-ff", "baseBranch": "main", "ahead": 2, "behind": 5 }),
            "Can't fast-forward",
            "Rebase or merge it in the session instead.",
        ),
        (
            json!({ "status": "dirty-tree", "baseBranch": "main" }),
            "Can't pull from main",
            "The worktree has uncommitted changes.",
        ),
        // Only the first line of the reason is told, as a sentence.
        (
            json!({
                "status": "fetch-failed", "baseBranch": "main",
                "reason": "network unreachable\nverbose git trailer",
            }),
            "Couldn't fetch main",
            "Network unreachable.",
        ),
        (
            json!({ "status": "no-remote", "baseBranch": "main" }),
            "No origin remote",
            "There is no remote to fetch main from.",
        ),
        // The base can become a tag or a commit after the menu has opened.
        (
            json!({ "status": "fixed-base", "baseBranch": "v2.4.0", "baseKind": "tag" }),
            "Nothing to pull",
            "The base is the tag v2.4.0, which does not move.",
        ),
        (
            json!({ "status": "fixed-base", "baseBranch": COMMIT, "baseKind": "commit" }),
            "Nothing to pull",
            "The base is the commit 3f9c2a1, which does not move.",
        ),
    ];

    let page = launch();
    let detail = Detail::open(&page, "task-worktree");
    for (result, title, body) in ends {
        page.evaluate_with(
            "(result) => { window.__mockUpdateFromBaseResult = result; }",
            result,
        );
        detail.open_menu();
        // This click closes the menu too.
        item(&page).click();
        let toast = page.get_by_test_id("toast").having_text(body);
        expect(&toast).to_be_visible();
        expect(&toast.get_by_test_id("toast-title")).to_have_text(title);
        expect(&toast.get_by_test_id("toast-body")).to_have_text(body);
    }
}
