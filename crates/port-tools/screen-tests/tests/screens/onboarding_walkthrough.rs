//! The first steps: the checklist that opens over the first project, and the spotlight that shows where a step is done.
use serde_json::{Value, json};

use super::search_palette::drawn_and_settled;
use crate::app::{WINDOW, launch_page, load_app, mock_page, wait_for_board};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Onboarding checklist > opens for a freshly created project, listing five steps at 0 of 5",
        opens_for_the_first_project,
    ),
    (
        "Onboarding checklist > does NOT reopen after an explicit skip, even on a backfill-shaped rewrite",
        stays_away_after_a_skip,
    ),
    (
        "Onboarding checklist > does NOT open for a project added to an install that already has one",
        not_for_a_second_project,
    ),
    (
        "Onboarding checklist > the Developer settings tab reopens it after it was skipped",
        developer_tab_opens_it,
    ),
    (
        "Onboarding checklist > the Developer trigger is disabled, with a reason, when no project is open",
        trigger_without_a_project,
    ),
    (
        "Onboarding checklist > the Developer trigger restarts the flow from step one, not just reopens it",
        trigger_starts_from_one,
    ),
    (
        "Onboarding checklist > the Developer trigger opens the checklist only after the reset lands, not before",
        trigger_waits_for_the_reset,
    ),
    (
        "Onboarding checklist > step 1 redirects to Settings, keeps its callout, and dims nothing",
        step_one_opens_settings,
    ),
    (
        "Onboarding checklist > step 2 redirects to Board manager, keeps its callout, and dims nothing",
        step_two_opens_the_board_manager,
    ),
    (
        "Onboarding checklist > ticking a redirect step confirms in place instead of jumping the checklist in front",
        a_tick_leaves_the_panel_alone,
    ),
    (
        "Onboarding checklist > activating \"Choose your defaults\" switches an already-open Settings panel to Agent",
        step_one_with_settings_open,
    ),
    (
        "Onboarding checklist > Next step goes straight to the next step, never back through the checklist",
        next_step,
    ),
    (
        "Onboarding checklist > walking the whole flow with Next alone ends, with nothing left on screen",
        next_to_the_end,
    ),
    (
        "Onboarding checklist > the checklist primary starts the next unfinished step",
        primary_button,
    ),
    (
        "Onboarding checklist > step 5 rings the task card once one is running",
        step_five_rings_the_card,
    ),
    (
        "Onboarding checklist > opening a task detail ticks step 5 on the checklist",
        step_five_is_ticked,
    ),
    (
        "Onboarding checklist > opening a task detail in one project does not tick step 5 in another",
        step_five_of_another_project,
    ),
    (
        "Onboarding checklist > a switch of the project while the checklist is open marks the project it is skipped on",
        switch_under_the_checklist,
    ),
    (
        "Onboarding checklist > changing a default ticks step 1, but merely visiting Settings does not",
        step_one_needs_a_change,
    ),
    (
        "Onboarding checklist > creating a task ticks step 3 without any manual check-off",
        step_three_is_ticked,
    ),
    (
        "Onboarding checklist > backing out of a step returns to the checklist rather than pushing on",
        back_out_of_step_two,
    ),
    (
        "Onboarding checklist > backing out of \"Create a task\" via Escape brings the checklist back, not a silent end",
        back_out_of_step_three,
    ),
    (
        "Walkthrough spotlight > anchors to the agent-starting column AFTER it has been renamed",
        renamed_column,
    ),
    (
        "Walkthrough spotlight > the ring sits centred on the control it points at",
        ring_is_centred,
    ),
    (
        "Walkthrough spotlight > the scrim never blocks a click on the app underneath it",
        click_through,
    ),
    (
        "Walkthrough spotlight > a drag in progress dismisses the walkthrough",
        drag_ends_it,
    ),
    (
        "Walkthrough spotlight > a project switch clears the walkthrough instead of pointing at the old board",
        switch_ends_it,
    ),
    (
        "Walkthrough spotlight > Escape ends the walkthrough",
        escape_ends_it,
    ),
    (
        "Walkthrough spotlight > the skip control on the callout ends the walkthrough",
        skip_ends_it,
    ),
]);

