//! A task that waits because its column or the whole app has no place for one more agent. Without these a user sees a card that stands
//! still and does not learn what it waits for, how many are ahead of it, or where to change the limit.
//!
//! The core works the line out, so each case hands over the line that the core would send.
use serde_json::{Value, json};

use crate::app::{WINDOW_FLOOR, fill, launch_seeded, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "column agent limit > Column Manager > the switch closes the Sessions section, off by default, and saves one agent at a time",
        switch_saves,
    ),
    (
        "column agent limit > Column Manager > All columns shows the limit as a read-only switch, dashed where no agent runs",
        all_columns,
    ),
    (
        "column agent limit > cards > a queued card reads its place in line with a still clock, and no context track",
        card_reads_its_place,
    ),
    (
        "column agent limit > cards > its tip names the column it waits for",
        tip_names_the_column,
    ),
    (
        "column agent limit > cards > a task held by Max concurrent sessions counts the queued tasks ahead of it",
        held_by_the_app,
    ),
    (
        "column agent limit > cards > a compact card says it in place of the description",
        compact_card,
    ),
    (
        "column agent limit > cards > the card follows the line as main pushes it",
        card_follows,
    ),
    (
        "column agent limit > Agent Monitor > a queued session's card reads its place in line from the seeded snapshot",
        monitor_card,
    ),
    (
        "column agent limit > Agent Monitor > a window it hosts keeps the reason, with no link to a Column Manager it cannot show",
        monitor_window,
    ),
    (
        "column agent limit > task detail > a column limit says the place in words, with the waiting count and the reason over the line",
        window_of_a_column_limit,
    ),
    (
        "column agent limit > task detail > Max concurrent sessions uses the same shape, and names the limit",
        window_of_the_app_limit,
    ),
    (
        "column agent limit > task detail > with the Agent queue off, a global-queue task names no reason, but a column limit still does",
        no_queue_no_reason,
    ),
    (
        "column agent limit > task detail > with the Agent queue off, a column limit reason still shows",
        no_queue_but_a_column_limit,
    ),
    (
        "column agent limit > task detail > the reason opens Settings on the Agent queue card",
        reason_opens_settings,
    ),
    (
        "column agent limit > task detail > the reason opens the Column Manager for a column limit, over the window",
        reason_opens_manager,
    ),
    (
        "column agent limit > task detail > a task that starts while its window is open leaves the line for its terminal",
        task_starts,
    ),
    (
        "column agent limit > task detail > the Changes pill opens Changes beside the line",
        changes_beside_the_line,
    ),
    (
        "column agent limit > task detail > a row opens its task",
        row_opens_its_task,
    ),
    (
        "column agent limit > task detail > a row whose task was deleted opens no window",
        row_of_a_deleted_task,
    ),
    (
        "column agent limit > task detail > a restart keeping its slot reads as working, not as needing you",
        restart_keeps_its_slot,
    ),
    (
        "column agent limit > task detail > a row shows the title the board has now, since a rename sends no new snapshot",
        renamed_task,
    ),
    (
        "column agent limit > task detail > a row for a task not on this board keeps the snapshot title",
        task_of_another_board,
    ),
    (
        "column agent limit > task detail > a long line scrolls at the smallest window, under the heading and over the bar",
        long_line,
    ),
    (
        "column agent limit > task detail > the title holds its height as the line changes",
        title_stays,
    ),
    (
        "column agent limit > queued context bar > shows the model and effort the task carries, and tips that pausing changes them",
        own_model_and_effort,
    ),
    (
        "column agent limit > queued context bar > names the task's board profile",
        board_profile,
    ),
    (
        "column agent limit > queued context bar > falls back to the open project's defaults for its own task",
        defaults_of_the_project,
    ),
    (
        "column agent limit > queued context bar > does not show the open project's defaults for a task hosted from another project",
        no_defaults_for_another_project,
    ),
    (
        "column agent limit > queued placeholder rows > a Command Terminal in the line reads by name and opens nothing",
        command_terminal,
    ),
    (
        "column agent limit > queued placeholder rows > this task's own row is not a button and opens nothing",
        own_row,
    ),
    (
        "column agent limit > queued placeholder rows > a session with no place in the line is headed Queued, with no count and no reason",
        no_place,
    ),
    (
        "column agent limit > queued placeholder rows > in a column line only a row from another project names its project",
        row_names_another_project,
    ),
]);

