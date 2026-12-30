//! Settings > Accounts: the order of the list and its switches, a key file that cannot be added, which rows have a menu, and the line in
//! the tip of the limits that names the account of a session.
use serde_json::{Value, json};

use crate::app::{create_project, launch_seeded, open_settings, run_id};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::one_agent::{OneAgent, SESSION, TASK};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Settings > Accounts: order and switches > the Order control, the auto-switch switch and a drag write their settings and bridge calls",
        order_and_switches,
    ),
    (
        "Settings > Accounts: key-file Add account failures > each failed answer raises the Couldn't add account toast",
        key_files_refused,
    ),
    (
        "Settings > Accounts: cards and rows > a card for a target that cannot hold accounts shows the remote note and no Add account",
        target_without_accounts,
    ),
    (
        "Settings > Accounts: cards and rows > a signed-out folder row and a signed-out own login each sign in from their menu",
        sign_in_from_the_menu,
    ),
    (
        "Settings > Accounts: cards and rows > the own login offers no Remove where its card would lose its rows",
        own_login_that_has_to_stay,
    ),
    (
        "Settings > Accounts: cards and rows > a key-file agent shows each key file with its key count, and \"Own sign-in\" for its own row",
        key_file_rows,
    ),
    (
        "Context bar rate-limits tip names the account > a session that moves to another account: the tip names the new one",
        tip_of_a_session_that_moves,
    ),
    (
        "Context bar rate-limits tip names the account > a session with no account: the tip has no line for one",
        tip_of_a_session_without_an_account,
    ),
    (
        "Context bar rate-limits tip names the account > an agent with one account: the tip names no account",
        tip_with_a_single_account,
    ),
]);

fn seed_cards(cards: &Value) -> String {
    format!("window.__mockAccountCards = {cards};")
}

/// The app at Settings > Accounts with these cards.
#[track_caller]
fn launch_with_cards(cards: &Value) -> Page {
    let page = launch_seeded(&seed_cards(cards));
    create_project(&page, &format!("settings-accounts-flows-{}", run_id()));
    open_settings(&page);
    page.get_by_test_id("settings-tab-list")
        .get_by_role(&Role::exactly("button", "Accounts"))
        .click();
    expect(&page.get_by_test_id("accounts-tab")).to_be_visible();
    page
}

fn row(page: &Page, account: &str) -> Locator {
    page.get_by_test_id(&format!("account-row-{account}"))
}

/// What the page handed over in each call of this name, the oldest first.
#[track_caller]
fn calls(page: &Page, name: &str) -> Vec<Value> {
    page.read(
        "(name) => (window.__mockAccountCalls ?? []).filter((call) => call.name === name).map((call) => call.args)",
        name,
    )
}

/// A setting of the accounts, as it is saved.
#[track_caller]
fn saved(page: &Page, name: &str) -> Value {
    page.evaluate_with(
        "async (name) => (await window.electronAPI.config.getGlobal()).agent.accounts[name]",
        name,
    )
}

#[track_caller]
fn times_listed(page: &Page) -> u64 {
    page.read("() => window.__timesListed", Value::Null)
}

