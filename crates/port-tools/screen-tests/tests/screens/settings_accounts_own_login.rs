//! Settings > Accounts, when the agent's own login is taken off the list: what its menu has where the app cannot run the sign-in, what
//! the question says of a login without an email, and that it comes back once it is the only one.
use serde_json::{Value, json};

use crate::app::{create_project, launch_seeded, open_settings, run_id};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "Settings > Accounts: the own login > a signed-out own row offers no Sign in where Kangentic cannot run it, and Remove hides then restores the own login",
    own_login,
)]);

/// Three cards. The app runs no sign-in for the first two: one takes files with keys, and the program of the other is in WSL. The own
/// login of the third has no email yet.
fn cards() -> Value {
    json!([
        { "agent": "codex", "kind": "key-file", "accounts": [
            { "id": "codex-own", "status": "signed-out" },
            { "id": "codex-key", "kind": "key-file", "keyFilePath": "/keys/work.env", "keyNames": ["FIRST_KEY"] },
        ] },
        { "agent": "droid", "unsupportedTarget": true, "reportsUsage": false, "accounts": [
            { "id": "droid-own", "status": "signed-out" },
            { "id": "droid-folder", "email": "droid-two@example.com" },
        ] },
        { "agent": "claude", "accounts": [
            { "id": "claude-own" },
            { "id": "claude-two", "email": "two@example.com", "plan": "Max" },
        ] },
    ])
}

fn row(page: &Page, account: &str) -> Locator {
    page.get_by_test_id(&format!("account-row-{account}"))
}

/// Opens the menu of the account and takes Remove. The question is open then.
#[track_caller]
fn ask_to_remove(page: &Page, account: &str) {
    row(page, account).get_by_test_id("account-menu").click();
    page.get_by_test_id("account-remove").click();
}

fn own_login() {
    set_timeout(45_000);
    let page = launch_seeded(&format!("window.__mockAccountCards = {};", cards()));
    create_project(&page, &format!("settings-accounts-own-login-{}", run_id()));
    open_settings(&page);
    page.get_by_test_id("settings-tab-list")
        .get_by_role(&Role::exactly("button", "Accounts"))
        .click();
    expect(&page.get_by_test_id("accounts-tab")).to_be_visible();

    for account in ["codex-own", "droid-own"] {
        let own = row(&page, account);
        expect(&own).to_contain_text("Not signed in");
        own.get_by_test_id("account-menu").click();
        let menu = page.get_by_role(&Role::of("menu"));
        expect(&menu.get_by_role(&Role::of("button"))).to_have_texts(&["Remove"]);
        expect(&page.get_by_test_id("account-sign-in")).to_have_count(0);
        page.press("Escape");
        expect(&menu).to_have_count(0);
    }

    let question = page.get_by_test_id("account-remove-confirm");
    let yes = page.get_by_test_id("account-remove-confirm-confirm");
    ask_to_remove(&page, "claude-own");
    expect(&question).to_contain_text("This account will be removed from the account list.");
    yes.click();
    let removed = || {
        page.evaluate(
            "() => (window.__mockAccountCalls ?? []).filter((call) => call.name === 'remove').map((call) => call.args)",
        )
    };
    poll(removed).timeout(3_000).to_be(json!([["claude-own"]]));
    expect(&row(&page, "claude-own")).to_have_count(0);
    expect(&row(&page, "claude-two")).to_be_visible();

    // Without the last other account the own login is on the list again.
    ask_to_remove(&page, "claude-two");
    expect(&question).to_contain_text("two@example.com will be removed from the account list.");
    yes.click();
    expect(&row(&page, "claude-two")).to_have_count(0);
    expect(&row(&page, "claude-own")).to_be_visible();

    // As the only one it cannot go.
    let is_removed = page.evaluate("() => window.electronAPI.accounts.remove('claude-own')");
    assert_eq!(is_removed, false);
    expect(&row(&page, "claude-own")).to_be_visible();
}
