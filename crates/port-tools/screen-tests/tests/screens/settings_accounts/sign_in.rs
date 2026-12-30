//! The dialog with the terminal in which an agent signs in, and what stands in for a card while it loads.
//!
//! The text of the terminal is drawn on a canvas, so a page test cannot read it. The end to end tests do.
use serde_json::{Value, json};

use super::{
    calls, claude_card, launch_with_cards, number, open_accounts, open_accounts_tab, row,
    seed_cards, three_accounts,
};
use crate::app::{WINDOW, launch_page, launch_seeded, open_app};
use crate::board::let_any_close_finish;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::{Open, Page};

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("account-login-dialog")
}

fn terminal(page: &Page) -> Locator {
    page.get_by_test_id("account-login-terminal")
}

#[track_caller]
fn click_add_claude(page: &Page) {
    page.get_by_test_id("accounts-add-claude").click();
}

#[track_caller]
fn close(page: &Page) {
    page.get_by_test_id("account-login-close").click();
}

/// Ends the sign-in as the agent does, with the account it came to.
#[track_caller]
fn finish(page: &Page, account: Value) {
    page.evaluate_with(
        "(account) => { window.__mockFinishAccountLogin(account); }",
        account,
    );
}

/// The height in the layout. The dialog grows a little as it comes, which does not change this one.
#[track_caller]
fn layout_height(target: &Locator) -> f64 {
    number(target, "(element) => element.offsetHeight")
}

pub fn loading() {
    // Nothing is saved from an earlier time, and reading the usage takes until it is let go.
    let cards = seed_cards(&json!([
        three_accounts(),
        { "agent": "droid", "reportsUsage": false, "usageWindows": [], "accounts": [
            { "id": "droid-1" },
            { "id": "droid-2", "email": "droid@example.com" },
        ] },
    ]));
    let page = launch_seeded(&format!(
        "{cards} window.__mockAccountsUnchecked = true; window.__mockHoldAccountUsage = true;"
    ));
    open_accounts_tab(&page);

    let skeleton = page.get_by_test_id("settings-card-accounts-skeleton");
    let claude = claude_card(&page);
    expect(&skeleton).to_be_visible();
    expect(&skeleton).to_have_attribute("aria-busy", "true");
    expect(&page.get_by_test_id("settings-card-accounts-empty")).to_have_count(0);
    expect(&claude).to_have_count(0);
    // The title is only a bar, and a screen reader still hears it.
    let title = skeleton.get_by_role(&Role::named("heading", "Accounts"));
    expect(&title).to_have_count(1);
    let skeleton_row = page.get_by_test_id("account-row-skeleton").bounding_box();
    assert!(skeleton_row.height > 0.0);
    let skeleton_add = page.get_by_test_id("accounts-add-skeleton").bounding_box();
    assert!(skeleton_add.height > 0.0);

    // The real card takes its place, and nothing moves. This account has two lines of usage, as the skeleton has.
    page.evaluate("() => { window.__mockFinishAccountsCheck(); }");
    expect(&claude).to_be_visible();
    expect(&skeleton).to_have_count(0);
    let with_room = row(&page, "account-2");
    expect(&with_room.get_by_test_id("account-usage-line")).to_have_count(2);
    assert!((with_room.bounding_box().height - skeleton_row.height).abs() <= 1.0);
    let add = page.get_by_test_id("accounts-add-claude").bounding_box();
    assert!((add.height - skeleton_add.height).abs() <= 1.0);

    // Only a card with usage says that it reads. What was read the last time still shows.
    let reading = page.get_by_test_id("accounts-usage-reading");
    expect(&claude.get_by_test_id("accounts-usage-reading")).to_be_visible();
    expect(&page.get_by_test_id("settings-card-accounts-droid")).to_be_visible();
    expect(&reading).to_have_count(1);
    expect(&with_room).to_contain_text("81%");
    expect(&with_room).to_contain_text("64%");
    page.evaluate("() => { window.__mockReleaseAccountUsage(); }");
    expect(&reading).to_have_count(0);

    // The dialog is there before the sign-in has started, at the size it will keep.
    page.evaluate("() => { window.__mockHoldAccountLoginStart = true; }");
    click_add_claude(&page);
    let dialog = dialog(&page);
    let starting = page.get_by_test_id("account-login-terminal-starting");
    expect(&dialog).to_be_visible();
    expect(&starting).to_be_visible();
    let dialog_before = layout_height(&dialog);
    let terminal_before = layout_height(&starting);
    assert!(dialog_before > 0.0);
    page.evaluate("() => { window.__mockReleaseAccountLoginStart(); }");
    let terminal = terminal(&page);
    expect(&terminal).to_be_visible();
    expect(&starting).to_have_count(0);
    assert!((layout_height(&terminal) - terminal_before).abs() <= 1.0);
    assert!((layout_height(&dialog) - dialog_before).abs() <= 1.0);

    // A click beside it ends nothing.
    let_any_close_finish(&page);
    let area = dialog.bounding_box();
    page.mouse_click(area.x - 20.0, area.y + area.height / 2.0);
    let_any_close_finish(&page);
    expect(&dialog).to_be_visible();
    assert!(calls(&page, "cancelLogin").is_empty());
    close(&page);
    expect(&dialog).to_have_count(0);
    poll(|| calls(&page, "cancelLogin").len()).to_be(1);
}

