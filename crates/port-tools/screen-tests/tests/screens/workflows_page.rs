//! The Workflows page with the workflows of every project, by their state. Without these tests a user no longer finds one of another
//! project or one that has finished, a folded section forgets that it is, a new workflow starts in the wrong project, or the page comes
//! back somewhere else than where it was left.
use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::locator::{Click, Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::workflow_seed::{PROJECT, WorkflowSeed, planned, tap_mouse_back};
use crate::workflows_page::{
    close_workflows_page, open_workflow_on_page, open_workflows_page, workflow_row,
};

pub const FILE: File = File::free(&[
    (
        "the list shows every project's workflows and keeps the page's place",
        list,
    ),
    (
        "a project chip leaves the page for that project's board, and the rest of the row opens the workflow",
        project_chip,
    ),
    (
        "the columns follow the list's width in one order: Created only when wide, no Projects when narrow",
        columns,
    ),
    (
        "New workflow asks for a project, then opens the new workflow there",
        new_workflow,
    ),
    (
        "the name menu renames the workflow, and Delete goes back to the list",
        name_menu,
    ),
    (
        "Open in new window lands on the workflow it detached from, and on the list from the list",
        own_window,
    ),
    (
        "each section's fold is remembered: Running, Paused and Draft hide their rows and write their own key",
        folds,
    ),
    (
        "the first crumb sits on the list title, and the page has no Command Terminal",
        crumb_and_terminal,
    ),
    (
        "a row on three projects shows two chips and +N for the rest when its column is too narrow",
        more_projects,
    ),
]);

const OTHER_PROJECT: &str = "project-mobile";

/// The draft of the other project is the newest. It has a task for the board that is open.
fn seed() -> WorkflowSeed {
    let mut task = planned("task-1", "Token table");
    task["project_id"] = json!(PROJECT);
    WorkflowSeed {
        project: json!({ "last_opened": -24, "created_at": -24 }),
        other_projects: vec![
            json!({ "id": OTHER_PROJECT, "name": "kangentic-mobile", "created_at": -24 }),
        ],
        workflows: vec![
            json!({
                "projectId": OTHER_PROJECT, "agent_name": null, "id": "wf-tokens", "title": "Theme tokens",
                "state": "draft", "color_slot": 2, "created_at": -1, "draft": { "tasks": [task] },
            }),
            json!({
                "projectId": PROJECT, "agent_name": null, "id": "wf-api", "title": "Harden the API",
                "state": "running", "color_slot": 3, "created_at": -5, "started_at": -4,
            }),
            json!({
                "projectId": PROJECT, "agent_name": null, "id": "wf-invoices", "title": "Ship invoices",
                "state": "done", "color_slot": 4, "created_at": -30, "started_at": -29, "finished_at": -27,
            }),
        ],
        starts_agent: true,
        ..WorkflowSeed::default()
    }
}

/// The names of the workflows in a section.
fn names(page: &Page, section: &str) -> Locator {
    page.get_by_test_id(section)
        .get_by_test_id("workflows-row-name")
}

/// Opens a workflow from the list, which is there.
#[track_caller]
fn open_row(page: &Page, title: &str) {
    workflow_row(page, title)
        .get_by_test_id("workflows-row-name")
        .click();
}

#[track_caller]
fn expect_visible(page: &Page, id: &str) {
    expect(&page.get_by_test_id(id)).to_be_visible();
}

#[track_caller]
fn expect_open_workflow(page: &Page, title: &str) {
    expect(&page.get_by_test_id("workflow-name-text")).to_have_text(title);
}

#[track_caller]
fn expect_folded(page: &Page, section: &str, is_folded: bool) {
    let state = if is_folded { "true" } else { "false" };
    expect(&page.get_by_test_id(section)).to_have_attribute("data-folded", state);
}

#[track_caller]
fn setting(page: &Page, name: &str) -> Value {
    page.evaluate_with(
        "(name) => window.__zustandStores.config.getState().config[name]",
        name,
    )
}

fn list() {
    let page = seed().launch();
    let click = |id| page.get_by_test_id(id).click();
    // The mark at the edge of the app is green while a workflow runs.
    expect(&page.get_by_test_id("app-rail-workflows-mark"))
        .to_have_attribute("data-tone", "working");

    // A section for each state that a workflow is in, and no other.
    open_workflows_page(&page);
    let sections = page
        .locator(r#"[data-testid="workflows-sections"] > section"#)
        .evaluate_all("(all) => all.map((one) => one.getAttribute('data-testid'))");
    assert_eq!(
        sections,
        json!(["workflows-running", "workflows-draft", "workflows-finished"])
    );
    let finished = names(&page, "workflows-finished");
    expect(&names(&page, "workflows-running")).to_have_texts(&["Harden the API"]);
    expect(&names(&page, "workflows-draft")).to_have_texts(&["Theme tokens"]);
    expect(&finished).to_have_texts(&["Ship invoices"]);
    expect(&page.get_by_test_id("workflows-running-count")).to_have_text("1");
    expect(&page.get_by_test_id("workflows-row-chevron")).to_have_count(3);
    expect(&page.get_by_test_id("workflows-column-headers")).to_contain_text("Duration");
    let draft = workflow_row(&page, "Theme tokens");
    let done = workflow_row(&page, "Ship invoices");
    // Its own project first, then that of its task.
    expect(&draft.get_by_test_id("workflows-row-project"))
        .to_have_texts(&["kangentic-mobile", "kangentic"]);
    expect(&draft.get_by_test_id("workflow-state-chip")).to_have_attribute("data-state", "draft");
    expect(&done.get_by_test_id("workflow-state-chip")).to_have_attribute("data-state", "done");
    // A draft has not run at all.
    expect(&draft.get_by_test_id("workflows-row-duration")).to_have_count(0);
    expect(&done.get_by_test_id("workflows-row-duration")).to_have_count(1);

    // A fold is remembered. A search looks into it and leaves it as it is.
    let search = page.get_by_test_id("workflows-search");
    click("workflows-finished-toggle");
    expect_folded(&page, "workflows-finished", true);
    expect(&finished).to_have_count(0);
    search.fill("invoices");
    expect(&finished).to_have_texts(&["Ship invoices"]);
    expect(&page.get_by_test_id("workflows-running")).to_have_count(0);
    expect_folded(&page, "workflows-finished", true);
    search.fill("");
    expect(&finished).to_have_count(0);
    poll(|| setting(&page, "workflowsFinishedFolded")).to_be(true);
    close_workflows_page(&page);
    open_workflows_page(&page);
    expect_folded(&page, "workflows-finished", true);
    click("workflows-finished-toggle");
    expect(&finished).to_have_texts(&["Ship invoices"]);

    // The list of one project. All are ticked at first, so a click takes one away.
    click("workflows-projects");
    page.locator(&format!(
        r#"[data-testid="workflows-projects-row"][data-project-id="{PROJECT}"]"#
    ))
    .click();
    page.press("Escape");
    expect(&names(&page, "workflows-draft")).to_have_texts(&["Theme tokens"]);
    expect(&page.get_by_test_id("workflows-running")).to_have_count(0);
    expect(&page.get_by_test_id("workflows-finished")).to_have_count(0);
    click("workflows-projects");
    click("workflows-projects-all");
    page.press("Escape");
    expect(&page.get_by_test_id("workflows-row")).to_have_count(3);

    // A row opens its workflow, and Back shows the list.
    open_row(&page, "Harden the API");
    expect_visible(&page, "workflows-view");
    expect_open_workflow(&page, "Harden the API");
    click("workflows-back");
    expect_visible(&page, "workflows-list");

    // From the board the button at the edge brings the workflow back. On the page it shows the list.
    open_row(&page, "Harden the API");
    expect_visible(&page, "workflows-view");
    close_workflows_page(&page);
    click("app-rail-workflows");
    expect_open_workflow(&page, "Harden the API");
    click("app-rail-workflows");
    expect_visible(&page, "workflows-list");

    // The keys do what the button does.
    close_workflows_page(&page);
    page.locator("body").click_with(Click {
        position: Some((5.0, 5.0)),
        ..Click::default()
    });
    for _ in 0..2 {
        page.press("ControlOrMeta+Shift+L");
        expect_visible(&page, "workflows-list");
    }
}

fn project_chip() {
    let page = seed().launch();
    open_workflows_page(&page);
    workflow_row(&page, "Theme tokens")
        .locator(&format!(
            r#"[data-testid="workflows-row-project"][data-project-id="{OTHER_PROJECT}"]"#
        ))
        .click();
    expect(&page.get_by_test_id("workflows-page")).to_have_count(0);
    let project =
        || page.evaluate("() => window.__zustandStores.project.getState().currentProject?.id");
    poll(project).to_be(OTHER_PROJECT);

    // Beside its chips a row opens the workflow, and no board.
    open_workflows_page(&page);
    let cell = workflow_row(&page, "Harden the API").get_by_test_id("workflows-row-activity-cell");
    let (x, y) = cell.bounding_box().middle();
    page.mouse_click(x, y);
    expect_open_workflow(&page, "Harden the API");
}

/// Whether these parts of a row stand one after the other, from the left.
#[track_caller]
fn stand_in_order(row: &Locator, ids: &[&str]) -> bool {
    let edges = row.evaluate_with(
        "(row, ids) => ids.map((id) => row.querySelector(`[data-testid=\"${id}\"]`).getBoundingClientRect().left)",
        ids,
    );
    let edges: Vec<f64> = serde_json::from_value(edges).expect("a list of numbers");
    edges.is_sorted_by(|one, next| one < next)
}

/// How far the pill of the progress goes past its column with the longest count that there is.
#[track_caller]
fn progress_overflow(row: &Locator) -> f64 {
    let overflow = row.get_by_test_id("workflow-progress-pill").evaluate(
        r#"(pill) => {
          const count = pill.querySelector('[data-testid="workflow-progress-count"]');
          const before = count.textContent;
          count.textContent = '120/150';
          const overflow = pill.getBoundingClientRect().right - pill.parentElement.getBoundingClientRect().right;
          count.textContent = before;
          return overflow;
        }"#,
    );
    overflow.as_f64().expect("a number of pixels")
}

/// The list looks at its own width and not at that of the window: it has all columns from 1140 pixels on, and one more from 1550 on.
fn columns() {
    let page = seed().launch();
    open_workflows_page(&page);
    let headers = page.get_by_test_id("workflows-column-headers");
    let gap = || headers.evaluate("(element) => getComputedStyle(element).columnGap");
    let row = workflow_row(&page, "Harden the API");
    let has_projects = || row.get_by_test_id("workflows-row-projects").is_visible();
    let has_created = || row.get_by_test_id("workflows-row-created").is_visible();

    page.set_viewport_size(1300, 950);
    poll(gap).to_be("16px");
    assert!(has_projects());
    assert!(!has_created());
    assert!(stand_in_order(
        &row,
        &[
            "workflows-row-name",
            "workflow-state-chip",
            "workflows-row-projects",
            "workflow-progress-pill",
            "workflows-row-activity-cell",
            "workflows-row-duration",
        ],
    ));
    let overflow = progress_overflow(&row);
    assert!(overflow <= 0.5, "{overflow}");

    page.set_viewport_size(1440, 950);
    poll(gap).to_be("16px");
    assert!(has_projects());
    assert!(!has_created());

    page.set_viewport_size(2000, 950);
    poll(gap).to_be("24px");
    poll(has_created).to_be(true);
    assert!(stand_in_order(
        &row,
        &[
            "workflows-row-activity-cell",
            "workflows-row-created",
            "workflows-row-duration",
        ],
    ));
    // The pills of all rows are as wide as each other.
    let widths = page
        .get_by_test_id("workflows-row")
        .get_by_test_id("workflow-progress-pill")
        .evaluate_all("(all) => all.map((one) => one.getBoundingClientRect().width)");
    let widths: Vec<f64> = serde_json::from_value(widths).expect("a list of numbers");
    assert_eq!(widths.len(), 3);
    for width in &widths {
        assert!((width - widths[0]).abs() < 2.0, "{widths:?}");
    }

    // The window of its own can be this narrow.
    page.set_viewport_size(1100, 950);
    poll(has_projects).to_be(false);
    let done = workflow_row(&page, "Ship invoices");
    expect(&done.get_by_test_id("workflows-row-duration")).to_be_hidden();
    assert!(stand_in_order(
        &row,
        &[
            "workflows-row-name",
            "workflow-state-chip",
            "workflow-progress-pill",
            "workflows-row-activity-cell",
        ],
    ));
    let overflow = progress_overflow(&row);
    assert!(overflow <= 0.5, "{overflow}");

    // No agent runs in either.
    expect(&row.get_by_test_id("workflows-row-activity")).to_have_text("-");
    expect(&done.get_by_test_id("workflows-row-activity")).to_have_text("-");
}

fn new_workflow() {
    let page = seed().launch();
    open_workflows_page(&page);
    page.get_by_test_id("workflows-new").click();
    let menu = page.get_by_test_id("workflows-new-menu");
    expect(&menu).to_be_visible();
    expect(&menu).to_contain_text("Pick a project");
    expect(&page.get_by_test_id("workflows-new-menu-info")).to_have_accessible_description(
        pattern(r"The workflow agent starts in this project\.", ""),
    );
    // The one that was used last comes first.
    expect(&page.get_by_test_id("workflows-new-menu-project"))
        .to_have_texts(&["kangentic-mobile", "kangentic"]);
    page.locator(&format!(
        r#"[data-testid="workflows-new-menu-project"][data-project-id="{OTHER_PROJECT}"]"#
    ))
    .click();
    expect_visible(&page, "workflows-view");
    expect_visible(&page, "workflow-start");
    page.get_by_test_id("workflows-back").click();
    expect(&page.get_by_test_id("workflows-draft-count")).to_have_text("2");
    let homes: Vec<String> = page.read(
        "async () => (await window.electronAPI.workflows.listAll()).map((entry) => entry.homeProjectId)",
        (),
    );
    let there = homes.iter().filter(|home| *home == OTHER_PROJECT).count();
    assert_eq!(there, 2, "{homes:?}");
}

fn name_menu() {
    let page = seed().launch();
    let click = |id| page.get_by_test_id(id).click();
    open_workflow_on_page(&page, Some("Theme tokens"));
    click("workflow-name");
    click("workflow-rename");
    page.get_by_test_id("workflow-rename-input")
        .fill("Design tokens");
    click("workflow-rename-confirm");
    expect_open_workflow(&page, "Design tokens");

    click("workflow-name");
    click("workflow-delete");
    click("workflow-delete-confirm-confirm");
    expect_visible(&page, "workflows-list");
    expect(&names(&page, "workflows-running")).to_have_texts(&["Harden the API"]);
    // It was the only one in its section.
    expect(&page.get_by_test_id("workflows-draft")).to_have_count(0);
}

/// The page in a window of its own. Only these params tell it what the main window showed.
#[track_caller]
fn open_own_window(params: &Value) -> Page {
    let seed = WorkflowSeed {
        pop_out: json!({ "kind": "workflows", "params": params }),
        ..seed()
    };
    seed.launch()
}

fn own_window() {
    let page = open_own_window(&json!({ "homeProjectId": PROJECT, "workflowId": "wf-api" }));
    let view = page.get_by_test_id("workflows-view");
    expect(&view).timeout(10_000).to_be_visible();
    expect(&page.get_by_test_id("workflow-name")).to_contain_text("Harden the API");
    // It is a window of its own already, and has no board to go back to.
    expect(&page.get_by_test_id("pop-out-button-workflows")).to_have_count(0);
    expect(&page.get_by_test_id("workflow-crumb-origin")).to_have_count(0);
    expect_visible(&page, "workflows-back");
    tap_mouse_back(&page);
    expect_visible(&page, "workflows-list");
    open_row(&page, "Harden the API");
    expect(&view).to_be_visible();
    page.get_by_test_id("workflows-back").click();
    expect_visible(&page, "workflows-list");

    let page = open_own_window(&json!({}));
    expect(&page.get_by_test_id("workflows-list"))
        .timeout(10_000)
        .to_be_visible();
    expect(&page.get_by_test_id("workflows-view")).to_have_count(0);
    // Without a board the chip of a project is nothing to click.
    let chip = page.get_by_test_id("workflows-row-project").first();
    expect(&chip).to_be_visible();
    assert_eq!(chip.evaluate("(element) => element.tagName"), "SPAN");
}

fn folds() {
    const SECTIONS: [(&str, &str, &str); 3] = [
        (
            "workflows-running",
            "workflowsRunningFolded",
            "Harden the API",
        ),
        (
            "workflows-paused",
            "workflowsPausedFolded",
            "Paused rollout",
        ),
        ("workflows-draft", "workflowsDraftFolded", "Theme tokens"),
    ];
    let mut seed = seed();
    seed.workflows.push(json!({
        "projectId": PROJECT, "agent_name": null, "id": "wf-paused", "title": "Paused rollout",
        "state": "paused", "color_slot": 5, "created_at": -8, "started_at": -7, "paused_at": -6,
    }));
    let page = seed.launch();
    open_workflows_page(&page);
    for (section, key, title) in SECTIONS {
        let toggle = page.get_by_test_id(&format!("{section}-toggle"));
        expect(&names(&page, section)).to_have_texts(&[title]);
        toggle.click();
        expect_folded(&page, section, true);
        expect(&names(&page, section)).to_have_count(0);
        poll(|| setting(&page, key)).to_be(true);
        for (other, ..) in SECTIONS {
            if other != section {
                expect_folded(&page, other, false);
            }
        }

        close_workflows_page(&page);
        open_workflows_page(&page);
        expect_folded(&page, section, true);
        toggle.click();
        expect(&names(&page, section)).to_have_texts(&[title]);
        poll(|| setting(&page, key)).to_be(false);
    }
}

/// How many lines of 1 pixel stand between the buttons of the window, or nothing when there are no such buttons.
#[track_caller]
fn rules_in_window_controls(page: &Page) -> Value {
    page.evaluate(
        r#"() => {
          const controls = document.querySelector('[data-testid="window-controls"]');
          if (!controls) return null;
          return [...controls.children].filter((child) => getComputedStyle(child).width === '1px').length;
        }"#,
    )
}

