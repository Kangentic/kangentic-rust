//! What a card and its rows show.
use serde_json::json;

use super::{
    DAY, HOUR, claude_card, five_hour, launch_with_cards, menu_items, opacity, open_accounts_tab,
    row, seed_cards, seven_day, three_accounts, usage_grid,
};
use crate::app::launch_seeded;
use crate::board::let_any_close_finish;
use crate::expect::expect;
use crate::locator::{Find, Role, pattern};

pub fn three_accounts_and_one_without_a_window() {
    // The plan of the fourth has no limit for five hours at all.
    let mut card = three_accounts();
    let accounts = card["accounts"].as_array_mut().expect("the accounts");
    accounts.push(json!({
        "id": "account-4", "email": "four@example.com", "plan": "Max",
        "lastUsage": [seven_day(20, 5 * DAY)], "absentWindowIds": ["five-hour"],
    }));
    let page = launch_with_cards(&json!([card]));
    expect(&page.get_by_test_id("settings-card-accounts-switching")).to_be_visible();

    let full = row(&page, "account-1");
    let with_room = row(&page, "account-2");
    let signed_out = row(&page, "account-3");
    expect(&full.locator("[data-skipped]")).to_have_count(1);
    expect(&full).not().to_contain_text("Active");
    expect(&with_room).to_contain_text("Active");
    expect(&with_room.locator("[data-skipped]")).to_have_count(0);
    expect(&with_room.get_by_test_id("account-usage-line")).to_have_count(2);
    // It told of its week alone. The other line is drawn too, so all rows of an agent have one height.
    expect(&full.get_by_test_id("account-usage-line")).to_have_count(2);
    expect(&full.get_by_test_id("account-usage-not-started")).to_have_text("Not started");
    expect(&signed_out).to_contain_text("Not signed in");
    expect(&signed_out.get_by_test_id("account-usage-line")).to_have_count(0);
    expect(&signed_out.get_by_test_id("account-switch-to")).to_have_count(0);
    expect(&signed_out.get_by_test_id("account-limit-reached")).to_have_count(0);

    // Nobody can switch to an account with nothing left. The label stays strong while the name and the usage step back.
    expect(&full.locator("[data-full]")).to_have_count(1);
    expect(&full.get_by_test_id("account-switch-to")).to_have_count(0);
    let label = full.get_by_test_id("account-limit-reached");
    expect(&label).to_have_text("Limit reached");
    expect(&label).to_have_accessible_description(pattern("^No usage left until ", ""));
    assert_eq!(opacity(&label), 1.0);
    assert!(opacity(&full.get_by_test_id("account-name")) < 1.0);
    expect(&with_room.locator("[data-full]")).to_have_count(0);
    assert_eq!(opacity(&with_room.get_by_test_id("account-name")), 1.0);
    assert!(opacity(&usage_grid(&full)) < 1.0);
    assert_eq!(opacity(&usage_grid(&with_room)), 1.0);

    let week_only = row(&page, "account-4");
    expect(&week_only.get_by_test_id("account-usage-line")).to_have_count(1);
    expect(&week_only.get_by_test_id("account-usage-not-started")).to_have_count(0);

    // The first one is the agent's own login. It can go while there are others.
    full.get_by_test_id("account-menu").click();
    expect(&menu_items(&page)).to_have_texts(&["Remove"]);
    page.press("Escape");
    expect(&menu_items(&page)).to_have_count(0);
    // Escape closes the menu and never the settings.
    let_any_close_finish(&page);

    let order = page.get_by_test_id("setting-row-accounts.orderMode");
    expect(&order).to_contain_text("Soonest reset first, full accounts last.");
    let about = order.get_by_role(&Role::named("button", pattern("^About ", "")));
    expect(&about).to_have_count(0);
}

pub fn full_single_accounts() {
    let mut without_a_reset = seven_day(100, 0);
    without_a_reset["resetsAt"] = json!(0);
    let page = launch_with_cards(&json!([
        { "agent": "claude", "accounts": [
            { "id": "account-1", "email": "one@example.com", "plan": "Max", "lastUsage": [seven_day(100, 3 * DAY)] },
        ] },
        { "agent": "codex", "accounts": [
            { "id": "account-c1", "email": "codex@example.com", "plan": "Pro", "lastUsage": [without_a_reset] },
        ] },
    ]));
    let known = row(&page, "account-1");
    let label = known.get_by_test_id("account-limit-reached");
    expect(&known.locator("[data-full]")).to_have_count(1);
    expect(&label).to_have_text("Limit reached");
    expect(&known.get_by_test_id("account-switch-to")).to_have_count(0);
    expect(&known.get_by_test_id("account-active")).to_have_count(0);
    expect(&label).to_have_accessible_description(pattern("^No usage left until ", ""));

    let unknown = row(&page, "account-c1");
    let label = unknown.get_by_test_id("account-limit-reached");
    expect(&unknown.locator("[data-full]")).to_have_count(1);
    expect(&label).to_have_text("Limit reached");
    expect(&unknown.get_by_test_id("account-switch-to")).to_have_count(0);
    label.hover();
    expect(&label).to_have_accessible_description("");
    expect(&page.get_by_role(&Role::of("tooltip"))).to_have_count(0);
}