/// The task whose window the cases open. It is the last in each line.
const THIRD: &str = "Fix login redirect";
const SECOND: &str = "Add CSV export";
const SWITCH: &str = "Run one agent in this column at a time";
const COLUMN_REASON: &str = "Merge runs one agent at a time";

/// A task in a line, as the core sends it.
fn waiter(id: &str, number: u32, title: &str) -> Value {
    json!({
        "sessionId": format!("sess-{id}"),
        "taskId": format!("task-{id}"),
        "projectId": "proj-limit",
        "projectName": "Sample app",
        "title": title,
        "displayId": number,
    })
}

/// The same for a task of a project that is not the open one.
fn docs_waiter(id: &str, number: u32, title: &str) -> Value {
    let mut task = waiter(id, number, title);
    task["projectId"] = json!("proj-docs");
    task["projectName"] = json!("Docs site");
    task
}

fn running() -> Value {
    waiter("running", 412, "Migrate settings")
}

fn second() -> Value {
    waiter("second", 420, SECOND)
}

fn third() -> Value {
    waiter("third", 421, THIRD)
}

fn pricing_page() -> Value {
    docs_waiter("other", 88, "Update the pricing page")
}

/// The line of Merge, which runs one agent at a time.
fn line_behind(holder: &Value, waiting: &[Value]) -> Value {
    json!({
        "columns": [{
            "projectId": "proj-limit",
            "swimlaneId": "lane-merge",
            "columnName": "Merge",
            "maxAgents": 1,
            "holders": [holder],
            "waiting": waiting,
        }],
        "global": waiting,
    })
}

/// One agent runs in Merge and two tasks wait for its place.
fn column_line() -> Value {
    line_behind(&running(), &[second(), third()])
}

/// The first of the two has started.
fn shorter_line() -> Value {
    line_behind(&second(), &[third()])
}

/// No column has a limit, and three tasks wait for a place in the app.
fn app_line() -> Value {
    json!({ "columns": [], "global": [pricing_page(), second(), third()] })
}

/// The board, with what the seed names under SETUP.
#[track_caller]
fn open_with(setup: &Value) -> Page {
    let page = launch_seeded(&fill(
        include_str!("seeds/column_agent_limit.js"),
        &[("SETUP", &setup.to_string())],
    ));
    page.get_by_text_exactly("Sample app").first().click();
    column(&page).wait_visible(15_000);
    page
}

#[track_caller]
fn open(line: &Value) -> Page {
    open_with(&json!({ "line": line }))
}

/// The board with the window of the last waiting task.
#[track_caller]
fn open_window(line: &Value) -> Page {
    let page = open(line);
    open_third(&page);
    page
}

#[track_caller]
fn open_third(page: &Page) {
    card(page, THIRD).click();
    expect(&page.get_by_test_id("queued-placeholder")).to_be_visible();
}

fn column(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="Merge"]"#)
}

fn card(page: &Page, title: &str) -> Locator {
    column(page).locator("[data-task-id]").having_text(title)
}

fn footer(page: &Page, title: &str) -> Locator {
    card(page, title).get_by_test_id("status-bar")
}

fn tooltip(page: &Page) -> Locator {
    page.get_by_role(&Role::of("tooltip"))
}

fn manager(page: &Page) -> Locator {
    page.get_by_test_id("board-manager-dialog")
}

/// The rows of the line in the window. That of the task itself is another one.
fn rows(page: &Page) -> Locator {
    page.get_by_test_id("queue-row")
}

fn own_line_row(page: &Page) -> Locator {
    page.get_by_test_id("queue-row-self")
}

fn title(page: &Page) -> Locator {
    page.get_by_test_id("queued-title")
}

