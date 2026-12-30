//! The pill of a pull request on a card: its number, its state in a color and a word, its tip, and what a click on it opens.
use serde_json::{Value, json};

use crate::app::launch_seeded;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "PR link: state badge and clickable affordance > board card shows PR number, open badge, and external-open affordance",
        open_pull_request,
    ),
    (
        "PR link: state badge and clickable affordance > a task with no running agent has one row, and a click and a Ctrl+click both open the default browser",
        clicks_without_an_agent,
    ),
    (
        "PR link: state badge and clickable affordance > a running task: a click opens the default browser, and a Ctrl+click opens its window and loads the PR in its Kangentic browser",
        clicks_with_an_agent,
    ),
    (
        "PR link: state badge and clickable affordance > detail header has no PR pill; the kebab \"Open pull request\" entry opens the same URL",
        menu_opens_it,
    ),
    (
        "PR merge readiness on the card pill > each verdict has its color, icon, word and tip, and a stale one on a merged PR never shows",
        each_verdict,
    ),
    (
        "PR merge readiness on the card pill > the kebab offers Refresh pull request for a task linked by PR number alone",
        menu_of_a_number,
    ),
    (
        "PR pill on a host with no sign-in > the tip names where to connect, and a saved sign-in removes the line and re-reads the PR",
        sign_in_saved,
    ),
    (
        "PR pill on a host with no sign-in > the tip opens while the answer about the sign-in is still out, and its note comes with the answer",
        late_answer,
    ),
    (
        "PR pill on a host with no sign-in > the tip draws the host mark before its head, and a muted note line only while the host has no sign-in",
        mark_and_note,
    ),
]);

const PULL_287: &str = "https://github.com/owner/repo/pull/287";
const PULL_302: &str = "https://github.com/owner/repo/pull/302";
/// The task whose host has no sign-in, and its pull request.
const NOT_CONNECTED: &str = "task-pr-sign-in-missing";
const NOT_CONNECTED_PULL: &str = "https://bitbucket.org/acme/web/pull-requests/309";
const CONNECT: &str = "Connect Bitbucket in Backlog > Import Tasks";

#[track_caller]
fn open_board() -> Page {
    let page = launch_seeded(include_str!("seeds/pr_link_badge.js"));
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .wait_visible(10_000);
    page
}

/// The one pill in the column Code Review. An agent works on its task.
fn pill_in_review(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .get_by_test_id("task-card-pr-link")
}

fn pill_of(page: &Page, task: &str) -> Locator {
    page.locator(&format!(
        r#"[data-task-id="{task}"] [data-testid="task-card-pr-link"]"#
    ))
}

fn window(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

/// Writes down from now on what goes to the default browser.
#[track_caller]
fn watch_default_browser(page: &Page) {
    page.evaluate(
        "() => {
          window.__openedExternalUrls = [];
          window.electronAPI.shell.openExternal = async (url) => { window.__openedExternalUrls.push(url); };
        }",
    );
}

#[track_caller]
fn opened(page: &Page) -> Value {
    page.evaluate("() => window.__openedExternalUrls")
}