fn crumb_and_terminal() {
    let page = seed().launch();
    // The first crumb of a workflow stands where the title of the list was, so nothing moves.
    open_workflows_page(&page);
    let (icon, word): (f64, f64) = page.read(
        r#"() => {
          const title = document.querySelector('[data-testid="surface-header-workflows"] h1');
          return [title.previousElementSibling.getBoundingClientRect().x, title.getBoundingClientRect().x];
        }"#,
        (),
    );
    open_workflow_on_page(&page, Some("Harden the API"));
    let crumb = page.get_by_test_id("workflow-crumb-origin");
    expect(&crumb).to_have_attribute("data-crumb-kind", "project");
    // The icon stands in the middle of a place that is 18 pixels wide.
    let (crumb_icon, crumb_word, weight): (f64, f64, String) = page.read(
        r#"() => {
          const button = document.querySelector('[data-testid="workflow-crumb-origin"]');
          const icon = button.querySelector('svg').getBoundingClientRect();
          const word = button.querySelector('[data-crumb-origin-word]').getBoundingClientRect();
          return [icon.x - (18 - icon.width) / 2, word.x, getComputedStyle(button).fontWeight];
        }"#,
        (),
    );
    assert!(
        (crumb_icon - icon).abs() <= 1.0,
        "the icon moves: {crumb_icon} {icon}"
    );
    assert!(
        (crumb_word - word).abs() <= 1.0,
        "the word moves: {crumb_word} {word}"
    );
    assert_eq!(weight, "500", "it is lighter than the name");
    // The lines of the header: how many stand between the crumb and the name, and the space around each one after the name.
    let (between, after_name): (u32, Vec<Value>) = page.read(
        r#"() => {
          const crumb = document.querySelector('[data-testid="workflow-crumb-origin"]');
          const name = document.querySelector('[data-testid="workflow-name"]');
          const rules = [...document.querySelectorAll('[data-testid="workflow-header-divider"]')];
          const isAfter = (rule, element) => (
            (element.compareDocumentPosition(rule) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0
          );
          const isBefore = (rule, element) => (
            (element.compareDocumentPosition(rule) & Node.DOCUMENT_POSITION_PRECEDING) !== 0
          );
          const spaces = rules.filter((rule) => isAfter(rule, name)).map((rule) => {
            const { marginLeft, marginRight } = getComputedStyle(rule);
            return [marginLeft, marginRight];
          });
          return [rules.filter((rule) => isAfter(rule, crumb) && isBefore(rule, name)).length, spaces];
        }"#,
        (),
    );
    assert_eq!(between, 0, "a line stands between the crumb and the name");
    // The first one stands before the button that starts or pauses the workflow.
    assert_eq!(after_name.first(), Some(&json!(["6px", "6px"])));

    // The page is about all projects, so the title bar names none and offers no terminal of one.
    expect_visible(&page, "app-rail-command-terminal");
    expect(&page.get_by_test_id("titlebar-project-name")).to_have_count(0);
    assert_eq!(rules_in_window_controls(&page), 0);
    close_workflows_page(&page);
    expect_visible(&page, "board-command-terminal");
    expect_visible(&page, "titlebar-project-name");
    assert_eq!(rules_in_window_controls(&page), 0);

    // Whether the panel of the terminals is open, and whether the page is.
    let is_open = || -> (bool, bool) {
        page.read(
            "() => {
              const { session, workflowsPage } = window.__zustandStores;
              return [session.getState().commandBarVisible, workflowsPage.getState().pageOpen];
            }",
            (),
        )
    };
    // On the board the keys open the panel, so they do reach the app.
    page.press("Control+Shift+P");
    poll(is_open).to_be((true, false));
    page.press("Control+Shift+P");
    poll(is_open).to_be((false, false));
    open_workflows_page(&page);
    page.press("Control+Shift+P");
    // The panel would be open by now, because the stand-in for the core answers at once.
    assert_eq!(is_open(), (false, true));

    // Whatever else opens the terminals shows the board with them.
    page.evaluate(
        "() => { window.__zustandStores.session.getState().setPendingOpenCommandTerminal(true); }",
    );
    poll(is_open).to_be((true, false));
}

