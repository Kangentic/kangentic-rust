//! Settings > Accounts: what each account's row says, how one takes over from another, and how one is added or removed.
//!
//! New sessions start on the first account with room. The stand-in for the core has the accounts, and no agent runs.
use serde_json::{Value, json};

use crate::app::{create_project, launch_seeded, open_settings, run_id};
use crate::expect::expect;
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;

mod rows;
mod sign_in;
mod switching;

pub const FILE: File = File::free(&[
    (
        "Settings > Accounts > three accounts: the first with room is Active, a full one is skipped, a signed-out one says so",
        rows::three_accounts_and_one_without_a_window,
    ),
    (
        "Settings > Accounts > a full account on a one-account agent shows Limit reached, with a tip only when its reset is known",
        rows::full_single_accounts,
    ),
    (
        "Settings > Accounts > loading: a skeleton card until the CLI check lands, a spinner while usage is read, a sign-in dialog at once",
        sign_in::loading,
    ),
    (
        "Settings > Accounts > saved cards before the CLI check: drawn at once with no skeleton or empty state, and kept when it lands",
        rows::saved_cards,
    ),
    (
        "Settings > Accounts > checked and no cards: the empty state shows and the skeleton does not",
        rows::no_cards,
    ),
    (
        "Settings > Accounts > a replaced account reads as signed out: its label, no usage, and Sign in on every row",
        rows::replaced_accounts,
    ),
    (
        "Settings > Accounts > an account whose plan ran out: No subscription with Claude's words, muted, no plan, and Try again",
        switching::plan_that_ran_out,
    ),
    (
        "Settings > Accounts > a check that cannot run says so, and a refused task session raises its own toasts",
        switching::check_that_cannot_run,
    ),
    (
        "Settings > Accounts > position is one signal: no numbers, a grip only once the order is Manual, and no outline on the active row",
        rows::position,
    ),
    (
        "Settings > Accounts > Switch to moves the account to the top",
        switching::switch_to,
    ),
    (
        "Settings > Accounts > the switch toast counts the running sessions that moved, and says when some could not",
        switching::sessions_that_moved,
    ),
    (
        "Settings > Accounts > with a session running on another account, Switch to switches at once with no menu",
        switching::with_a_running_session,
    ),
    (
        "Settings > Accounts > Remove asks first, names the account, and takes it out of the list",
        switching::remove,
    ),
    (
        "Settings > Accounts > Add account opens the sign-in terminal, and a finished sign-in adds the row and closes it",
        sign_in::add_account,
    ),
    (
        "Settings > Accounts > a CLI that signs in on its own screen says to exit it, where a browser sign-in says how to pick the account",
        sign_in::hint_for_each_way,
    ),
    (
        "Settings > Accounts > keys typed and text pasted into the sign-in terminal reach the sign-in",
        sign_in::keys_and_paste,
    ),
    (
        "Settings > Accounts > a sign-in that turns out to be an account already listed adds nothing and says which",
        sign_in::account_already_listed,
    ),
    (
        "Settings > Accounts > one account shows its login and usage with nothing to switch or remove, and closing the dialog mid sign-in cancels it",
        sign_in::single_account,
    ),
    (
        "Settings > Accounts > the switching card is absent when only a no-usage agent has two accounts",
        rows::no_switching_without_usage,
    ),
    (
        "Settings > Accounts > the add menu trigger on More agents is named by its visible text, with no aria-label and no tip",
        rows::add_menu,
    ),
    (
        "Settings > Accounts > a live usage track says how much of its window has passed",
        rows::passed_part_of_a_window,
    ),
    (
        "Settings > Accounts > an environment key that overrides the accounts gets one line on the card",
        rows::environment_key,
    ),
]);

const HOUR: u32 = 3_600;
const DAY: u32 = 86_400;

fn five_hour(used: u32, resets_in: u32) -> Value {
    json!({
        "id": "five-hour", "label": "5h session", "iconKind": "session",
        "usedPercentage": used, "resetsInSeconds": resets_in, "windowDurationSeconds": 5 * HOUR,
    })
}

fn seven_day(used: u32, resets_in: u32) -> Value {
    json!({
        "id": "seven-day", "label": "7d weekly", "iconKind": "period",
        "usedPercentage": used, "resetsInSeconds": resets_in, "windowDurationSeconds": 7 * DAY,
    })
}

/// A card with one account at its limit, one with room, and one that is signed out.
fn three_accounts() -> Value {
    let with_room = [five_hour(81, 2 * HOUR + 600), seven_day(64, 26 * HOUR)];
    json!({ "agent": "claude", "accounts": [
        { "id": "account-1", "email": "one@example.com", "plan": "Max", "lastUsage": [seven_day(100, 3 * DAY)] },
        { "id": "account-2", "email": "two@example.com", "plan": "Max", "lastUsage": with_room },
        { "id": "account-3", "email": "three@example.com", "plan": "Pro", "status": "signed-out" },
    ] })
}

fn seed_cards(cards: &Value) -> String {
    format!("window.__mockAccountCards = {cards};")
}

#[track_caller]
fn open_accounts_tab(page: &Page) {
    create_project(page, &format!("settings-accounts-{}", run_id()));
    open_settings(page);
    page.get_by_test_id("settings-tab-list")
        .get_by_role(&Role::exactly("button", "Accounts"))
        .click();
}

/// The app at Settings > Accounts with these cards, and Claude's is there.
#[track_caller]
fn launch_with_cards(cards: &Value) -> Page {
    let page = launch_seeded(&seed_cards(cards));
    open_accounts(&page);
    page
}

#[track_caller]
fn open_accounts(page: &Page) {
    open_accounts_tab(page);
    expect(&claude_card(page)).to_be_visible();
}

fn claude_card(page: &Page) -> Locator {
    page.get_by_test_id("settings-card-accounts-claude")
}

fn row(page: &Page, account: &str) -> Locator {
    page.get_by_test_id(&format!("account-row-{account}"))
}

fn menu_items(page: &Page) -> Locator {
    page.get_by_role(&Role::of("menu"))
        .get_by_role(&Role::of("button"))
}

/// What the page handed over in each call of this name, the oldest first.
#[track_caller]
fn calls(page: &Page, name: &str) -> Vec<Value> {
    page.read(
        "(name) => (window.__mockAccountCalls ?? []).filter((call) => call.name === name).map((call) => call.args)",
        name,
    )
}

#[track_caller]
fn number(target: &Locator, function: &str) -> f64 {
    target.evaluate(function).as_f64().expect("a number")
}

#[track_caller]
fn opacity(target: &Locator) -> f64 {
    number(
        target,
        "(element) => Number(getComputedStyle(element).opacity)",
    )
}

/// What holds the usage of a row.
fn usage_grid(row: &Locator) -> Locator {
    row.get_by_test_id("account-usage-line")
        .first()
        .locator("xpath=..")
}
