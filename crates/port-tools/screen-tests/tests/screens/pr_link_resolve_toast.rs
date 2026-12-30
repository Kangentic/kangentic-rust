//! "Refresh pull request" in the menu of a task's window: the toast says what the host's own reader answered, and the item is there
//! only for a task with a pull request.
use serde_json::{Value, json};

use crate::app::launch_seeded;
use crate::expect::expect;
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Refresh pull request: the degrade toast uses the resolver message > shows the resolver-unavailable message, not the hardcoded gh CLI copy",
        no_reader_says_why,
    ),
    (
        "Refresh pull request: the degrade toast uses the resolver message > falls back to a generic, non-gh-branded message when the resolver supplies none",
        no_reader_without_words,
    ),
    (
        "Refresh pull request: the degrade toast uses the resolver message > transient-error also shows the resolver message, not hardcoded GitHub copy",
        host_unreachable,
    ),
    (
        "Refresh pull request: the degrade toast uses the resolver message > the success toast names the merge verdict when the PR is open and judged",
        linked_and_blocked,
    ),
    (
        "Refresh pull request: the degrade toast uses the resolver message > the success toast falls back to \"open\" when the PR has no reported state",
        linked_without_state,
    ),
    (
        "Refresh pull request: the degrade toast uses the resolver message > the success toast names the chip word for a conflicting verdict, not the raw enum",
        linked_with_conflicts,
    ),
    (
        "Refresh pull request kebab item: shown once a PR is linked > shows for a no-worktree task with only pr_number set",
        shown_for_a_number,
    ),
    (
        "Refresh pull request kebab item: shown once a PR is linked > hides for a task with a branch and no pull request",
        hidden_for_a_branch,
    ),
]);

const NOT_REFRESHED: &str = "Couldn't refresh pull request";

#[track_caller]
fn open_board() -> Page {
    let page = launch_seeded(include_str!("seeds/pr_link_resolve_toast.js"));
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .wait_visible(10_000);
    page
}

/// Opens the window of a task by its card.
#[track_caller]
fn open_window(page: &Page, card: &Locator) -> Locator {
    card.click();
    let window = page.get_by_test_id("task-detail-dialog");
    window.wait_visible(5_000);
    window
}

#[track_caller]
fn open_menu(window: &Locator) {
    window.locator(r#"[aria-label="Actions"]"#).click();
}

fn refresh_item(page: &Page) -> Locator {
    page.get_by_role(&Role::exactly("button", "Refresh pull request"))
}

/// Escape would go to the terminal of the window.
#[track_caller]
fn close(page: &Page, window: &Locator) {
    page.press("Control+Shift+W");
    expect(window).timeout(8_000).not().to_be_visible();
}

/// Asks for a refresh that the core answers with `answer`, and looks at the toast with these words in it.
#[track_caller]
fn refresh(answer: Value, words: &str, title: &str, check_more: impl FnOnce(&Locator)) {
    let page = open_board();
    let card = page
        .locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=PR Link Toast Task")
        .first();
    let window = open_window(&page, &card);
    page.evaluate_with(
        "(answer) => { window.__mockResolvePrResult = () => Promise.resolve(answer); }",
        answer,
    );
    open_menu(&window);
    expect(&refresh_item(&page)).to_be_visible();
    refresh_item(&page).click();

    let toast = page.get_by_test_id("toast").having_text(words);
    expect(&toast).timeout(5_000).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text(title);
    check_more(&toast);
    close(&page, &window);
}

#[track_caller]
fn expect_body(toast: &Locator, text: &str) {
    expect(&toast.get_by_test_id("toast-body")).to_have_text(text);
}

/// Somebody with another host must not be told to sign in to GitHub's program. The message gets the period of a sentence.
fn no_reader_says_why() {
    let message = "Azure CLI unavailable for PR lookup. Check: az login, az extension add --name azure-devops";
    let answer = json!({ "reason": "resolver-unavailable", "message": message });
    refresh(answer, message, NOT_REFRESHED, |toast| {
        expect_body(toast, &format!("{message}."));
        expect(toast).not().to_contain_text("gh auth login");
    });
}

fn no_reader_without_words() {
    let answer = json!({ "reason": "resolver-unavailable" });
    let words = "None is available for this repository.";
    refresh(answer, words, NOT_REFRESHED, |toast| {
        expect(toast).not().to_contain_text("gh auth login");
    });
}

fn host_unreachable() {
    let message = "Temporary Azure DevOps error - try again.";
    let answer = json!({ "reason": "transient-error", "message": message });
    refresh(answer, message, "PR host unreachable", |toast| {
        expect_body(toast, message);
        expect(toast).not().to_contain_text("GitHub");
    });
}

/// The core found the pull request. `words` are the whole body of the toast.
#[track_caller]
fn refresh_linked(number: u32, state: Option<&str>, readiness: Option<&str>, words: &str) {
    let answer = json!({
        "reason": "linked", "linked": true,
        "task": {
            "id": "task-pr-link-toast", "pr_number": number, "pr_url": format!("https://github.com/owner/repo/pull/{number}"),
            "pr_state": state, "pr_merge_readiness": readiness,
        },
    });
    refresh(answer, words, "PR linked", |toast| {
        expect_body(toast, words);
    });
}

fn linked_and_blocked() {
    refresh_linked(42, Some("open"), Some("blocked"), "#42 (Blocked)");
}

fn linked_without_state() {
    refresh_linked(43, None, None, "#43 (Open)");
}

/// The word is the one on the card's pill, and not the name of the state.
fn linked_with_conflicts() {
    refresh_linked(44, Some("open"), Some("conflicting"), "#44 (Conflicts)");
}

#[track_caller]
fn open_menu_of(page: &Page, task: &str) -> Locator {
    let window = open_window(page, &page.locator(&format!(r#"[data-task-id="{task}"]"#)));
    open_menu(&window);
    window
}

fn shown_for_a_number() {
    let page = open_board();
    let window = open_menu_of(&page, "task-pr-link-toast-pr-number");
    expect(&refresh_item(&page)).to_be_visible();
    close(&page, &window);
}

fn hidden_for_a_branch() {
    let page = open_board();
    let window = open_menu_of(&page, "task-pr-link-toast-no-anchor");
    // This one is in every menu, so the menu is open.
    expect(&page.get_by_test_id("view-conversation-btn")).to_be_visible();
    let either = pattern("^(Link PR|Refresh pull request)$", "");
    expect(&page.get_by_role(&Role::named("button", either))).to_have_count(0);
    close(&page, &window);
}