/// The app with the account that the stand-in has by itself.
#[track_caller]
fn launch() -> Page {
    let page = launch_page();
    open_accounts(&page);
    page
}

/// It has the keyboard as soon as it takes keys, which is the last thing it does as it comes.
#[track_caller]
fn expect_terminal_with_keyboard(page: &Page) {
    expect(&terminal(page).locator(".xterm-helper-textarea")).to_be_focused();
}

pub fn add_account() {
    let page = launch();
    click_add_claude(&page);
    expect(&dialog(&page)).to_be_visible();
    expect_terminal_with_keyboard(&page);

    finish(
        &page,
        json!({ "email": "second@example.com", "plan": "Pro" }),
    );
    expect(&dialog(&page)).to_have_count(0);
    let names = claude_card(&page).get_by_test_id("account-name");
    expect(&names).to_have_texts(&["dev@example.com", "second@example.com"]);
    expect(&page.get_by_test_id("settings-card-accounts-switching")).to_be_visible();
}

pub fn hint_for_each_way() {
    let page = launch_with_cards(&json!([
        { "agent": "claude", "accounts": [{ "id": "account-1", "email": "one@example.com", "plan": "Max" }] },
        { "agent": "gemini", "signInIsInteractive": true, "reportsUsage": false, "accounts": [
            { "id": "account-g1", "email": "google@example.com" },
        ] },
    ]));
    // An agent with one login and no usage has no card. It is added from a menu.
    expect(&page.get_by_test_id("settings-card-accounts-gemini")).to_have_count(0);
    expect(&page.get_by_test_id("accounts-more-gemini")).to_be_visible();
    page.get_by_test_id("accounts-add-more").click();
    page.get_by_test_id("accounts-add-gemini").click();
    let hint = page.get_by_test_id("account-login-hint");
    expect(&hint).to_have_text(pattern(r"^Sign in here, then exit .+ to finish\.$", ""));
    close(&page);
    expect(&dialog(&page)).to_have_count(0);

    click_add_claude(&page);
    expect(&hint).to_contain_text("use its Switch account");
}

pub fn keys_and_paste() {
    let how = Open {
        size: Some(WINDOW),
        permissions: &["clipboard-read", "clipboard-write"],
        ..Open::default()
    };
    let page = open_app(&how, &[]);
    page.wait_for_selector("text=Kangentic", 15_000);
    open_accounts(&page);
    click_add_claude(&page);
    // Nobody clicks into it.
    expect_terminal_with_keyboard(&page);
    let typed = || -> String {
        calls(&page, "loginInput")
            .iter()
            .filter_map(|call| call[1].as_str())
            .collect()
    };
    page.type_text("abc");
    poll(typed)
        .timeout(3_000)
        .until(|typed| typed.contains("abc"));

    // A terminal by itself sends Ctrl+V as a control character, and pastes nothing.
    page.evaluate("() => navigator.clipboard.writeText('code-from-browser')");
    page.press("Control+v");
    poll(typed)
        .timeout(3_000)
        .until(|typed| typed.contains("code-from-browser"));
    assert!(!typed().contains('\u{16}'));
}

pub fn account_already_listed() {
    let page = launch();
    click_add_claude(&page);
    expect(&dialog(&page)).to_be_visible();
    finish(&page, json!({ "email": "dev@example.com" }));
    expect(&page.get_by_test_id("account-login-result"))
        .to_have_text("dev@example.com is already in the list.");
    close(&page);
    expect(&claude_card(&page).get_by_test_id("account-name")).to_have_count(1);
}

pub fn single_account() {
    let page = launch();
    let account = row(&page, "account-claude-1");
    expect(&account.get_by_test_id("account-name")).to_have_text("dev@example.com");
    expect(&account.get_by_test_id("account-usage-line")).to_have_count(2);
    expect(&page.get_by_test_id("settings-card-accounts-switching")).to_have_count(0);
    expect(&account.get_by_test_id("account-switch-to")).to_have_count(0);
    expect(&account.get_by_test_id("account-menu")).to_have_count(0);
    expect(&page.get_by_test_id("accounts-add-claude")).to_be_visible();

    click_add_claude(&page);
    expect(&dialog(&page)).to_be_visible();
    close(&page);
    expect(&dialog(&page)).to_have_count(0);
    poll(|| calls(&page, "cancelLogin").len())
        .timeout(3_000)
        .to_be(1);
}
