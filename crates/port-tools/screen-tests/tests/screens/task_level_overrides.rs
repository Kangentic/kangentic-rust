//! A task follows the settings of its columns, a profile of the board, or an agent, a model, an effort and a permission of its own.
//! Without these its agent starts with other settings than the form showed, or the choice is lost when somebody saves the task.
use serde_json::Value;

use crate::board::let_any_close_finish;
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::one_agent::OneAgent;
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

mod fields;
mod models;
mod new_task;
mod run_mode;
mod task_window;

pub const FILE: File = File::free(&[
    (
        "NewTaskDialog Advanced section > Agent Override is offered as the unselected half of the run-mode choice",
        new_task::override_is_not_selected,
    ),
    (
        "NewTaskDialog Advanced section > with no saved profiles the Profile picker shows Default, disabled, beside an edit button",
        new_task::no_saved_profiles,
    ),
    (
        "NewTaskDialog Advanced section > the profile edit button opens the Board Manager over the dialog, and Escape closes only that",
        new_task::board_manager_over_the_dialog,
    ),
    (
        "NewTaskDialog Advanced section > with one agent detected the Agent picker renders locked, beside an enabled edit button",
        new_task::one_agent_is_locked,
    ),
    (
        "NewTaskDialog Advanced section > the agent edit button opens Settings on the Agent tab over the dialog, and Escape closes only that",
        new_task::settings_over_the_dialog,
    ),
    (
        "NewTaskDialog Advanced section > the agent edit button opens Settings scoped to THIS project, so a picked default actually persists",
        new_task::settings_of_this_project,
    ),
    (
        "NewTaskDialog Advanced section > the panel.close hotkey (Control+Shift+W) is suppressed while Settings is open over the dialog, same as Escape",
        new_task::close_keys_with_settings_open,
    ),
    (
        "NewTaskDialog Advanced section > expanding Advanced reveals model combobox and effort select with a resolved-default placeholder",
        new_task::model_and_effort,
    ),
    (
        "NewTaskDialog Advanced section > Permission picker shows a bare, muted inherit placeholder with no clear button until a value is picked",
        new_task::permission,
    ),
    (
        "NewTaskDialog Advanced section > selected overrides persist on the created task row",
        new_task::picks_are_stored,
    ),
    (
        "NewTaskDialog Advanced section > leaving overrides on column default omits them from the row",
        new_task::no_picks_store_nothing,
    ),
    (
        "TaskDetailEditForm Advanced section (edit-mode overrides) > Advanced section is available in edit mode when the task has no live session",
        task_window::advanced_is_there,
    ),
    (
        "TaskDetailEditForm Advanced section (edit-mode overrides) > a To Do task opens with its run-mode controls reachable without scrolling",
        task_window::nothing_to_scroll,
    ),
    (
        "TaskDetailEditForm Advanced section (edit-mode overrides) > Advanced section pre-fills from the task and persists changes on save",
        task_window::changes_are_saved,
    ),
    (
        "TaskDetailEditForm Advanced section (edit-mode overrides) > the agent edit button opens Settings over the task window, and Escape closes only that",
        task_window::settings_over_the_window,
    ),
    (
        "TaskDetailEditForm Advanced section (edit-mode overrides) > the panel.close hotkey (Control+Shift+W) is suppressed while Settings is open over the task window, same as Escape",
        task_window::close_keys_with_settings_open,
    ),
    (
        "TaskDetailEditForm Advanced section (edit-mode overrides) > clearing an override in edit mode persists the cleared value",
        task_window::cleared_pick_is_saved,
    ),
    (
        "NewTaskDialog Advanced - Agent picker (multi-agent fixture) > Agent dropdown lists every found agent with a resolved-default option",
        new_task::found_agents_are_listed,
    ),
    (
        "NewTaskDialog Advanced - Agent picker (multi-agent fixture) > picking a different agent re-filters the model list and resets the model + effort state",
        new_task::another_agent_has_its_own_models,
    ),
    (
        "NewTaskDialog Advanced - Agent picker (multi-agent fixture) > selected agent persists on the created task row as agent_override",
        new_task::picked_agent_is_stored,
    ),
    (
        "NewTaskDialog Advanced - Agent picker (multi-agent fixture) > leaving agent on column default omits agent_override from the row",
        new_task::no_agent_picked_stores_none,
    ),
    (
        "NewTaskDialog Advanced - Agent picker (no agent detected fixture) > with no agent detected the Agent picker renders locked with \"none detected\" copy, distinct from the single-agent case",
        new_task::no_agent_is_locked,
    ),
    (
        "NewTaskDialog Advanced - grouped model dropdown (suffixed fixture) > collapses variants to one humanized row per current-generation model, demoting the superseded generation and the dated pin",
        models::one_row_per_model,
    ),
    (
        "NewTaskDialog Advanced - grouped model dropdown (suffixed fixture) > clicking the 1M chip persists the exact [1m] string",
        models::large_context_chip,
    ),
    (
        "NewTaskDialog Advanced - grouped model dropdown (suffixed fixture) > expanding Older versions and selecting the dated pin persists the exact dated string, humanized with its date",
        models::dated_version,
    ),
    (
        "NewTaskDialog Advanced - grouped model dropdown (suffixed fixture) > expanding Older versions and selecting the superseded generation persists its exact id",
        models::older_version,
    ),
    (
        "NewTaskDialog Advanced - grouped model dropdown (suffixed fixture) > a query that only matches a demoted row auto-expands the Older versions section",
        models::search_opens_older_versions,
    ),
    (
        "NewTaskDialog Advanced - grouped model dropdown (suffixed fixture) > a query matching a superseded generation's humanized label (not its raw id) filters to that row and auto-expands",
        models::search_by_the_shown_name,
    ),
    (
        "NewTaskDialog Advanced - grouped model dropdown (suffixed fixture) > opening the dropdown on a task already set to a superseded generation auto-expands Older versions",
        models::older_version_is_the_value,
    ),
    (
        "NewTaskDialog Advanced - grouped model dropdown (suffixed fixture) > reopening the dropdown on an already-selected model shows the friendly label immediately, with no raw-id flash",
        models::name_stays_as_the_list_opens,
    ),
    (
        "NewTaskDialog Advanced - Model dropdown open triggers a rescan > focusing the model input fires a forced rescan without blocking the dropdown, and a reopen within the cooldown does not fire a second one",
        models::rescan_once,
    ),
    (
        "NewTaskDialog Advanced - context-window badge (telemetry-learned) > badges rows with a learned context window and omits rows with none observed",
        models::learned_context_windows,
    ),
    (
        "NewTaskDialog Advanced - context-window badge suppressed by a 1M chip > omits the badge on a row with a selectable 1M chip, but shows it on a row without one",
        models::no_badge_beside_the_chip,
    ),
    (
        "NewTaskDialog Advanced - context-window badge on a demoted superseded row > badges a demoted superseded row from its own learned context window once expanded",
        models::badge_of_an_older_version,
    ),
    (
        "Combobox (Effort field) - typing filters, never auto-commits > typing filters the option list; clicking away without picking one leaves the value uncommitted",
        fields::typed_text_is_no_value,
    ),
    (
        "Combobox (Effort field) - typing filters, never auto-commits > pressing Enter while the input itself is focused reverts without committing the typed text",
        fields::enter_in_the_field,
    ),
    (
        "Combobox (Effort field) - typing filters, never auto-commits > pressing Enter on a keyboard-focused option commits it, same as a mouse click",
        fields::enter_on_an_option,
    ),
    (
        "placeholderVariant: muted vs resolved > with no project default set, Settings > Agent Default Model/Effort and New Task Advanced Model/Effort are all muted",
        fields::muted_without_defaults,
    ),
    (
        "placeholderVariant: muted vs resolved > setting a project default model/effort shows the bare resolved values as New Task Advanced placeholders, still muted",
        fields::muted_with_defaults,
    ),
    (
        "Advanced overrides placeholder resolves against the task's own column > shows the project default, not a different column's override, and saves no pin",
        fields::own_column,
    ),
    (
        "NewTaskDialog run-mode choice (profiles fixture) > the Profile branch is selected by default and lists Default plus every saved profile",
        run_mode::profiles_are_listed,
    ),
    (
        "NewTaskDialog run-mode choice (profiles fixture) > picking a profile stores profile_id and leaves every lifetime pin null",
        run_mode::profile_is_stored,
    ),
    (
        "NewTaskDialog run-mode choice (profiles fixture) > switching to Agent Override discards the chosen profile",
        run_mode::override_drops_the_profile,
    ),
    (
        "NewTaskDialog run-mode choice (profiles fixture) > switching back to Profile discards the lifetime pins",
        run_mode::profile_drops_the_picks,
    ),
    (
        "NewTaskDialog run-mode choice (profiles fixture) > switching an existing profile task to Agent Override saves the swap",
        run_mode::saved_task_to_override,
    ),
    (
        "NewTaskDialog run-mode choice (profiles fixture) > switching an existing pinned task to a profile saves the swap",
        run_mode::saved_task_to_profile,
    ),
    (
        "NewTaskDialog run-mode choice (profiles fixture) > creating in Agent Override with nothing picked persists the mode and no pins",
        run_mode::override_without_picks,
    ),
    (
        "NewTaskDialog run-mode choice (profiles fixture) > editing a bare task to Agent Override survives a reopen",
        run_mode::bare_task_to_override,
    ),
    (
        "NewTaskDialog run-mode choice (profiles fixture) > cancelling an edit reverts the branch to the persisted mode",
        run_mode::cancel_brings_the_mode_back,
    ),
    (
        "NewTaskDialog run-mode choice (profiles fixture) > cancelling an edit reverts a changed profile to the persisted value, not merely to null",
        run_mode::cancel_brings_the_profile_back,
    ),
    (
        "NewTaskDialog run-mode choice (profiles fixture) > selecting Agent Override alone makes a fresh dialog dirty",
        run_mode::override_alone_is_a_change,
    ),
    (
        "NewTaskDialog run-mode choice (profiles fixture) > picking a profile alone makes a fresh dialog dirty",
        run_mode::profile_alone_is_a_change,
    ),
    (
        "NewTaskDialog run-mode choice (profiles fixture) > switching only the run-mode branch makes the task-detail window dirty, so Escape prompts to discard",
        run_mode::mode_alone_is_a_change_of_the_window,
    ),
    (
        "NewTaskDialog run-mode choice (profiles fixture) > ProfilePicker pill reads Custom for an Agent-Override task with no pins, and Default for a Column-Settings task",
        run_mode::pill_of_the_mode,
    ),
    (
        "TaskDetailEditForm save gate: run_mode + pins omitted while a session is active > Save sends the title change but omits run_mode and every override pin from the update payload",
        task_window::picks_are_not_sent_while_an_agent_runs,
    ),
]);

