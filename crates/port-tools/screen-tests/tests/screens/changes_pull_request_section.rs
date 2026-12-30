//! Without these a user can miss that the pull request of a task has a problem, send its failed checks to the agent twice, or find the
//! section open or closed against their own choice.
use serde_json::{Value, json};

use crate::app::{launch_seeded, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::page::Page;
use crate::runner::{File, shared};
use crate::steps::and_then_always;

pub const FILE: File = File::sharing(&[
    (
        "Changes panel: the pull request section > the Changes button marks a PR with problems while the panel is closed",
        button_badge,
    ),
    (
        "Changes panel: the pull request section > something to fix opens the section itself, its header counts them, and the remembered choice is never written",
        opens_itself,
    ),
    (
        "Changes panel: the pull request section > failed rows open their check, the header opens the PR, Send goes to the bridge with the project, and a sent message shows no toast",
        links_and_send,
    ),
    (
        "Changes panel: the pull request section > a message held for the next agent says so in a toast",
        held_message,
    ),
    (
        "Changes panel: the pull request section > a running check shows progress and no Send; a PR with no checks shows the header alone, which opens it; no PR shows no section",
        nothing_to_fix,
    ),
    (
        "Changes panel: the pull request section > a PR whose server has no sign-in names where to connect it, and offers no Send",
        no_sign_in,
    ),
    (
        "Changes panel: the pull request section > with nothing to fix, toggling the section writes the remembered choice to config, both directions",
        remembered_choice,
    ),
    (
        "Changes panel: the pull request section > a failed Send shows the reason without Electron's remote-method prefix",
        failed_send,
    ),
    (
        "Changes panel: the pull request section > Send pressed twice while the first send is out sends once",
        sends_once,
    ),
    (
        "Changes panel: the pull request section > a changed merge readiness re-reads the checks at once, inside the 10 s shared read window",
        changed_readiness,
    ),
    (
        "Changes panel: the pull request section > a collapse made while there is something to fix is forgotten once the fixes clear in place, and fixes returning open the section again",
        forgotten_collapse,
    ),
    (
        "Changes panel: the pull request section > the count and the button badge draw the same danger fill, not the accent fill, and the open button does not toggle the section and says which PR it opens",
        fills_and_open_button,
    ),
]);

/// The board with a task for each state that a pull request can be in.
#[track_caller]
fn make_page() -> Page {
    let page = launch_seeded(include_str!("seeds/changes_pull_request_section.js"));
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .wait_visible(10_000);
    page
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

fn changes_toggle(page: &Page) -> Locator {
    page.get_by_test_id("changes-toggle")
}

fn file_tree(page: &Page) -> Locator {
    page.get_by_test_id("changes-file-tree").first()
}

/// The mark on the Changes button.
fn badge(page: &Page) -> Locator {
    page.get_by_test_id("changes-toggle-badge")
}

/// The header of the section, which opens and closes it.
fn section_toggle(page: &Page) -> Locator {
    page.get_by_test_id("changes-pr-toggle")
}

fn fix_count(page: &Page) -> Locator {
    page.get_by_test_id("changes-pr-fix-count")
}

fn progress(page: &Page) -> Locator {
    page.get_by_test_id("changes-pr-progress")
}

fn send(page: &Page) -> Locator {
    page.get_by_test_id("changes-pr-send")
}

fn open_button(page: &Page) -> Locator {
    page.get_by_test_id("changes-pr-open")
}

/// Opens the window of a task, and leaves its panel closed.
#[track_caller]
fn open_task(page: &Page, title: &str) {
    if dialog(page).is_visible() {
        page.press("Control+Shift+W");
        expect(&dialog(page)).not().timeout(8_000).to_be_visible();
    }
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator(&format!("text={title}"))
        .first()
        .click();
    dialog(page).wait_visible(8_000);
}

#[track_caller]
fn open_changes(page: &Page, title: &str) {
    open_task(page, title);
    changes_toggle(page).click();
    file_tree(page).wait_visible(10_000);
}

#[track_caller]
fn close_task(page: &Page) {
    if file_tree(page).is_visible() {
        changes_toggle(page).click();
    }
    page.press("Control+Shift+W");
    expect(&dialog(page)).not().timeout(8_000).to_be_visible();
}

#[track_caller]
fn expect_open(page: &Page, is_open: bool) {
    let wanted = if is_open { "true" } else { "false" };
    expect(&section_toggle(page)).to_have_attribute("aria-expanded", wanted);
}

/// The choice that holds for every task, saved the way the header saves it.
#[track_caller]
fn set_remembered(page: &Page, is_open: bool) {
    page.evaluate_with(
        "(open) => window.__zustandStores.config.getState().updateConfig({ changesChecksOpen: open })",
        is_open,
    );
}

#[track_caller]
fn remembered(page: &Page) -> Value {
    page.evaluate("async () => (await window.electronAPI.config.get()).changesChecksOpen")
}

/// Keeps each address that the app asks the system to open, from now on.
#[track_caller]
fn record_opened_urls(page: &Page) {
    page.evaluate(
        "() => {
          window.__openedUrls = [];
          window.electronAPI.shell.openExternal = async (url) => { window.__openedUrls.push(url); };
        }",
    );
}

#[track_caller]
fn opened_urls(page: &Page) -> Value {
    page.evaluate("() => window.__openedUrls")
}

#[track_caller]
fn forget_send_calls(page: &Page) {
    page.evaluate("() => { window.__mockSendPrChecksCalls = []; }");
}

#[track_caller]
fn send_calls(page: &Page) -> Value {
    page.evaluate("() => window.__mockSendPrChecksCalls ?? []")
}

/// Lets the mock answer a Send as it does by itself again.
#[track_caller]
fn forget_send_result(page: &Page) {
    page.evaluate("() => { delete window.__mockSendPrChecksResult; }");
}

#[track_caller]
fn toast_count(page: &Page) -> Value {
    page.evaluate("() => window.__zustandStores.toast.getState().toasts.length")
}

/// Changes a check and what the pull request is ready for, in place, as its refresh does.
#[track_caller]
fn set_pull_request(page: &Page, task: &str, check: &str, status: &str, readiness: &str) {
    page.evaluate_with(
        "({ task, check, status, readiness }) => {
          window.__mockPrChecks[task].checks
            .filter((entry) => entry.name === check)
            .forEach((entry) => { entry.status = status; });
          const { board } = window.__zustandStores;
          board.setState({
            tasks: board.getState().tasks
              .map((one) => (one.id === task ? { ...one, pr_merge_readiness: readiness } : one)),
          });
        }",
        json!({ "task": task, "check": check, "status": status, "readiness": readiness }),
    );
}

