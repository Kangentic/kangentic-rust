//! Which account the sessions run on: a switch by hand, one whose plan ran out, and one that is removed.
use serde_json::{Value, json};

use super::{
    DAY, HOUR, calls, claude_card, five_hour, launch_with_cards, opacity, row, seven_day,
    three_accounts, usage_grid,
};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;

const REFUSED_AT: &str = "2026-12-01T16:38:46.000Z";

#[track_caller]
fn set_mock(page: &Page, name: &str, value: Value) {
    page.evaluate_with(
        "([name, value]) => { window[name] = value; }",
        json!([name, value]),
    );
}

pub fn plan_that_ran_out() {
    let refusal =
        "Claude Code can't use your Claude subscription, usually because a payment is past due.";
    let own_usage = [five_hour(1, 4 * HOUR), seven_day(1, DAY)];
    let page = launch_with_cards(&json!([{ "agent": "claude", "accounts": [
        {
            "id": "account-2", "kind": "folder", "email": "work@example.com", "plan": "Max",
            "lastUsage": [seven_day(0, 5 * DAY)], "absentWindowIds": ["five-hour"],
        },
        {
            "id": "account-1", "kind": "default", "email": "own@example.com", "plan": "Max",
            "lastUsage": own_usage, "refusedAt": REFUSED_AT, "refusalText": refusal,
        },
    ] }]));
    let own = row(&page, "account-1");
    let status = own.get_by_test_id("account-status");
    let again = own.get_by_test_id("account-try-again");
    expect(&status).to_have_text("No subscription");
    let words = format!("^{} Since ", refusal.replace('.', r"\."));
    expect(&status).to_have_accessible_description(pattern(&words, ""));
    expect(&own.locator("[data-no-plan]")).to_have_count(1);
    // The plan is over, so its name is gone, and new sessions start on the other account.
    expect(&own).not().to_contain_text("Max");
    expect(&own).not().to_contain_text("Active");
    expect(&row(&page, "account-2")).to_contain_text("Active");

    assert!(opacity(&own.get_by_test_id("account-name")) < 1.0);
    assert!(opacity(&usage_grid(&own)) < 1.0);
    assert_eq!(opacity(&status), 1.0);
    assert_eq!(opacity(&again), 1.0);
    expect(&own.get_by_test_id("account-switch-to")).to_have_count(0);

    set_mock(&page, "__mockHoldAccountPlanCheck", json!(true));
    again.click();
    expect(&again).to_have_text("Checking");
    expect(&again).to_be_disabled();
    assert_eq!(calls(&page, "checkPlan"), [json!(["account-1"])]);
    page.evaluate("() => { window.__mockReleaseAccountPlanCheck(); }");
    let still_refused = page
        .get_by_test_id("toast-title")
        .having_text("Still no subscription");
    expect(&still_refused).to_be_visible();
    expect(&again).to_have_text("Try again");

    set_mock(&page, "__mockHoldAccountPlanCheck", json!(false));
    set_mock(&page, "__mockAccountPlanCheck", json!("answered"));
    again.click();
    expect(&status).to_have_count(0);
    expect(&again).to_have_count(0);
    expect(&own).to_contain_text("Max");
}

fn toast_titled(page: &Page, title: &str) -> Locator {
    let title = page.get_by_test_id("toast-title").having_text(title);
    page.get_by_test_id("toast").having(&title)
}

pub fn check_that_cannot_run() {
    let page = launch_with_cards(&json!([{ "agent": "claude", "accounts": [
        {
            "id": "account-1", "kind": "default", "email": "own@example.com", "plan": "Max",
            "lastUsage": [seven_day(1, DAY)], "refusedAt": REFUSED_AT,
        },
    ] }]));
    // With no other account this button is the only way back.
    let own = row(&page, "account-1");
    let again = own.get_by_test_id("account-try-again");
    expect(&own.get_by_test_id("account-status")).to_have_text("No subscription");
    expect(&again).to_be_visible();

    set_mock(&page, "__mockRejectAccountPlanCheck", json!(true));
    again.click();
    let failed = toast_titled(&page, "Couldn't check account");
    expect(&failed).to_be_visible();
    expect(&failed).to_have_attribute("data-variant", "error");
    expect(&again).to_have_text("Try again");
    expect(&again).to_be_enabled();

    // A session that was refused goes on with another account, and then one finds none.
    page.evaluate(
        "() => {
          window.__mockFireAccountSwitched({
            projectId: 'project-1', taskId: 'task-1', agent: 'claude', accountName: 'work@example.com',
            reason: 'no-subscription',
          });
        }",
    );
    let moved = toast_titled(&page, "No subscription").having_text("continues on work@example.com");
    expect(&moved).to_be_visible();
    expect(&moved).to_have_attribute("data-variant", "warning");

    page.evaluate(
        "() => {
          window.__mockFireAccountsAllFull({
            agent: 'claude', resetsAt: null, reason: 'no-subscription', projectId: 'project-1', taskId: 'task-1',
          });
        }",
    );
    let waiting =
        toast_titled(&page, "No subscription").having_text("waits until an account can take it");
    expect(&waiting).to_be_visible();
    expect(&waiting).to_have_attribute("data-variant", "warning");
}