/// `STEP_COUNT`: how many steps the list has.
const STEP_COUNT: usize = 5;
/// The step for the defaults of the agent. Settings is where it is done.
const DEFAULTS: &str = "defaultsChosen";
/// The step for the columns, which the board manager is for.
const BOARD: &str = "boardShaped";
const TASK_CREATED: &str = "taskCreated";
/// The step in which a card is dragged to a column that starts an agent.
const DRAGGED: &str = "draggedToAutoSpawnLane";
const DETAIL_OPENED: &str = "taskDetailOpened";
/// How long an Escape has until it counts as lost. It is far longer than the animation of a dialog that closes.
const PRESS_SETTLES: u64 = 2_500;

fn checklist(page: &Page) -> Locator {
    page.get_by_test_id("onboarding-checklist")
}

fn progress(page: &Page) -> Locator {
    page.get_by_test_id("onboarding-progress")
}

fn step_row(page: &Page, step: &str) -> Locator {
    page.get_by_test_id(&format!("onboarding-step-{step}"))
}

fn callout(page: &Page) -> Locator {
    page.get_by_test_id("walkthrough-callout")
}

fn ring(page: &Page) -> Locator {
    page.get_by_test_id("walkthrough-ring")
}

/// Makes a project the way a user does, and leaves the checklist where it is. `create_project` would skip it.
#[track_caller]
fn add_project(page: &Page, name: &str) {
    page.evaluate_with(
        "(name) => { window.__mockFolderPath = '/mock/projects/' + name; }",
        name,
    );
    let welcome = page.get_by_test_id("welcome-open-project");
    if welcome.is_visible() {
        welcome.click();
    } else {
        page.get_by_test_id("sidebar-new-project-button").click();
    }
    wait_for_board(page);
}

/// A new install with its first project, so the checklist is open.
#[track_caller]
fn open_first_project() -> Page {
    let page = launch_page();
    add_project(&page, "walkthrough-first");
    page
}

/// Skips the checklist and waits until it is gone. As it goes, it also takes back a step that was started meanwhile.
#[track_caller]
fn skip(page: &Page) {
    page.get_by_test_id("onboarding-skip").click();
    expect(&checklist(page)).to_be_hidden();
}

#[track_caller]
fn open_first_project_and_skip() -> Page {
    let page = open_first_project();
    skip(&page);
    page
}

/// Presses Escape until the checklist is back.
///
/// A dialog is on the page a moment before it listens to keys, so an Escape can be lost. A second one that comes too early closes the
/// checklist that has just come back. That is why each press waits long. The checklist that goes as a step begins has to be gone
/// first, or it would look like one that came back.
#[track_caller]
fn press_escape_until_checklist_returns(page: &Page) {
    let checklist = checklist(page);
    checklist.wait_detached(5_000);
    for _ in 0..4 {
        if checklist.count() > 0 {
            return;
        }
        page.press("Escape");
        if checklist.comes_to_be("visible", PRESS_SETTLES) {
            return;
        }
    }
    expect(&checklist).timeout(PRESS_SETTLES).to_be_visible();
}

/// Waits until the checklist is there and says this. It looks for both at once, because the list can close and open again.
#[track_caller]
fn expect_checklist_says(page: &Page, text: &str) {
    poll(|| (checklist(page).count() > 0).then(|| progress(page).text_content()))
        .to_be(Some(text.to_owned()));
}

/// Opens the checklist through the store. The button for it is in Settings, and an open Settings panel would count as a step.
#[track_caller]
fn reopen_checklist(page: &Page) {
    page.evaluate(
        "() => { window.__zustandStores?.config.getState().setOnboardingChecklistOpen(true); }",
    );
    expect(&checklist(page)).to_be_visible();
}

/// The tab for developers in Settings, with the button that starts the checklist anew.
#[track_caller]
fn open_developer_tab(page: &Page) -> Locator {
    page.get_by_test_id("settings-button").click();
    expect(&page.get_by_test_id("settings-panel")).to_be_visible();
    settings_tab(page, "Developer").click();
    let trigger = page.get_by_test_id("dev-trigger-onboarding-checklist");
    expect(&trigger).to_be_visible();
    trigger
}