fn count(page: &Page) -> Locator {
    page.get_by_test_id("queued-count")
}

fn reason(page: &Page) -> Locator {
    page.get_by_test_id("queue-reason")
}

/// The bar below the line, which says what the task will run with.
fn context_bar(page: &Page) -> Locator {
    page.get_by_test_id("queued-context-bar")
}

fn model(bar: &Locator) -> Locator {
    bar.get_by_test_id("queued-context-bar-model")
}

fn effort(bar: &Locator) -> Locator {
    bar.get_by_test_id("queued-context-bar-effort")
}

#[track_caller]
fn open_manager(page: &Page) -> Locator {
    column(page).locator("text=Merge").first().click();
    let dialog = manager(page);
    expect(&dialog).timeout(3_000).to_be_visible();
    dialog
}

/// The core says that the line has changed.
#[track_caller]
fn push_line(page: &Page, line: &Value) {
    page.evaluate_with("(line) => { window.__mockFireQueueChanged(line); }", line);
}

/// Changes the title of the second task on the board alone. The core sends no line for it.
#[track_caller]
fn rename_second(page: &Page) {
    page.evaluate(
        "() => {
          window.__zustandStores.board.setState((state) => ({
            tasks: state.tasks.map((task) => (
              task.id === 'task-second' ? { ...task, title: 'Add Excel export' } : task
            )),
          }));
        }",
    );
}

/// A row of the Agent Monitor for a task of a line.
fn monitor_row(task: &Value, status: &str) -> Value {
    json!({
        "sessionId": task["sessionId"],
        "projectId": task["projectId"],
        "projectName": task["projectName"],
        "taskId": task["taskId"],
        "taskTitle": task["title"],
        "displayId": task["displayId"],
        "outputPeek": [],
        "columnName": "Merge",
        "commandTerminalBranch": null,
        "labels": [],
        "prUrl": null,
        "prNumber": null,
        "prState": null,
        "agentName": "claude",
        "modelDisplayName": null,
        "effort": null,
        "permissionMode": null,
        "startedAt": "2026-01-01T00:00:00.000Z",
        "exitedAt": null,
        "status": status,
        "activity": null,
        "activityReason": null,
        "lastEvent": null,
        "contextPercent": null,
        "isolated": false,
        "isCommandTerminal": false,
    })
}