/// Two accounts with room. New sessions start on the first.
#[track_caller]
fn launch_with_two() -> Page {
    launch_with_cards(&json!([{ "agent": "claude", "accounts": [
        { "id": "account-1", "email": "one@example.com", "plan": "Max", "lastUsage": [seven_day(20, 3 * DAY)] },
        { "id": "account-2", "email": "two@example.com", "plan": "Max", "lastUsage": [seven_day(30, 2 * DAY)] },
    ] }]))
}

#[track_caller]
fn click_switch_to(page: &Page, account: &str) {
    row(page, account)
        .get_by_test_id("account-switch-to")
        .click();
}

pub fn switch_to() {
    let page = launch_with_two();
    expect(&page.get_by_test_id("settings-card-accounts-switching"))
        .to_contain_text("Applies to agents that report usage: Claude Code.");
    click_switch_to(&page, "account-2");
    poll(|| calls(&page, "switchTo").len())
        .timeout(3_000)
        .to_be(1);
    let names = claude_card(&page).get_by_test_id("account-name");
    expect(&names.first()).to_have_text("two@example.com");
    expect(&row(&page, "account-2")).to_contain_text("Active");
    // No session runs, so the toast says where new ones start.
    let toast = page.get_by_test_id("toast");
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Switched account");
    let words = pattern(r"^New .+ sessions start on two@example\.com\.$", "");
    expect(&toast.get_by_test_id("toast-body")).to_have_text(words);
}

pub fn sessions_that_moved() {
    let page = launch_with_two();
    let toast_body = |title: &str| {
        page.get_by_test_id("toast")
            .having_text(title)
            .get_by_test_id("toast-body")
    };
    let outcome = "__mockAccountSwitchOutcome";
    set_mock(&page, outcome, json!({ "moved": 3, "failed": 0 }));
    click_switch_to(&page, "account-2");
    expect(&toast_body("Switched account"))
        .to_have_text("3 running sessions moved to two@example.com.");

    // One could not start again. Then the toast tells of that, and of no success beside it.
    set_mock(&page, outcome, json!({ "moved": 2, "failed": 1 }));
    click_switch_to(&page, "account-1");
    expect(&toast_body("Couldn't move every session"))
        .to_have_text("1 running session could not move.");
}

pub fn with_a_running_session() {
    let page = launch_with_two();
    page.evaluate(
        "() => {
          const session = {
            id: 'running-session', taskId: 'running-task', projectId: 'another-project', pid: 1, status: 'running', shell: 'bash',
            cwd: '/mock/project', startedAt: new Date().toISOString(), exitCode: null, resuming: false, isolatedSwimlaneId: null,
            agentSessionId: null, accountId: 'account-1',
          };
          window.__zustandStores.session.setState((state) => ({ sessions: [...state.sessions, session] }));
        }",
    );
    click_switch_to(&page, "account-2");
    // The core moves the session. The page asks once, and shows no choice.
    poll(|| calls(&page, "switchTo"))
        .timeout(3_000)
        .to_be([json!(["account-2"])]);
    expect(&page.get_by_role(&Role::of("menu"))).to_have_count(0);
    expect(&row(&page, "account-2")).to_contain_text("Active");
}

pub fn remove() {
    let page = launch_with_cards(&json!([three_accounts()]));
    let ask = |account: &str| {
        row(&page, account).get_by_test_id("account-menu").click();
        page.get_by_test_id("account-remove").click();
    };
    let question = page.get_by_test_id("account-remove-confirm");
    let yes = page.get_by_test_id("account-remove-confirm-confirm");
    ask("account-2");
    expect(&question).to_contain_text("Remove account?");
    expect(&question).to_contain_text("two@example.com will be removed from the account list.");
    expect(&question).not().to_contain_text("new sessions");
    assert!(calls(&page, "remove").is_empty());
    yes.click();
    expect(&row(&page, "account-2")).to_have_count(0);
    expect(&row(&page, "account-1")).to_be_visible();

    // The agent's own login is asked about and removed in the same way.
    ask("account-1");
    expect(&question).to_contain_text("one@example.com will be removed from the account list.");
    yes.click();
    poll(|| calls(&page, "remove"))
        .timeout(3_000)
        .to_be([json!(["account-2"]), json!(["account-1"])]);
    expect(&row(&page, "account-1")).to_have_count(0);
}