fn settings_tab(page: &Page, name: &str) -> Locator {
    page.locator(r#"[data-testid="settings-tab-list"] button"#)
        .having_text(name)
}

/// Starts the spotlight of a step without a click on its row.
#[track_caller]
fn start_step(page: &Page, step: &str) {
    page.evaluate_with(
        "(step) => { window.__zustandStores?.config.getState().setWalkthroughStep(step); }",
        step,
    );
}

/// Puts a task into Planning, the column that starts an agent.
#[track_caller]
fn put_task_into_planning(page: &Page) {
    page.evaluate(
        "async () => {
          const { swimlanes, tasks } = window.electronAPI;
          const planning = (await swimlanes.list()).find((lane) => lane.name === 'Planning');
          const task = await tasks.create({ title: 'Running task', description: '' });
          await tasks.move({ taskId: task.id, targetSwimlaneId: planning.id, targetPosition: 0 });
          window.__zustandStores?.board.getState().loadBoard();
        }",
    );
}

fn card_in_planning(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="Planning"] [data-task-id]"#)
}

/// Makes one more project and opens it through the store, because the sidebar can be covered. It gives back its id.
#[track_caller]
fn switch_to_new_project(page: &Page) -> String {
    page.read(
        "async () => {
          const { project } = window.__zustandStores;
          const created = await project.getState()
            .createProject({ name: 'switch-target', path: '/mock/projects/switch-target' });
          await project.getState().openProject(created.id);
          return created.id;
        }",
        Value::Null,
    )
}

fn opens_for_the_first_project() {
    set_timeout(30_000);
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    // The page has a clock of the test's own, so that a long time can go by at once.
    let page = mock_page(&how, &[], &[]);
    page.install_clock(None);
    load_app(&page);
    page.wait_for_selector("text=Kangentic", 15_000);
    add_project(&page, "walkthrough-first");

    expect(&checklist(&page)).to_be_visible();
    expect(&progress(&page)).to_have_text("0 of 5 done");
    for step in [DEFAULTS, BOARD, TASK_CREATED, DRAGGED, DETAIL_OPENED] {
        expect(&step_row(&page, step)).to_be_visible();
    }

    // Nobody can say how long somebody reads, so it never goes by itself.
    page.run_for(20_000);
    drawn_and_settled(&page);
    expect(&checklist(&page)).to_be_visible();
}

/// Also the start of an old install writes this list of projects. So a new write may not bring the checklist back.
fn stays_away_after_a_skip() {
    let page = open_first_project_and_skip();
    page.evaluate(
        "async () => {
          const { config, project } = window.__zustandStores;
          const id = project.getState().currentProject?.id;
          await config.getState().updateConfig({ onboardedProjectIds: [id] });
        }",
    );
    expect(&checklist(&page)).to_be_hidden();
}

/// It explains the app and not a project.
fn not_for_a_second_project() {
    let page = open_first_project_and_skip();
    add_project(&page, "walkthrough-second");
    // The board of the first one stays until the second one is open.
    poll(|| page.evaluate("() => window.__zustandStores?.project.getState().currentProject?.name"))
        .to_be("walkthrough-second");
    // It would open with the picture that shows the new board.
    drawn_and_settled(&page);
    expect(&checklist(&page)).to_have_count(0);
}

fn developer_tab_opens_it() {
    let page = open_first_project_and_skip();
    let trigger = open_developer_tab(&page);
    expect(&page.locator("text=Open a project first")).to_have_count(0);
    trigger.click();
    let checklist = checklist(&page);
    expect(&checklist).to_be_visible();
    // Settings stays open below it.
    expect(&page.get_by_test_id("settings-panel")).to_be_visible();

    // One that lies below Settings would be visible too, so this asks what is on top in its middle.
    poll(|| {
        checklist
            .evaluate("(node) => Number(getComputedStyle(node).opacity)")
            .as_f64()
    })
    .to_be(Some(1.0));
    let is_on_top = checklist.evaluate(
        "(node) => {
          const box = node.getBoundingClientRect();
          return node.contains(document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2));
        }",
    );
    assert_eq!(is_on_top, true);
}