/// The rows of the open tip, one for each kind of click.
#[track_caller]
fn open_tip_rows(page: &Page, pill: &Locator) -> Locator {
    pill.hover();
    let row = "[data-tooltip-row]";
    let tip = page
        .locator(r#"[data-shape="stack"]"#)
        .having(&page.locator(row));
    expect(&tip).timeout(5_000).to_be_visible();
    tip.locator(row)
}

#[track_caller]
fn expect_described(pill: &Locator, words: &str) {
    expect(pill).to_have_accessible_description(pattern(words, ""));
}

#[track_caller]
fn expect_not_described(pill: &Locator, words: &str) {
    expect(pill)
        .not()
        .to_have_accessible_description(pattern(words, ""));
}

#[track_caller]
fn expect_class(pill: &Locator, class: &str) {
    expect(pill).to_have_class(pattern(class, ""));
}

/// The word at the end of a pill.
#[track_caller]
fn expect_word(pill: &Locator, word: &str) {
    expect(pill).to_have_text(pattern(&format!("{word}$"), ""));
}

fn open_pull_request() {
    let page = open_board();
    let pill = pill_in_review(&page);
    expect(&pill).timeout(10_000).to_be_visible();
    expect(&pill).to_have_accessible_name("PR #287");
    // Alone on its row, it has room for the word.
    expect(&pill).to_have_attribute("data-pr-form", "word");
    expect(&pill).to_have_text(pattern(r"^#287\s*Open$", ""));
    expect(&pill).to_have_class(pattern("text-emerald-400", ""));
    expect(&pill).to_have_attribute("data-pr-state", "open");
    expect(&pill.locator(".lucide-external-link")).to_have_count(0);

    // The first line of the tip is the name already, so the description has only the rest.
    expect_not_described(&pill, "^PR #287");
    expect_described(&pill, "open");
    expect_described(&pill, r"Open in default browser \(Click\)");
    // Ctrl, or the sign of the Command key on a Mac.
    expect(&pill).to_have_accessible_description(pattern(
        r"Open in Kangentic browser \((Ctrl|\u2318)\+Click\)",
        "u",
    ));
}

fn clicks_without_an_agent() {
    let page = open_board();
    let pill = pill_of(&page, "task-readiness-blocked");
    watch_default_browser(&page);
    let rows = open_tip_rows(&page, &pill);
    expect(&rows).to_have_count(1);
    expect(&rows).to_have_attribute("data-tooltip-row", "default-browser");

    pill.click();
    pill.click_holding("ControlOrMeta");
    poll(|| opened(&page)).to_be(json!([PULL_302, PULL_302]));
    // The card under the pill got neither click.
    expect(&window(&page)).to_have_count(0);
}

fn clicks_with_an_agent() {
    let page = open_board();
    let pill = pill_in_review(&page);
    watch_default_browser(&page);
    let rows = open_tip_rows(&page, &pill);
    expect(&rows).to_have_count(2);
    expect(&rows.first()).to_have_attribute("data-tooltip-row", "default-browser");
    expect(&rows.last()).to_have_attribute("data-tooltip-row", "kangentic-browser");

    pill.click();
    poll(|| opened(&page)).to_be(json!([PULL_287]));
    expect(&window(&page)).to_have_count(0);

    pill.click_holding("ControlOrMeta");
    expect(&window(&page)).timeout(10_000).to_be_visible();
    expect(&page.get_by_test_id("browser-url-input"))
        .timeout(10_000)
        .to_have_value(PULL_287);
    // The window took it, so the default browser got nothing more.
    assert_eq!(opened(&page), json!([PULL_287]));

    page.get_by_test_id("task-detail-close").click();
    expect(&window(&page)).timeout(10_000).to_have_count(0);
}

/// Opens the window of a task by the title on its card. The middle of a small card is its pill.
#[track_caller]
fn open_window(page: &Page, card: &Locator, title: &str) {
    card.locator(&format!("text={title}")).first().click();
    window(page).wait_visible(5_000);
}

fn menu_item(page: &Page, name: &str) -> Locator {
    page.get_by_role(&Role::exactly("button", name))
}

/// Escape would go to the terminal of the window.
#[track_caller]
fn close_window(page: &Page) {
    page.press("Control+Shift+W");
    expect(&window(page)).timeout(8_000).not().to_be_visible();
}

fn menu_opens_it() {
    let page = open_board();
    let column = page.locator(r#"[data-swimlane-name="Code Review"]"#);
    open_window(&page, &column, "PR Link Task");
    expect(&page.get_by_test_id("pr-pill")).to_have_count(0);
    watch_default_browser(&page);

    window(&page).locator(r#"[aria-label="Actions"]"#).click();
    let item = menu_item(&page, "Open pull request");
    expect(&item).to_be_visible();
    item.click();
    poll(|| opened(&page)).to_be(json!([PULL_287]));
    close_window(&page);
}

/// All pills are on one board, and nothing here changes it.
fn each_verdict() {
    let page = open_board();
    let pill_for = |verdict: &str| pill_of(&page, &format!("task-readiness-{verdict}"));

    let ready = pill_for("ready");
    expect_word(&ready, r"^#301\s*Ready");
    expect(&ready).to_have_accessible_name("PR #301");
    expect_class(&ready, "text-emerald-400");
    expect(&ready.locator(".lucide-circle-check")).to_be_visible();
    expect_described(&ready, "last PR refresh");

    let blocked = pill_for("blocked");
    expect_class(&blocked, "text-amber-400");
    expect_word(&blocked, "Blocked");
    expect_described(&blocked, "Merge blocked");

    let conflicting = pill_for("conflicting");
    expect_class(&conflicting, "text-red-400");
    expect(&conflicting.locator(".lucide-git-pull-request")).to_be_visible();
    expect(&conflicting.locator(".lucide-git-merge-conflict")).to_have_count(0);
    expect(&conflicting.locator(".lucide-circle-x")).to_be_visible();
    expect_word(&conflicting, "Conflicts");
    expect_described(&conflicting, "Merge conflicts");

    let failing = pill_for("failing");
    expect(&failing).to_have_attribute("data-pr-readiness", "failing");
    expect_class(&failing, "text-red-400");
    expect(&failing.locator(".lucide-circle-x")).to_be_visible();
    expect_word(&failing, "Checks");
    expect(&failing.locator(".kng-pr-pulse")).to_have_count(0);
    expect_described(
        &failing,
        "A check or build failed as of the last PR refresh",
    );

    // Not judged yet, which looks as open does.
    let unknown = pill_for("unknown");
    expect_class(&unknown, "text-emerald-400");
    expect_word(&unknown, "Open");
    expect(&unknown.locator("svg")).to_have_count(1);
    expect_not_described(&unknown, "last PR refresh");

    // Only the word tells these two apart.
    for (verdict, word) in [("queued", "Queued"), ("running", "Running")] {
        let pill = pill_for(verdict);
        expect_class(&pill, "text-sky-400");
        expect(&pill.locator(".lucide-clock")).to_be_visible();
        expect(&pill.locator(".kng-pr-pulse")).to_have_count(0);
        expect_word(&pill, word);
    }
    expect_described(&pill_for("queued"), "queued as of the last PR refresh");
    expect_described(&pill_for("running"), "running as of the last PR refresh");

    let merged = pill_for("stale-merged");
    expect_class(&merged, "text-purple-400");
    expect(&merged.locator(".lucide-git-merge")).to_be_visible();
    expect_word(&merged, "Merged");
    expect_not_described(&merged, "last PR refresh");
}

/// The task has no branch and no work tree, only the number.
fn menu_of_a_number() {
    let page = open_board();
    let card = page.locator(r#"[data-task-id="task-readiness-ready"]"#);
    open_window(&page, &card, "Readiness ready open");
    window(&page).locator(r#"[aria-label="Actions"]"#).click();
    expect(&menu_item(&page, "Refresh pull request")).to_be_visible();
    expect(&menu_item(&page, "Open pull request")).to_be_visible();
    page.press("Escape");
    close_window(&page);
}

/// Which hosts have no sign-in, from the next question on.
#[track_caller]
fn set_missing_sign_ins(page: &Page, missing: Value) {
    page.evaluate_with(
        "(missing) => { window.__mockPrSignInsMissing = missing; }",
        missing,
    );
}

fn without_bitbucket() -> Value {
    json!({ NOT_CONNECTED_PULL: "Bitbucket" })
}

fn sign_in_saved() {
    let page = open_board();
    let pill = pill_of(&page, NOT_CONNECTED);
    expect_described(&pill, CONNECT);
    let github = pill_of(&page, "task-readiness-blocked");
    expect_described(&github, "Open in default browser");
    expect_not_described(&github, "Connect");

    // What each dialog that connects a host runs at its end.
    page.evaluate(
        "async () => {
          window.__mockPrSignInsMissing = {};
          window.__mockResolvePrCalls = [];
          await window.__kangenticTestModules?.afterSignInSaved.afterSignInSaved();
        }",
    );
    expect_not_described(&pill, "Connect");
    // Only the task of this host is read again.
    assert_eq!(
        page.evaluate("() => window.__mockResolvePrCalls"),
        json!([{ "taskId": NOT_CONNECTED, "projectId": "proj-pr-link" }])
    );

    // The host takes the sign-in no longer. No task changes, so the pill hears of it as its tip opens.
    set_missing_sign_ins(&page, without_bitbucket());
    expect_not_described(&pill, "Connect");
    pill.hover();
    expect_described(&pill, CONNECT);
}

fn part_of_the_tip(page: &Page, part: &str) -> Locator {
    page.locator(&format!(r#"[data-tooltip-part="{part}"]"#))
}

fn late_answer() {
    let page = open_board();
    let pill = pill_of(&page, NOT_CONNECTED);
    let tip = page.get_by_role(&Role::of("tooltip"));
    let note = part_of_the_tip(&page, "note");

    set_missing_sign_ins(&page, json!({}));
    page.mouse_move(0.0, 0.0);
    pill.hover();
    expect(&tip).to_be_visible();
    expect(&note).to_have_count(0);
    page.mouse_move(0.0, 0.0);
    expect(&tip).to_have_count(0);

    // The next question waits for its answer, and those after it do not.
    page.evaluate_with(
        "(missing) => {
          const { git } = window.electronAPI;
          const answered = new Promise((resolve) => { window.__answerSignInAsk = resolve; });
          const answerAtOnce = git.prSignInsMissing;
          window.__heldSignInAsks = 0;
          git.prSignInsMissing = async () => {
            git.prSignInsMissing = answerAtOnce;
            window.__heldSignInAsks += 1;
            await answered;
            return missing;
          };
        }",
        without_bitbucket(),
    );
    pill.hover();
    poll(|| page.evaluate("() => window.__heldSignInAsks")).to_be(1);
    expect(&tip).to_be_visible();
    expect(&tip).to_contain_text("Open in default browser");
    expect(&note).to_have_count(0);
    page.evaluate("() => { window.__answerSignInAsk(); }");
    expect(&note).to_have_text(CONNECT);
}

fn mark_and_note() {
    let page = open_board();
    let pill = pill_of(&page, NOT_CONNECTED);
    let mark = part_of_the_tip(&page, "head-icon");
    let note = part_of_the_tip(&page, "note");

    set_missing_sign_ins(&page, json!({}));
    page.mouse_move(0.0, 0.0);
    pill.hover();
    expect(&mark).to_be_visible();
    expect(&note).to_have_count(0);
    expect_not_described(&pill, "Connect");

    page.mouse_move(0.0, 0.0);
    expect(&mark).to_have_count(0);
    set_missing_sign_ins(&page, without_bitbucket());
    pill.hover();
    expect(&note).to_have_text(CONNECT);
    expect(&mark).to_be_visible();
    expect_described(&pill, CONNECT);
}