fn order_and_switches() {
    set_timeout(30_000);
    let page = launch_with_cards(&json!([{ "agent": "claude", "accounts": [
        { "id": "account-1", "email": "one@example.com", "plan": "Max" },
        { "id": "account-2", "email": "two@example.com", "plan": "Max" },
    ] }]));
    let order = page.get_by_test_id("accounts-order-mode");
    let automatic = order.get_by_role(&Role::named("radio", "Automatic"));
    let manual = order.get_by_role(&Role::named("radio", "Manual"));

    expect(&automatic).to_be_checked();
    manual.click();
    poll(|| saved(&page, "orderMode"))
        .timeout(3_000)
        .to_be("manual");
    expect(&manual).to_be_checked();
    automatic.click();
    poll(|| saved(&page, "orderMode"))
        .timeout(3_000)
        .to_be("automatic");

    // The list itself is asked for again after each change, because the core says that the accounts are others now.
    page.evaluate(
        "() => {
          window.__timesListed = 0;
          const accounts = window.electronAPI.accounts;
          const list = accounts.list.bind(accounts);
          accounts.list = (...parts) => {
            window.__timesListed += 1;
            return list(...parts);
          };
        }",
    );
    for mode in [&manual, &automatic] {
        let before = times_listed(&page);
        mode.click();
        poll(|| times_listed(&page))
            .timeout(3_000)
            .until(|times| *times > before);
    }

    assert_eq!(saved(&page, "autoSwitchAtLimit"), true);
    let auto_switch = page.get_by_test_id("setting-row-accounts.autoSwitchAtLimit");
    for wanted in [false, true] {
        auto_switch.click();
        poll(|| saved(&page, "autoSwitchAtLimit"))
            .timeout(3_000)
            .to_be(wanted);
    }

    // Only the user's own order can be changed by hand. This comes last, because the order stays changed.
    let grip = row(&page, "account-1").get_by_label("Reorder");
    expect(&grip).to_have_count(0);
    manual.click();
    expect(&grip).to_be_visible();
    let (start_x, start_y) = grip.bounding_box().middle();
    let target = row(&page, "account-2").bounding_box();
    page.mouse_move(start_x, start_y);
    page.mouse_down();
    page.mouse_move_in(start_x + 4.0, start_y + 12.0, 4);
    page.mouse_move_in(start_x, target.y + target.height * 0.7, 15);
    page.mouse_up();
    poll(|| calls(&page, "reorder"))
        .timeout(3_000)
        .to_be([json!(["claude", ["account-2", "account-1"]])]);
    let names = page
        .get_by_test_id("settings-card-accounts-claude")
        .get_by_test_id("account-name");
    expect(&names).to_have_texts(&["two@example.com", "one@example.com"]);
}

fn key_files_refused() {
    set_timeout(30_000);
    let page = launch_with_cards(
        &json!([{ "agent": "codex", "kind": "key-file", "accounts": [{ "id": "account-k1" }] }]),
    );
    let refusals = [
        ("unsupported", pattern(r"does not take a key file\.$", "")),
        ("unreadable", "The file could not be read.".into()),
        (
            "no-keys",
            pattern(r"^The file sets none of the keys .+ reads\.$", ""),
        ),
        ("duplicate", "That file is already in the list.".into()),
    ];
    for (before, (reason, words)) in refusals.into_iter().enumerate() {
        page.evaluate_with(
            "(reason) => { window.__mockAccountKeyFileResult = { ok: false, reason }; }",
            reason,
        );
        page.get_by_test_id("accounts-add-codex").click();
        // Behind the settings no toast can be closed, so those of the turns before are still there.
        let body = page.get_by_test_id("toast-body").having_text(words.clone());
        let toast = page.get_by_test_id("toast").having(&body);
        expect(&toast.get_by_test_id("toast-title")).to_have_text("Couldn't add account");
        expect(&toast.get_by_test_id("toast-body")).to_have_text(words);
        assert_eq!(calls(&page, "addKeyFile").len(), before + 1);
    }
}

fn target_without_accounts() {
    let page = launch_with_cards(
        &json!([{ "agent": "claude", "unsupportedTarget": true, "accounts": [
        { "id": "account-1", "email": "one@example.com" },
    ] }]),
    );
    expect(&page.get_by_test_id("accounts-remote-note")).to_be_visible();
    expect(&page.get_by_test_id("accounts-add-claude")).to_have_count(0);
}

fn sign_in_from_the_menu() {
    let page = launch_with_cards(&json!([{ "agent": "claude", "accounts": [
        { "id": "account-1", "status": "signed-out" },
        { "id": "account-2", "email": "two@example.com", "status": "signed-out" },
    ] }]));
    let dialog = page.get_by_test_id("account-login-dialog");
    let sign_in = page.get_by_test_id("account-sign-in");
    let own = row(&page, "account-1");
    expect(&own).to_contain_text("Not signed in");
    own.get_by_test_id("account-menu").click();
    let items = page
        .get_by_role(&Role::of("menu"))
        .get_by_role(&Role::of("button"));
    expect(&items).to_have_texts(&["Sign in", "Remove"]);
    sign_in.click();
    let first = json!([{ "accountId": "account-1" }]);
    poll(|| calls(&page, "startLogin"))
        .timeout(3_000)
        .to_be([first.clone()]);
    expect(&dialog).to_be_visible();
    page.get_by_test_id("account-login-close").click();
    expect(&dialog).to_have_count(0);

    row(&page, "account-2")
        .get_by_test_id("account-menu")
        .click();
    sign_in.click();
    poll(|| calls(&page, "startLogin"))
        .timeout(3_000)
        .to_be([first, json!([{ "accountId": "account-2" }])]);
    expect(&dialog).to_be_visible();
}

