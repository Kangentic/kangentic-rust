//! The dialog that changes the columns of the board. Without these a user can lose what was typed into one tab by a look at another,
//! save something that was cancelled, or lose a column that has tasks in it or that was only marked for removal.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{WINDOW, create_project, launch_page, run_id};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::{File, shared};

pub const FILE: File = File::sharing(&[
    (
        "BoardManagerDialog > opens with the clicked column preselected as active tab",
        opens_on_clicked,
    ),
    (
        "BoardManagerDialog > tab switch preserves drafts; dirty dot survives swap",
        drafts_survive,
    ),
    (
        "BoardManagerDialog > Save fires updateSwimlane IPC once per dirty column",
        saves_once_each,
    ),
    (
        "BoardManagerDialog > Description is one row for a short line, two rows once the text fills two, and never taller",
        description_height,
    ),
    (
        "BoardManagerDialog > Description edits persist and round-trip back into the dialog",
        description_is_kept,
    ),
    (
        "BoardManagerDialog > Cancel with dirty drafts opens the discard confirm modal",
        cancel_asks,
    ),
    (
        "BoardManagerDialog > a plan column shows Plan approval then After Plan Mode, starting on Manual, and saves Automatic",
        plan_approval,
    ),
    (
        "BoardManagerDialog > Automatic is disabled, with the reason, for an agent that cannot approve plans",
        no_automatic,
    ),
    (
        "BoardManagerDialog > After Plan Mode lists the column itself to stay, each column with its glyph, and saves the pick",
        after_plan_mode,
    ),
    (
        "BoardManagerDialog > Delete column is hidden for To Do and Done",
        no_delete_for_roles,
    ),
    (
        "BoardManagerDialog > Remove column on a column with tasks refuses on the click, without a confirm",
        refused_on_click,
    ),
    (
        "BoardManagerDialog > Remove column on a column with tasks refuses on confirm too, when the task arrives after the confirm opens",
        refused_on_confirm,
    ),
    (
        "BoardManagerDialog > the settings column does not scroll at the default size on a tall display, and does on a short one",
        scrolls_when_short,
    ),
    (
        "BoardManagerDialog > Cancel and dirty-enabled Save render pointer cursor; disabled Save does not",
        cursors,
    ),
    (
        "BoardManagerDialog > Add column inserts a new draft tab inline; empty name blocks save",
        add_column,
    ),
    (
        "BoardManagerDialog > removing a column enables Save and persists only once saved",
        remove_is_staged,
    ),
    (
        "BoardManagerDialog > removing the last sortable column selects the new last column, not the first",
        remove_the_last,
    ),
    (
        "BoardManagerDialog > discarding after removing a column keeps the column",
        discard_keeps_column,
    ),
    (
        "BoardManagerDialog > saving a staged delete alongside a profile edit does not restore the profile entry",
        delete_with_profile_edit,
    ),
]);

/// Runs a case on the page they share. Then it closes the dialog, takes away what the case added, and reads the board again, so
/// that the next case begins with the columns of a new project. A case that fails takes the page along.
#[track_caller]
fn on_shared_page(case: impl FnOnce(&Page)) {
    let page = shared(|| {
        let page = launch_page();
        create_project(&page, &format!("BoardMgr Test {}", run_id()));
        page
    });
    case(&page);
    if manager(&page).is_visible() {
        close_manager(&page);
    }
    page.evaluate(
        "async () => {
          const { swimlanes, boardConfig } = window.electronAPI;
          const added = ['Triage', 'Retire Me', 'Keep Me', 'Profiled Column', 'Last Sortable'];
          for (const lane of await swimlanes.list()) {
            if (added.includes(lane.name)) await swimlanes.delete(lane.id).catch(() => {});
          }
          const profiles = await boardConfig.getBoardProfiles();
          const kept = profiles.filter((profile) => !['Heavy', 'Extra'].includes(profile.name));
          if (kept.length !== profiles.length) await boardConfig.setBoardProfiles(kept);
        }",
    );
    reload_board(&page);
}

/// Reads the board again after a change that went past the page, so that the next dialog starts from it.
#[track_caller]
fn reload_board(page: &Page) {
    page.evaluate("() => window.__zustandStores.board.getState().loadBoard()");
}

fn manager(page: &Page) -> Locator {
    page.get_by_test_id("board-manager-dialog")
}

fn save_button(page: &Page) -> Locator {
    page.get_by_test_id("board-manager-save")
}