fn button_badge() {
    let page = shared(make_page);
    open_task(&page, "Failing PR Task");
    expect(&badge(&page))
        .timeout(10_000)
        .to_have_attribute("data-badge", "problems");
    close_task(&page);
    open_task(&page, "Conflict PR Task");
    expect(&badge(&page))
        .timeout(10_000)
        .to_have_attribute("data-badge", "problems");
    close_task(&page);
    open_task(&page, "Running PR Task");
    expect(&changes_toggle(&page)).to_be_visible();
    expect(&badge(&page)).to_have_count(0);
    close_task(&page);
}

fn opens_itself() {
    let page = shared(make_page);
    set_remembered(&page, false);
    open_changes(&page, "Failing PR Task");
    // The section is the only place for the pull request. Whatever else shows one has this attribute.
    let panel_header = page.get_by_test_id("surface-header-changes");
    expect(&panel_header).to_be_visible();
    expect(&panel_header.locator("[data-pr-state]")).to_have_count(0);

    expect_open(&page, true);
    // Two checks failed. The one that was skipped does not count.
    let toggle = section_toggle(&page);
    expect(&toggle.get_by_test_id("changes-pr-fix-count")).to_have_text("2");
    expect(&badge(&page)).to_have_attribute("data-badge", "problems");
    // A screen reader does not read the number, so the header says it in words.
    expect(&toggle).to_contain_text("2 problems on the PR");
    expect(&progress(&page)).to_have_count(0);
    assert_eq!(remembered(&page), false);

    // To close it here is no choice for every task either. What is inside stays in the page and is only cut off, so whether it can
    // be seen says nothing.
    toggle.click();
    expect_open(&page, false);
    expect(&page.get_by_test_id("changes-pr-body").locator(".."))
        .to_have_attribute("aria-hidden", "true");
    assert_eq!(remembered(&page), false);
    close_task(&page);

    // It was closed only until the panel closed.
    open_changes(&page, "Failing PR Task");
    expect_open(&page, true);
    close_task(&page);
}