/// Opens a window inside the Agent Monitor, and gives back the layer it lies in.
#[track_caller]
fn open_in_monitor(page: &Page, session: &str) -> Locator {
    page.get_by_test_id("agent-monitor-button").click();
    page.locator(&format!(r#"[data-session-id="{session}"]"#))
        .get_by_test_id("monitor-card-title")
        .click();
    page.locator("#monitor-detail-layer-root")
}

/// All of the element is in the window, and not only a part of it.
#[track_caller]
fn switch_saves() {
    let page = open(&column_line());
    let dialog = open_manager(&page);
    expect(&dialog.get_by_text_exactly("Sessions")).to_be_visible();

    let switch = dialog.get_by_test_id("column-one-at-a-time");
    expect(&switch).to_contain_text(SWITCH);
    expect(&switch).to_contain_text("Other tasks wait below it and start from the top down.");
    expect(&switch).to_have_attribute("aria-checked", "false");
    switch.click();
    expect(&switch).to_have_attribute("aria-checked", "true");
    dialog.get_by_role(&Role::named("button", "Save")).click();

    let saved = || {
        page.evaluate(
            "async () => (await window.electronAPI.swimlanes.list())
              .find((lane) => lane.name === 'Merge')?.max_agents",
        )
    };
    poll(saved).to_be(1);
}

fn all_columns() {
    let page = open(&column_line());
    let dialog = open_manager(&page);
    dialog.get_by_test_id("column-one-at-a-time").click();
    dialog.get_by_test_id("board-manager-tab-all").click();

    let header = Role::named("columnheader", "One at a time");
    expect(&dialog.get_by_role(&header)).to_be_visible();
    let switch = |column: &str| {
        dialog
            .get_by_test_id("board-manager-overview-row")
            .having_text(column)
            .get_by_role(&Role::named("switch", SWITCH))
    };
    expect(&switch("Merge")).to_have_attribute("aria-checked", "true");
    expect(&switch("Merge")).to_be_disabled();
    expect(&switch("Testing")).to_have_attribute("aria-checked", "false");
    expect(&switch("To Do")).to_have_count(0);
}

fn card_reads_its_place() {
    let page = open(&column_line());
    let next = footer(&page, SECOND);
    expect(&next).to_have_text("Next in line...");
    expect(&footer(&page, THIRD)).to_have_text("1 task ahead...");
    expect(&next.locator(".animate-spin")).to_have_count(0);
    // The track that shows how full the context is.
    expect(&next.locator(".h-1")).to_have_count(0);
}

fn tip_names_the_column() {
    let page = open(&column_line());
    card(&page, SECOND).get_by_text("Next in line...").hover();
    expect(&tooltip(&page)).to_have_text("Waiting for a slot in Merge.");
}

fn held_by_the_app() {
    let page = open(&app_line());
    expect(&footer(&page, THIRD)).to_have_text("2 tasks ahead...");
    card(&page, THIRD).get_by_text("2 tasks ahead...").hover();
    expect(&tooltip(&page)).to_have_text("Waiting for a free agent slot.");
}

fn compact_card() {
    let page = open(&column_line());
    page.evaluate(
        "() => {
          window.__zustandStores.config.setState((state) => ({
            config: { ...state.config, cardDensity: 'compact' },
          }));
        }",
    );
    let card = card(&page, SECOND);
    expect(&card.get_by_test_id("task-card-queued-line")).to_have_text("Next in line...");
    expect(&card.get_by_test_id("task-card-description")).to_have_count(0);
}

fn card_follows() {
    let page = open(&column_line());
    expect(&footer(&page, THIRD)).to_have_text("1 task ahead...");
    push_line(&page, &shorter_line());
    expect(&footer(&page, THIRD)).to_have_text("Next in line...");
}

fn monitor_card() {
    let page = open_with(&json!({
        "line": column_line(),
        "rows": [
            monitor_row(&running(), "running"),
            monitor_row(&second(), "queued"),
            monitor_row(&third(), "queued"),
        ],
    }));
    page.get_by_test_id("agent-monitor-button").click();
    page.get_by_test_id("monitor-grid").wait_visible(10_000);
    let status = |session: &str| {
        page.locator(&format!(
            r#"[data-testid="monitor-card"][data-session-id="{session}"]"#
        ))
        .get_by_test_id("monitor-card-status")
    };
    expect(&status("sess-second")).to_have_text("Next in line...");
    expect(&status("sess-third")).to_have_text("1 task ahead...");

    // It follows the line, as the card on the board does.
    push_line(&page, &shorter_line());
    expect(&status("sess-third")).to_have_text("Next in line...");
}

/// The Column Manager belongs to the board, which the monitor covers.
fn monitor_window() {
    let page = open_with(&json!({
        "line": column_line(),
        "rows": [monitor_row(&third(), "queued")],
    }));
    let layer = open_in_monitor(&page, "sess-third");
    let reason = layer.get_by_test_id("queue-reason");
    expect(&reason).to_have_text(COLUMN_REASON);
    expect(&layer.get_by_role(&Role::named("button", COLUMN_REASON))).to_have_count(0);
    reason.hover();
    expect(&tooltip(&page)).to_have_text("Open the board to change this");
    expect(&layer.get_by_test_id("queued-context-bar")).to_be_visible();
}

/// All of it is read from one window, part after part.
fn window_of_a_column_limit() {
    let page = open_window(&column_line());
    let holder = rows(&page).first();
    let bar = context_bar(&page);
    expect(&title(&page)).to_have_text("1 task ahead");
    expect(&count(&page)).to_have_text("2 of 2");
    expect(&reason(&page)).to_have_text(COLUMN_REASON);
    expect(&rows(&page)).to_have_count(2);
    expect(&holder).to_contain_text("Migrate settings");
    expect(&holder).not().to_contain_text("Working");
    expect(&rows(&page).nth(1)).to_contain_text(SECOND);
    expect(&own_line_row(&page)).to_contain_text(THIRD);
    expect(&own_line_row(&page)).to_contain_text("#421");
    expect(&page.get_by_text("agent slots in use")).to_have_count(0);

    // The bar shows what the task will run with, and offers no choice.
    expect(&bar).to_contain_text("Claude Code");
    expect(&bar.get_by_role(&Role::of("button"))).to_have_count(0);
    expect(&page.get_by_test_id("context-bar-model-trigger")).to_have_count(0);

    // The running agent has a session that has not said yet what it does. That is not work.
    expect(&holder).to_contain_text("Migrate settings");
    expect(&holder.get_by_role(&Role::named("img", "Needs you"))).to_be_visible();
    expect(&holder.get_by_role(&Role::named("img", "Working"))).to_have_count(0);
    expect(&holder).to_have_class(pattern("border-attention", ""));

    // Nobody chose a model or an effort, so the bar names none.
    expect(&bar).to_be_visible();
    expect(&model(&bar)).to_have_count(0);
    expect(&effort(&bar)).to_have_count(0);
    expect(&bar).to_have_text("Claude Code");
}

fn window_of_the_app_limit() {
    let page = open_window(&app_line());
    expect(&title(&page)).to_have_text("2 tasks ahead");
    expect(&count(&page)).to_have_text("3 of 3");
    expect(&reason(&page)).to_have_text("Up to 8 agents run at a time");
    // Only a task of another project says which one it is of.
    expect(&rows(&page).first()).to_contain_text("Update the pricing page");
    expect(&rows(&page).first()).to_contain_text("Docs site");
    expect(&rows(&page).nth(1))
        .not()
        .to_contain_text("Sample app");
    expect(&page.get_by_text("agent slots in use")).to_have_count(0);
}

/// The window of the last task while the limit of the app is switched off.
#[track_caller]
fn open_without_queue(line: &Value) -> Page {
    let page = open_with(&json!({
        "line": line,
        "agents": { "maxConcurrentSessionsEnabled": false },
    }));
    open_third(&page);
    page
}

fn no_queue_no_reason() {
    let page = open_without_queue(&app_line());
    expect(&title(&page)).to_have_text("2 tasks ahead");
    expect(&reason(&page)).to_have_count(0);
    let any_reason = pattern("agents? runs? at a time", "");
    expect(&page.get_by_text(any_reason)).to_have_count(0);
}

fn no_queue_but_a_column_limit() {
    let page = open_without_queue(&column_line());
    expect(&reason(&page)).to_have_text(COLUMN_REASON);
}

fn reason_opens_settings() {
    let page = open_window(&app_line());
    reason(&page).click();
    expect(&page.get_by_test_id("settings-panel")).to_be_visible();
    expect(&page.get_by_test_id("settings-card-agent-queue")).to_be_visible();
}

fn reason_opens_manager() {
    let page = open_window(&column_line());
    reason(&page).click();
    expect(&manager(&page)).to_be_visible();
    expect(&page.get_by_test_id("queued-placeholder")).to_be_visible();
}

fn task_starts() {
    let page = open_window(&column_line());
    page.evaluate(
        "() => {
          window.__mockFireStatus('sess-third', {
            id: 'sess-third', taskId: 'task-third', projectId: 'proj-limit', pid: 4242, status: 'running', shell: 'bash',
            cwd: '/mock/sample-app', startedAt: new Date().toISOString(), exitCode: null,
          });
        }",
    );
    expect(&page.get_by_test_id("queued-placeholder")).to_have_count(0);
    let terminal = page
        .get_by_test_id("task-detail-dialog")
        .get_by_test_id("terminal-tab-container");
    expect(&terminal).to_be_visible();
}

