//! The switch that pauses the automations of one task: in the menu of its card, of its row in the Agent Monitor and of its card on the
//! Workflows canvas, and the mark a paused task has in each of these places.
//!
//! A task of a running workflow has no such switch, because one pauses the workflow. One that was paused before that rule can still be
//! resumed.
use serde_json::{Value, json};

use crate::app::{WINDOW, fill, open_app};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, pattern};
use crate::monitor_writes::{board_card, open_monitor};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::workflows_page::open_workflow_on_page;

pub const FILE: File = File::free(&[
    (
        "per-task automations switch: the card menu > a To Do card offers Pause automations in the top group, and the switch round-trips",
        round_trip,
    ),
    (
        "per-task automations switch: the card menu > a running workflow's card offers no automations row, and a card left held keeps its Resume",
        workflow_card,
    ),
    (
        "per-task automations switch: the card menu > a task with a worktree offers Show changes, and it opens the changes dialog",
        show_changes,
    ),
    (
        "per-task automations switch: the card menu > a card toggle the desktop rejects toasts the plain reason and leaves the card as it was",
        refused_on_card,
    ),
    (
        "per-task automations switch: the card menu > the failure toast's card opens the task whose write the desktop refused",
        toast_opens_task,
    ),
    (
        "per-task automations switch: the card menu > restoring an archived task with automations off keeps them off",
        restore,
    ),
    (
        "per-task automations switch: the footer divider > a paused card keeps the rule, even though the store still holds the agent trail",
        rule_of_paused_card,
    ),
    (
        "per-task automations switch: the Agent Monitor row menu > the row menu offers the switch after Edit and before Open on board, and writes to the row's project",
        monitor_row,
    ),
    (
        "per-task automations switch: the Agent Monitor row menu > a toggle the desktop rejects, from a row of another project, toasts the plain reason",
        refused_on_other_row,
    ),
    (
        "per-task automations switch: the Agent Monitor row menu > a toggle the desktop rejects, from a row of the open project, toasts the plain reason",
        refused_on_open_row,
    ),
    (
        "per-task automations switch: the Agent Monitor row menu > a row of a running workflow's task offers no automations row",
        workflow_row,
    ),
    (
        "per-task automations switch: the Agent Monitor row menu > a row of a running workflow's task left held keeps its Resume",
        held_workflow_row,
    ),
    (
        "per-task automations switch: the Agent Monitor row menu > a toggle on a row of the open project reaches the board card under the overlay",
        row_reaches_card,
    ),
    (
        "per-task automations switch: the Agent Monitor marks a held task > the card wears the strip above the location strip, the list row closes with it, and the table names it",
        marks,
    ),
    (
        "per-task automations switch: the Agent Monitor marks a held task > a pushed toggle takes the mark off and puts it back in every layout",
        pushed_toggle,
    ),
    (
        "per-task automations switch: the Workflows canvas > the canvas card's menu offers no switch, and the inspector no Resume",
        canvas_card,
    ),
    (
        "per-task automations switch: the Workflows canvas > a canvas card left held keeps its Resume, and the switch resumes it",
        held_canvas_card,
    ),
]);

/// The projects of the seed.
const PROJECT: &str = "proj-automations-disabled";
const OTHER_PROJECT: &str = "proj-automations-monitor-other";
/// The session of the row that the seed makes for a task in the monitor.
const ROW: &str = "sess-ad-monitor";

const STRIP: &str = "task-card-automations-disabled";
const TIP: &str = "Column automations don't run for this task. Resume them from the card's menu.";
const REFUSED: &str = "Couldn't pause automations";
/// What a refused message says in the page. The program puts its own words before those of the core.
const DECORATION: &str = "Error invoking remote method";
const DECORATED: &str = "Error invoking remote method 'task:update': Error: The board is busy.";

#[track_caller]
fn launch(seed: &Value) -> Page {
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let script = include_str!("seeds/task_automations_disabled.js");
    let page = open_app(&how, &[&fill(script, &[("SEED", &seed.to_string())])]);
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    page
}

/// Opens the menu of a card or of a row, and waits for it.
#[track_caller]
fn menu_of(target: &Locator, menu: &str) -> Locator {
    target.right_click();
    let menu = target.page().get_by_test_id(menu);
    menu.wait_visible(10_000);
    menu
}

#[track_caller]
fn card_menu(page: &Page, task: &str) -> Locator {
    menu_of(&board_card(page, task), "task-context-menu")
}