fn links_and_send() {
    let page = shared(make_page);
    open_changes(&page, "Failing PR Task");
    let rows = page.get_by_test_id("changes-pr-row");
    expect(&rows).to_have_count(2);
    expect(&rows.first()).to_contain_text("CI / UI Test (10/11)");
    let passed = page.get_by_test_id("changes-pr-passed");
    expect(&passed).to_contain_text("1 passed");

    record_opened_urls(&page);
    rows.first().click();
    passed.click();
    open_button(&page).click();
    poll(|| opened_urls(&page)).to_be(json!([
        "https://ci.example/2",
        "https://github.com/o/r/pull/38/checks",
        "https://github.com/o/r/pull/38",
    ]));

    let toasts_before = toast_count(&page);
    forget_send_calls(&page);
    send(&page).click();
    poll(|| send_calls(&page)).to_be(json!([
        { "taskId": "task-failing", "projectId": "proj-pr-checks" },
    ]));
    // It can be pressed again once the answer is there, and with the answer a notice would have come.
    expect(&send(&page)).to_be_enabled();
    assert_eq!(toast_count(&page), toasts_before);
    close_task(&page);
}

fn held_message() {
    let page = shared(make_page);
    page.evaluate("() => { window.__mockSendPrChecksResult = { outcome: 'held', count: 1 }; }");
    open_changes(&page, "Conflict PR Task");
    // Every check passed, and a conflict is something to fix all the same.
    expect_open(&page, true);
    expect(&page.get_by_test_id("changes-pr-conflict")).to_contain_text("Conflicts with main");
    expect(&fix_count(&page)).to_have_text("1");
    expect(&section_toggle(&page)).to_contain_text("1 problem on the PR");
    send(&page).click();
    expect(&page.get_by_text("Held for the next agent")).to_be_visible();
    forget_send_result(&page);
    close_task(&page);
}

fn nothing_to_fix() {
    let page = shared(make_page);
    set_remembered(&page, false);
    open_changes(&page, "Running PR Task");
    let progress = progress(&page);
    expect(&progress).to_have_attribute("data-progress-state", "pending");
    expect(&progress).to_have_text("1/2");
    expect(&fix_count(&page)).to_have_count(0);
    expect(&send(&page)).to_have_count(0);

    // One spinner at a time: that of the header while the section is closed, and that of the running check while it is open.
    let toggle = section_toggle(&page);
    let running = page.locator(r#"[data-testid="changes-pr-row"][data-check-status="pending"]"#);
    let section = page.get_by_test_id("changes-pr-section");
    expect_open(&page, false);
    expect(&progress.locator(".animate-spin")).to_have_count(1);
    toggle.click();
    expect_open(&page, true);
    expect(&progress.locator("svg")).to_have_count(1);
    expect(&progress.locator("svg.lucide-clock")).to_have_count(1);
    expect(&progress.locator(".animate-spin")).to_have_count(0);
    expect(&running.locator(".animate-spin")).to_have_count(1);
    expect(&section.locator(".animate-spin")).to_have_count(1);
    expect(&progress).to_have_attribute("data-progress-state", "pending");
    // The two icons of the header have one size and one line. The arrow turns as the section opens, and its box is higher until then.
    let icons = || {
        page.evaluate(
            r#"() => {
              const boxOf = (selector) => {
                const rect = document.querySelector(selector)?.getBoundingClientRect();
                return rect ? { height: rect.height, centerY: rect.top + rect.height / 2 } : null;
              };
              const arrow = boxOf('[data-testid="changes-pr-toggle"] svg');
              const open = boxOf('[data-testid="changes-pr-open"] svg');
              if (!arrow || !open) return null;
              return {
                heightMatches: Math.abs(open.height - arrow.height) < 0.5,
                centerMatches: Math.abs(open.centerY - arrow.centerY) < 0.5,
              };
            }"#,
        )
    };
    poll(icons).to_be(json!({ "heightMatches": true, "centerMatches": true }));
    toggle.click();
    expect_open(&page, false);
    close_task(&page);

    // Without checks there is nothing to open, and the pull request is still one click away.
    open_changes(&page, "No Checks PR Task");
    expect(&page.get_by_test_id("changes-pr-header")).to_contain_text("Pull request");
    expect(&toggle).to_have_count(0);
    expect(&page.get_by_test_id("changes-pr-body")).to_have_count(0);
    record_opened_urls(&page);
    open_button(&page).click();
    poll(|| opened_urls(&page)).to_be(json!(["https://github.com/o/r/pull/41"]));
    close_task(&page);

    open_changes(&page, "No PR Task");
    expect(&section).to_have_count(0);
    close_task(&page);
}