fn changes_beside_the_line() {
    let page = open_window(&column_line());
    let divider = page.get_by_test_id("task-detail-split-divider");
    expect(&divider).to_have_count(0);
    page.get_by_test_id("changes-toggle").click();
    expect(&divider).to_be_visible();
    expect(&title(&page)).to_have_text("1 task ahead");
}

fn row_opens_its_task() {
    let page = open_window(&column_line());
    rows(&page).nth(1).click();
    expect(&title(&page).having_text("Next in line")).to_be_visible();
}

fn row_of_a_deleted_task() {
    let page = open_window(&column_line());
    // Only the board knows. The line keeps its row until the core sends the next one.
    page.evaluate(
        "() => {
          window.__zustandStores.board.setState((state) => ({
            tasks: state.tasks.filter((task) => task.id !== 'task-second'),
          }));
        }",
    );
    expect(&card(&page, SECOND)).to_have_count(0);

    let windows = page.get_by_test_id("task-detail-dialog");
    rows(&page).nth(1).click();
    settle_frames(&page, 2);
    expect(&windows).to_have_count(1);
    // The other row does open its task, so the click before it was heard too.
    rows(&page).first().click();
    expect(&windows).to_have_count(2);
    settle_frames(&page, 2);
    expect(&windows).to_have_count(2);
}