fn more_projects() {
    let tasks: Vec<Value> = [OTHER_PROJECT, "project-third"]
        .iter()
        .enumerate()
        .map(|(place, project)| {
            let mut task = planned(&format!("task-{place}"), &format!("Task {place}"));
            task["project_id"] = json!(project);
            task
        })
        .collect();
    let mut seed = seed();
    seed.workflows.push(json!({
        "projectId": PROJECT, "agent_name": null, "id": "wf-spread", "title": "Spread across boards",
        "state": "draft", "color_slot": 6, "created_at": 0, "draft": { "tasks": tasks },
    }));
    seed.other_projects.push(json!({
        "id": "project-third", "name": "a-deliberately-long-third-project-name-for-the-chip-cell",
        "last_opened": -24, "created_at": -24,
    }));
    // A narrower window has no column for the projects.
    seed.size = Some((1300, 950));
    let page = seed.launch();
    open_workflows_page(&page);
    let row = workflow_row(&page, "Spread across boards");
    expect(&row.get_by_test_id("workflows-row-projects-more")).to_have_text("+1");
    expect(&row.get_by_test_id("workflows-row-project"))
        .to_have_texts(&["kangentic", "kangentic-mobile"]);
    let draft = workflow_row(&page, "Theme tokens");
    expect(&draft.get_by_test_id("workflows-row-projects-more")).to_have_count(0);
}
