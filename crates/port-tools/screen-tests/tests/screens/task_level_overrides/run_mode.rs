//! "How this task runs" is one choice of two: a profile of the board, or an agent for the whole life of the task. The one that is not
//! chosen leaves nothing behind.
use serde_json::{Value, json};

use super::{
    EFFORT, PERMISSION, assert_has, cancel, choose, choose_edit, close_dialog, confirm_discard,
    create, discard_button, field, open_card, open_dialog, open_with, override_card,
    override_fields, profile_select, save, settings_card, stored, title, window,
};
use crate::board::{let_any_close_finish, move_to_planning_and_open};
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::page::Page;

const LIGHT: &str = "profile-light";
const HEAVY: &str = "profile-heavy";

/// A board with two profiles.
#[track_caller]
fn open() -> Page {
    let profiles = json!([
        { "id": LIGHT, "name": "Light", "columns": {} },
        { "id": HEAVY, "name": "Heavy", "columns": {} },
    ]);
    open_with(&[("__mockBoardProfiles", profiles)])
}

#[track_caller]
fn open_titled(page: &Page, task: &str) {
    open_dialog(page);
    title(page).fill(task);
}

#[track_caller]
fn save_and_read(page: &Page, task: &str) -> Value {
    save(page);
    let saved = stored(page, task);
    assert!(saved.is_object(), "there is no task {task}");
    saved
}

/// Opens a task on what it shows. After a click on its card Cancel would close the window, and not bring the old values back.
#[track_caller]
fn open_on_its_view(page: &Page, task: &Value) -> Locator {
    let id = task["id"].as_str().expect("a task has an id");
    move_to_planning_and_open(page, id);
    let dialog = window(page);
    dialog.wait_visible(5_000);
    dialog
}

#[track_caller]
fn open_form(page: &Page, dialog: &Locator) {
    choose_edit(page);
    expect(&dialog.get_by_test_id("task-run-mode")).to_be_visible();
}

#[track_caller]
fn close(dialog: &Locator) {
    dialog.get_by_test_id("task-detail-close").click();
    dialog.wait_hidden(5_000);
}

pub fn profiles_are_listed() {
    let page = open();
    open_dialog(&page);
    expect(&settings_card(&page)).to_be_checked();
    let select = profile_select(&page);
    expect(&select).to_be_enabled();
    let options = select.locator("option").all_text_contents();
    assert_eq!(options, ["Default", "Light", "Heavy"]);
    close_dialog(&page);
}

pub fn profile_is_stored() {
    let page = open();
    open_titled(&page, "Profile Ride Task");
    profile_select(&page).select_option(HEAVY);
    let task = create(&page, "Profile Ride Task");
    assert_has(
        &task,
        &json!({
            "profile_id": HEAVY,
            "model_override": null,
            "effort_override": null,
            "permission_mode": null,
        }),
    );
}

pub fn override_drops_the_profile() {
    let page = open();
    open_titled(&page, "Override Wins Task");
    profile_select(&page).select_option(LIGHT);
    override_card(&page).click();
    expect(&profile_select(&page)).to_have_count(0);
    choose(&page, EFFORT, "high");
    let task = create(&page, "Override Wins Task");
    assert_has(
        &task,
        &json!({ "profile_id": null, "effort_override": "high" }),
    );
}

pub fn profile_drops_the_picks() {
    let page = open();
    open_titled(&page, "Profile Wins Task");
    override_card(&page).click();
    choose(&page, EFFORT, "high");
    choose(&page, PERMISSION, "plan");
    settings_card(&page).click();
    expect(&override_fields(&page)).to_have_count(0);
    profile_select(&page).select_option(LIGHT);
    let task = create(&page, "Profile Wins Task");
    assert_has(
        &task,
        &json!({ "profile_id": LIGHT, "effort_override": null, "permission_mode": null }),
    );
}

pub fn saved_task_to_override() {
    let page = open();
    let name = "Edit To Override Task";
    open_titled(&page, name);
    profile_select(&page).select_option(HEAVY);
    create(&page, name);

    open_card(&page, name);
    expect(&settings_card(&page)).to_be_checked();
    expect(&profile_select(&page)).to_have_value(HEAVY);
    override_card(&page).click();
    choose(&page, EFFORT, "high");
    assert_has(
        &save_and_read(&page, name),
        &json!({ "profile_id": null, "effort_override": "high" }),
    );
}

pub fn saved_task_to_profile() {
    let page = open();
    let name = "Edit To Profile Task";
    open_titled(&page, name);
    override_card(&page).click();
    choose(&page, EFFORT, "high");
    create(&page, name);

    open_card(&page, name);
    expect(&override_card(&page)).to_be_checked();
    expect(&field(&page, EFFORT)).to_have_value("high");
    settings_card(&page).click();
    profile_select(&page).select_option(HEAVY);
    assert_has(
        &save_and_read(&page, name),
        &json!({ "profile_id": HEAVY, "effort_override": null }),
    );
}