fn delete_button(page: &Page) -> Locator {
    page.get_by_test_id("board-manager-delete")
}

fn name_input(page: &Page) -> Locator {
    page.get_by_test_id("board-manager-name")
}

fn description_input(page: &Page) -> Locator {
    page.get_by_test_id("board-manager-description")
}

fn cancel_button(page: &Page) -> Locator {
    manager(page).get_by_role(&Role::named("button", "Cancel"))
}

/// The tab of a column in the list at the side.
fn tab(page: &Page, name: &str) -> Locator {
    page.locator(&format!(
        "[data-testid=\"board-manager-tab\"][data-tab-name=\"{name}\"]"
    ))
}

fn selected_tab(page: &Page) -> Locator {
    page.locator(r#"[data-testid="board-manager-tab"][aria-selected="true"]"#)
}

/// The title of a dialog.
fn title(page: &Page, words: &str) -> Locator {
    page.locator("h3").having_text(words)
}

#[track_caller]
fn click_header(page: &Page, name: &str) {
    page.locator(&format!("[data-swimlane-name=\"{name}\"]"))
        .locator(&format!("text={name}"))
        .click();
}

#[track_caller]
fn open_manager(page: &Page, name: &str) {
    click_header(page, name);
    expect(&manager(page)).timeout(3_000).to_be_visible();
    expect(&title(page, "Column Manager")).to_be_visible();
}

/// Cancels, and throws away what was changed.
#[track_caller]
fn close_manager(page: &Page) {
    cancel_button(page).click();
    // Without a change the dialog goes. With one it asks first.
    page.wait_for_function(
        r#"() => !document.querySelector('[data-testid="board-manager-dialog"]')
          || [...document.querySelectorAll('button')].some((button) => button.textContent.includes('Discard'))"#,
        (),
        2_000,
    );
    let discard = page.locator("button").having_text("Discard");
    if discard.is_visible() {
        discard.click();
    }
    manager(page).wait_detached(2_000);
}

#[track_caller]
fn save(page: &Page) {
    save_button(page).click();
    manager(page).wait_detached(3_000);
}

/// One value of a column as the core has it. A column that is not there has none.
#[track_caller]
fn stored(page: &Page, column: &str, field: &str) -> Value {
    page.evaluate_with(
        "async ([name, field]) => {
          const lanes = await window.electronAPI.swimlanes.list();
          return lanes.find((lane) => lane.name === name)?.[field] ?? null;
        }",
        [column, field],
    )
}

#[track_caller]
fn is_stored(page: &Page, column: &str) -> bool {
    page.read(
        "async (name) => (await window.electronAPI.swimlanes.list()).some((lane) => lane.name === name)",
        column,
    )
}

/// Changes Planning past the page.
#[track_caller]
fn change_planning(page: &Page, fields: &Value) {
    page.evaluate_with(
        "async (fields) => {
          const lanes = await window.electronAPI.swimlanes.list();
          const { id } = lanes.find((lane) => lane.name === 'Planning');
          await window.electronAPI.swimlanes.update({ id, ...fields });
        }",
        fields,
    );
    reload_board(page);
}

/// Makes a task in a column past the page, and gives back its id. Its title must not hold the name of the column, because the
/// header is found by that.
#[track_caller]
fn put_task_in(page: &Page, column: &str, title: &str) -> String {
    let id = page.read(
        "async ([name, title]) => {
          const lanes = await window.electronAPI.swimlanes.list();
          const lane = lanes.find((candidate) => candidate.name === name);
          if (!lane) throw new Error(name + ' lane not found');
          const task = await window.electronAPI.tasks.create({
            title, description: '', swimlane_id: lane.id, agent: 'claude', labels: [], priority: 0,
          });
          return task.id;
        }",
        [column, title],
    );
    reload_board(page);
    id
}

#[track_caller]
fn delete_task(page: &Page, id: &str) {
    page.evaluate_with("(id) => window.electronAPI.tasks.delete(id)", id);
}

/// The notice that a column cannot go because of its task.
#[track_caller]
fn expect_refusal(page: &Page, column: &str) {
    let words = format!("Can't remove \"{column}\"");
    let toast = page.get_by_test_id("toast").having_text(&words);
    expect(&toast).timeout(3_000).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text(&words);
    expect(&toast.get_by_test_id("toast-body")).to_have_text("Move or delete its task first.");
}