/// Without a project the checklist would be open and show nothing.
fn trigger_without_a_project() {
    let page = launch_page();
    let trigger = open_developer_tab(&page);
    expect(&trigger).to_be_disabled();
    expect(&page.locator("text=Open a project first")).to_be_visible();
}

/// It forgets the steps that were done. What the checklist compares the settings with is forgotten too, and the stand-in for the
/// core cannot show that: a test of the settings holds it.
fn trigger_starts_from_one() {
    let page = open_first_project();
    expect(&progress(&page)).to_have_text("0 of 5 done");
    page.evaluate_with(
        "(steps) => {
          const { config, project } = window.__zustandStores;
          const id = project.getState().currentProject.id;
          for (const step of steps) config.getState().markOnboardingStepCompleted(id, step);
        }",
        [DEFAULTS, DETAIL_OPENED],
    );
    expect(&progress(&page)).to_have_text("2 of 5 done");
    skip(&page);

    open_developer_tab(&page).click();
    expect(&checklist(&page)).to_be_visible();
    expect(&progress(&page)).to_have_text("0 of 5 done");
}

/// The list notes the settings as it opens. Before the reset is written it would find the old ones, and steps would stay ticked.
fn trigger_waits_for_the_reset() {
    let page = open_first_project_and_skip();
    let trigger = open_developer_tab(&page);
    page.evaluate(
        "() => {
          const { config } = window.electronAPI;
          const write = config.set;
          config.set = (partial) => new Promise((resolve) => {
            setTimeout(() => resolve(write(partial)), 800);
          });
        }",
    );
    trigger.click();
    // It looks once, while the write is on its way.
    assert_eq!(checklist(&page).count(), 0);
    expect(&checklist(&page)).timeout(3_000).to_be_visible();
}

fn step_one_opens_settings() {
    let page = open_first_project();
    step_row(&page, DEFAULTS).click();
    expect(&page.get_by_test_id("project-default-agent")).to_be_visible();
    expect(&callout(&page)).to_be_visible();
    expect(&callout(&page)).to_contain_text("Step 1 of 5");
    expect(&ring(&page)).to_have_count(0);
    expect(&page.get_by_test_id("walkthrough-layer")).to_have_count(0);

    // The callout takes clicks, so on the panel it would cover the settings it speaks of.
    let words = present(callout(&page).try_bounding_box(), "place of the callout");
    let panel = page.get_by_test_id("settings-panel").try_bounding_box();
    let panel = present(panel, "place of the panel");
    assert!(words.right() <= panel.x || words.x >= panel.right());
}

fn step_two_opens_the_board_manager() {
    let page = open_first_project();
    step_row(&page, BOARD).click();
    expect(&page.get_by_test_id("board-manager-dialog")).to_be_visible();
    expect(&callout(&page)).to_be_visible();
    expect(&ring(&page)).to_have_count(0);
}

/// Changes one default of the agent.
#[track_caller]
fn choose_plan_mode(page: &Page) {
    let mode = page.get_by_test_id("agent-permission-mode");
    expect(&mode).to_be_visible();
    mode.click();
    page.get_by_test_id("agent-permission-mode-option-plan")
        .click();
}

/// One change ends the step, and the user may want to change more. So nothing opens in front of the panel.
fn a_tick_leaves_the_panel_alone() {
    let page = open_first_project();
    step_row(&page, DEFAULTS).click();
    choose_plan_mode(&page);
    expect(&callout(&page)).to_contain_text("Change any one and this step is done");
    expect(&checklist(&page)).to_be_hidden();
    expect(&page.get_by_test_id("project-default-agent")).to_be_visible();

    // The step is done, so it goes on with the next one.
    page.press("Escape");
    expect(&page.get_by_test_id("board-manager-dialog")).to_be_visible();
    expect(&callout(&page)).to_contain_text("Step 2 of 5");
    expect(&checklist(&page)).to_have_count(0);
}