fn monitor_row_of(page: &Page) -> Locator {
    page.locator(&format!(r#"[data-session-id="{ROW}"]"#))
}

#[track_caller]
fn row_menu(page: &Page) -> Locator {
    menu_of(&monitor_row_of(page), "monitor-row-menu")
}

#[track_caller]
fn expect_closed(page: &Page, menu: &str) {
    expect(&page.get_by_test_id(menu)).to_have_count(0);
}

fn toggle_in(menu: &Locator) -> Locator {
    menu.get_by_test_id("context-toggle-automations")
}

/// The entries of a menu from top to bottom. How many columns a task can move to is not its order, so those are one entry.
#[track_caller]
fn layout_of(menu: &Locator) -> Vec<String> {
    let rows = menu.evaluate(
        "(element) => [...element.children].map((child) => {
          const text = child.textContent.trim();
          return child.getAttribute('data-testid') ?? (text === '' ? 'divider' : `header:${text}`);
        })",
    );
    let mut rows: Vec<String> = serde_json::from_value(rows).expect("a list of entries");
    rows.dedup_by(|row, before| row == before && row == "context-move-to");
    rows
}

/// The layout of a menu with these entries between Edit and the columns.
fn layout_with(top: &[&'static str]) -> Vec<&'static str> {
    let head = ["context-copy-task-id", "divider", "context-edit-task"];
    let move_to = ["divider", "header:Move to", "context-move-to"];
    let bottom = [
        "divider",
        "context-send-to-backlog",
        "context-archive-task",
        "context-delete-task",
    ];
    [&head[..], top, &move_to, &bottom].concat()
}

/// Waits until the core was asked for exactly these changes of the switch.
#[track_caller]
fn expect_updates(page: &Page, updates: &[(&str, bool)]) {
    let wanted: Value = updates
        .iter()
        .map(|(id, is_off)| json!({ "id": id, "automations_disabled": is_off }))
        .collect();
    poll(|| page.evaluate("() => window.electronAPI.tasks.__updateCalls")).to_be(wanted);
}

/// From now on the core refuses each change of a task. The error is made in the page, because the app only trusts one of its own kind.
#[track_caller]
fn refuse_updates(page: &Page) {
    page.evaluate_with(
        "(words) => {
          const { tasks } = window.electronAPI;
          tasks.update = (input) => {
            tasks.__updateCalls.push({ ...input });
            return Promise.reject(new Error(words));
          };
        }",
        DECORATED,
    );
}

/// Keeps the project that each change of a task is sent with. The mock's own list has not got it.
#[track_caller]
fn record_projects(page: &Page) {
    page.evaluate(
        "() => {
          const { tasks } = window.electronAPI;
          const update = tasks.update;
          window.__updateProjectIds = [];
          tasks.update = (input, project) => {
            window.__updateProjectIds.push(project ?? null);
            return update(input, project);
          };
        }",
    );
}

#[track_caller]
fn recorded_projects(page: &Page) -> Value {
    page.evaluate("() => window.__updateProjectIds")
}

fn refusal(page: &Page) -> Locator {
    page.get_by_test_id("toast").having_text(REFUSED)
}