const AGENT: &str = "task-agent-override";
const MODEL: &str = "task-model-override";
const EFFORT: &str = "task-effort-override";
const PERMISSION: &str = "task-permission-override";
/// A row of the lists for agents, efforts and permissions, and one of the list for models.
const OPTION: &str = "[data-combobox-option]";
const MODEL_OPTION: &str = "[data-model-option]";

/// The two halves of "How this task runs".
fn settings_card(page: &impl Find) -> Locator {
    page.get_by_test_id("task-run-mode-profile")
}

fn override_card(page: &impl Find) -> Locator {
    page.get_by_test_id("task-advanced-toggle")
}

/// What Agent Override opens.
fn override_fields(page: &Page) -> Locator {
    page.get_by_test_id("task-advanced-section")
}

fn profile_select(page: &impl Find) -> Locator {
    page.get_by_test_id("task-profile-select")
}

fn title(page: &Page) -> Locator {
    page.locator(r#"input[placeholder="Task title"]"#)
}

fn discard_button(page: &Page) -> Locator {
    page.locator(r#"button:has-text("Discard")"#)
}

/// The window of a task. The dialog for a new task is something else.
fn window(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

fn field(page: &impl Find, id: &str) -> Locator {
    page.locator(&format!(r#"input[data-testid="{id}"]"#))
}

/// The box with a field and its buttons, which have the same names in every field.
fn box_of(page: &Page, id: &str) -> Locator {
    page.locator(&format!(r#"div:has(> input[data-testid="{id}"])"#))
}

fn clear_button(page: &Page, id: &str) -> Locator {
    box_of(page, id).locator(r#"button[aria-label="Clear"]"#)
}

/// The time counts from here on, and the page opens in it.
#[track_caller]
fn launch(board: &OneAgent) -> Page {
    set_timeout(30_000);
    board.launch()
}

/// A board on which no agent runs. The settings are variables that the stand-in for the core reads.
#[track_caller]
fn open_with(settings: &[(&str, Value)]) -> Page {
    let lines: Vec<String> = settings
        .iter()
        .map(|(name, value)| format!("window.{name} = {value};"))
        .collect();
    launch(&OneAgent {
        without_session: true,
        before: lines.join("\n"),
        ..OneAgent::default()
    })
}

/// One installed agent and no profile.
#[track_caller]
fn open() -> Page {
    open_with(&[])
}

#[track_caller]
fn open_dialog(page: &Page) {
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .locator("text=Add task")
        .click();
    title(page).wait_visible(15_000);
}

/// The dialog for a new task with Agent Override chosen. That alone is a change, so the dialog asks before it closes.
#[track_caller]
fn open_override(page: &Page) {
    open_dialog(page);
    override_card(page).click();
}

/// Closes a dialog in which nothing was changed.
#[track_caller]
fn close_dialog(page: &Page) {
    page.press("Escape");
    title(page).wait_hidden(2_000);
}

/// Closes a changed dialog, which asks first.
#[track_caller]
fn confirm_discard(page: &Page) {
    page.press("Escape");
    discard_button(page).click();
    title(page).wait_hidden(2_000);
}

/// The same when a list may still be open, which takes the first Escape. The arrow says whether one is. The list itself still shows for a
/// moment after it was closed.
#[track_caller]
fn discard(page: &Page) {
    let arrow = page
        .locator(r#"button[aria-label="Close dropdown"]"#)
        .first();
    if arrow.is_visible() {
        page.press("Escape");
        expect(&arrow).timeout(2_000).to_be_hidden();
    }
    confirm_discard(page);
}

/// Waits until a field's list is shut. An Escape before that closes the list and nothing else.
#[track_caller]
fn wait_until_shut(page: &Page, id: &str) {
    box_of(page, id)
        .locator(r#"button[aria-label="Open dropdown"]"#)
        .wait_visible(5_000);
}

#[track_caller]
fn shut_list(page: &Page, id: &str) {
    box_of(page, id)
        .locator(r#"button[aria-label="Close dropdown"]"#)
        .click();
    wait_until_shut(page, id);
}

/// Picks from a list by the value, which is not always what the row says.
#[track_caller]
fn choose(page: &Page, id: &str, value: &str) {
    field(page, id).click();
    page.get_by_test_id(&format!("{id}-option-{value}")).click();
    wait_until_shut(page, id);
}

#[track_caller]
fn choose_model(page: &Page, id: &str, name: &str) {
    field(page, id).click();
    page.locator(&format!(r#"{MODEL_OPTION}:has-text("{name}")"#))
        .click();
    wait_until_shut(page, id);
}

/// What the rows of an open list say. They are drawn a moment after the click that opens it.
#[track_caller]
fn texts_of(rows: &Locator) -> Vec<String> {
    rows.first().wait_visible(5_000);
    rows.all_text_contents()
}

#[track_caller]
fn assert_offers(texts: &[String], wanted: &[&str]) {
    assert!(
        wanted
            .iter()
            .all(|wanted| texts.iter().any(|text| text == wanted)),
        "{wanted:?} should all be in {texts:?}"
    );
}

/// The task with this title as the core has it, or `null`.
#[track_caller]
fn stored(page: &Page, title: &str) -> Value {
    page.evaluate_with(
        "async (title) => (await window.electronAPI.tasks.list()).find((task) => task.title === title)",
        title,
    )
}

/// One claim for each field. A field that is missing is not the same as one that is `null`.
#[track_caller]
fn assert_has(task: &Value, wanted: &Value) {
    for (name, wanted) in wanted.as_object().expect("fields with their values") {
        assert_eq!(task.get(name), Some(wanted), "{name}");
    }
}

#[track_caller]
fn submit(page: &Page) {
    page.locator(r#"button[type="submit"]:has-text("Create")"#)
        .click();
    title(page).wait_hidden(3_000);
}

/// Creates what the dialog holds, and gives back the new task.
#[track_caller]
fn create(page: &Page, title: &str) -> Value {
    submit(page);
    let task = stored(page, title);
    assert!(task.is_object(), "there is no task {title}");
    task
}

/// Clicks a card. A task without an agent opens on its form.
#[track_caller]
fn open_card(page: &Page, title: &str) {
    page.locator(&format!("text={title}")).first().click();
    window(page).wait_visible(15_000);
}

/// Closes the window of a task that a click on its card opened.
#[track_caller]
fn cancel(page: &Page) {
    page.locator(r#"button:has-text("Cancel")"#).click();
    window(page).wait_hidden(15_000);
}

#[track_caller]
fn save(page: &Page) {
    page.locator(r#"button:has-text("Save")"#).click();
    window(page).wait_hidden(15_000);
}

/// Goes from what a task shows to its form. The menu lies outside of the window.
#[track_caller]
fn choose_edit(page: &Page) {
    window(page).locator(r#"[aria-label="Actions"]"#).click();
    let edit = page
        .locator(r#"button:has-text("Edit")"#)
        .having(&page.locator(".lucide-pencil"));
    expect(&edit).to_be_visible();
    edit.click();
}

/// Opens the settings with the pencil beside the agent.
#[track_caller]
fn open_agent_settings(page: &Page) -> Locator {
    page.get_by_test_id("task-agent-edit").click();
    let settings = page.get_by_test_id("settings-panel");
    expect(&settings).to_be_visible();
    settings
}

#[track_caller]
fn escape_closes(page: &Page, panel: &Locator) {
    page.press("Escape");
    expect(panel).to_be_hidden();
}

/// The key that closed what lay above did not reach the form: it still has its title, and nothing asks whether to discard it.
#[track_caller]
fn expect_untouched(page: &Page, text: &str) {
    let_any_close_finish(page);
    expect(&title(page)).to_have_value(text);
    expect(&discard_button(page)).to_have_count(0);
}