/// Makes a column the way a user does.
#[track_caller]
fn add_and_save(page: &Page, name: &str) {
    open_manager(page, "Code Review");
    page.get_by_test_id("board-manager-add-column").click();
    name_input(page).fill(name);
    save(page);
}

/// Removes the column whose tab is open, and says yes.
#[track_caller]
fn remove_active(page: &Page) {
    delete_button(page).click();
    confirm_remove(page);
}

#[track_caller]
fn confirm_remove(page: &Page) {
    page.get_by_role(&Role::exactly("button", "Remove")).click();
}

fn opens_on_clicked() {
    on_shared_page(|page| {
        open_manager(page, "Code Review");
        expect(&tab(page, "Code Review")).to_have_attribute("aria-selected", "true");
    });
}

fn drafts_survive() {
    on_shared_page(|page| {
        open_manager(page, "Code Review");
        name_input(page).fill("Reviews");
        tab(page, "Testing").click();
        expect(&name_input(page)).to_have_value("Testing");
        tab(page, "Code Review").click();
        expect(&name_input(page)).to_have_value("Reviews");
        let dot = tab(page, "Code Review").get_by_test_id("board-manager-tab-dirty");
        expect(&dot).to_be_visible();
    });
}

fn saves_once_each() {
    on_shared_page(|page| {
        page.evaluate(
            "() => {
              window.__updated = [];
              const original = window.electronAPI.swimlanes.update;
              window.electronAPI.swimlanes.update = async (input) => {
                window.__updated.push(input.name);
                return original(input);
              };
            }",
        );
        open_manager(page, "Code Review");
        name_input(page).fill("Reviews");
        tab(page, "Testing").click();
        name_input(page).fill("QA");
        save(page);
        let updated: Vec<String> = page.read("() => window.__updated.sort()", ());
        assert_eq!(updated, ["QA", "Reviews"]);

        // The names go back the same way. The tab has the new one by now.
        click_header(page, "Reviews");
        name_input(page).fill("Code Review");
        tab(page, "QA").click();
        name_input(page).fill("Testing");
        save(page);
    });
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Measure {
    height: f64,
    line_height: f64,
    scrolls: bool,
}

/// The height as it is laid out. A bounding box is scaled while the dialog still grows into view.
#[track_caller]
fn measure(field: &Locator) -> Measure {
    let measured = field.evaluate(
        "(node) => ({
          height: node.offsetHeight,
          lineHeight: Number.parseFloat(getComputedStyle(node).lineHeight),
          scrolls: node.scrollHeight > node.clientHeight + 1,
        })",
    );
    serde_json::from_value(measured).expect("the three values")
}

fn description_height() {
    on_shared_page(|page| {
        open_manager(page, "Code Review");
        let field = description_input(page);
        let is_near = |one: f64, other: f64| (one - other).abs() < 2.0;
        let words = |count: usize| vec!["word"; count].join(" ");

        field.fill("Reviews the diff.");
        let one_row = measure(&field);
        assert!(!one_row.scrolls, "a short line scrolls: {one_row:?}");

        // How many words fill a row depends on the width and the font, so the text grows until it wraps.
        let mut wrapped = one_row;
        for count in (10..=400).step_by(10) {
            if wrapped.height >= one_row.height + 1.0 {
                break;
            }
            field.fill(&words(count));
            wrapped = measure(&field);
        }
        assert!(
            is_near(wrapped.height, one_row.height + one_row.line_height),
            "not one row more: {one_row:?}, {wrapped:?}"
        );
        assert!(!wrapped.scrolls, "two rows scroll: {wrapped:?}");

        // Far more than two rows of text.
        field.fill(&words(190));
        let full = measure(&field);
        assert!(
            is_near(full.height, wrapped.height),
            "it is taller than two rows: {wrapped:?}, {full:?}"
        );
        assert!(full.scrolls, "a long text does not scroll: {full:?}");

        field.fill("");
        let empty = measure(&field);
        assert!(
            is_near(empty.height, one_row.height),
            "it did not go back to one row: {one_row:?}, {empty:?}"
        );
        close_manager(page);
    });
}

fn description_is_kept() {
    on_shared_page(|page| {
        let description = "Agents run /code-review here in an isolated session.";
        open_manager(page, "Code Review");
        description_input(page).fill(description);
        save(page);
        assert_eq!(stored(page, "Code Review", "description"), description);

        open_manager(page, "Code Review");
        expect(&description_input(page)).to_have_value(description);

        // An empty field is no description, and not an empty one.
        description_input(page).fill("");
        save(page);
        assert_eq!(stored(page, "Code Review", "description"), Value::Null);
    });
}