/// Settings chooses its tab as it opens. When it is open already, the step still has to get to its own tab.
fn step_one_with_settings_open() {
    let page = open_first_project_and_skip();
    page.get_by_test_id("settings-button").click();
    expect(&page.get_by_test_id("settings-panel")).to_be_visible();
    settings_tab(&page, "Git").click();
    expect(&page.get_by_test_id("project-default-agent")).to_have_count(0);

    reopen_checklist(&page);
    step_row(&page, DEFAULTS).click();
    expect(&page.get_by_test_id("project-default-agent")).to_be_visible();
    expect(&page.get_by_test_id("settings-panel")).to_be_visible();
}

fn next_step() {
    let page = open_first_project();
    step_row(&page, DEFAULTS).click();
    let agent = page.get_by_test_id("project-default-agent");
    expect(&agent).to_be_visible();
    let next = page.get_by_test_id("walkthrough-next-step");
    expect(&next).to_have_text("Next step");
    next.click();
    expect(&page.get_by_test_id("board-manager-dialog")).to_be_visible();
    expect(&agent).to_be_hidden();
    expect(&checklist(&page)).to_have_count(0);
    expect(&callout(&page)).to_contain_text("Step 2 of 5");
}

/// Somebody can read all of it and do nothing. At the end nothing is left to close, and it does not come back.
fn next_to_the_end() {
    let page = open_first_project();
    page.get_by_test_id("onboarding-primary").click();
    let next = page.get_by_test_id("walkthrough-next-step");
    for number in 1..=STEP_COUNT {
        let words = if number == STEP_COUNT {
            "Finish"
        } else {
            "Next step"
        };
        expect(&next).to_be_visible();
        expect(&next).to_have_text(words);
        next.click();
    }
    expect(&callout(&page)).to_have_count(0);
    expect(&checklist(&page)).to_have_count(0);
    drawn_and_settled(&page);
    expect(&checklist(&page)).to_have_count(0);
}

fn primary_button() {
    let page = open_first_project();
    let primary = page.get_by_test_id("onboarding-primary");
    expect(&primary).to_have_text("Start");
    primary.click();
    expect(&callout(&page)).to_contain_text("Step 1 of 5");
    page.get_by_test_id("walkthrough-next-step").click();
    expect(&callout(&page)).to_contain_text("Step 2 of 5");
}

fn step_five_rings_the_card() {
    let page = open_first_project_and_skip();
    put_task_into_planning(&page);
    start_step(&page, DETAIL_OPENED);
    expect(&callout(&page)).to_be_visible();
    expect(&ring(&page)).to_be_visible();
    let ring_box = ring(&page).try_bounding_box();
    let card_box = card_in_planning(&page).try_bounding_box();
    let ring_box = present(ring_box, "place of the ring");
    let card_box = present(card_box, "place of the card");
    // The ring is a little wider than what it is around.
    assert!((ring_box.x - card_box.x).abs() < 24.0);
}

/// The ring and the tick come from two places, so each has a case.
fn step_five_is_ticked() {
    let page = open_first_project_and_skip();
    put_task_into_planning(&page);
    let row = step_row(&page, DETAIL_OPENED);
    let detail = page.get_by_test_id("task-detail-dialog");

    // The task is there and in its column, and nobody has opened it.
    reopen_checklist(&page);
    expect(&progress(&page)).to_have_text("2 of 5 done");
    expect(&row).to_have_attribute("data-done", "false");
    page.press("Escape");
    expect(&checklist(&page)).to_be_hidden();

    card_in_planning(&page).click();
    expect(&detail).to_be_visible();
    reopen_checklist(&page);
    expect(&detail).to_be_visible();
    expect(&progress(&page)).to_have_text("3 of 5 done");
    expect(&row).to_have_attribute("data-done", "true");

    // It stays done when the window closes. Escape would go to that window, so this skips.
    skip(&page);
    page.get_by_test_id("task-detail-close").first().click();
    expect(&detail).to_have_count(0);
    reopen_checklist(&page);
    expect(&progress(&page)).to_have_text("3 of 5 done");
    expect(&row).to_have_attribute("data-done", "true");
}

