//! The Agent Monitor, which lists the sessions of all projects while one board is open. Without these a session is missing or shown in
//! a wrong state, a filter cannot be taken back, or one terminal is drawn in two windows that both change its size.
use kangentic_browser_page::Media;
use serde_json::{Value, json};

use crate::app::{
    WINDOW, computed_color, fill, load_app, mock_page, open_app, page_now, settle_frames,
};
use crate::expect::{expect, poll};
use crate::locator::{Click, Find, Locator, Role, pattern};
use crate::monitor_writes::open_monitor;
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;
use crate::terminal::ensure_command_terminal;

pub const FILE: File = File::free(&[
    (
        "agent monitor > the default monitor seed: its cards, strips, peeks, footers and summary tiles",
        default_cards,
    ),
    (
        "agent monitor > the state mark carries the engine's reason as its tip, on the slot that takes the pointer",
        reason_in_the_tip,
    ),
    (
        "agent monitor > a stopped card wears the board card's pennant here too, and has no tip",
        stopped_card,
    ),
    (
        "agent monitor > the footer says Starting, Queued or Paused as the board card does, and a parked card draws no mark",
        footer_words,
    ),
    (
        "agent monitor > the card follows compact density, the Ticket Numbers setting and the browser globe, as the board card does",
        card_settings,
    ),
    (
        "agent monitor > the table names the workflow and the automations, and speaks the Column Manager's labels",
        table_words,
    ),
    (
        "agent monitor > the table's Activity column: the mark in the cell, a clock chip only on a wait, columns that step out as it narrows",
        activity_column,
    ),
    (
        "agent monitor > the detached monitor loads the agent list, so its table speaks each agent's own labels",
        detached_labels,
    ),
    (
        "agent monitor > a live peek push patches one card without refetching the snapshot",
        live_peek,
    ),
    (
        "agent monitor > the peek keeps a fixed height as output arrives, so cards never resize",
        peek_height,
    ),
    (
        "agent monitor > a new message keeps the height of its card, and the cards after it stay where they are",
        message_height,
    ),
    (
        "agent monitor > a peek longer than the card shows keeps the NEWEST lines",
        newest_lines,
    ),
    (
        "agent monitor > the peek follows card density, the same setting the board card uses, not label presence",
        peek_density,
    ),
    (
        "agent monitor > the card slot follows Card Preview: the latest message, recent messages, the description, and the peek",
        card_preview,
    ),
    (
        "agent monitor > a suspended row with no description keeps its peek sampled after it gains a trail",
        suspended_peek,
    ),
    (
        "agent monitor > the footer model name falls back to a bare \"-\", never a derived agent display name",
        unknown_model,
    ),
    (
        "agent monitor > opens from the keybinding and closes via Projects and Escape",
        opens_and_closes,
    ),
    (
        "agent monitor > a state change re-buckets a card under a labelled separator",
        moves_to_idle,
    ),
    (
        "agent monitor > live only removes paused sessions, and the text filter narrows by title",
        live_only_and_text,
    ),
    (
        "agent monitor > the Projects filter scopes the list and the tiles, and never narrows its own options",
        project_filter,
    ),
    (
        "agent monitor > unchecking one of two selected projects removes only that project from the filter",
        uncheck_one_project,
    ),
    (
        "agent monitor > the trigger text intersects the filter with representable projects, not a raw count",
        gone_project_in_filter,
    ),
    (
        "agent monitor > the Projects control stays reachable with only one project, reading singular \"1 of 1 project\"",
        filter_with_one_project,
    ),
    (
        "agent monitor > a persisted Projects filter with zero sessions anywhere hides the control entirely",
        filter_without_sessions,
    ),
    (
        "agent monitor > a persisted project filter is honoured on boot, and stale ids reconcile away",
        saved_filter,
    ),
    (
        "agent monitor > with filters that match nothing, both filters can still be taken back",
        filters_that_match_nothing,
    ),
    (
        "agent monitor > clicking a Projects option leaves an open monitor detail window alone",
        filter_beside_a_window,
    ),
    (
        "agent monitor > each layout renders its own presentation, not just a changed attribute",
        three_layouts,
    ),
    (
        "agent monitor > the chosen view survives closing and reopening the monitor",
        view_survives,
    ),
    (
        "agent monitor > closing every detail saves an empty layout, so nothing comes back",
        empty_layout_saved,
    ),
    (
        "agent monitor > a saved layout restores its detail when the monitor opens with nothing open",
        layout_restored,
    ),
    (
        "agent monitor > the restore does NOT steal a task the board already has open",
        restore_steals_nothing,
    ),
    (
        "agent monitor > clicking a row opens the detail IN the monitor, which stays open behind it",
        opens_in_the_monitor,
    ),
    (
        "agent monitor > the same task cannot be open twice, and the board takes it back",
        never_open_twice,
    ),
    (
        "agent monitor > a monitor-hosted detail claims its session, so only one xterm owns the PTY",
        claims_its_session,
    ),
    (
        "agent monitor > a monitor task detail does not refetch its bundle per activity tick",
        no_refetch,
    ),
    (
        "agent monitor > closing the monitor with a detail open releases the claim (no starved panel)",
        close_releases_the_claim,
    ),
    (
        "agent monitor > Escape closes a detail open over the monitor before the monitor",
        escape_order,
    ),
    (
        "agent monitor > a dismissed detail can be reopened, even after the monitor was closed in between",
        reopen_after_dismiss,
    ),
    (
        "agent monitor > the bottom panel yields its terminal to a detail hosted in another renderer",
        bottom_panel_yields,
    ),
    (
        "agent monitor > a click on the monitor dismisses ITS window and leaves the board's alone",
        dismisses_its_own_window,
    ),
    (
        "agent monitor > right-clicking a row offers Open on board as the explicit override",
        open_on_board,
    ),
    (
        "agent monitor > opening the monitor hides the Command Terminal layer rather than opening behind it",
        hides_the_command_terminal,
    ),
    (
        "agent monitor > the card grid actually adds columns at a wide width and collapses when narrow",
        columns_of_cards,
    ),
    (
        "agent monitor > shows a zero-state when no agents are running anywhere",
        no_agents,
    ),
    (
        "agent monitor > the Active tile freezes its ring when no agent is working",
        ring_stands_still,
    ),
    (
        "agent monitor > the Active tile keeps its ring rotating while an agent is working",
        ring_rotates,
    ),
    (
        "agent monitor: the list row slice > the list row slice: a workflow row closes with its workflow name and a plain row closes with none",
        workflow_in_the_list,
    ),
    (
        "agent monitor: the list row slice > the list row shows its ticket number only while the Ticket Numbers setting is on",
        number_in_the_list,
    ),
    (
        "agent monitor: the table columns > the table Task cell shows its ticket number only while the Ticket Numbers setting is on",
        number_in_the_table,
    ),
    (
        "agent monitor: the table columns > the table Model column maps a raw id through its own agent display names and leaves any other raw",
        model_names,
    ),
    (
        "agent monitor: held tasks in the list and the table > a held workflow row in the list shows both slices, the held one first, and a workflow row that is not held shows only its own",
        held_in_the_list,
    ),
    (
        "agent monitor: held tasks in the list and the table > a held workflow row's card keeps both strips, the held one over the workflow's",
        held_card,
    ),
    (
        "agent monitor: held tasks in the list and the table > the Automations header sorts held tasks first and keeps the Command Terminal last in both directions",
        sort_by_automations,
    ),
    (
        "agent monitor: held tasks in the list and the table > the table Automations cell reads On, a Paused chip and a bare dash for a Command Terminal",
        automations_cell,
    ),
    (
        "agent monitor: the Activity line over time and by sort > the table's Activity cell names a tool after the settle time, ticks on the minute, and sorts waits, working, finished",
        activity_over_time,
    ),
    (
        "agent monitor: the Activity line over time and by sort > the list row prints the Activity line, and a card with no reason carries the line as its glyph tip",
        activity_line_in_the_list,
    ),
]);

/// What the longest cases may take, in milliseconds.
const TIME: u64 = 45_000;

const ALPHA: &str = "proj-monitor-a";
const BETA: &str = "proj-monitor-b";
/// The tasks of `WORKING` and `OTHER`, as a window names them.
const TASK_A: &str = "proj-monitor-a:task-a";
const TASK_B: &str = "proj-monitor-b:task-b";

/// The sessions of the seed. `OTHER` and the terminal are of the project that is not open.
const WORKING: &str = "sess-working";
const OTHER: &str = "sess-other-project";
const PAUSED: &str = "sess-paused";
const TERMINAL: &str = "sess-command-terminal";
const WORKING_TITLE: &str = "Fix PTY capture race";

/// The minute 2026-06-01T12:00Z. A case with a clock starts five seconds later, so that 60 seconds more cross one minute, and the 11
/// seconds before cross none.
const NOON: i64 = 1_780_315_200_000;