fn cancel_asks() {
    on_shared_page(|page| {
        open_manager(page, "Code Review");
        name_input(page).fill("Reviews-temp");
        cancel_button(page).click();
        expect(&title(page, "Discard unsaved changes?"))
            .timeout(1_500)
            .to_be_visible();

        page.locator("button").having_text("Keep editing").click();
        expect(&name_input(page)).to_have_value("Reviews-temp");

        cancel_button(page).click();
        page.locator("button").having_text("Discard").click();
        manager(page).wait_detached(2_000);
    });
}

/// First whether the plan is approved, then where the task goes. Only a column in plan mode has the two.
fn plan_approval() {
    on_shared_page(|page| {
        open_manager(page, "Code Review");
        let dialog = manager(page);
        let approval = dialog.get_by_test_id("column-plan-approval");
        let target = dialog.get_by_test_id("plan-exit-target");
        expect(&approval).to_have_count(0);
        expect(&target).to_be_hidden();

        tab(page, "Planning").click();
        expect(&approval).to_be_visible();
        let is_approval_first = page.evaluate(
            r#"() => {
              const approval = document.querySelector('[data-testid="column-plan-approval"]');
              const target = document.querySelector('[data-testid="plan-exit-target"]');
              return !!approval && !!target
                && (approval.compareDocumentPosition(target) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0;
            }"#,
        );
        assert_eq!(is_approval_first, true, "Plan approval is not the first");
        expect(&target).to_be_visible();
        let about = |name: &str| dialog.get_by_role(&Role::named("button", name));
        expect(&about("About Plan approval")).to_have_accessible_description(
            "Whether you approve each plan or Kangentic does. A workflow task can override it for itself.",
        );
        expect(&about("About After Plan Mode"))
            .to_have_accessible_description("Where the task goes when the agent exits Plan mode.");

        let automatic = dialog.get_by_test_id("column-plan-approval-automatic");
        let manual = dialog.get_by_test_id("column-plan-approval-manual");
        expect(&manual).to_have_attribute("aria-checked", "true");
        expect(&automatic).to_have_accessible_description(
            "Approve each plan for you. Questions the agent asks still wait.",
        );

        automatic.click();
        save(page);
        assert_eq!(stored(page, "Planning", "plan_approval"), "automatic");
        change_planning(page, &json!({ "plan_approval": "manual" }));
    });
}

/// Codex cannot approve its own plans, in the mock as in the app.
fn no_automatic() {
    on_shared_page(|page| {
        change_planning(
            page,
            &json!({ "agent_override": "codex", "plan_approval": "automatic" }),
        );
        open_manager(page, "Planning");
        let dialog = manager(page);
        let automatic = dialog.get_by_test_id("column-plan-approval-automatic");
        // Automatic can come from somebody else on the team. It still reads as Manual, because the plans wait.
        expect(&dialog.get_by_test_id("column-plan-approval-manual"))
            .to_have_attribute("aria-checked", "true");
        expect(&automatic).to_be_disabled();
        expect(&automatic).to_have_accessible_description(
            "Kangentic can't approve Codex CLI's plans, so they wait for you.",
        );
        change_planning(
            page,
            &json!({ "agent_override": null, "plan_approval": "manual" }),
        );
    });
}

fn after_plan_mode() {
    on_shared_page(|page| {
        open_manager(page, "Planning");
        let target = manager(page).get_by_test_id("plan-exit-target");
        expect(&target).to_have_text("Executing");
        expect(&target.get_by_test_id("column-picker-glyph")).to_have_count(1);

        target.click();
        let options = page.get_by_test_id("plan-exit-target-option");
        let names = options.evaluate_all("(all) => all.map((option) => option.textContent)");
        // The columns of the board with this one among them, and no To Do, no Done and no entry for nowhere.
        assert_eq!(
            names,
            json!(["Planning", "Executing", "Code Review", "Testing", "Merge"])
        );
        expect(&options.get_by_test_id("column-picker-glyph")).to_have_count(5);
        expect(&page.get_by_test_id("column-picker-leading-glyph")).to_have_count(0);

        // The column itself means to stay, and is stored as no target.
        options.having_text("Planning").click();
        expect(&target).to_have_text("Planning");
        save(page);
        assert_eq!(stored(page, "Planning", "plan_exit_target_id"), Value::Null);
        let executing = stored(page, "Executing", "id");
        change_planning(page, &json!({ "plan_exit_target_id": executing }));
    });
}