fn own_login_that_has_to_stay() {
    let page = launch_with_cards(
        &json!([{ "agent": "droid", "kind": "key-file", "reportsUsage": false, "accounts": [
            { "id": "account-own", "email": "own@example.com" },
            { "id": "account-key", "kind": "key-file", "keyFilePath": "/keys/work.env", "keyNames": ["FIRST_KEY"] },
        ] }]),
    );
    let own = row(&page, "account-own");
    expect(&own).to_be_visible();
    expect(&own.get_by_test_id("account-menu")).to_have_count(0);
    expect(&row(&page, "account-key").get_by_test_id("account-menu")).to_be_visible();
}

fn key_file_rows() {
    let keys = json!(["FIRST_KEY", "SECOND_KEY"]);
    let page = launch_with_cards(
        &json!([{ "agent": "codex", "kind": "key-file", "reportsUsage": false, "accounts": [
            { "id": "account-own" },
            { "id": "account-key", "kind": "key-file", "keyFilePath": "/keys/work.env", "keyNames": keys },
        ] }]),
    );
    let own = row(&page, "account-own");
    expect(&own.get_by_test_id("account-name")).to_have_text("Own sign-in");
    // Without usage there is nothing to sort by, so the order is always the user's.
    expect(&own.get_by_test_id("account-grip")).to_have_count(1);
    let key_file = row(&page, "account-key");
    expect(&key_file.get_by_test_id("account-name")).to_have_text("work.env");
    expect(&key_file).to_contain_text("2");
}

/// Opens the task of a running session on `account`, and the tip that has its limits. The agent has these accounts.
#[track_caller]
fn open_limits(account: Option<&str>, accounts: &Value) -> (Page, Locator) {
    let cards = seed_cards(&json!([{ "agent": "claude", "accounts": accounts }]));
    let usage = include_str!("seeds/settings_accounts_flows.js");
    let page = OneAgent {
        session: json!({ "accountId": account }),
        activity: Some("idle"),
        after: format!("{cards}\n{usage}"),
        ..OneAgent::default()
    }
    .launch();
    page.locator(&format!(r#"[data-task-id="{TASK}"]"#))
        .first()
        .click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(15_000);
    let bar = dialog.locator(r#"[data-testid="usage-bar"].min-h-8"#);
    expect(&bar).timeout(10_000).to_be_visible();
    let limits = bar.get_by_test_id("rate-limits-pill");
    expect(&limits).to_be_visible();
    limits.hover();
    let tip = page.get_by_test_id("rate-limits-tip");
    expect(&tip).to_be_visible();
    (page, tip)
}

fn two_accounts() -> Value {
    json!([
        { "id": "account-b", "email": "other@example.com" },
        { "id": "account-a", "email": "session@example.com" },
    ])
}

fn tip_of_a_session_that_moves() {
    let (page, tip) = open_limits(Some("account-a"), &two_accounts());
    let account = tip.get_by_test_id("rate-limits-tip-account");
    expect(&account).to_have_text("session@example.com");

    // As the core says it once the login was replaced.
    page.evaluate_with(
        "async (id) => {
          const session = (await window.electronAPI.sessions.list()).find((one) => one.id === id);
          window.__mockFireStatus(id, { ...session, accountId: 'account-b' });
        }",
        SESSION,
    );
    expect(&account).to_have_text("other@example.com");
}

#[track_caller]
fn expect_no_account(tip: &Locator) {
    expect(&tip.get_by_test_id("rate-limits-tip-window")).to_have_count(1);
    expect(&tip.get_by_test_id("rate-limits-tip-account")).to_have_count(0);
}

fn tip_of_a_session_without_an_account() {
    let (_page, tip) = open_limits(None, &two_accounts());
    expect_no_account(&tip);
}

fn tip_with_a_single_account() {
    let accounts = json!([{ "id": "account-a", "email": "session@example.com" }]);
    let (_page, tip) = open_limits(Some("account-a"), &accounts);
    expect_no_account(&tip);
}