/// An agent that starts anew in its place has no session for a moment. It has nothing to ask yet.
fn restart_keeps_its_slot() {
    let mut holder = running();
    holder["sessionId"] = Value::Null;
    let page = open_window(&line_behind(&holder, &[second(), third()]));
    let holder = rows(&page).first();
    expect(&holder).to_contain_text("Migrate settings");
    expect(&holder.get_by_role(&Role::named("img", "Working"))).to_be_visible();
    expect(&holder.get_by_role(&Role::named("img", "Needs you"))).to_have_count(0);
    expect(&holder)
        .not()
        .to_have_class(pattern("border-attention", ""));
}

fn renamed_task() {
    let page = open_window(&column_line());
    let row = rows(&page).nth(1);
    expect(&row).to_contain_text(SECOND);
    rename_second(&page);
    expect(&row).to_contain_text("Add Excel export");
    expect(&row).not().to_contain_text(SECOND);
    // The other rows take their titles from the board too, and nothing changed there.
    expect(&rows(&page).first()).to_contain_text("Migrate settings");
    expect(&own_line_row(&page)).to_contain_text(THIRD);
}

fn task_of_another_board() {
    let page = open_window(&app_line());
    let other = rows(&page).first();
    expect(&other).to_contain_text("Update the pricing page");
    // A new title on this board reaches the row of its own task, and no other.
    rename_second(&page);
    expect(&rows(&page).nth(1)).to_contain_text("Add Excel export");
    expect(&other).to_contain_text("Update the pricing page");
}

fn long_line() {
    let mut waiting: Vec<Value> = (0..12)
        .map(|index| {
            let title = format!("Waiting task {}", index + 1);
            waiter(&format!("other-{index}"), 500 + index, &title)
        })
        .collect();
    waiting.extend([second(), third()]);
    let page = open(&line_behind(&running(), &waiting));
    page.set_viewport_size(WINDOW_FLOOR.0, WINDOW_FLOOR.1);
    open_third(&page);

    expect(&title(&page)).to_have_text("13 tasks ahead");
    expect(&count(&page)).to_have_text("14 of 14");
    let line = page.get_by_test_id("queue-line");
    poll(|| line.evaluate("(line) => line.scrollHeight > line.clientHeight")).to_be(true);
    expect(&reason(&page)).to_be_in_viewport();
    expect(&context_bar(&page)).to_be_in_viewport_by(1.0);
}

fn title_stays() {
    let page = open_window(&column_line());
    let before = title(&page).bounding_box().y;
    push_line(&page, &shorter_line());
    expect(&title(&page)).to_have_text("Next in line");
    let after = title(&page).bounding_box().y;
    assert!(
        (after - before).abs() < 2.0,
        "the title went from {before} to {after}"
    );
}