pub fn saved_cards() {
    // As after a restart: the cards of the last time are there before the check of the agents ends.
    let cards = seed_cards(&json!([
        three_accounts(),
        { "agent": "droid", "reportsUsage": false, "usageWindows": [], "unsupportedTarget": true, "accounts": [
            { "id": "droid-1" },
            { "id": "droid-2", "email": "droid@example.com" },
        ] },
    ]));
    let page = launch_seeded(&format!(
        "{cards} window.__mockAccountsUnchecked = true; window.__mockAccountsUncheckedCards = true;"
    ));
    open_accounts_tab(&page);
    let droid = page.get_by_test_id("settings-card-accounts-droid");
    let skeleton = page.get_by_test_id("settings-card-accounts-skeleton");
    let empty = page.get_by_test_id("settings-card-accounts-empty");
    let add_droid = page.get_by_test_id("accounts-add-droid");
    expect(&claude_card(&page)).to_be_visible();
    expect(&droid).to_be_visible();
    expect(&skeleton).to_have_count(0);
    expect(&empty).to_have_count(0);

    expect(&page.get_by_test_id("accounts-remote-note")).to_be_visible();
    expect(&add_droid).to_have_count(0);
    expect(&page.get_by_test_id("accounts-add-claude")).to_be_visible();

    page.evaluate("() => { window.__mockFinishAccountsCheck(); }");
    expect(&claude_card(&page)).to_be_visible();
    expect(&droid).to_be_visible();
    expect(&skeleton).to_have_count(0);
    expect(&empty).to_have_count(0);
    expect(&add_droid).to_have_count(0);
}

pub fn no_cards() {
    let page = launch_seeded(&seed_cards(&json!([])));
    open_accounts_tab(&page);
    expect(&page.get_by_test_id("settings-card-accounts-empty")).to_be_visible();
    expect(&page.get_by_test_id("settings-card-accounts-skeleton")).to_have_count(0);
}

pub fn replaced_accounts() {
    let accounts = [
        ("account-1", "own@example.com"),
        ("account-2", "folder@example.com"),
    ];
    let usage = [five_hour(30, 2 * HOUR), seven_day(40, 2 * DAY)];
    let listed = accounts.map(|(id, email)| {
        json!({ "id": id, "email": email, "plan": "Max", "status": "replaced", "lastUsage": usage })
    });
    let page = launch_with_cards(&json!([{ "agent": "claude", "accounts": listed }]));
    for (id, email) in accounts {
        let account = row(&page, id);
        expect(&account).to_contain_text("Not signed in");
        expect(&account.get_by_test_id("account-name")).to_have_text(email);
        expect(&account.get_by_test_id("account-usage-line")).to_have_count(0);
    }
    for (id, _) in accounts {
        row(&page, id).get_by_test_id("account-menu").click();
        expect(&menu_items(&page)).to_have_texts(&["Sign in", "Remove"]);
        page.press("Escape");
        expect(&menu_items(&page)).to_have_count(0);
    }
}

pub fn position() {
    let page = launch_with_cards(&json!([three_accounts()]));
    let card = claude_card(&page);
    let grips = card.get_by_test_id("account-grip");
    expect(&card.get_by_test_id("account-place")).to_have_count(0);
    // The list is sorted by itself, so nothing can be dragged.
    expect(&grips).to_have_count(0);
    let shadow =
        row(&page, "account-2").evaluate("(element) => getComputedStyle(element).boxShadow");
    assert_eq!(shadow, "none");

    page.get_by_test_id("accounts-order-mode")
        .get_by_role(&Role::named("radio", "Manual"))
        .click();
    expect(&grips).to_have_count(3);
}

pub fn no_switching_without_usage() {
    let page = launch_with_cards(&json!([
        { "agent": "claude", "accounts": [{ "id": "account-1", "email": "one@example.com", "plan": "Max" }] },
        { "agent": "droid", "kind": "key-file", "reportsUsage": false, "accounts": [
            { "id": "account-d1", "kind": "default" },
            { "id": "account-d2", "kind": "key-file", "keyFilePath": "/mock/work.env", "keyNames": ["FACTORY_API_KEY"] },
        ] },
    ]));
    expect(&row(&page, "account-d2")).to_be_visible();
    expect(&page.get_by_test_id("settings-card-accounts-switching")).to_have_count(0);
}

pub fn add_menu() {
    let page = launch_with_cards(&json!([
        { "agent": "claude", "accounts": [{ "id": "account-1", "email": "one@example.com", "plan": "Max" }] },
        { "agent": "gemini", "reportsUsage": false, "accounts": [{ "id": "account-gemini-1" }] },
    ]));
    let add = page.get_by_test_id("accounts-add-more");
    expect(&add).to_be_visible();
    expect(&add).not().to_have_some_attribute("aria-label");
    expect(&add).to_have_accessible_name("Add account");
    // A tip would only say the same again.
    add.hover();
    expect(&add).to_have_accessible_description("");
}

pub fn passed_part_of_a_window() {
    let page = launch_with_cards(&json!([{ "agent": "claude", "accounts": [
        { "id": "account-1", "email": "one@example.com", "plan": "Max", "lastUsage": [seven_day(20, 3 * DAY)] },
    ] }]));
    // Four of seven days are 57.1 percent, and a little more by the time it is read.
    let track = row(&page, "account-1")
        .locator(r#"[data-testid="account-usage-line"] span[aria-description]"#)
        .first();
    track.hover();
    let passed = pattern(r"^5[78]% of the window has passed\.$", "");
    expect(&track).to_have_accessible_description(passed);
}

pub fn environment_key() {
    let key = json!({ "variable": "ANTHROPIC_API_KEY", "source": "environment" });
    let page = launch_with_cards(
        &json!([{ "agent": "claude", "overrides": [key], "accounts": [
        { "id": "account-1", "email": "one@example.com", "plan": "Max", "lastUsage": [seven_day(20, 3 * DAY)] },
    ] }]),
    );
    expect(&page.get_by_test_id("accounts-override-line"))
        .to_have_text("ANTHROPIC_API_KEY overrides these accounts.");
}