fn no_sign_in() {
    let page = shared(make_page);
    set_remembered(&page, false);
    open_changes(&page, "Sign In PR Task");
    expect_open(&page, false);
    section_toggle(&page).click();
    expect(&page.get_by_test_id("changes-pr-sign-in"))
        .to_have_text("Connect gitlab.com in Backlog > Import Tasks");
    expect(&page.get_by_test_id("changes-pr-row")).to_have_count(0);
    expect(&send(&page)).to_have_count(0);
    section_toggle(&page).click();
    close_task(&page);
}

fn remembered_choice() {
    let page = shared(make_page);
    set_remembered(&page, false);
    open_changes(&page, "Running PR Task");
    expect_open(&page, false);
    poll(|| remembered(&page)).to_be(false);

    section_toggle(&page).click();
    expect_open(&page, true);
    poll(|| remembered(&page)).to_be(true);

    section_toggle(&page).click();
    expect_open(&page, false);
    poll(|| remembered(&page)).to_be(false);
    close_task(&page);
}

fn failed_send() {
    let page = shared(make_page);
    page.evaluate(
        r#"() => {
          window.__mockSendPrChecksResult = () => {
            throw new Error("Error invoking remote method 'task:prSendChecks': "
              + 'Error: Nothing on this pull request needs fixing');
          };
        }"#,
    );
    let errors = || -> Vec<String> {
        page.read(
            "() => window.__zustandStores.toast.getState().toasts
              .filter((toast) => toast.variant === 'error').map((toast) => toast.message ?? '')",
            (),
        )
    };
    and_then_always(
        || {
            open_changes(&page, "Failing PR Task");
            send(&page).click();
            poll(errors).until(|errors| {
                errors
                    .iter()
                    .any(|error| error == "Nothing on this pull request needs fixing.")
            });
            let words = errors().join("\n");
            assert!(
                !words.contains("Error invoking remote method"),
                "the user reads {words}"
            );
            expect(&page.get_by_text("Error invoking remote method")).to_have_count(0);
        },
        || forget_send_result(&page),
    );
    close_task(&page);
}

fn sends_once() {
    let page = shared(make_page);
    // Each Send waits for its answer until the test gives it.
    page.evaluate(
        "() => {
          window.__mockSendPrChecksCalls = [];
          window.__mockSendPrChecksResult = () => new Promise((resolve) => {
            window.__releasePrChecksSend = () => resolve({ outcome: 'sent', count: 2 });
          });
        }",
    );
    and_then_always(
        || {
            open_changes(&page, "Failing PR Task");
            send(&page).dblclick();
            poll(|| send_calls(&page))
                .until(|calls| calls.as_array().is_some_and(|calls| !calls.is_empty()));
            expect(&send(&page)).to_be_disabled();
            // A second one would be there by then.
            settle_frames(&page, 2);
            assert_eq!(
                send_calls(&page),
                json!([{ "taskId": "task-failing", "projectId": "proj-pr-checks" }])
            );
        },
        || {
            forget_send_result(&page);
            page.evaluate("() => { window.__releasePrChecksSend?.(); }");
        },
    );
    // The answer gives the button back.
    expect(&send(&page)).to_be_enabled();
    close_task(&page);
}