/// The user reads why in the words of the core, with the name of the task, and the core was asked once.
#[track_caller]
fn expect_refusal(page: &Page, task: &str, title: &str) {
    let toast = refusal(page);
    expect(&toast.get_by_test_id("toast-title")).to_have_text(REFUSED);
    expect(&toast.get_by_test_id("toast-body"))
        .to_have_text(format!(r#""{title}": The board is busy."#));
    expect(&toast).not().to_contain_text(DECORATION);
    expect_updates(page, &[(task, true)]);
}

fn round_trip() {
    let task = "task-ad-todo";
    let page = launch(&json!({ "tasks": [
        { "id": task, "display_id": 41, "title": "Ordinary To Do task", "lane": "To Do", "description": "Nothing special." },
    ] }));
    let card = board_card(&page, task);
    let strip = card.get_by_test_id(STRIP);
    expect(&card).to_be_visible();
    expect(&strip).to_have_count(0);

    let menu = card_menu(&page, task);
    let toggle = toggle_in(&menu);
    assert_eq!(
        layout_of(&menu),
        layout_with(&["context-toggle-automations", "context-new-workflow"])
    );
    expect(&toggle).to_have_text("Pause automations");
    expect(&toggle).to_have_attribute("data-automations-disabled", "false");
    toggle.click();
    expect_closed(&page, "task-context-menu");
    expect(&strip).to_be_visible();
    expect(&strip).to_have_text("Automations paused");
    expect_updates(&page, &[(task, true)]);

    card_menu(&page, task);
    expect(&toggle).to_have_text("Resume automations");
    expect(&toggle).to_have_attribute("data-automations-disabled", "true");
    toggle.click();
    expect_closed(&page, "task-context-menu");
    expect(&strip).to_have_count(0);
    expect_updates(&page, &[(task, true), (task, false)]);
}

fn workflow_card() {
    let (free, held) = ("task-ad-workflow", "task-ad-workflow-held");
    let page = launch(&json!({
        "workflows": [{ "id": "wf-ad-menu", "title": "Menu order" }],
        "tasks": [
            {
                "id": free, "display_id": 52, "title": "Task inside a workflow", "lane": "Executing",
                "description": "Planned by the workflow agent.", "worktree": true, "workflow_id": "wf-ad-menu",
            },
            {
                "id": held, "display_id": 53, "title": "Task left held", "lane": "Executing",
                "description": "Held before the rule changed.", "worktree": true, "workflow_id": "wf-ad-menu",
                "automations_disabled": true,
            },
        ],
    }));
    // The menu reads the workflows as it opens. This is there once they have come.
    board_card(&page, free)
        .get_by_test_id("workflow-card-strip")
        .wait_visible(10_000);
    let menu = card_menu(&page, free);
    assert_eq!(
        layout_of(&menu),
        layout_with(&["context-show-changes", "context-open-workflow"])
    );
    expect(&toggle_in(&menu)).to_have_count(0);
    page.press("Escape");
    expect_closed(&page, "task-context-menu");

    let menu = card_menu(&page, held);
    expect(&toggle_in(&menu)).to_have_text("Resume automations");
}

fn show_changes() {
    let task = "task-ad-worktree";
    let page = launch(&json!({ "tasks": [{
        "id": task, "display_id": 63, "title": "Task with a worktree", "lane": "To Do",
        "description": "Has a branch.", "worktree": true,
    }] }));
    let menu = card_menu(&page, task);
    assert_eq!(
        layout_of(&menu),
        layout_with(&[
            "context-show-changes",
            "context-toggle-automations",
            "context-new-workflow",
        ])
    );
    let entry = menu.get_by_test_id("context-show-changes");
    expect(&entry).to_have_text("Show changes");

    let dialog = page.get_by_test_id("task-changes-dialog");
    expect(&dialog).to_have_count(0);
    entry.click();
    expect(&dialog).to_be_visible();
    expect(&dialog).to_contain_text("Changes - #63 Task with a worktree");
    expect_closed(&page, "task-context-menu");
}

fn refused_on_card() {
    let (task, title) = ("task-ad-card-reject", "Held task whose write fails");
    let page = launch(&json!({ "tasks": [
        { "id": task, "display_id": 45, "title": title, "lane": "To Do", "description": "The write is refused." },
    ] }));
    let card = board_card(&page, task);
    expect(&card).to_be_visible();
    refuse_updates(&page);
    toggle_in(&card_menu(&page, task)).click();
    expect_closed(&page, "task-context-menu");
    expect_refusal(&page, task, title);

    expect(&card.get_by_test_id(STRIP)).to_have_count(0);
    expect(&toggle_in(&card_menu(&page, task))).to_have_text("Pause automations");
}

/// There are two tasks, and the second one fails. A toast that opens just any task would open the first.
fn toast_opens_task() {
    let task = "task-ad-toast-open-failing";
    let page = launch(&json!({ "tasks": [
        {
            "id": "task-ad-toast-open-bystander", "display_id": 46, "title": "Task that is left alone", "lane": "To Do",
            "description": "Nothing is written to it.",
        },
        {
            "id": task, "display_id": 47, "title": "Task whose write is refused", "lane": "To Do",
            "description": "The write is refused.",
        },
    ] }));
    expect(&board_card(&page, task)).to_be_visible();
    refuse_updates(&page);
    toggle_in(&card_menu(&page, task)).click();
    expect_closed(&page, "task-context-menu");
    let words = refusal(&page).get_by_test_id("toast-body");
    expect(&words).to_have_text(r#""Task whose write is refused": The board is busy."#);

    let opened =
        || page.evaluate("() => window.__zustandStores.session.getState().detailTaskId ?? null");
    let detail = page.get_by_test_id("task-detail-dialog");
    assert_eq!(opened(), Value::Null);
    expect(&detail).to_have_count(0);
    // A toast that opens nothing lets a click through to what is under it, and this would then find nothing to click.
    words.try_click(3_000).expect("the toast takes a click");
    poll(opened).timeout(10_000).to_be(task);
    expect(&detail).to_be_visible();
}

fn restore() {
    let task = "task-ad-restore";
    let page = launch(&json!({ "tasks": [{
        "id": task, "display_id": 75, "title": "Finished task that was held", "lane": "Done",
        "archived": true, "automations_disabled": true,
    }] }));
    let before = page.evaluate_with(
        "async (id) => (await window.electronAPI.tasks.listArchived())
          .find((task) => task.id === id)?.automations_disabled ?? null",
        task,
    );
    assert_eq!(before, true);

    let archived = page.locator(&format!(r#"[data-task-id="{task}"]"#)).first();
    archived.wait_visible(10_000);
    archived.right_click();
    page.get_by_test_id("archived-context-restore-to")
        .having_text(pattern("^To Do$", ""))
        .click();
    // The board first shows a copy that it made itself. This comes once it shows what the core has.
    expect(&page.get_by_test_id("toast").having_text("Task restored")).to_be_visible();

    let restored = page.locator(&format!(
        r#"[data-swimlane-name="To Do"] [data-task-id="{task}"]"#
    ));
    expect(&restored).to_be_visible();
    let strip = restored.get_by_test_id(STRIP);
    expect(&strip).to_be_visible();
    expect(&strip).to_have_text("Automations paused");
    let after = page.evaluate_with(
        "async (id) => {
          const task = (await window.electronAPI.tasks.list()).find((one) => one.id === id);
          return task ? [task.archived_at, task.automations_disabled] : null;
        }",
        task,
    );
    assert_eq!(after, json!([null, true]));
}

/// The line above the footer of a card ends what is over it. The words of an agent have an edge of their own and need none, but a paused
/// card does not show them.
fn rule_of_paused_card() {
    let task = "task-ad-div-paused";
    let said = [
        "Read the task and the files it touches.",
        "Writing the first failing test now.",
    ];
    let page = launch(&json!({
        "tasks": [{
            "id": task, "display_id": 94, "title": "Paused, no labels", "lane": "Executing",
            "description": "Parked until later.", "session": "suspended",
        }],
        "trails": { task: [
            { "uuid": "a1", "ts": 1, "text": said[0] },
            { "uuid": "a2", "ts": 2, "text": said[1] },
        ] },
    }));
    let card = board_card(&page, task);
    expect(&card).to_be_visible();
    let held = page.evaluate_with(
        "(task) => (window.__zustandStores.session.getState().sessionMessageTrails[`session-${task}`] ?? [])
          .map((entry) => entry.text)",
        task,
    );
    assert_eq!(held, json!(said));

    expect(&card.get_by_test_id("task-card-trail")).to_have_count(0);
    expect(&card.get_by_test_id("task-card-description")).to_have_text("Parked until later.");
    let footer = card.get_by_test_id("status-bar");
    expect(&footer).to_contain_text("Paused");
    expect(&footer).to_have_class(pattern(r"(^|\s)border-t(\s|$)", ""));
    expect(&footer).to_have_class(pattern(r"(^|\s)pt-2(\s|$)", ""));
}

fn monitor_row() {
    let task = "task-ad-monitor";
    let page = launch(&json!({
        "monitored": "other",
        "tasks": [{
            "id": task, "display_id": 31, "title": "Monitored task", "lane": "To Do",
            "description": "Seen from the monitor.",
        }],
    }));
    open_monitor(&page);
    record_projects(&page);
    let menu = row_menu(&page);
    let toggle = toggle_in(&menu);
    assert_eq!(
        layout_of(&menu),
        layout_with(&["context-toggle-automations", "monitor-menu-open-on-board"])
    );
    expect(&toggle).to_have_text("Pause automations");
    toggle.click();
    expect_closed(&page, "monitor-row-menu");
    expect_updates(&page, &[(task, true)]);
    assert_eq!(recorded_projects(&page), json!([OTHER_PROJECT]));

    // The next menu reads the task again.
    monitor_row_of(&page).right_click();
    expect(&toggle).to_have_text("Resume automations");
}

/// A row of another project asks the core directly, and one of the open project asks through the board. Both tell the user.
#[track_caller]
fn refused_on_row(task: &str, project: &str) {
    let title = "Monitored task whose write fails";
    let page = launch(&json!({
        "monitored": project,
        "tasks": [{
            "id": task, "display_id": 32, "title": title, "lane": "To Do",
            "description": "Seen from the monitor.",
        }],
    }));
    open_monitor(&page);
    refuse_updates(&page);
    toggle_in(&row_menu(&page)).click();
    expect_closed(&page, "monitor-row-menu");
    expect_refusal(&page, task, title);
    expect(&toggle_in(&row_menu(&page))).to_have_text("Pause automations");
}

fn refused_on_other_row() {
    refused_on_row("task-ad-monitor-reject-other", "other");
}

fn refused_on_open_row() {
    refused_on_row("task-ad-monitor-reject-open", "open");
}

/// The menu of a row whose task is in a running workflow. Its entry for the board shows that it is not just empty.
#[track_caller]
fn menu_of_workflow_row(is_held: bool) -> Locator {
    let page = launch(&json!({
        "monitored": "open",
        "workflows": [{ "id": "wf-ad-monitor", "title": "Monitor menu" }],
        "tasks": [{
            "id": "task-ad-monitor-workflow", "display_id": 33, "title": "Monitored workflow task", "lane": "Executing",
            "description": "Planned by the workflow agent.", "workflow_id": "wf-ad-monitor",
            "automations_disabled": is_held,
        }],
    }));
    open_monitor(&page);
    let menu = row_menu(&page);
    expect(&menu.get_by_test_id("monitor-menu-open-on-board")).to_be_visible();
    menu
}

fn workflow_row() {
    expect(&toggle_in(&menu_of_workflow_row(false))).to_have_count(0);
}

fn held_workflow_row() {
    expect(&toggle_in(&menu_of_workflow_row(true))).to_have_text("Resume automations");
}

fn row_reaches_card() {
    let task = "task-ad-monitor-open";
    let page = launch(&json!({
        "monitored": "open",
        "tasks": [{
            "id": task, "display_id": 34, "title": "Monitored task on the open board", "lane": "To Do",
            "description": "Seen from both places.",
        }],
    }));
    let card = board_card(&page, task);
    let strip = card.get_by_test_id(STRIP);
    expect(&card).to_be_visible();
    expect(&strip).to_have_count(0);

    open_monitor(&page);
    record_projects(&page);
    toggle_in(&row_menu(&page)).click();
    expect_closed(&page, "monitor-row-menu");
    expect_updates(&page, &[(task, true)]);
    assert_eq!(recorded_projects(&page), json!([PROJECT]));

    // Back on the board, which loads nothing again.
    page.get_by_test_id("app-rail-projects").click();
    page.get_by_test_id("monitor-page").wait_hidden(10_000);
    expect(&strip).to_be_visible();
    expect(&strip).to_have_text("Automations paused");
    let toggle = toggle_in(&card_menu(&page, task));
    expect(&toggle).to_have_text("Resume automations");
    expect(&toggle).to_have_attribute("data-automations-disabled", "true");
}

const HELD: &str = "sess-ad-held";
const ORDINARY: &str = "sess-ad-ordinary";
const TERMINAL: &str = "sess-ad-terminal";

/// The monitor with a paused task, an ordinary one, and a Command Terminal, which has no automations.
#[track_caller]
fn launch_marks() -> Page {
    let page = launch(&json!({
        "tasks": [],
        "rows": [
            {
                "sessionId": HELD, "taskId": "task-ad-held", "taskTitle": "Held task", "displayId": 21,
                "automationsDisabled": true,
            },
            { "sessionId": ORDINARY, "taskId": "task-ad-ordinary", "taskTitle": "Ordinary task", "displayId": 22 },
            {
                "sessionId": TERMINAL, "taskId": "transient-ad-1", "taskTitle": "Command Terminal 1", "displayId": null,
                "columnName": "", "commandTerminalBranch": "main", "isCommandTerminal": true,
            },
        ],
    }));
    open_monitor(&page);
    page
}

/// A row of the monitor as a card, which it also is in the list.
fn session_card(page: &Page, session: &str) -> Locator {
    page.locator(&format!(
        r#"[data-testid="monitor-card"][data-session-id="{session}"]"#
    ))
}

#[track_caller]
fn show_layout(page: &Page, layout: &str) {
    page.get_by_test_id(&format!("monitor-layout-{layout}"))
        .click();
}

fn marks() {
    let page = launch_marks();
    let mark_of =
        |session| session_card(&page, session).get_by_test_id("monitor-card-automations-disabled");
    let held = session_card(&page, HELD);
    expect(&mark_of(HELD)).to_have_text("Automations paused");
    expect(&mark_of(HELD)).to_have_accessible_description(TIP);
    let order = held.evaluate(
        r#"(card) => [...card.querySelectorAll(
          '[data-testid="monitor-card-automations-disabled"], [data-testid="monitor-card-strip"]',
        )].map((element) => element.getAttribute('data-testid'))"#,
    );
    assert_eq!(
        order,
        json!(["monitor-card-automations-disabled", "monitor-card-strip"])
    );
    expect(&mark_of(ORDINARY)).to_have_count(0);
    expect(&mark_of(TERMINAL)).to_have_count(0);

    show_layout(&page, "list");
    expect(&held).to_have_attribute("data-dense", "true");
    let slice = page.get_by_test_id("monitor-row-automations-disabled");
    let slice_of_held = held.get_by_test_id("monitor-row-automations-disabled");
    expect(&slice_of_held).to_have_text("Automations paused");
    expect(&slice_of_held).to_have_accessible_description(TIP);
    expect(&slice).to_have_count(1);

    show_layout(&page, "table");
    let row_of = |title: &str| page.get_by_test_id("monitor-table-row").having_text(title);
    let chip_of = |title| row_of(title).get_by_test_id("monitor-table-automations-disabled");
    expect(&chip_of("Held task")).to_have_text("Paused");
    // The whole text, because another cell could hold these letters.
    expect(&row_of("Ordinary task").get_by_text_exactly("On")).to_be_visible();
    expect(&chip_of("Ordinary task")).to_have_count(0);
    expect(&row_of("Command Terminal 1").get_by_text_exactly("On")).to_have_count(0);
    expect(&chip_of("Command Terminal 1")).to_have_count(0);
}

/// The core tells the monitor of a changed switch, whoever changed it.
fn pushed_toggle() {
    let page = launch_marks();
    let push = |is_held: bool| {
        page.evaluate_with(
            "([session, automationsDisabled]) => window.__mockFireMonitorChanged(window.__mockMonitorRows
              .map((row) => (row.sessionId === session ? { ...row, automationsDisabled } : row)))",
            json!([HELD, is_held]),
        );
    };
    let strip = session_card(&page, HELD).get_by_test_id("monitor-card-automations-disabled");
    let slice = page.get_by_test_id("monitor-row-automations-disabled");
    let chip = page.get_by_test_id("monitor-table-automations-disabled");
    expect(&strip).to_be_visible();

    push(false);
    expect(&strip).to_have_count(0);
    show_layout(&page, "list");
    expect(&slice).to_have_count(0);
    show_layout(&page, "table");
    expect(&chip).to_have_count(0);

    push(true);
    expect(&chip).to_have_count(1);
    show_layout(&page, "list");
    expect(&slice).to_have_count(1);
    show_layout(&page, "cards");
    expect(&strip).to_be_visible();
}

const CANVAS_TASK: &str = "task-ad-canvas";

/// The menu of a card on the canvas of a running workflow. Its entry for the board shows that it is not just empty.
#[track_caller]
fn menu_on_canvas(is_held: bool) -> Locator {
    let title = "Canvas menu";
    let page = launch(&json!({
        "workflows": [{ "id": "wf-ad-canvas", "title": title, "agent_name": "claude" }],
        "tasks": [{
            "id": CANVAS_TASK, "display_id": 61, "title": "Task the workflow runs", "lane": "Executing",
            "description": "The workflow runs this one.", "workflow_id": "wf-ad-canvas",
            "automations_disabled": is_held,
        }],
    }));
    open_workflow_on_page(&page, Some(title));
    let card = page.locator(&format!(
        r#"[data-testid="workflow-canvas-card"][data-workflow-task-key="{CANVAS_TASK}"]"#
    ));
    card.wait_visible(10_000);
    let menu = menu_of(&card, "workflow-card-menu");
    expect(&menu.get_by_test_id("workflow-card-menu-open-on-board")).to_be_visible();
    menu
}

fn canvas_card() {
    expect(&toggle_in(&menu_on_canvas(false))).to_have_count(0);
}

fn held_canvas_card() {
    let toggle = toggle_in(&menu_on_canvas(true));
    expect(&toggle).to_have_text("Resume automations");
    toggle.click();
    expect_updates(toggle.page(), &[(CANVAS_TASK, false)]);
}