fn no_delete_for_roles() {
    on_shared_page(|page| {
        open_manager(page, "To Do");
        expect(&delete_button(page)).to_be_hidden();
        close_manager(page);
        open_manager(page, "Done");
        expect(&delete_button(page)).to_be_hidden();
    });
}

/// Once the user was asked first and then refused.
fn refused_on_click() {
    on_shared_page(|page| {
        let task = put_task_in(page, "Merge", "Column occupant");
        open_manager(page, "Merge");
        delete_button(page).click();
        expect_refusal(page, "Merge");
        expect(&title(page, "Remove column")).to_have_count(0);
        // Nothing is marked for removal.
        expect(&save_button(page)).to_be_disabled();
        expect(&tab(page, "Merge")).to_be_visible();
        delete_task(page, &task);
    });
}

/// A task can come into the column while the question is open, from another window, an automation or an agent. So the answer is
/// checked again.
fn refused_on_confirm() {
    on_shared_page(|page| {
        open_manager(page, "Executing");
        delete_button(page).click();
        let question = title(page, "Remove column");
        expect(&question).timeout(1_500).to_be_visible();
        let task = put_task_in(page, "Executing", "Landed mid-confirm");
        confirm_remove(page);
        expect_refusal(page, "Executing");
        // The question goes with either answer.
        expect(&question).timeout(1_500).to_be_hidden();
        expect(&save_button(page)).to_be_disabled();
        expect(&tab(page, "Executing")).to_be_visible();
        delete_task(page, &task);
    });
}

/// The dialog is as high as its tallest tab, and at most a part of the window. Planning is the tallest, because only a column in
/// plan mode says where the task goes after it.
fn scrolls_when_short() {
    on_shared_page(|page| {
        let hidden_height = || -> i64 {
            page.read(
                r#"() => {
                  const general = document.querySelector('[data-testid="board-manager-section-general"]');
                  let node = general?.parentElement ?? null;
                  while (node && getComputedStyle(node).overflowY !== 'auto') node = node.parentElement;
                  if (!node) throw new Error('No scroller above the General card');
                  return node.scrollHeight - node.clientHeight;
                }"#,
                (),
            )
        };
        let target = page.get_by_test_id("plan-exit-target");

        page.set_viewport_size(2200, 1400);
        open_manager(page, "Planning");
        expect(&target).to_be_visible();
        assert_eq!(hidden_height(), 0, "pixels that do not fit a tall window");
        close_manager(page);

        page.set_viewport_size(1280, 800);
        open_manager(page, "Planning");
        expect(&target).to_be_visible();
        assert!(hidden_height() > 0, "nothing scrolls in a short window");
        page.set_viewport_size(WINDOW.0, WINDOW.1);
    });
}

/// The hand comes from one rule for all buttons, which the order of the style layers can undo.
fn cursors() {
    on_shared_page(|page| {
        open_manager(page, "Code Review");
        let save = save_button(page);
        expect(&save).to_be_disabled();
        expect(&save).not().to_have_css("cursor", "pointer");
        expect(&cancel_button(page)).to_have_css("cursor", "pointer");
        name_input(page).fill("Reviews-cursor-check");
        expect(&save).to_be_enabled();
        expect(&save).to_have_css("cursor", "pointer");
    });
}

fn add_column() {
    on_shared_page(|page| {
        open_manager(page, "Code Review");
        page.get_by_test_id("board-manager-add-column").click();
        let name = name_input(page);
        expect(&name).to_have_value("New column");
        // A column that is not saved yet can go again too.
        expect(&delete_button(page)).to_be_visible();

        name.fill("   ");
        save_button(page).click();
        expect(&manager(page)).to_be_visible();

        name.fill("Triage");
        save(page);
        assert!(is_stored(page, "Triage"), "the column was not saved");
    });
}

fn remove_is_staged() {
    on_shared_page(|page| {
        add_and_save(page, "Retire Me");
        open_manager(page, "Retire Me");
        expect(&save_button(page)).to_be_disabled();
        remove_active(page);
        expect(&save_button(page)).to_be_enabled();
        expect(&tab(page, "Retire Me")).to_have_count(0);
        // The question says nothing about Save, so this notice does. It stays for a few seconds only.
        let toast = page
            .get_by_test_id("toast")
            .having_text("\"Retire Me\" will be removed when you save.");
        expect(&toast).timeout(3_000).to_be_visible();
        // A new column goes right before Done, so Done takes its place.
        expect(&selected_tab(page)).to_have_attribute("data-tab-name", "Done");
        assert!(is_stored(page, "Retire Me"), "it was gone before Save");

        save(page);
        poll(|| is_stored(page, "Retire Me"))
            .timeout(3_000)
            .to_be(false);
    });
}