/// As the project changes, the window of the old one is still open for a moment. It may not count for the new one.
fn step_five_of_another_project() {
    let page = open_first_project_and_skip();
    put_task_into_planning(&page);
    card_in_planning(&page).click();
    expect(&page.get_by_test_id("task-detail-dialog")).to_be_visible();
    switch_to_new_project(&page);
    wait_for_board(&page);
    // It does not open by itself for a second project.
    reopen_checklist(&page);
    expect(&step_row(&page, DETAIL_OPENED)).to_have_attribute("data-done", "false");
}

/// A notice can switch the project while the checklist covers all else.
fn switch_under_the_checklist() {
    let page = open_first_project();
    expect(&checklist(&page)).to_be_visible();
    let second = switch_to_new_project(&page);
    let projects = || {
        page.evaluate(
            "() => {
              const { config, project } = window.__zustandStores;
              return {
                current: project.getState().currentProject?.id,
                onboarded: config.getState().config.onboardedProjectIds,
              };
            }",
        )
    };
    poll(projects).to_be(json!({ "current": second, "onboarded": [] }));
    drawn_and_settled(&page);
    expect(&checklist(&page)).to_be_visible();

    skip(&page);
    // Nobody skipped or finished the first one, so it is not in the list.
    poll(projects).to_be(json!({ "current": second, "onboarded": [second] }));
}

fn step_one_needs_a_change() {
    let page = open_first_project();
    expect(&progress(&page)).to_have_text("0 of 5 done");

    // A look at the settings alone. The checklist comes back by itself.
    step_row(&page, DEFAULTS).click();
    expect(&page.get_by_test_id("project-default-agent")).to_be_visible();
    page.press("Escape");
    expect(&checklist(&page)).to_be_visible();
    expect(&progress(&page)).to_have_text("0 of 5 done");

    // A change. Then it goes on to step 2, and the way back to the list is out of that one.
    step_row(&page, DEFAULTS).click();
    choose_plan_mode(&page);
    page.press("Escape");
    expect(&page.get_by_test_id("board-manager-dialog")).to_be_visible();
    press_escape_until_checklist_returns(&page);
    expect_checklist_says(&page, "1 of 5 done");
}

