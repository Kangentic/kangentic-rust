//! The dialog for a new task: which half of the choice is on, which agents it offers, and what lies above it while it is open.
use serde_json::{Value, json};

use super::{
    AGENT, EFFORT, MODEL, MODEL_OPTION, OPTION, PERMISSION, assert_has, assert_offers, choose,
    choose_model, clear_button, close_dialog, confirm_discard, create, escape_closes,
    expect_untouched, field, open, open_agent_settings, open_dialog, open_override, open_with,
    override_card, override_fields, profile_select, settings_card, shut_list, texts_of, title,
    wait_until_shut,
};
use crate::board::let_any_close_finish;
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::page::Page;

fn agent_pencil(page: &Page) -> Locator {
    page.get_by_test_id("task-agent-edit")
}

/// The hint of the agent's field says why nothing can be picked there.
#[track_caller]
fn expect_agent_hint(page: &Page, words: &str) {
    expect(&page.get_by_test_id("task-agent-field")).to_have_accessible_description(words);
}

pub fn override_is_not_selected() {
    let page = open();
    open_dialog(&page);
    expect(&override_card(&page)).to_be_visible();
    expect(&override_card(&page)).not().to_be_checked();
    expect(&settings_card(&page)).to_be_checked();
    expect(&override_fields(&page)).not().to_be_visible();
    close_dialog(&page);
}

pub fn no_saved_profiles() {
    let page = open();
    open_dialog(&page);
    expect(&settings_card(&page)).to_contain_text("Column Settings");
    // It stays there to show what this task will use. The button beside it is the only way to make a profile.
    let select = profile_select(&page);
    expect(&select).to_be_disabled();
    assert_eq!(select.locator("option").all_text_contents(), ["Default"]);
    expect(&page.get_by_test_id("task-profile-edit")).to_be_enabled();
    close_dialog(&page);
}

pub fn board_manager_over_the_dialog() {
    let page = open();
    open_dialog(&page);
    title(&page).fill("Draft Survives Task");
    page.get_by_test_id("task-profile-edit").click();
    let manager = page.get_by_test_id("board-manager-dialog");
    expect(&manager).to_be_visible();

    escape_closes(&page, &manager);
    expect_untouched(&page, "Draft Survives Task");
    // With nothing above it the dialog hears the key again.
    confirm_discard(&page);
}

pub fn one_agent_is_locked() {
    let page = open();
    open_override(&page);
    // The field still names the agent that this task will run on.
    let agent = field(&page, AGENT);
    expect(&agent).to_be_visible();
    expect(&agent).to_be_disabled();
    expect(&agent).to_have_attribute("placeholder", "Claude Code");
    expect_agent_hint(
        &page,
        "Only one agent CLI detected - install another to choose",
    );
    expect(&agent_pencil(&page)).to_be_enabled();
}

pub fn settings_over_the_dialog() {
    let page = open();
    open_dialog(&page);
    title(&page).fill("Draft Survives Settings");
    override_card(&page).click();
    let settings = open_agent_settings(&page);
    // Only the tab for agents has this heading.
    expect(&settings.locator("text=Project Defaults")).to_be_visible();

    escape_closes(&page, &settings);
    expect_untouched(&page, "Draft Survives Settings");
    confirm_discard(&page);
}

pub fn settings_of_this_project() {
    let page = open();
    open_override(&page);
    let settings = open_agent_settings(&page);
    // Opened without a project the tab looks the same, and drops each change without a word. So this asks the core what it has.
    let id = "agent-permission-mode";
    choose(&page, id, "plan");
    expect(&field(&page, id)).to_have_value("Plan (Read-Only)");
    let kept = page.evaluate(
        "async () => {
          const { path } = window.__zustandStores.project.getState().currentProject;
          const overrides = await window.electronAPI.config.getProjectOverridesByPath(path);
          return overrides?.agent?.permissionMode ?? null;
        }",
    );
    assert_eq!(kept, "plan");

    choose(&page, id, "acceptEdits");
    expect(&field(&page, id)).to_have_value("Accept Edits");
    escape_closes(&page, &settings);
}

pub fn close_keys_with_settings_open() {
    let page = open();
    open_dialog(&page);
    title(&page).fill("Draft Survives Panel Close Hotkey");
    override_card(&page).click();
    let settings = open_agent_settings(&page);

    // The dialog hears these keys in another place than Escape.
    page.press("Control+Shift+W");
    let_any_close_finish(&page);
    expect(&settings).to_be_visible();
    expect_untouched(&page, "Draft Survives Panel Close Hotkey");

    escape_closes(&page, &settings);
    let_any_close_finish(&page);
    confirm_discard(&page);
}