/// Nothing comes after the last column, so the one before it is chosen.
fn remove_the_last() {
    on_shared_page(|page| {
        add_and_save(page, "Last Sortable");
        // A new column stands before Done. This lets the two change places, as a drag does.
        page.evaluate(
            "async () => {
              const board = window.__zustandStores.board.getState();
              const ids = [...board.swimlanes]
                .sort((left, right) => left.position - right.position)
                .map((lane) => lane.id);
              ids.push(...ids.splice(-2).reverse());
              await board.reorderSwimlanes(ids);
            }",
        );
        open_manager(page, "Last Sortable");
        let names = manager(page)
            .get_by_test_id("board-manager-tab")
            .evaluate_all("(tabs) => tabs.map((tab) => tab.getAttribute('data-tab-name'))");
        let names: Vec<String> = serde_json::from_value(names).expect("a list of names");
        let [.., neighbor, last] = names.as_slice() else {
            panic!("fewer than two tabs: {names:?}");
        };
        assert_eq!(last, "Last Sortable");

        remove_active(page);
        expect(&selected_tab(page)).to_have_attribute("data-tab-name", neighbor);
        expect(&selected_tab(page))
            .not()
            .to_have_attribute("data-tab-name", "To Do");

        save(page);
        poll(|| is_stored(page, "Last Sortable"))
            .timeout(3_000)
            .to_be(false);
    });
}

fn discard_keeps_column() {
    on_shared_page(|page| {
        add_and_save(page, "Keep Me");
        open_manager(page, "Keep Me");
        remove_active(page);

        cancel_button(page).click();
        let discard = page.get_by_role(&Role::named("button", "Discard"));
        expect(&discard).timeout(2_000).to_be_visible();
        // The question has to say what is thrown away, also when nothing but a removal is.
        let reason = "These columns are staged for removal. Discarding keeps them:";
        expect(&page.get_by_text(reason)).to_be_visible();
        // Only the list of the question. The header of the column on the board has the same words.
        let removals = page
            .get_by_test_id("board-manager-staged-removals")
            .locator("li");
        poll(|| removals.count()).timeout(2_000).to_be(1_usize);
        expect(&removals.first()).to_contain_text("Keep Me");

        discard.click();
        manager(page).wait_detached(3_000);
        assert!(is_stored(page, "Keep Me"), "Discard removed the column");
    });
}

/// Makes a profile in the open dialog.
#[track_caller]
fn add_profile(page: &Page, name: &str) {
    page.get_by_test_id("board-manager-profile-new").click();
    let input = page.get_by_test_id("profile-name-input");
    input.fill(name);
    page.get_by_test_id("profile-name-confirm").click();
    expect(&input).timeout(2_000).to_be_hidden();
}

/// What the profile Heavy changes, by the id of the column.
#[track_caller]
fn heavy_columns(page: &Page) -> Value {
    page.evaluate(
        "async () => (await window.electronAPI.boardConfig.getBoardProfiles())
          .find((profile) => profile.name === 'Heavy')?.columns ?? {}",
    )
}

/// The core takes a removed column out of the profiles. A save that also changes the profiles writes all of them after that, and
/// must not bring the column back.
fn delete_with_profile_edit() {
    on_shared_page(|page| {
        add_and_save(page, "Profiled Column");
        let lane = stored(page, "Profiled Column", "id");
        assert_ne!(lane, Value::Null, "the column was not saved");
        let lane = lane.as_str().expect("an id is a text");

        // A profile that changes something in that column.
        open_manager(page, "Profiled Column");
        add_profile(page, "Heavy");
        manager(page)
            .locator(r#"[role="switch"][aria-label="Start an agent here"]"#)
            .click();
        save(page);
        let columns = heavy_columns(page);
        assert!(columns.get(lane).is_some(), "it is not in {columns}");

        // A column can be removed only while no profile is chosen, so that comes first.
        open_manager(page, "Profiled Column");
        remove_active(page);
        add_profile(page, "Extra");
        save(page);
        let columns = heavy_columns(page);
        assert!(columns.get(lane).is_none(), "it is back in {columns}");
    });
}