fn seed(setup: &Value) -> String {
    let setup = setup.to_string();
    fill(include_str!("seeds/agent_monitor.js"), &[("SETUP", &setup)])
}

/// The app with the board open. With a clock the page begins at that date.
#[track_caller]
fn launch(setup: &Value, clock: Option<i64>) -> Page {
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = mock_page(&how, &[], &[]);
    if clock.is_some() {
        page.install_clock(clock);
    }
    // The dates of the seed are of that clock too.
    page.add_init_script(&seed(setup));
    load_app(&page);
    page.wait_for_selector("text=Kangentic", 15_000);
    page
}

#[track_caller]
fn launch_plain() -> Page {
    launch(&json!({}), None)
}

/// The app with the monitor open. The head of the seed says what a setup can have.
#[track_caller]
fn open_with(setup: &Value) -> Page {
    let page = launch(setup, None);
    open_monitor(&page);
    page
}

#[track_caller]
fn open() -> Page {
    open_with(&json!({}))
}

/// All that belongs to a session. The tab in the panel below the board does too.
fn of(page: &Page, session: &str) -> Locator {
    page.locator(&format!(r#"[data-session-id="{session}"]"#))
}

fn cards(page: &Page) -> Locator {
    page.get_by_test_id("monitor-card")
}

fn card(page: &Page, session: &str) -> Locator {
    page.locator(&format!(
        r#"[data-testid="monitor-card"][data-session-id="{session}"]"#
    ))
}

fn mark(page: &Page, session: &str) -> Locator {
    page.get_by_test_id("monitor-page")
        .locator(&format!(r#"[data-session-id="{session}"] svg[data-mark]"#))
}

fn tip(page: &Page) -> Locator {
    page.get_by_role(&Role::of("tooltip"))
}

/// The number on one of the tiles above the list.
fn tile(page: &Page, name: &str) -> Locator {
    page.get_by_test_id(&format!("monitor-summary-{name}-value"))
}

#[track_caller]
fn show(page: &Page, layout: &str) {
    page.get_by_test_id(&format!("monitor-layout-{layout}"))
        .click();
}

fn table_rows(page: &Page) -> Locator {
    page.get_by_test_id("monitor-table-row")
}

fn header(page: &Page, column: &str) -> Locator {
    page.locator(&format!(r#"th[data-column-key="{column}"]"#))
}

/// A cell of the table. Its place is read from the head of its own table, because a column can be left out.
#[track_caller]
fn cell(page: &Page, session: &str, column: &str) -> Locator {
    let row = page.locator(&format!(
        r#"[data-testid="monitor-table-row"][data-row-id="{session}"]"#
    ));
    row.wait_visible(10_000);
    let place = row.evaluate_with(
        "(row, column) => [...row.closest('table').querySelectorAll('th[data-column-key]')]
          .findIndex((header) => header.dataset.columnKey === column)",
        column,
    );
    let place = place.as_u64().and_then(|place| usize::try_from(place).ok());
    assert!(place.is_some(), "no \"{column}\" column in the table");
    row.locator("td").nth(place.unwrap_or_default())
}

#[track_caller]
fn activity(page: &Page, session: &str) -> Locator {
    cell(page, session, "activity").get_by_test_id("monitor-table-activity")
}

/// The sessions of the table from the top down.
#[track_caller]
fn row_order(page: &Page) -> Value {
    table_rows(page).evaluate_all("(rows) => rows.map((row) => row.getAttribute('data-row-id'))")
}

/// Writes a setting the way the settings do.
#[track_caller]
fn set_config(page: &Page, change: Value) {
    page.evaluate_with(
        "(change) => window.__zustandStores.config.getState().updateConfig(change)",
        change,
    );
}

/// Sends all rows again, with other fields for some of them, by their session.
#[track_caller]
fn change_rows(page: &Page, patches: Value) {
    page.evaluate_with(
        "(patches) => {
          const rows = window.__mockMonitorRows;
          window.__mockFireMonitorChanged(rows.map((row) => ({ ...row, ...patches[row.sessionId] })));
        }",
        patches,
    );
}

/// Sends new last lines of terminals, by their session.
#[track_caller]
fn fire_peek(page: &Page, lines: Value) {
    page.evaluate_with("(lines) => { window.__mockFireMonitorPeek(lines); }", lines);
}

/// Sends what an agent has said, each with its time.
#[track_caller]
fn fire_messages(page: &Page, session: &str, messages: &[(usize, &str)]) {
    page.evaluate_with(
        "([session, messages]) => {
          const entries = messages.map(([ts, text]) => ({ uuid: 'm' + ts, ts, text }));
          window.__mockFireMessageTrail(session, entries);
        }",
        json!([session, messages]),
    );
}

/// Sends what an agent does: its session, the state, the reason, the project and the task.
#[track_caller]
fn fire_activity(page: &Page, activity: Value) {
    page.evaluate_with(
        "(activity) => { window.__mockFireActivity(...activity); }",
        activity,
    );
}

/// The sessions whose terminal lines the page asked for last.
#[track_caller]
fn wanted_peeks(page: &Page) -> Option<Vec<String>> {
    page.read(
        "() => window.electronAPI.monitor.__peekWantedCalls.at(-1)",
        (),
    )
}

#[track_caller]
fn is_peek_wanted(page: &Page, session: &str) -> Option<bool> {
    wanted_peeks(page).map(|wanted| wanted.iter().any(|one| one == session))
}

#[track_caller]
fn expect_wanted_peeks(page: &Page, count: usize) {
    poll(|| wanted_peeks(page).map(|wanted| wanted.len())).to_be(Some(count));
}

fn project_button(page: &Page) -> Locator {
    page.get_by_test_id("monitor-project-filter")
        .locator("button")
}

fn project_option(page: &Page, project: &str) -> Locator {
    page.get_by_test_id(&format!("filter-option-projects-{project}"))
}

#[track_caller]
fn clear_projects(page: &Page) {
    page.get_by_test_id("filter-menu-projects")
        .get_by_text("Clear")
        .click();
}

/// Opens the window of a task from its card.
#[track_caller]
fn open_detail(page: &Page, session: &str) {
    of(page, session)
        .get_by_test_id("monitor-card-title")
        .click();
}

fn monitor_windows(page: &Page) -> Locator {
    page.locator(r#"#monitor-detail-layer-root [data-testid^="window-frame-"]"#)
}

#[track_caller]
fn expect_monitor_windows(page: &Page, count: usize) {
    poll(|| monitor_windows(page).count())
        .timeout(10_000)
        .to_be(count);
}

/// Clicks where the monitor has nothing, which closes its window.
#[track_caller]
fn click_beside(page: &Page) {
    page.get_by_test_id("monitor-scroll").click_with(Click {
        position: Some((8.0, 8.0)),
        ..Click::default()
    });
}

#[track_caller]
fn back_to_projects(page: &Page) {
    page.get_by_test_id("app-rail-projects").click();
    page.get_by_test_id("monitor-page").wait_hidden(10_000);
}

/// `board` or `monitor`, whichever the core has down as the place of a task's window.
#[track_caller]
fn owner(page: &Page, task: &str) -> Value {
    page.evaluate_with(
        "(task) => window.electronAPI.taskDetailOwnership.__owners[task]?.host",
        task,
    )
}

#[track_caller]
fn expect_owner(page: &Page, task: &str, wanted: &str) {
    poll(|| owner(page, task)).timeout(10_000).to_be(wanted);
}

/// Waits until a window has taken the terminals of just these sessions. The panel below the board draws none of those. The mock has
/// no real terminal whose size two windows could change, so this is what can be seen.
#[track_caller]
fn expect_claimed(page: &Page, sessions: &[&str]) {
    let claimed =
        || page.evaluate("() => window.__zustandStores.session.getState().dialogSessionIds");
    poll(claimed).timeout(10_000).to_be(json!(sessions));
}

/// Waits until the windows of just these tasks are saved.
#[track_caller]
fn expect_saved(page: &Page, tasks: &[&str]) {
    let saved = || {
        page.evaluate(
            "async () => ((await window.electronAPI.config.get()).monitorWorkspace?.windows ?? [])
              .map((entry) => entry.taskId)",
        )
    };
    poll(saved).timeout(10_000).to_be(json!(tasks));
}

/// Waits until what was just asked for is drawn, and no animation that has an end still runs.
#[track_caller]
fn let_it_settle(page: &Page) {
    settle_frames(page, 2);
    let running = || {
        page.evaluate(
            "() => document.getAnimations().filter((animation) => animation.playState === 'running'
              && animation.effect?.getComputedTiming().iterations !== Infinity).length",
        )
    };
    poll(running).to_be(0);
    settle_frames(page, 2);
}

/// The title of the first card can be cut, so its tip has all of it.
#[track_caller]
fn expect_title_in_tip(page: &Page, title: &Locator) {
    title.hover();
    // A tip that repeats the words of its element is no description, so it is read by its attribute.
    let tip = page.locator("[data-tooltip]");
    expect(&tip).to_have_text(WORKING_TITLE);
    page.mouse_move(0.0, 0.0);
    expect(&tip).to_have_count(0);
}

/// The two parts are both in the card, in this order.
#[track_caller]
fn expect_order_in(card: &Locator, parts: [&str; 2]) {
    let seen = card.evaluate_with(
        "(card, parts) => [...card.querySelectorAll('[data-testid]')]
          .map((element) => element.dataset.testid).filter((id) => parts.includes(id))",
        parts,
    );
    assert_eq!(seen, json!(parts));
}

fn default_cards() {
    set_timeout(TIME);
    let page = open();

    // Also the sessions of the project that is not open. Its name is above the group and on the card.
    expect(&cards(&page)).to_have_count(4);
    expect(&of(&page, OTHER)).to_be_visible();
    let groups = page.get_by_test_id("monitor-group-header");
    expect(&groups.having_text("Monitor Beta")).to_be_visible();
    expect(&of(&page, OTHER).get_by_test_id("monitor-card-project"))
        .to_contain_text("Monitor Beta");
    // Two Command Terminals differ by their number.
    expect(&of(&page, TERMINAL).get_by_test_id("monitor-card-title"))
        .to_have_text("Command Terminal 2");

    // What the terminal says is on a task's card and on that of a Command Terminal. The mark tells them apart.
    expect(&of(&page, WORKING).get_by_test_id("monitor-card-peek"))
        .to_contain_text("npm run typecheck");
    expect(&of(&page, TERMINAL).get_by_test_id("monitor-card-peek"))
        .to_contain_text("nothing to commit");
    expect(&mark(&page, WORKING)).to_have_attribute("data-mark", "agent-working");
    expect(&mark(&page, TERMINAL)).to_have_attribute("data-mark", "terminal-working");

    // The strip has the project on its left and the column as the mark of the steps.
    let strip = of(&page, WORKING).get_by_test_id("monitor-card-strip");
    expect(&strip.get_by_test_id("monitor-card-project")).to_contain_text("Monitor Alpha");
    let step = strip.get_by_test_id("workflow-step-marker");
    expect(&step).to_have_attribute("data-step-state", "current");
    expect(&step).to_have_accessible_name("Testing: now");
    expect(&strip.get_by_test_id("monitor-card-workflow")).to_have_count(0);
    expect(&strip.get_by_test_id("monitor-card-branch")).to_have_count(0);
    let strip = of(&page, OTHER).get_by_test_id("monitor-card-strip");
    expect(&strip.get_by_test_id("monitor-card-workflow")).to_contain_text("Launch week");
    // A Command Terminal is in no column, so its branch stands there.
    let strip = of(&page, TERMINAL).get_by_test_id("monitor-card-strip");
    expect(&strip.get_by_test_id("monitor-card-project")).to_contain_text("Monitor Beta");
    expect(&strip.get_by_test_id("monitor-card-branch")).to_contain_text("main");
    expect(&strip.get_by_test_id("workflow-step-track")).to_have_count(0);
    expect(&page.get_by_test_id("monitor-card-origin")).to_have_count(0);
    expect(&page.get_by_test_id("monitor-card-activity")).to_have_count(0);

    // Without any output there is no empty box.
    expect(&of(&page, PAUSED).get_by_test_id("monitor-card-peek")).to_have_count(0);
    expect(&of(&page, OTHER).get_by_test_id("monitor-card-peek")).to_have_count(0);

    let footer = of(&page, WORKING).get_by_test_id("monitor-card-usage");
    expect(&footer).to_be_visible();
    expect(&footer).to_have_class(pattern("border-t", ""));

    // A context that nobody knows is no 0%. Only the number is read, because the name of the model can be "-" too.
    for session in [OTHER, TERMINAL] {
        let unknown = of(&page, session).get_by_test_id("monitor-card-usage");
        expect(&unknown.get_by_test_id("monitor-card-usage-percent")).to_have_text("-");
        expect(&unknown).to_have_attribute("data-context-window", "unknown");
    }
    expect(&footer.get_by_test_id("monitor-card-usage-percent")).to_have_text("62%");
    expect(&footer)
        .not()
        .to_have_attribute("data-context-window", "unknown");

    let summary = |name: &str| page.get_by_test_id(&format!("monitor-summary-{name}"));
    expect(&summary("needs-you")).to_have_accessible_description(
        "Agents waiting on a response from you, across every project in view",
    );
    expect(&summary("working")).to_have_accessible_description(
        "Agents actively running right now, across every project in view",
    );
    expect(&summary("idle")).to_have_accessible_description(
        "Sessions you paused, plus any queued waiting for a free slot",
    );
    expect(&summary("projects"))
        .to_have_accessible_description("Projects in view with at least one live session");
}

fn reason_in_the_tip() {
    let page = open();
    let reason =
        json!({ "kind": "permission", "since": page_now() - 60_000, "waitKind": "approval" });
    change_rows(
        &page,
        json!({ WORKING: { "activity": "permission", "activityReason": reason } }),
    );
    let mark = mark(&page, WORKING);
    expect(&mark).to_have_attribute("data-mark", "agent-approval");
    // The mark itself takes no pointer, what it lies in does.
    let slot = mark.locator("xpath=..");
    expect(&slot).to_have_css("pointer-events", "auto");
    expect(&mark).to_have_css("pointer-events", "none");
    // The reason is its name, so a description would say the same words twice.
    expect(&mark).to_have_accessible_name(pattern("^Waiting for your approval for ", ""));
    expect(&slot).to_have_accessible_description("");
    slot.hover();
    expect(&tip(&page).having_text("Waiting for your approval for")).to_be_visible();
}

fn stopped_card() {
    let page = open();
    let reason = json!({ "kind": "idle", "since": page_now() - 60_000, "stopped": true });
    change_rows(
        &page,
        json!({ WORKING: { "activity": "idle", "activityReason": reason } }),
    );
    let mark = mark(&page, WORKING);
    expect(&mark).to_have_attribute("data-mark", "agent-stopped");
    expect(&mark).to_have_accessible_name("Stopped");
    mark.locator("xpath=..").hover();
    expect(&tip(&page)).to_have_count(0);

    show(&page, "table");
    let mark = table_rows(&page)
        .having_text(WORKING_TITLE)
        .locator("svg[data-mark]");
    expect(&mark).to_have_attribute("data-mark", "agent-stopped");
    expect(&mark).to_have_accessible_name("Stopped");
}

fn footer_words() {
    let page = open();
    let parked = of(&page, PAUSED);
    let status = parked.get_by_test_id("monitor-card-status");
    expect(&status).to_have_text("Paused");
    expect(&parked.get_by_label_exactly("Paused")).to_have_count(0);
    expect(&parked.get_by_test_id("monitor-card-usage")).to_have_count(0);

    // Paused by the app after a while, and by the user.
    change_rows(&page, json!({ PAUSED: { "suspendedBy": "auto" } }));
    expect(&status).to_have_text("Paused while idle");
    change_rows(&page, json!({ PAUSED: { "suspendedBy": "user" } }));
    expect(&status).to_have_text("Paused");

    change_rows(
        &page,
        json!({ PAUSED: { "startBlockedReason": "never-started" } }),
    );
    expect(&status).to_have_text("Didn't start");

    change_rows(
        &page,
        json!({ OTHER: { "modelReported": false }, PAUSED: { "status": "queued" } }),
    );
    let footer = of(&page, OTHER).get_by_test_id("monitor-card-usage");
    expect(&footer).to_have_text("Starting agent...");
    expect(&status).to_have_text("Queued...");
    expect(&of(&page, WORKING).get_by_test_id("monitor-card-usage-model")).to_have_text("Opus 5");

    // This agent never names its model, so its card must not say forever that it starts.
    change_rows(
        &page,
        json!({ OTHER: { "agentName": "droid", "modelReported": false } }),
    );
    expect(&footer).to_contain_text("Telemetry: TUI only");
    expect(&footer).not().to_contain_text("Starting agent...");
}

fn card_settings() {
    let page = open();
    change_rows(
        &page,
        json!({ WORKING: {
            "prUrl": "https://github.com/owner/repo/pull/7", "prNumber": 7, "prState": "open",
            "browserRunning": true,
        } }),
    );
    // The mock has the numbers off, the app has them on.
    set_config(&page, json!({ "showTaskNumbers": true }));
    let card = of(&page, WORKING);
    let number = card.get_by_test_id("monitor-card-display-id");
    let pull_request = card.get_by_test_id("monitor-card-pr-link");
    let usage = card.get_by_test_id("monitor-card-usage");
    expect(&number).to_have_text("#142");
    expect(&card.get_by_test_id("monitor-card-browser-alive")).to_be_visible();
    expect(&pull_request).to_be_visible();
    expect(&usage).to_be_visible();
    expect(&page.get_by_test_id("monitor-card-browser-alive")).to_have_count(1);

    set_config(&page, json!({ "cardDensity": "compact" }));
    expect(&usage).to_have_count(0);
    expect(&pull_request).to_have_count(0);

    set_config(&page, json!({ "showTaskNumbers": false }));
    expect(&number).to_have_count(0);
}

fn table_words() {
    let page = open();
    change_rows(&page, json!({ PAUSED: { "automationsDisabled": true } }));
    show(&page, "table");
    expect(&table_rows(&page)).to_have_count(4);
    let head = page.locator("th");
    expect(&head.having_text("Workflow").first()).to_be_visible();
    expect(&head.having_text("Automations").first()).to_be_visible();

    let working = table_rows(&page).having_text(WORKING_TITLE);
    let other = table_rows(&page).having_text("Landing copy pass");
    let paused = table_rows(&page).having_text("Paused work");
    expect(&other.get_by_test_id("monitor-table-workflow")).to_have_text("Launch week");
    expect(&working.get_by_test_id("monitor-table-workflow")).to_have_count(0);
    expect(&paused.get_by_test_id("monitor-table-automations-disabled")).to_have_text("Paused");
    expect(&working.get_by_text_exactly("On")).to_be_visible();
    // The words of the agent and not its ids.
    expect(&working).to_contain_text("Claude Code");
    expect(&working).to_contain_text("Plan (Read-Only)");
    expect(&other).to_contain_text("Auto (Classifier)");
    expect(&paused).to_contain_text("Default");
}

fn activity_column() {
    // One and a half hours ago, which is "1h" at any second of the minute.
    let reason =
        json!({ "kind": "permission", "since": page_now() - 5_400_000, "waitKind": "question" });
    let page = open_with(&json!({
        "patches": { WORKING: { "activity": "permission", "activityReason": reason } },
    }));
    show(&page, "table");
    let header = |column: &str| header(&page, column).first();
    expect(&header("activity")).to_have_text("Activity");
    expect(&page.locator(r#"th[data-column-key="state"]"#)).to_have_count(0);
    expect(&page.locator(r#"th[data-column-key="doing"]"#)).to_have_count(0);

    let waiting = activity(&page, WORKING);
    expect(&waiting).to_have_attribute("data-activity-state", "needs-you");
    expect(&waiting).to_contain_text("Asking you a question");
    expect(&waiting.locator("svg[data-mark]")).to_have_attribute("data-mark", "agent-question");
    let chip = waiting.get_by_test_id("activity-wait-chip");
    expect(&chip).to_have_text("1h");
    assert_eq!(
        chip.evaluate("(chip) => getComputedStyle(chip).color"),
        computed_color(&page, "var(--color-attention)")
    );

    let working = activity(&page, OTHER);
    expect(&working).to_have_attribute("data-activity-state", "working");
    expect(&working).to_contain_text("Thinking");
    expect(&working.get_by_test_id("activity-wait-chip")).to_have_count(0);

    page.set_viewport_size(1440, 1080);
    expect(&header("agent")).to_be_hidden();
    expect(&header("effort")).to_be_hidden();
    expect(&header("workflow")).to_be_visible();

    // The smallest width of the app.
    page.set_viewport_size(964, 700);
    for column in ["workflow", "automations", "model", "permission"] {
        expect(&header(column)).to_be_hidden();
    }
    for column in ["task", "column", "runtime", "context", "activity"] {
        expect(&header(column)).to_be_visible();
    }
    let cut = page
        .locator(r#"[data-testid="monitor-table-activity"] .truncate"#)
        .evaluate_all(
            "(spans) => spans.filter((span) => span.scrollWidth > span.clientWidth + 1)
              .map((span) => span.textContent)",
        );
    assert_eq!(cut, json!([]), "these texts are cut");
}

fn detached_labels() {
    // Only the agent's own list has this label. A window of its own has to load that list itself.
    let permissions = json!([{ "mode": "plan", "label": "Plan (agent wording)" }]);
    let setup = json!({
        "agents": { "claude": { "permissions": permissions } },
        "monitor": { "layout": "table" },
        "isDetached": true,
    });
    let how = Open {
        size: Some((1600, 1000)),
        ..Open::default()
    };
    // Such a window does not draw the name of the app, so nothing waits for that.
    let page = open_app(&how, &[&seed(&setup)]);
    expect(&table_rows(&page).having_text(WORKING_TITLE))
        .timeout(10_000)
        .to_contain_text("Plan (agent wording)");
}

fn live_peek() {
    let page = open();
    // Only the last call counts, because a mount can happen twice.
    let is_subscribed =
        || page.evaluate("() => window.electronAPI.monitor.__peekSubscribeCalls.at(-1)");
    poll(is_subscribed).to_be(true);
    fire_peek(&page, json!({ WORKING: ["npm test", "42 passed"] }));
    expect(&of(&page, WORKING).get_by_test_id("monitor-card-peek")).to_contain_text("42 passed");
    expect(&of(&page, TERMINAL).get_by_test_id("monitor-card-peek"))
        .to_contain_text("nothing to commit");

    // Else the core goes on reading terminals for nobody.
    page.press("Escape");
    page.get_by_test_id("monitor-page").wait_hidden(10_000);
    poll(is_subscribed).to_be(false);
}

fn peek_height() {
    let page = open();
    let card = of(&page, TERMINAL);
    let peek = card.get_by_test_id("monitor-card-peek");
    expect(&peek).to_be_visible();
    let before = peek.bounding_box().height;
    let card_before = card.bounding_box().height;

    fire_peek(&page, json!({ TERMINAL: ["one line only"] }));
    expect(&peek).to_contain_text("one line only");
    let one_line = peek.bounding_box().height;

    fire_peek(&page, json!({ TERMINAL: ["alpha", "bravo", "charlie"] }));
    expect(&peek).to_contain_text("charlie");
    let three_lines = peek.bounding_box().height;
    let card_after = card.bounding_box().height;

    assert!(
        (one_line - before).abs() <= 1.0,
        "{before}, then {one_line} with one line"
    );
    assert!(
        (three_lines - before).abs() <= 1.0,
        "{before}, then {three_lines} with three lines"
    );
    assert!(
        (card_after - card_before).abs() <= 1.0,
        "the card was {card_before} high and is {card_after}"
    );
}

fn message_height() {
    let page = open();
    // The top and the height of each card.
    let places = || -> Vec<(f64, f64)> {
        page.read(
            "() => [...document.querySelectorAll('[data-testid=\"monitor-card\"]')].map((card) => {
              const box = card.getBoundingClientRect();
              return [box.top, box.height];
            })",
            (),
        )
    };
    let trail = of(&page, WORKING).get_by_test_id("monitor-card-trail");
    fire_messages(&page, WORKING, &[(1, "Done.")]);
    expect(&trail).to_contain_text("Done.");
    let before = places();
    let long = "the drain path races with the resize of the terminal. ".repeat(12);
    let long = format!("Here is all I found: {long}");
    fire_messages(&page, WORKING, &[(2, &long)]);
    expect(&trail).to_contain_text("Here is all I found");
    let after = places();

    assert!(before.len() > 1, "only {} cards", before.len());
    assert_eq!(after.len(), before.len());
    for ((top, height), (top_before, height_before)) in after.into_iter().zip(before) {
        assert!(
            (top - top_before).abs() <= 1.0,
            "a card went from {top_before} to {top}"
        );
        assert!(
            (height - height_before).abs() <= 1.0,
            "a card was {height_before} high and is {height}"
        );
    }
}

fn newest_lines() {
    let page = open();
    let peek = of(&page, TERMINAL).get_by_test_id("monitor-card-peek");
    fire_peek(
        &page,
        json!({ TERMINAL: ["line that is too old", "oldest line", "middle line", "newest line"] }),
    );
    expect(&peek).to_contain_text("newest line");
    expect(&peek).not().to_contain_text("line that is too old");
    expect(&peek).to_have_attribute("data-rows", "3");
    expect(&peek).to_contain_text("oldest line");
}

fn peek_density() {
    let page = open();
    let labelled = of(&page, WORKING).get_by_test_id("monitor-card-peek");
    let unlabelled = of(&page, TERMINAL).get_by_test_id("monitor-card-peek");
    expect(&labelled).to_have_attribute("data-rows", "3");
    expect(&unlabelled).to_have_attribute("data-rows", "3");
    expect(&of(&page, WORKING).get_by_text_exactly("bug")).to_be_visible();

    set_config(&page, json!({ "cardDensity": "comfortable" }));
    expect(&labelled).to_have_attribute("data-rows", "5");
    expect(&unlabelled).to_have_attribute("data-rows", "5");

    set_config(&page, json!({ "cardDensity": "compact" }));
    expect(&labelled).to_have_attribute("data-rows", "1");
    expect(&unlabelled).to_have_attribute("data-rows", "1");
}

fn card_preview() {
    let page = open();
    let card = of(&page, WORKING);
    let peek = card.get_by_test_id("monitor-card-peek");
    let terminal_peek = of(&page, TERMINAL).get_by_test_id("monitor-card-peek");
    expect(&peek).to_contain_text("npm run typecheck");

    // Once the agent has said something, its last message takes the place of the terminal lines.
    let said = [
        "Reading the buffer manager.",
        "Found the race in the drain path.",
        "Adding the guard now.",
    ];
    fire_messages(&page, WORKING, &[(1, said[0]), (2, said[1]), (3, said[2])]);
    let trail = card.get_by_test_id("monitor-card-trail");
    let lines = trail.locator("> div > div");
    expect(&trail).to_have_attribute("data-mode", "latest");
    expect(&trail).to_have_attribute("data-lines", "3");
    expect(&lines).to_have_texts(&[said[2]]);
    expect(&lines).to_have_class(pattern("line-clamp-3", ""));
    expect(&peek).to_have_count(0);
    expect(&terminal_peek).to_contain_text("nothing to commit");

    // Both are the same kind of box.
    expect(&trail).to_have_attribute("data-terminal", "true");
    let class = |well: &Locator| well.get_attribute("class").unwrap_or_default();
    let seen = class(&trail);
    assert!(seen.contains("bg-surface-hover/50"), "its class is {seen}");
    let seen = class(&terminal_peek);
    assert!(seen.contains("bg-surface-hover/50"), "its class is {seen}");

    // The core stops reading the terminal that no card shows.
    poll(|| is_peek_wanted(&page, WORKING)).to_be(Some(false));
    poll(|| is_peek_wanted(&page, TERMINAL)).to_be(Some(true));

    set_config(&page, json!({ "cardPreview": "agent-messages" }));
    expect(&trail).to_have_attribute("data-mode", "lines");
    expect(&lines).to_have_texts(&said);

    // The terminal has no description, so it keeps its lines.
    let description = "Fix the PTY capture race in the buffer manager.";
    change_rows(&page, json!({ WORKING: { "description": description } }));
    set_config(&page, json!({ "cardPreview": "description" }));
    expect(&card.get_by_test_id("monitor-card-description"))
        .to_contain_text("Fix the PTY capture race");
    expect(&trail).to_have_count(0);
    expect(&terminal_peek).to_contain_text("nothing to commit");

    set_config(&page, json!({ "cardPreview": "agent-latest-message" }));
    expect(&trail).to_have_attribute("data-mode", "latest");
}

fn suspended_peek() {
    let page = open();
    fire_messages(
        &page,
        PAUSED,
        &[(1, "Should never render: this row is not live.")],
    );
    fire_peek(&page, json!({ PAUSED: ["queued build output"] }));
    let card = of(&page, PAUSED);
    expect(&card.get_by_test_id("monitor-card-peek")).to_contain_text("queued build output");
    expect(&card.get_by_test_id("monitor-card-trail")).to_have_count(0);
    // It has no description, so it shows its terminal, and the core has to go on reading that.
    poll(|| is_peek_wanted(&page, PAUSED)).to_be(Some(true));
}

fn unknown_model() {
    let page = open();
    let now = page.evaluate("() => new Date().toISOString()");
    change_rows(
        &page,
        json!({ PAUSED: { "status": "exited", "exitedAt": now } }),
    );
    let finished = of(&page, PAUSED).get_by_test_id("monitor-card-usage-model");
    expect(&finished).to_have_text("-");
    expect(&finished).not().to_have_text("Claude Code");
    expect(&of(&page, WORKING).get_by_test_id("monitor-card-usage-model")).to_have_text("Opus 5");
}

fn opens_and_closes() {
    let page = launch_plain();
    let overlay = page.get_by_test_id("monitor-page");
    // The core makes its list only while a page has asked for it.
    let calls = |name: &str| page.evaluate_with("(name) => window.electronAPI.monitor[name]", name);

    page.press("Control+Shift+M");
    overlay.wait_visible(10_000);
    poll(|| calls("__subscribeCalls")).to_be(1);
    back_to_projects(&page);
    poll(|| calls("__unsubscribeCalls")).to_be(1);

    page.get_by_test_id("agent-monitor-button").click();
    overlay.wait_visible(10_000);
    poll(|| calls("__subscribeCalls")).to_be(2);
    page.press("Escape");
    overlay.wait_hidden(10_000);
    poll(|| calls("__unsubscribeCalls")).to_be(2);
}

fn moves_to_idle() {
    let page = open();
    page.get_by_test_id("monitor-toolbar")
        .locator("button")
        .having_text("Status")
        .click();
    let first_group = page.get_by_test_id("monitor-group-header").first();
    expect(&first_group).to_contain_text("Active");

    // This comes without a new list, and has to move the row all the same.
    let reason = json!({ "kind": "permission", "since": page_now() - 60_000 });
    fire_activity(
        &page,
        json!([WORKING, "permission", reason, ALPHA, "task-a"]),
    );
    expect(&first_group).to_contain_text("Idle");
    expect(&tile(&page, "needs-you")).to_have_text("1");
    expect(&cards(&page).first()).to_have_attribute("data-session-id", WORKING);
}

fn live_only_and_text() {
    let page = open();
    let cards = cards(&page);
    expect(&cards).to_have_count(4);
    let live_only = page.get_by_test_id("monitor-live-only");
    live_only.click();
    expect(&live_only).to_have_attribute("aria-pressed", "true");
    expect(&cards).to_have_count(3);
    expect(&of(&page, PAUSED)).to_have_count(0);

    live_only.click();
    expect(&live_only).to_have_attribute("aria-pressed", "false");
    expect(&cards).to_have_count(4);

    page.get_by_test_id("monitor-text-filter").fill("Landing");
    expect(&cards).to_have_count(1);
    expect(&of(&page, OTHER)).to_be_visible();
}

fn project_filter() {
    let page = open();
    let cards = cards(&page);
    expect(&cards).to_have_count(4);
    expect(&tile(&page, "projects")).to_have_text("2");

    let button = project_button(&page);
    expect(&button).to_have_text("All projects");
    button.click();
    let menu = page.get_by_test_id("filter-menu-projects");
    expect(&menu).to_be_visible();
    // The menu gets its place once, and the button changes its width with each choice. So their left sides are together.
    let shift = || (menu.bounding_box().x - button.bounding_box().x).abs();
    let seen = shift();
    assert!(seen <= 2.0, "the menu is {seen} beside its button");
    let alpha = project_option(&page, ALPHA);
    let beta = project_option(&page, BETA);
    expect(&alpha).to_contain_text("Monitor Alpha");
    expect(&beta).to_contain_text("Monitor Beta");

    alpha.click();
    expect(&cards).to_have_count(2);
    expect(&button).to_have_text("1 of 2 projects");
    let seen = shift();
    assert!(seen <= 2.0, "the menu is {seen} beside its button now");
    expect(&of(&page, OTHER)).to_have_count(0);
    let visible_count = page.get_by_test_id("monitor-visible-count");
    expect(&visible_count).to_be_visible();
    expect(&visible_count.locator("span").first()).to_have_text("2");
    expect(&tile(&page, "projects")).to_have_text("1");
    expect(&tile(&page, "working")).to_have_text("1");
    expect(&tile(&page, "idle")).to_have_text("1");

    // The other project is still there to be chosen.
    expect(&menu).to_be_visible();
    expect(&beta).to_be_visible();
    expect(&alpha.locator("input")).to_be_checked();
    expect(&beta.locator("input")).not().to_be_checked();

    clear_projects(&page);
    expect(&cards).to_have_count(4);
    expect(&visible_count).to_have_count(0);
    expect(&button).to_have_text("All projects");
    expect(&tile(&page, "projects")).to_have_text("2");
}

fn uncheck_one_project() {
    let page = open();
    let cards = cards(&page);
    let button = project_button(&page);
    button.click();
    let alpha = project_option(&page, ALPHA);
    let beta = project_option(&page, BETA);
    alpha.click();
    expect(&button).to_have_text("1 of 2 projects");
    beta.click();
    expect(&button).to_have_text("2 of 2 projects");
    expect(&cards).to_have_count(4);

    alpha.click();
    expect(&button).to_have_text("1 of 2 projects");
    expect(&alpha.locator("input")).not().to_be_checked();
    expect(&beta.locator("input")).to_be_checked();
    expect(&cards).to_have_count(2);
    expect(&of(&page, OTHER)).to_be_visible();
    expect(&of(&page, TERMINAL)).to_be_visible();
    // The panel below the board has a tab of this session, so only cards are looked at.
    expect(&card(&page, WORKING)).to_have_count(0);
    expect(&card(&page, PAUSED)).to_have_count(0);
}

fn gone_project_in_filter() {
    let page = open();
    let button = project_button(&page);
    expect(&button).to_have_text("All projects");
    page.evaluate_with(
        "(projectFilter) => { window.__zustandStores.monitor.getState().setView({ projectFilter }); }",
        ["proj-gone", ALPHA],
    );
    // The filter has two projects, and only one of them can be shown.
    expect(&button).to_have_text("1 of 2 projects");
}

fn filter_with_one_project() {
    let page = open_with(&json!({ "isAlone": true, "monitor": { "projectFilter": [ALPHA] } }));
    expect(&cards(&page)).to_have_count(1);
    let control = page.get_by_test_id("monitor-project-filter");
    expect(&control).to_be_visible();
    expect(&control.locator("button")).to_have_text("1 of 1 project");

    control.locator("button").click();
    clear_projects(&page);
    expect(&control).to_have_count(0);
}

fn filter_without_sessions() {
    let page = open_with(&json!({
        "isAlone": true, "rowCount": 0, "monitor": { "projectFilter": [ALPHA] },
    }));
    expect(&page.get_by_test_id("monitor-empty")).to_be_visible();
    expect(&page.get_by_test_id("monitor-project-filter")).to_have_count(0);
}

fn saved_filter() {
    let page = open_with(&json!({ "monitor": { "projectFilter": [ALPHA, "proj-gone"] } }));
    let cards = cards(&page);
    expect(&cards).to_have_count(2);
    expect(&of(&page, OTHER)).to_have_count(0);

    // The project that is gone also leaves the settings.
    let saved = || {
        page.evaluate(
            "async () => (await window.electronAPI.config.getGlobal()).monitor?.projectFilter ?? []",
        )
    };
    poll(saved).timeout(10_000).to_be(json!([ALPHA]));

    project_button(&page).click();
    clear_projects(&page);
    expect(&cards).to_have_count(4);
}

fn filters_that_match_nothing() {
    let page = open_with(&json!({ "monitor": { "projectFilter": [ALPHA] } }));
    let cards = cards(&page);
    let text = page.get_by_test_id("monitor-text-filter");
    expect(&cards).to_have_count(2);
    // A title of the other project.
    text.fill("Landing");
    expect(&page.get_by_test_id("monitor-empty-filtered")).to_be_visible();
    expect(&cards).to_have_count(0);

    project_button(&page).click();
    clear_projects(&page);
    expect(&cards).to_have_count(1);
    text.fill("");
    expect(&cards).to_have_count(4);
}

fn filter_beside_a_window() {
    let page = open();
    // Of the project that stays in the list below.
    open_detail(&page, WORKING);
    expect_monitor_windows(&page, 1);

    // The window lies over the toolbar, so it is dragged down once it stands still.
    let title_bar = monitor_windows(&page).get_by_test_id("task-detail-titlebar");
    title_bar.wait_visible(10_000);
    let mut place = title_bar.bounding_box();
    let stands_still = || {
        let last = std::mem::replace(&mut place, title_bar.bounding_box());
        (place.x - last.x).abs() < 1.0 && (place.y - last.y).abs() < 1.0
    };
    poll(stands_still).to_be(true);
    let monitor = page.get_by_test_id("monitor-page").bounding_box();
    let (x, y) = place.middle();
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(
        monitor.x + monitor.width * 0.55,
        monitor.y + monitor.height * 0.8,
        12,
    );
    page.mouse_up();
    expect_monitor_windows(&page, 1);

    // The menu lies outside of the monitor in the page, and a click in it is none beside the window.
    project_button(&page).click();
    project_option(&page, ALPHA).click();
    expect(&cards(&page)).to_have_count(2);
    // A window that closes first plays its animation.
    let_it_settle(&page);
    assert_eq!(monitor_windows(&page).count(), 1);
}

fn three_layouts() {
    let page = open();
    let cards = cards(&page);
    let rows = table_rows(&page);
    let working = card(&page, WORKING);
    expect(&cards).to_have_count(4);
    expect(&rows).to_have_count(0);
    expect(&cards.first())
        .not()
        .to_have_attribute("data-dense", "true");
    expect_wanted_peeks(&page, 4);
    // Only the title has a tip, and not the card.
    expect(&working).to_have_accessible_description("");
    expect_title_in_tip(&page, &working.get_by_test_id("monitor-card-title"));

    // Each of the two groups has a table of its own.
    show(&page, "table");
    expect(&rows).to_have_count(4);
    expect(&cards).to_have_count(0);
    expect(&page.get_by_test_id("monitor-group-header")).to_have_count(2);
    expect(&page.locator("table")).to_have_count(2);
    let head = page.locator("th");
    expect(&head.having_text("Effort").first()).to_be_visible();
    expect(&head.having_text("Permission").first()).to_be_visible();
    // It shows no terminal lines, so the core reads none.
    expect_wanted_peeks(&page, 0);

    show(&page, "list");
    expect(&rows).to_have_count(0);
    expect(&cards.first()).to_have_attribute("data-dense", "true");
    expect(&page.get_by_test_id("monitor-grid")).to_have_attribute("data-columns", "1");
    expect_wanted_peeks(&page, 0);
    expect(&working).to_have_attribute("data-dense", "true");
    expect(&working).to_have_accessible_description("");
    expect_title_in_tip(&page, &working.get_by_text_exactly(WORKING_TITLE));

    // The columns come back, although the window has the same size as before.
    show(&page, "cards");
    expect(&cards.first())
        .not()
        .to_have_attribute("data-dense", "true");
    poll(|| column_count(&page))
        .timeout(10_000)
        .until(|count| *count >= 2);
    expect_wanted_peeks(&page, 4);
}

fn view_survives() {
    let page = open();
    let grid = page.get_by_test_id("monitor-grid");
    show(&page, "table");
    expect(&table_rows(&page)).to_have_count(4);
    expect(&grid).to_have_attribute("data-layout", "table");
    back_to_projects(&page);

    open_monitor(&page);
    expect(&grid).to_have_attribute("data-layout", "table");
    expect(&table_rows(&page)).to_have_count(4);
}

fn empty_layout_saved() {
    let page = open();
    open_detail(&page, WORKING);
    expect_saved(&page, &[TASK_A]);
    page.locator(r#"#monitor-detail-layer-root [data-testid="task-detail-close"]"#)
        .click();
    expect_saved(&page, &[]);
}

fn layout_restored() {
    let page = open_with(&json!({ "hasLayout": true }));
    expect_monitor_windows(&page, 1);
    // Without an owner the task could be opened once more elsewhere.
    expect_owner(&page, TASK_A, "monitor");
}

fn restore_steals_nothing() {
    let page = launch(&json!({ "hasLayout": true }), None);
    page.locator(r#"[data-task-id="task-a"]"#).click();
    expect_owner(&page, TASK_A, "board");

    open_monitor(&page);
    // With the cards there and nothing moving, a window of the saved layout would be there too.
    expect(&cards(&page).first()).to_be_visible();
    let_it_settle(&page);
    assert_eq!(monitor_windows(&page).count(), 0);
    assert_eq!(owner(&page, TASK_A), "board");
}

fn opens_in_the_monitor() {
    let page = open();
    open_detail(&page, OTHER);
    expect_owner(&page, TASK_B, "monitor");
    expect(&page.get_by_test_id("monitor-page")).to_be_visible();
}

fn never_open_twice() {
    let page = open();
    let windows = page.get_by_test_id("task-detail-dialog");
    open_detail(&page, WORKING);
    expect_owner(&page, TASK_A, "monitor");
    open_detail(&page, WORKING);
    poll(|| windows.count()).timeout(10_000).to_be(1_usize);

    // The board may take it back.
    back_to_projects(&page);
    page.locator(r#"[data-task-id="task-a"]"#).click();
    expect_owner(&page, TASK_A, "board");
    poll(|| windows.count()).timeout(10_000).to_be(1_usize);
}

fn claims_its_session() {
    let page = open();
    open_detail(&page, WORKING);
    expect_owner(&page, TASK_A, "monitor");
    expect_claimed(&page, &[WORKING]);
    click_beside(&page);
    expect_claimed(&page, &[]);
}

fn no_refetch() {
    let page = open();
    open_detail(&page, WORKING);
    expect_owner(&page, TASK_A, "monitor");
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(10_000);

    let calls =
        || -> i64 { page.read("() => window.electronAPI.monitor.__getTaskDetailCalls", ()) };
    // The window can still be asking, so this waits until the number stays.
    let mut last = -1;
    let is_stable = || {
        let before = std::mem::replace(&mut last, calls());
        last == before && last > 0
    };
    poll(is_stable).pauses(&[200]).to_be(true);

    // A session that is in the list, or else nothing would change, and of another task.
    for _ in 0..5 {
        let reason = json!({ "kind": "permission", "since": page_now() });
        fire_activity(&page, json!([OTHER, "permission", reason, BETA, "task-b"]));
    }
    // The list has them.
    expect(&tile(&page, "needs-you")).to_have_text("1");
    assert_eq!(calls(), last, "it asked for the task again");
}

fn close_releases_the_claim() {
    let page = open();
    open_detail(&page, WORKING);
    expect_claimed(&page, &[WORKING]);
    // The window goes with the monitor, and the panel below the board needs the terminal.
    back_to_projects(&page);
    expect_claimed(&page, &[]);
    open_monitor(&page);
    expect_claimed(&page, &[WORKING]);
}

fn escape_order() {
    let page = open();
    open_detail(&page, WORKING);
    expect_monitor_windows(&page, 1);
    // It is saved half a second later. Before that, a window that wrongly comes back below could not.
    let saved = || {
        page.evaluate(
            "async () => (await window.electronAPI.config.getGlobal()).monitorWorkspace?.windows.length ?? 0",
        )
    };
    poll(saved).timeout(10_000).to_be(1);
    // Inside a terminal the key belongs to the agent.
    monitor_windows(&page).first().focus();

    page.press("Escape");
    expect_monitor_windows(&page, 0);
    let monitor = page.get_by_test_id("monitor-page");
    expect(&monitor).to_be_visible();
    page.press("Escape");
    monitor.wait_hidden(10_000);

    open_monitor(&page);
    poll(|| monitor_windows(&page).count()).to_be(0_usize);
}

fn reopen_after_dismiss() {
    let page = open();
    open_detail(&page, WORKING);
    expect_monitor_windows(&page, 1);
    back_to_projects(&page);
    open_monitor(&page);
    expect_monitor_windows(&page, 1);

    click_beside(&page);
    expect_monitor_windows(&page, 0);
    // If the core still had the old window down as open, this click would do nothing.
    open_detail(&page, WORKING);
    expect_monitor_windows(&page, 1);
    expect_owner(&page, TASK_A, "monitor");
}

fn bottom_panel_yields() {
    let page = launch_plain();
    let pane = page.get_by_test_id("terminal-session-pane");
    let tab = page.locator(&format!(
        r#"[data-testid="terminal-session-tab"][data-session-id="{WORKING}"]"#
    ));
    pane.wait_visible(10_000);
    tab.wait_visible(10_000);

    let set_owners = |owners: Value| {
        page.evaluate_with(
            "(owners) => { window.__mockSetRemoteDetailOwners(owners); }",
            owners,
        )
    };
    set_owners(json!([{ "projectId": ALPHA, "taskId": "task-a" }]));
    pane.wait_hidden(10_000);
    tab.wait_hidden(10_000);

    set_owners(json!([]));
    tab.wait_visible(10_000);
    pane.wait_visible(10_000);
}

fn dismisses_its_own_window() {
    let page = launch_plain();
    page.locator(r#"[data-task-id="task-a"]"#).click();
    expect_owner(&page, TASK_A, "board");

    open_monitor(&page);
    let board_windows = page.locator(r#"#window-layer-root [data-testid^="window-frame-"]"#);
    assert_eq!(board_windows.count(), 1);
    open_detail(&page, OTHER);
    expect_monitor_windows(&page, 1);

    // The monitor covers the board, so this is no click beside the board's window.
    click_beside(&page);
    expect_monitor_windows(&page, 0);
    assert_eq!(board_windows.count(), 1);
}

fn open_on_board() {
    let page = open();
    of(&page, OTHER).right_click();
    let menu = page.get_by_test_id("monitor-row-menu");
    expect(&menu).to_be_visible();
    // It has all that the menu of a card on the board has.
    let open_on_board = page.get_by_test_id("monitor-menu-open-on-board");
    expect(&open_on_board).to_be_visible();
    expect(&page.get_by_test_id("context-copy-task-id")).to_be_visible();
    expect(&page.get_by_test_id("context-edit-task")).to_be_visible();
    expect(&menu.get_by_text("Move to")).to_be_visible();
    expect(&menu.get_by_text_exactly("Archive")).to_be_visible();
    expect(&menu.get_by_text_exactly("Delete")).to_be_visible();

    open_on_board.click();
    page.get_by_test_id("monitor-page").wait_hidden(10_000);
    let current =
        || page.evaluate("async () => (await window.electronAPI.projects.getCurrent())?.id");
    poll(current).timeout(10_000).to_be(BETA);
}

fn hides_the_command_terminal() {
    let page = launch_plain();
    page.get_by_test_id("board-command-terminal").click();
    ensure_command_terminal(&page);
    let terminal = page.get_by_test_id("command-terminal-window");
    expect(&terminal).to_be_visible();

    open_monitor(&page);
    expect(&terminal).to_have_count(0);
    // The click reaches a card, so nothing lies over the monitor.
    open_detail(&page, WORKING);
    let owned = || {
        page.evaluate("() => Object.keys(window.electronAPI.taskDetailOwnership.__owners).length")
    };
    poll(owned).timeout(10_000).to_be(1);
}

/// How many cards lie side by side.
#[track_caller]
fn column_count(page: &Page) -> u32 {
    let columns = page
        .get_by_test_id("monitor-grid")
        .get_attribute("data-columns");
    columns
        .and_then(|columns| columns.parse().ok())
        .unwrap_or_default()
}

fn columns_of_cards() {
    let page = open();
    poll(|| column_count(&page))
        .timeout(10_000)
        .until(|count| *count >= 2);
    page.set_viewport_size(700, 900);
    poll(|| column_count(&page)).timeout(10_000).to_be(1_u32);
}

fn no_agents() {
    let page = open_with(&json!({ "rowCount": 0 }));
    expect(&page.get_by_test_id("monitor-empty")).to_be_visible();
    expect(&cards(&page)).to_have_count(0);
    expect(&page.get_by_test_id("monitor-summary")).to_have_count(0);
}

/// Looks at what the ring really does, because a class that should stop it can lose to another style.
#[track_caller]
fn expect_ring(setup: &Value, working: &str, animation: &str) {
    let page = launch(setup, None);
    // With less motion asked for, no ring would turn.
    page.emulate_media(&Media {
        reduced_motion: "no-preference".to_owned(),
        ..Media::default()
    });
    open_monitor(&page);
    expect(&tile(&page, "working")).to_have_text(working);
    let ring = page
        .get_by_test_id("monitor-summary-working")
        .locator(r#"[data-mark="agent-working"] .kng-spin"#);
    ring.wait_attached(10_000);
    poll(|| ring.evaluate("(ring) => getComputedStyle(ring).animationName")).to_be(animation);
}

fn ring_stands_still() {
    // One agent that runs and waits for its user, because without any row there are no tiles.
    let waiting = json!({
        "sessionId": "sess-idle-only", "activity": "idle",
        "activityReason": { "kind": "idle", "since": 0 },
    });
    expect_ring(
        &json!({ "rowCount": 1, "patches": { WORKING: waiting } }),
        "0",
        "none",
    );
}

fn ring_rotates() {
    expect_ring(&json!({}), "3", "kng-activity-spin");
}

fn workflow_in_the_list() {
    set_timeout(TIME);
    let page = open_with(&json!({ "isTracked": true }));
    show(&page, "list");
    let row = card(&page, OTHER);
    let slice = row.get_by_test_id("monitor-row-workflow");
    expect(&row).to_have_attribute("data-dense", "true");
    expect(&slice).to_be_visible();
    expect(&slice.get_by_test_id("monitor-row-workflow-name")).to_have_text("Launch week");
    expect(&slice.get_by_test_id("workflow-step-track")).to_be_visible();
    expect(&slice.get_by_test_id("workflow-step-marker"))
        .to_have_attribute("aria-label", "Testing: now");
    expect(&row.get_by_test_id("monitor-row-automations-disabled")).to_have_count(0);

    // The same list draws it for a row with a workflow, so it is missing below for a reason. Steps alone are none.
    expect(&row).to_have_attribute("data-dense", "true");
    expect(&slice).to_be_visible();
    for session in [WORKING, PAUSED] {
        let row = card(&page, session);
        expect(&row).to_have_attribute("data-dense", "true");
        expect(&row.get_by_test_id("monitor-row-workflow")).to_have_count(0);
        expect(&row.get_by_test_id("monitor-row-automations-disabled")).to_have_count(0);
        expect(&row.get_by_test_id("workflow-step-track")).to_have_count(0);
    }
}

fn number_in_the_list() {
    let page = open();
    show(&page, "list");
    let working = card(&page, WORKING);
    expect(&working).to_have_attribute("data-dense", "true");
    let numbers = page.get_by_test_id("monitor-row-display-id");
    set_config(&page, json!({ "showTaskNumbers": false }));
    expect(&numbers).to_have_count(0);

    set_config(&page, json!({ "showTaskNumbers": true }));
    expect(&working.get_by_test_id("monitor-row-display-id")).to_have_text("#142");
    // The Command Terminal has none.
    expect(&numbers).to_have_count(3);
    expect(&card(&page, TERMINAL).get_by_test_id("monitor-row-display-id")).to_have_count(0);

    set_config(&page, json!({ "showTaskNumbers": false }));
    expect(&numbers).to_have_count(0);
}

fn number_in_the_table() {
    let page = open();
    show(&page, "table");
    expect(&table_rows(&page)).to_have_count(4);
    let numbers = page.get_by_test_id("monitor-table-display-id");
    set_config(&page, json!({ "showTaskNumbers": false }));
    expect(&numbers).to_have_count(0);

    set_config(&page, json!({ "showTaskNumbers": true }));
    let task = cell(&page, WORKING, "task");
    expect(&task.get_by_test_id("monitor-table-display-id")).to_have_text("#142");
    // The Command Terminal has none.
    expect(&numbers).to_have_count(3);
    let task = cell(&page, TERMINAL, "task");
    expect(&task.get_by_test_id("monitor-table-display-id")).to_have_count(0);

    set_config(&page, json!({ "showTaskNumbers": false }));
    expect(&numbers).to_have_count(0);
}

fn model_names() {
    // An id with a date at its end would get that date behind its name.
    let known = "claude-test-model-x";
    let unknown = "claude-test-model-y";
    // This takes the place of all the mock has there, so it has the other fields too.
    let capabilities = json!({
        "effortLevels": ["low", "medium", "high", "xhigh", "max"],
        "supportsModelOverride": true,
        "models": ["opus", "sonnet", "haiku"],
        "modelDisplayNames": { known: "Test Model X" },
    });
    let page = open_with(&json!({
        "agents": { "claude": { "capabilities": capabilities } },
        "patches": {
            WORKING: { "modelDisplayName": known },
            // The names of one agent are not for another one.
            OTHER: { "agentName": "gemini", "modelDisplayName": known },
            TERMINAL: { "modelDisplayName": unknown },
        },
    }));
    show(&page, "table");
    expect(&cell(&page, WORKING, "model")).to_have_text("Test Model X");
    expect(&cell(&page, OTHER, "model")).to_have_text(known);
    expect(&cell(&page, TERMINAL, "model")).to_have_text(unknown);
}

fn held_in_the_list() {
    let workflow = json!({ "id": "wf-control", "title": "Control flow", "colorSlot": 3 });
    let page = open_with(&json!({
        "isTracked": true,
        "patches": {
            OTHER: { "automationsDisabled": true },
            WORKING: { "workflow": workflow },
        },
    }));
    show(&page, "list");
    let free = card(&page, WORKING);
    expect(&free).to_have_attribute("data-dense", "true");
    expect(&free.get_by_test_id("monitor-row-workflow-name")).to_have_text("Control flow");
    expect(&free.get_by_test_id("workflow-step-track")).to_be_visible();
    expect(&free.get_by_test_id("monitor-row-automations-disabled")).to_have_count(0);

    let held = card(&page, OTHER);
    expect(&held).to_have_attribute("data-dense", "true");
    expect(&held.get_by_test_id("monitor-row-automations-disabled"))
        .to_have_text("Automations paused");
    expect(&held.get_by_test_id("monitor-row-workflow")).to_be_visible();
    expect(&held.get_by_test_id("monitor-row-workflow-name")).to_have_text("Launch week");
    expect(&held.get_by_test_id("workflow-step-track")).to_be_visible();
    expect_order_in(
        &held,
        ["monitor-row-automations-disabled", "monitor-row-workflow"],
    );
}

fn held_card() {
    let page = open_with(&json!({
        "isTracked": true, "patches": { OTHER: { "automationsDisabled": true } },
    }));
    let held = card(&page, OTHER);
    let strip = held.get_by_test_id("monitor-card-automations-disabled");
    expect(&strip).to_have_text("Automations paused");
    expect(&strip).to_have_accessible_description(
        "Column automations don't run for this task. Resume them from the card's menu.",
    );
    expect(&held.get_by_test_id("monitor-card-strip")).to_be_visible();
    expect_order_in(
        &held,
        ["monitor-card-automations-disabled", "monitor-card-strip"],
    );
}

fn sort_by_automations() {
    // All in one project, so there is one table. The oldest is first, which is an order that the sort has to change.
    let page = open_with(&json!({ "patches": {
        TERMINAL: {
            "projectId": ALPHA, "projectName": "Monitor Alpha", "startedAt": "2026-01-01T00:00:00.000Z",
        },
        WORKING: { "startedAt": "2026-01-01T00:01:00.000Z", "automationsDisabled": false },
        OTHER: {
            "projectId": ALPHA, "projectName": "Monitor Alpha", "startedAt": "2026-01-01T00:02:00.000Z",
            "automationsDisabled": false,
        },
        PAUSED: { "startedAt": "2026-01-01T00:03:00.000Z", "automationsDisabled": true },
    } }));
    show(&page, "table");
    let order = || row_order(&page);
    poll(order).to_be(json!([TERMINAL, WORKING, OTHER, PAUSED]));

    // The Command Terminal has no automations, so it is the last one both ways.
    let header = header(&page, "automations");
    header.click();
    expect(&header).to_have_attribute("aria-sort", "ascending");
    poll(order).to_be(json!([PAUSED, WORKING, OTHER, TERMINAL]));
    header.click();
    expect(&header).to_have_attribute("aria-sort", "descending");
    poll(order).to_be(json!([WORKING, OTHER, PAUSED, TERMINAL]));
}

fn automations_cell() {
    let page = open_with(&json!({ "patches": { PAUSED: { "automationsDisabled": true } } }));
    show(&page, "table");
    expect(&cell(&page, WORKING, "automations")).to_have_text("On");
    let held = cell(&page, PAUSED, "automations");
    expect(&held).to_have_text("Paused");
    expect(&held.get_by_test_id("monitor-table-automations-disabled")).to_be_visible();
    // Not "On", because there is no task.
    let terminal = cell(&page, TERMINAL, "automations");
    expect(&terminal).to_have_text("-");
    expect(&terminal.get_by_test_id("monitor-table-automations-disabled")).to_have_count(0);
}

fn activity_over_time() {
    set_timeout(TIME);
    // All in one project, so there is one table.
    let in_alpha = json!({ "projectId": ALPHA, "projectName": "Monitor Alpha" });
    let setup = json!({ "patches": { OTHER: in_alpha, TERMINAL: in_alpha } });
    let page = launch(&setup, Some(NOON + 5_000));
    open_monitor(&page);
    show(&page, "table");
    expect(&table_rows(&page)).to_have_count(4);
    let reason = json!({ "kind": "permission", "since": NOON - 70_000, "waitKind": "question" });
    change_rows(
        &page,
        json!({
            OTHER: { "activity": "permission", "activityReason": reason },
            PAUSED: { "status": "exited", "exitedAt": "2026-06-01T11:58:00.000Z" },
        }),
    );

    // A tool is named only once it has run for some seconds.
    let reason = json!({ "kind": "tool", "pendingCount": 1, "currentTool": "Bash" });
    fire_activity(&page, json!([WORKING, "thinking", reason, ALPHA, "task-a"]));
    let working = activity(&page, WORKING);
    expect(&working).to_contain_text("Thinking");
    expect(&working).not().to_contain_text("Running Bash");
    page.fast_forward(11_000);
    expect(&working).to_contain_text("Running Bash");

    let waiting = activity(&page, OTHER).get_by_test_id("activity-wait-chip");
    let finished = activity(&page, PAUSED);
    expect(&waiting).to_have_text("1m");
    expect(&finished).to_contain_text("2 minutes ago");
    page.fast_forward(60_000);
    expect(&waiting).to_have_text("2m");
    expect(&finished).to_contain_text("3 minutes ago");

    let is_in_order = |sessions: &[&str]| {
        let order = row_order(&page);
        let rows = order.as_array().map(Vec::as_slice).unwrap_or_default();
        sessions
            .iter()
            .map(|session| rows.iter().position(|row| row == session))
            .is_sorted_by(|one, next| one < next)
    };
    // The oldest is first, so the sort has to move the one that waits.
    poll(|| is_in_order(&[WORKING, OTHER])).to_be(true);
    let header = header(&page, "activity");
    header.click();
    expect(&header).to_have_attribute("aria-sort", "ascending");
    poll(|| is_in_order(&[OTHER, WORKING, PAUSED])).to_be(true);
    header.click();
    expect(&header).to_have_attribute("aria-sort", "descending");
    poll(|| is_in_order(&[PAUSED, WORKING, OTHER])).to_be(true);
}

fn activity_line_in_the_list() {
    let finished = json!({ "status": "exited", "exitedAt": "2026-06-01T11:55:00.000Z" });
    let page = launch(
        &json!({ "patches": { PAUSED: finished } }),
        Some(NOON + 5_000),
    );
    open_monitor(&page);
    show(&page, "list");
    expect(&card(&page, WORKING).get_by_test_id("monitor-row-activity"))
        .to_contain_text("Thinking");
    expect(&card(&page, PAUSED).get_by_test_id("monitor-row-activity"))
        .to_contain_text("Finished 5 minutes ago");

    // The name of the mark is only "Finished", and its tip has the whole line.
    show(&page, "cards");
    card(&page, PAUSED)
        .locator(r#"svg[aria-label="Finished"]"#)
        .locator("xpath=..")
        .hover();
    expect(&tip(&page).having_text("Finished 5 minutes ago")).to_be_visible();
}