fn step_three_is_ticked() {
    let page = open_first_project();
    step_row(&page, TASK_CREATED).click();
    let started =
        page.evaluate("() => window.__zustandStores?.config.getState().walkthroughStep ?? null");
    assert_eq!(started, TASK_CREATED);

    // A step that finds no element for its ring shows none and says nothing, so the ring needs a size.
    expect(&ring(&page)).to_be_visible();
    let ring_box = ring(&page).try_bounding_box();
    assert!(ring_box.is_some_and(|area| area.width > 0.0));
    assert!(ring_box.is_some_and(|area| area.height > 0.0));

    page.locator(".fixed.inset-0")
        .locator(r#"input[placeholder="Task title"]"#)
        .fill("First task");
    page.locator(r#"button[type="submit"]:has-text("Create")"#)
        .click();
    // It goes on as with Next.
    expect(&callout(&page)).to_contain_text("Step 4 of 5");
    expect(&checklist(&page)).to_have_count(0);
    reopen_checklist(&page);
    expect(&progress(&page)).to_have_text("1 of 5 done");
}

/// Who closes a step without doing it wants out of it, and not into the next one.
fn back_out_of_step_two() {
    let page = open_first_project();
    step_row(&page, BOARD).click();
    expect(&page.get_by_test_id("board-manager-dialog")).to_be_visible();
    press_escape_until_checklist_returns(&page);
    expect_checklist_says(&page, "0 of 5 done");
}

/// This step has a dialog and a ring, and both hear Escape. Once the ring's side forgot the step before the other had read it, and the
/// first steps were over without a word.
fn back_out_of_step_three() {
    let page = open_first_project();
    step_row(&page, TASK_CREATED).click();
    expect(&page.get_by_test_id("new-task-dialog")).to_be_visible();
    // Only with the ring there do both listen.
    expect(&ring(&page)).to_be_visible();
    press_escape_until_checklist_returns(&page);
    expect_checklist_says(&page, "0 of 5 done");
}

/// A board whose agent column has another name, with the spotlight on the step that drags a card there.
#[track_caller]
fn open_spotlight() -> Page {
    let page = open_first_project_and_skip();
    page.evaluate(
        "async () => {
          const { swimlanes } = window.electronAPI;
          const planning = (await swimlanes.list()).find((lane) => lane.name === 'Planning');
          if (planning) await swimlanes.update({ id: planning.id, name: 'Design first' });
          window.__zustandStores?.board.getState().loadBoard();
        }",
    );
    start_step(&page, DRAGGED);
    expect(&callout(&page)).to_be_visible();
    page
}

/// Step 2 asks the user to give the columns names. So the later steps know the column by what it does.
fn renamed_column() {
    let page = open_spotlight();
    let callout = callout(&page);
    expect(&callout).to_contain_text("Design first");
    expect(&callout).not().to_contain_text("Planning");
    expect(&page.get_by_test_id("walkthrough-next-step")).to_be_visible();

    // The light is on both ends of the way, or the card to drag would stand in the dark.
    expect(&ring(&page)).to_be_visible();
    let place = |name: &str| {
        page.locator(&format!("[data-swimlane-name=\"{name}\"]"))
            .try_bounding_box()
    };
    let light = ring(&page).try_bounding_box();
    let (from, to) = (place("To Do"), place("Design first"));
    let light = present(light, "place of the ring");
    let from = present(from, "place of To Do");
    let to = present(to, "place of the other column");
    assert!(light.x <= from.x + 2.0);
    assert!(light.right() >= to.right() - 2.0);

    // The lit columns leave no room above or below them. The callout is still whole on the screen.
    let words = callout.try_bounding_box();
    let size = page.viewport_size();
    let words = present(words, "place of the callout");
    let (width, height) = present(Some(size), "size of the window");
    assert!(words.x >= 0.0);
    assert!(words.y >= 0.0);
    assert!(words.right() <= width);
    assert!(words.bottom() <= height);

    // And it lies beside the lit columns.
    let light = present(Some(light), "place of the ring");
    let is_over_the_light = words.x < light.right()
        && words.right() > light.x
        && words.y < light.bottom()
        && words.bottom() > light.y;
    assert!(!is_over_the_light);
}

fn ring_is_centred() {
    let page = open_first_project();
    step_row(&page, TASK_CREATED).click();
    expect(&ring(&page)).to_be_visible();
    let around = ring(&page).try_bounding_box();
    let button = page.get_by_test_id("swimlane-add-task").try_bounding_box();
    let around = present(around, "place of the ring").middle();
    let button = present(button, "place of the button").middle();
    assert!((around.0 - button.0).abs() < 2.0);
    assert!((around.1 - button.1).abs() < 2.0);
}

/// The dark part takes no click. This one goes to a column beside the one that the step is about.
fn click_through() {
    let page = open_spotlight();
    let add = page.locator(r#"[data-swimlane-name="To Do"] [data-testid="swimlane-add-task"]"#);
    expect(&add).to_be_visible();
    add.click();
    expect(&page.locator(r#"input[placeholder="Task title"]"#)).to_be_visible();
}

/// It ends as the board shows a card that is dragged. The page looks for that element, so the test puts one there.
fn drag_ends_it() {
    let page = open_spotlight();
    page.evaluate(
        "() => {
          const overlay = document.createElement('div');
          overlay.className = 'drag-overlay';
          document.body.appendChild(overlay);
        }",
    );
    expect(&callout(&page)).to_be_hidden();
    expect(&page.get_by_test_id("walkthrough-layer")).to_have_count(0);
}

fn switch_ends_it() {
    let page = open_spotlight();
    switch_to_new_project(&page);
    expect(&callout(&page)).to_be_hidden();
    expect(&ring(&page)).to_have_count(0);
    expect(&page.get_by_test_id("walkthrough-layer")).to_have_count(0);
}

fn escape_ends_it() {
    let page = open_spotlight();
    // The callout is there a moment before it listens, so one Escape can be lost. One too many does nothing.
    poll(|| {
        page.press("Escape");
        callout(&page).count()
    })
    .to_be(0);
}

fn skip_ends_it() {
    let page = open_spotlight();
    page.get_by_test_id("walkthrough-skip").click();
    expect(&callout(&page)).to_be_hidden();
    expect(&ring(&page)).to_be_hidden();
}