fn own_model_and_effort() {
    let page = open_with(&json!({
        "line": column_line(),
        "task": { "model_override": "model-alpha", "effort_override": "high" },
    }));
    open_third(&page);
    let bar = context_bar(&page);
    expect(&model(&bar)).to_have_text("model-alpha");
    expect(&effort(&bar)).to_have_text("high");
    let tip = "Pause this task to change it";
    expect(&model(&bar)).to_have_accessible_description(tip);
    expect(&effort(&bar)).to_have_accessible_description(tip);
}

fn board_profile() {
    let page = open_with(&json!({
        "line": column_line(),
        "task": { "profile_id": "profile-release" },
    }));
    page.evaluate(
        "() => window.__zustandStores.board.getState()
          .saveBoardProfiles([{ id: 'profile-release', name: 'Release train', columns: {} }])",
    );
    open_third(&page);
    let bar = context_bar(&page);
    expect(&bar).to_contain_text("Release train");
    expect(&bar).to_contain_text("Claude Code");
}

fn defaults_of_the_project() {
    let page = open_with(&json!({
        "line": column_line(),
        "project": { "default_model": "model-default", "default_effort": "low" },
    }));
    open_third(&page);
    let bar = context_bar(&page);
    expect(&model(&bar)).to_have_text("model-default");
    expect(&effort(&bar)).to_have_text("low");
}

fn no_defaults_for_another_project() {
    let task = docs_waiter("remote", 430, "Audit docs");
    let page = open_with(&json!({
        "line": { "columns": [], "global": [task] },
        "rows": [monitor_row(&task, "queued")],
        "hasDocs": true,
        "project": { "default_model": "model-default", "default_effort": "low" },
    }));
    let layer = open_in_monitor(&page, "sess-remote");
    let bar = layer.get_by_test_id("queued-context-bar");
    expect(&bar).to_be_visible();
    expect(&model(&bar)).to_have_count(0);
    expect(&effort(&bar)).to_have_count(0);
}

/// Whether a row can be pressed shows in the element it is.
#[track_caller]
fn expect_no_button(row: &Locator) {
    let tag = row.evaluate("(row) => row.tagName");
    assert_ne!(tag, "BUTTON", "the row is a button");
}

/// The buttons of the line with these words.
fn buttons_named(page: &Page, words: &str) -> Locator {
    page.get_by_test_id("queue-line")
        .get_by_role(&Role::named("button", pattern(words, "")))
}

/// A Command Terminal takes a place too. It is no task, so it has no title and no number.
fn command_terminal() {
    let mut terminal = waiter("terminal", 0, "");
    terminal["title"] = Value::Null;
    terminal["displayId"] = Value::Null;
    let page = open_window(&line_behind(&running(), &[terminal, second(), third()]));
    let row = rows(&page).having_text("Command Terminal");
    expect(&row).to_have_count(1);
    expect_no_button(&row);
    expect(&buttons_named(&page, "Command Terminal")).to_have_count(0);

    row.click();
    expect(&page.get_by_test_id("queued-placeholder")).to_be_visible();
    expect(&title(&page)).to_have_text("2 tasks ahead");
}

fn own_row() {
    let page = open_window(&column_line());
    let row = own_line_row(&page);
    expect_no_button(&row);
    expect(&buttons_named(&page, THIRD)).to_have_count(0);
    row.click();
    expect(&title(&page)).to_have_text("1 task ahead");
    expect(&row).to_contain_text(THIRD);
}

fn no_place() {
    let page = open_window(&json!({ "columns": [], "global": [] }));
    expect(&title(&page)).to_have_text("Queued");
    expect(&count(&page)).to_have_count(0);
    expect(&reason(&page)).to_have_count(0);
}

fn row_names_another_project() {
    let waiting = [pricing_page(), second(), third()];
    let page = open_window(&line_behind(&running(), &waiting));
    let row = |words: &str| rows(&page).having_text(words);
    expect(&row("Update the pricing page")).to_contain_text("Docs site");
    expect(&row(SECOND)).not().to_contain_text("Sample app");
    expect(&own_line_row(&page))
        .not()
        .to_contain_text("Sample app");
    expect(&row("Migrate settings"))
        .not()
        .to_contain_text("Sample app");
}