fn changed_readiness() {
    let page = shared(make_page);
    // No other case opens this task, so its checks are read here for the first time, and what was read is kept for 10 s.
    open_task(&page, "Swap PR Task");
    changes_toggle(&page).click();
    expect(&fix_count(&page)).timeout(10_000).to_have_text("1");
    expect(&badge(&page)).to_have_attribute("data-badge", "problems");
    let reads = || -> usize {
        page.read(
            "() => (window.__mockListPrChecksCalls ?? [])
              .filter((call) => call.taskId === 'task-swap').length",
            (),
        )
    };
    let reads_before = reads();
    assert!(reads_before > 0, "nobody read the checks");

    set_pull_request(&page, "task-swap", "Unit Test", "passed", "ready");

    poll(reads).until(|reads| *reads > reads_before);
    // Nothing is left to fix, so the header is back to how many checks are done.
    expect(&progress(&page)).to_have_text("2/2");
    expect(&progress(&page)).to_have_attribute("data-progress-state", "passed");
    expect(&fix_count(&page)).to_have_count(0);
    expect(&badge(&page)).to_have_attribute("data-badge", "ready");
    close_task(&page);
}

fn forgotten_collapse() {
    let page = shared(make_page);
    set_remembered(&page, false);
    open_changes(&page, "Reset PR Task");
    expect_open(&page, true);
    section_toggle(&page).click();
    expect_open(&page, false);

    // With nothing to fix the section follows the choice for every task, which is closed.
    set_pull_request(&page, "task-reset", "Unit Test", "passed", "ready");
    expect(&progress(&page)).to_have_text("2/2");
    expect_open(&page, false);

    // That the user closed it before was about the problems that are gone.
    set_pull_request(&page, "task-reset", "Unit Test", "failed", "failing");
    expect(&fix_count(&page)).to_have_text("1");
    expect_open(&page, true);
    assert_eq!(remembered(&page), false);
    close_task(&page);
}

fn fills_and_open_button() {
    let page = shared(make_page);
    set_remembered(&page, false);
    open_changes(&page, "Failing PR Task");
    expect_open(&page, true);

    // The colors are compared with each other, because a theme can change them. The probe has a class that the app uses too.
    let fills = page.evaluate(
        r#"() => {
          const fillOf = (element) => (element ? getComputedStyle(element).backgroundColor : null);
          const probe = document.createElement('div');
          probe.className = 'bg-accent-emphasis';
          document.body.appendChild(probe);
          const accent = fillOf(probe);
          probe.remove();
          return {
            accent,
            section: fillOf(document.querySelector('[data-testid="changes-pr-fix-count"]')),
            button: fillOf(document.querySelector('[data-testid="changes-toggle-badge"]')),
          };
        }"#,
    );
    assert!(!fills["section"].is_null(), "the section has no count");
    assert_eq!(fills["section"], fills["button"]);
    assert_ne!(fills["section"], fills["accent"]);
    assert_ne!(fills["section"], "rgba(0, 0, 0, 0)");

    record_opened_urls(&page);
    let open_button = open_button(&page);
    open_button.click();
    poll(|| opened_urls(&page)).to_be(json!(["https://github.com/o/r/pull/38"]));
    expect_open(&page, true);
    let around = r#"xpath=ancestor::*[@data-testid="changes-pr-toggle"]"#;
    expect(&open_button.locator(around)).to_have_count(0);

    // The tip lists both clicks, because the window of a task has a browser of Kangentic beside it.
    open_button.hover();
    expect(&open_button).to_have_accessible_description(pattern(
        r"^PR #38 .*Open in default browser \(Click\) Open in Kangentic browser \(Ctrl\+Click\)$",
        "",
    ));
    expect(&open_button).to_have_accessible_description(pattern("A check or build failed", ""));
    close_task(&page);
}