pub fn model_and_effort() {
    let page = open();
    open_override(&page);

    let effort = field(&page, EFFORT);
    expect(&effort).to_be_visible();
    expect(&effort).to_have_attribute("placeholder", "Agent default");
    effort.click();
    let efforts = page.locator(OPTION);
    expect(&efforts.first()).to_be_visible();
    assert_offers(
        &efforts.all_text_contents(),
        &["low", "medium", "high", "xhigh", "max"],
    );
    shut_list(&page, EFFORT);
    expect(&efforts.first()).not().to_be_visible();

    let model = field(&page, MODEL);
    expect(&model).to_be_visible();
    expect(&model).to_have_attribute("placeholder", "Agent default");
    model.click();
    let models = page.locator(MODEL_OPTION);
    expect(&models.first()).to_be_visible();
    assert_offers(&models.all_text_contents(), &["opus", "sonnet", "haiku"]);
    shut_list(&page, MODEL);
}

pub fn permission() {
    let page = open();
    open_override(&page);
    let permission = field(&page, PERMISSION);
    expect(&permission).to_be_visible();
    // The app's own default. Without a button to clear it nobody takes it for a pick.
    expect(&permission).to_have_attribute("placeholder", "Accept Edits");
    expect(&clear_button(&page, PERMISSION)).to_have_count(0);

    permission.click();
    expect(&page.locator(OPTION).first()).to_be_visible();
    page.get_by_test_id("task-permission-override-option-plan")
        .click();
    expect(&permission).to_have_value("Plan (Read-Only)");
    expect(&clear_button(&page, PERMISSION)).to_be_visible();
    // The list is shut, so one Escape reaches the dialog.
    wait_until_shut(&page, PERMISSION);
    confirm_discard(&page);
}

pub fn picks_are_stored() {
    let page = open();
    open_dialog(&page);
    title(&page).fill("Override Task");
    override_card(&page).click();
    choose_model(&page, MODEL, "opus");
    choose(&page, EFFORT, "high");
    choose(&page, PERMISSION, "plan");
    let task = create(&page, "Override Task");
    assert_has(
        &task,
        &json!({ "model_override": "opus", "effort_override": "high", "permission_mode": "plan" }),
    );
}

pub fn no_picks_store_nothing() {
    let page = open();
    open_dialog(&page);
    title(&page).fill("Default Override Task");
    override_card(&page).click();
    let task = create(&page, "Default Override Task");
    assert_has(
        &task,
        &json!({ "model_override": null, "effort_override": null, "permission_mode": null }),
    );
}

/// The dialog on a computer that has these agents, given as what differs from the usual ones.
#[track_caller]
fn open_with_agents(agents: Value) -> Page {
    let page = open_with(&[("__mockAgentListOverrides", agents)]);
    open_override(&page);
    page
}

#[track_caller]
fn open_with_codex() -> Page {
    open_with_agents(json!({
        "codex": {
            "found": true,
            "path": "/usr/bin/codex",
            "version": "1.0.0",
            "capabilities": { "supportsModelOverride": true, "models": ["gpt-5", "gpt-5-mini"] },
        },
    }))
}

pub fn found_agents_are_listed() {
    let page = open_with_codex();
    let agent = field(&page, AGENT);
    expect(&agent).to_be_visible();
    expect(&agent).to_be_enabled();
    expect_agent_hint(&page, "The agent CLI this task runs on");
    expect(&agent_pencil(&page)).to_be_enabled();
    expect(&agent).to_have_attribute("placeholder", "Claude Code");

    agent.click();
    assert_offers(
        &texts_of(&page.locator(OPTION)),
        &["Claude Code", "Codex CLI"],
    );
}

pub fn another_agent_has_its_own_models() {
    let page = open_with_codex();
    choose_model(&page, MODEL, "opus");
    choose(&page, AGENT, "codex");
    let model = field(&page, MODEL);
    expect(&model).to_have_value("");

    model.click();
    let offered = texts_of(&page.locator(MODEL_OPTION));
    assert_offers(&offered, &["gpt-5", "gpt-5-mini"]);
    assert!(!offered.iter().any(|name| name == "opus"), "{offered:?}");

    // The first Escape is for the list, the second for the dialog.
    escape_closes(&page, &page.get_by_test_id("task-model-override-menu"));
    let_any_close_finish(&page);
    expect(&page.get_by_test_id("new-task-dialog")).to_be_visible();
    confirm_discard(&page);
}

pub fn picked_agent_is_stored() {
    let page = open_with_codex();
    title(&page).fill("Agent Override Task");
    choose(&page, AGENT, "codex");
    choose_model(&page, MODEL, "gpt-5-mini");
    let task = create(&page, "Agent Override Task");
    assert_has(
        &task,
        &json!({ "agent_override": "codex", "model_override": "gpt-5-mini" }),
    );
}

pub fn no_agent_picked_stores_none() {
    let page = open_with_codex();
    title(&page).fill("No Agent Override Task");
    let task = create(&page, "No Agent Override Task");
    assert_has(&task, &json!({ "agent_override": null }));
}

pub fn no_agent_is_locked() {
    // Claude is the only one that the stand-in for the core finds by itself.
    let page = open_with_agents(json!({
        "claude": { "found": false, "path": null, "version": null },
    }));
    let agent = field(&page, AGENT);
    expect(&agent).to_be_visible();
    expect(&agent).to_be_disabled();
    expect_agent_hint(&page, "No agent CLI detected yet");
    expect(&agent_pencil(&page)).to_be_enabled();
}