// With no pick a task looks like one that follows its columns, so only the stored mode tells the two apart.

pub fn override_without_picks() {
    let page = open();
    let name = "Override No Picks Task";
    open_titled(&page, name);
    override_card(&page).click();
    assert_has(
        &create(&page, name),
        &json!({
            "run_mode": "agent_override",
            "agent_override": null,
            "model_override": null,
            "effort_override": null,
            "permission_mode": null,
            "profile_id": null,
        }),
    );

    open_card(&page, name);
    expect(&override_card(&page)).to_be_checked();
    expect(&settings_card(&page)).not().to_be_checked();
    cancel(&page);
}

pub fn bare_task_to_override() {
    let page = open();
    let name = "Edit Bare To Override Task";
    open_titled(&page, name);
    create(&page, name);

    open_card(&page, name);
    expect(&settings_card(&page)).to_be_checked();
    override_card(&page).click();
    assert_has(
        &save_and_read(&page, name),
        &json!({ "run_mode": "agent_override", "effort_override": null }),
    );

    open_card(&page, name);
    expect(&override_card(&page)).to_be_checked();
    cancel(&page);
}

pub fn cancel_brings_the_mode_back() {
    let page = open();
    open_titled(&page, "Cancel Reverts Mode Task");
    let task = create(&page, "Cancel Reverts Mode Task");
    let dialog = open_on_its_view(&page, &task);

    open_form(&page, &dialog);
    expect(&settings_card(&dialog)).to_be_checked();
    override_card(&dialog).click();
    expect(&override_card(&dialog)).to_be_checked();
    dialog.locator(r#"button:has-text("Cancel")"#).click();
    // The form is gone and the window is not.
    let_any_close_finish(&page);
    expect(&dialog).to_be_visible();
    expect(&override_card(&dialog))
        .timeout(3_000)
        .to_be_hidden();

    // The window keeps the choice for longer than the form is there.
    open_form(&page, &dialog);
    expect(&settings_card(&dialog)).to_be_checked();
    expect(&override_card(&dialog)).not().to_be_checked();
    close(&dialog);
}

pub fn cancel_brings_the_profile_back() {
    let page = open();
    // A task without a profile could not tell its old value from an empty one.
    let name = "Cancel Reverts Profile Task";
    open_titled(&page, name);
    profile_select(&page).select_option(HEAVY);
    let task = create(&page, name);
    let dialog = open_on_its_view(&page, &task);

    open_form(&page, &dialog);
    let select = profile_select(&dialog);
    expect(&select).to_have_value(HEAVY);
    select.select_option(LIGHT);
    let cancel = dialog.locator(r#"button:has-text("Cancel")"#);
    expect(&cancel).to_be_visible();
    cancel.click();
    let_any_close_finish(&page);
    expect(&dialog).to_be_visible();
    expect(&select).timeout(3_000).to_be_hidden();

    open_form(&page, &dialog);
    expect(&select).to_have_value(HEAVY);
    assert_has(&stored(&page, name), &json!({ "profile_id": HEAVY }));
    close(&dialog);
}

pub fn override_alone_is_a_change() {
    let page = open();
    open_dialog(&page);
    override_card(&page).click();
    confirm_discard(&page);
}

pub fn profile_alone_is_a_change() {
    let page = open();
    open_dialog(&page);
    profile_select(&page).select_option(LIGHT);
    confirm_discard(&page);
}

pub fn mode_alone_is_a_change_of_the_window() {
    let page = open();
    let name = "Escape Guards RunMode Task";
    open_titled(&page, name);
    create(&page, name);

    open_card(&page, name);
    override_card(&page).click();
    page.press("Escape");
    expect(&page.get_by_test_id("task-detail-unsaved-confirm"))
        .timeout(3_000)
        .to_be_visible();
    let_any_close_finish(&page);
    expect(&window(&page)).to_be_visible();
    discard_button(&page).click();
    window(&page).wait_hidden(3_000);
}

pub fn pill_of_the_mode() {
    let page = open();
    open_titled(&page, "Pill Override Task");
    override_card(&page).click();
    let with_override = create(&page, "Pill Override Task");
    open_titled(&page, "Pill Default Task");
    let with_default = create(&page, "Pill Default Task");

    let dialog = open_on_its_view(&page, &with_override);
    let pill = dialog.get_by_test_id("context-bar-profile-trigger");
    expect(&pill).to_be_visible();
    expect(&pill).to_contain_text("Custom");
    close(&dialog);

    let dialog = open_on_its_view(&page, &with_default);
    let pill = dialog.get_by_test_id("context-bar-profile-trigger");
    expect(&pill).to_contain_text("Default");
    expect(&pill).not().to_contain_text("Custom");
    close(&dialog);
}
