//! The Prompts menu. Without these a saved prompt can start twice or in the wrong project, reach the wrong agent, get lost while the
//! Command Terminal is still opening, or fail without a word.
use serde_json::{Value, json};

use crate::app::{WINDOW_FLOOR, fill, open_app_after, settle_frames};
use crate::board::toast_count_right_now;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::terminal::open_command_terminal;
use crate::values::{assert_matches, matches};

pub const FILE: File = File::free(&[
    (
        "opens and dismisses the portaled toolbar menu by keyboard and starts the built-in once",
        menu_by_keyboard,
    ),
    (
        "Manage prompts in the toolbar menu and in a kebab flyout opens Settings on Prompts",
        manage_prompts,
    ),
    (
        "an empty list says there are no prompts and still leads to Manage prompts",
        empty_list,
    ),
    (
        "a picked prompt opens the panel on its starting terminal at once",
        panel_at_once,
    ),
    (
        "a prompt pressed twice in the toolbar menu starts one terminal",
        pressed_twice_in_toolbar,
    ),
    (
        "a prompt still being delivered shows its terminal, and the agent once it is on screen",
        still_delivered,
    ),
    (
        "a start that fails says so and leaves no empty terminal behind",
        failed_start,
    ),
    (
        "a prompt whose slot another terminal just took runs in the next one",
        slot_just_taken,
    ),
    (
        "a prompt picked while the panel waits runs in its own project after a switch",
        switch_while_waiting,
    ),
    (
        "a prompt whose panel never comes up runs once, in the background",
        panel_never_comes_up,
    ),
    (
        "a second prompt picked while the first waits runs in a terminal of its own",
        second_prompt,
    ),
    (
        "prompts still waiting count toward the cap of four terminals",
        waiting_prompts_count,
    ),
    (
        "a prompt left with no free slot when the panel comes up says so and starts nothing",
        no_free_slot,
    ),
    (
        "a prompt starts ahead of an Earlier conversation waiting on its slot",
        ahead_of_conversation,
    ),
    (
        "a refused slot moves a prompt and the conversation waiting with it, and keeps both",
        refused_slot_keeps_both,
    ),
    (
        "a prompt delivered after a branch switch leaves the new terminal in place",
        delivered_after_branch_switch,
    ),
    (
        "a prompt that started only partly right warns, unless another project is open",
        partly_right,
    ),
    (
        "a slot refused after the panel was hidden still runs the prompt, in the background",
        refused_after_hiding,
    ),
    (
        "a start keeps its project across a switch",
        start_keeps_project,
    ),
    (
        "hands the started session to the already detached window",
        detached_window_gets_session,
    ),
    (
        "a start with no panel to show it in still says when it fails",
        failed_start_without_panel,
    ),
    (
        "a reveal asked for the panel is cleared when the window is detached by the time it opens",
        reveal_is_cleared,
    ),
    (
        "an open detached host adds and focuses the supplied slot without another spawn",
        detached_host_adds_slot,
    ),
    (
        "a full project keeps its count and does not open the panel for a prompt",
        full_project,
    ),
    (
        "a task header send reaches a running agent with no toast, and an idle task holds it with one",
        send_to_task,
    ),
    (
        "a prompt pressed twice in the task header menu is sent once",
        pressed_twice_in_header,
    ),
    (
        "the Prompts flyout stays inside its menu and scrolls past five prompts",
        flyout_scrolls,
    ),
    ("a failed task send shows why", failed_send),
    (
        "a Command Terminal that is still starting offers no Prompts, and does once it runs",
        starting_terminal,
    ),
    (
        "a menu open on the prompts follows a change to the project's saved prompts",
        open_menu_follows,
    ),
    (
        "a shut prompts menu reads nothing as it closes or on a prompts change, and reads once as it reopens",
        shut_menu_reads_nothing,
    ),
    (
        "a running Command Terminal takes a prompt from its own menu",
        send_to_terminal,
    ),
    (
        "a prompt pressed twice in a Command Terminal menu is sent once",
        pressed_twice_in_terminal,
    ),
]);

const RUNNING_TASK: &str = "task-prompts-running";
const IDLE_TASK: &str = "task-prompts-idle";
const DONE_TASK: &str = "task-prompts-done";

/// What the page says when a start failed.
const START_FAILED: &str = "Couldn't run the prompt";
const STARTING: &str = "Starting Command Terminal...";

/// How the app is when a case begins.
#[derive(Clone, Copy, PartialEq)]
enum With {
    Usual,
    /// All starters are removed, and there is no other prompt.
    EmptyList,
    /// Each start waits for `release_start`.
    HeldStart,
    /// Each start with a prompt makes its terminal, and is answered only by `release_start` or a failure.
    HeldDelivery,
    /// So many Command Terminals run already.
    LiveTerminals(u32),
    /// One Command Terminal waits for a free place.
    QueuedTerminal,
    /// The Command Terminal is in a window of its own.
    Detached,
    /// This page is that window.
    DetachedWindow,
    /// The panel at the bottom is closed. Its terminal takes the focus from a button when it arrives, also in 0.74.0.
    ClosedPanel,
}

#[track_caller]
fn open(with: With) -> Page {
    open_in((1280, 720), with)
}

#[track_caller]
fn open_in(size: (u32, u32), with: With) -> Page {
    let live_terminals = match with {
        With::LiveTerminals(count) => count,
        _ => 0,
    };
    let setup = json!({
        "holdsStart": with == With::HeldStart,
        "holdsDelivery": with == With::HeldDelivery,
        "liveTerminals": live_terminals,
        "hasQueuedTerminal": with == With::QueuedTerminal,
        "isDetached": matches!(with, With::Detached | With::DetachedWindow),
        "isDetachedWindow": with == With::DetachedWindow,
        "isPanelClosed": with == With::ClosedPanel,
    });
    let is_empty = (with == With::EmptyList).to_string();
    let files = fill(
        include_str!("seeds/board_prompts_files.js"),
        &[("IS_EMPTY", &is_empty)],
    );
    let seed = fill(
        include_str!("seeds/board_prompts.js"),
        &[("SETUP", &setup.to_string())],
    );
    let how = Open {
        size: Some(size),
        ..Open::default()
    };
    let page = open_app_after(&how, &[&files], &[&seed]);
    let sign = if with == With::DetachedWindow {
        "command-terminal-detached"
    } else {
        "board-prompts-picker"
    };
    expect(&page.get_by_test_id(sign))
        .timeout(15_000)
        .to_be_visible();
    page
}

/// The id of the first starter, Review my board.
const REVIEW_BOARD: &str = "starter:review-board";

fn picker(page: &Page) -> Locator {
    page.get_by_test_id("board-prompts-picker")
}

/// A prompt in the menu of the toolbar.
fn option(page: &Page, prompt: &str) -> Locator {
    page.get_by_test_id(&format!("board-prompt-option-{prompt}"))
}

/// The windows of the Command Terminal.
fn terminals(page: &Page) -> Locator {
    page.get_by_test_id("command-terminal-window")
}

/// The panel that they are in.
fn panel(page: &Page) -> Locator {
    page.get_by_test_id("command-terminal-panel")
}

/// The button of the board that has the number of running terminals in `data-count`.
fn running(page: &Page) -> Locator {
    page.get_by_test_id("board-command-terminal")
}

/// What the page asked the core to start.
#[track_caller]
fn starts(page: &Page) -> Value {
    page.evaluate("() => window.__mockSpawnTransientCalls ?? []")
}

#[track_caller]
fn start_count(page: &Page) -> usize {
    starts(page).as_array().map_or(0, Vec::len)
}

/// A start of a prompt of project A in a slot.
fn start_in(slot: &str, prompt: &str) -> Value {
    json!({ "projectId": "project-a", "slot": slot, "boardPromptId": prompt })
}

/// A start in the background names no slot, because the core picks it.
fn start_in_background(prompt: &str) -> Value {
    json!({ "projectId": "project-a", "boardPromptId": prompt })
}

/// What the page sent to the agents of tasks.
#[track_caller]
fn task_sends(page: &Page) -> Value {
    page.evaluate("() => window.__mockSendBoardPromptCalls ?? []")
}

fn task_send(task: &str, prompt: &str) -> Value {
    json!({ "taskId": task, "promptId": prompt, "projectId": "project-a" })
}

/// What the page sent to Command Terminals.
#[track_caller]
fn terminal_sends(page: &Page) -> Value {
    page.evaluate("() => window.__mockSendTerminalPromptCalls ?? []")
}

#[track_caller]
fn release_start(page: &Page) {
    page.evaluate("() => { window.__releasePromptStart(); }");
}

/// Holds back the answer that the terminals of the last run are there again, which the panel waits for as it opens.
/// `release_restore` answers within its own call, so what a test does in the same call is in place when the panel goes on.
#[track_caller]
fn hold_restore(page: &Page) {
    page.evaluate(
        "() => {
          const waiting = [];
          window.__releaseRestore = () => { for (const answer of waiting.splice(0)) answer(true); };
          window.electronAPI.sessions.waitForCommandTerminalRestore = () => ({
            then: (answer) => { waiting.push(answer); },
          });
        }",
    );
}

#[track_caller]
fn release_restore(page: &Page) {
    page.evaluate("() => { window.__releaseRestore(); }");
}

#[track_caller]
fn hide_panel(page: &Page) {
    page.evaluate("() => { window.__zustandStores.session.getState().requestHideCommandBar(); }");
}

#[track_caller]
fn switch_to_project_b(page: &Page) {
    page.evaluate(
        "async () => { await window.__zustandStores.project.getState().openProject('project-b'); }",
    );
}

/// The terminal and the branch that the store has for the first slot of project A.
#[track_caller]
fn first_slot(page: &Page) -> Option<Value> {
    page.read(
        "() => window.__zustandStores.session.getState().transientSessions['project-a::slot-1']",
        (),
    )
}

/// The agent in the first slot is on screen, which takes the cover from its terminal.
#[track_caller]
fn show_agent_in_first_slot(page: &Page) {
    page.evaluate(
        "() => {
          const { transientSessions } = window.__zustandStores.session.getState();
          window.__mockFireFirstOutput(transientSessions['project-a::slot-1'].sessionId);
        }",
    );
}

/// Has each start fail because the prompt is gone.
#[track_caller]
fn fail_starts(page: &Page) {
    page.evaluate(
        "() => {
          window.electronAPI.sessions.spawnTransient = async () => {
            throw new Error('That prompt is no longer saved in this project.');
          };
        }",
    );
}

/// Has the core say that the first slot is taken, in the words that arrive in a window.
#[track_caller]
fn refuse_first_slot(page: &Page) {
    page.evaluate(
        r#"() => {
          const spawn = window.electronAPI.sessions.spawnTransient;
          window.electronAPI.sessions.spawnTransient = async (input) => {
            if (input.slot === 'slot-1') {
              throw new Error("Error invoking remote method 'session:spawnTransient': "
                + 'CommandTerminalSlotTakenError: Command Terminal 1 is already running.');
            }
            return spawn(input);
          };
        }"#,
    );
}

/// Chooses a prompt in the menu of the toolbar.
#[track_caller]
fn pick(page: &Page, prompt: &str) {
    picker(page).click();
    option(page, prompt).click();
}

/// Opens the window of a task. A second one comes beside the first, and the newest is the last.
#[track_caller]
fn open_task(page: &Page, task: &str) -> Locator {
    page.evaluate_with(
        "(id) => { window.__zustandStores.session.getState().setDetailTaskId(id); }",
        task,
    );
    let window = page.get_by_test_id("task-detail-dialog").last();
    expect(&window).to_be_visible();
    window
}

/// The same with the whole width, because a narrow head has Prompts in its menu.
#[track_caller]
fn open_wide_task(page: &Page, task: &str) {
    open_task(page, task)
        .get_by_test_id("task-detail-maximize")
        .click();
}

/// Opens the prompts in the ... menu of the newest task window.
#[track_caller]
fn open_prompts_of_task_menu(page: &Page) {
    page.locator(r#"[data-testid="task-detail-dialog"] [aria-label="Actions"]"#)
        .last()
        .click();
    page.get_by_test_id("kebab-prompts").hover();
}

/// Saves so many prompts that a list of them all would be higher than any menu.
#[track_caller]
fn add_extra_prompts(page: &Page) {
    page.evaluate(
        "async () => {
          for (let place = 1; place <= 8; place += 1) {
            await window.electronAPI.boardConfig.applyPromptChange('/mock/project-a', {
              kind: 'create',
              prompt: { id: `extra-${place}`, name: `Extra ${place}`, body: 'Extra.', icon: 'layers' },
              scope: 'team',
            });
          }
        }",
    );
}

/// Whether an open list of prompts keeps within the top and the bottom of the menu it belongs to.
#[track_caller]
fn stays_inside_its_menu(flyout: &Locator) -> Value {
    flyout.evaluate(
        r#"(element) => {
          const within = element.getBoundingClientRect();
          const bounds = element.parentElement.closest('[role="menu"]').getBoundingClientRect();
          return within.top >= bounds.top - 1 && within.bottom <= bounds.bottom + 1;
        }"#,
    )
}

/// Escape that nothing but the document hears, whatever has the focus.
#[track_caller]
fn send_escape(page: &Page) {
    page.evaluate(
        "() => {
          document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
        }",
    );
}

/// The settings are open on the prompts of project A.
#[track_caller]
fn expect_prompt_settings(page: &Page) {
    expect(&page.get_by_test_id("settings-card-boardPrompts")).to_be_visible();
    expect(&page.get_by_test_id("settings-project-switcher")).to_have_value("/mock/project-a");
}

#[track_caller]
fn expect_running(page: &Page, count: &str) {
    expect(&running(page)).to_have_attribute("data-count", count);
}

fn menu_by_keyboard() {
    let page = open(With::ClosedPanel);
    let picker = picker(&page);
    let menu = page.get_by_test_id("board-prompts-menu");
    let built_in = page.get_by_role(&Role::named("menuitem", "Review my board"));
    picker.focus();
    page.press("ArrowDown");
    expect(&built_in).to_be_focused();
    let is_in_body = menu.evaluate("(element) => element.parentElement === document.body");
    assert_eq!(is_in_body, true);
    // Manage prompts is the last one of the list, below a line.
    page.press("End");
    expect(&option(&page, "manage")).to_be_focused();
    page.press("Escape");
    expect(&picker).to_be_focused();
    expect(&picker).to_have_attribute("aria-expanded", "false");

    picker.press("Enter");
    expect(&built_in).to_be_focused();
    page.press("Enter");
    expect(&terminals(&page)).to_have_attribute("data-command-slot", "slot-1");
    assert_eq!(starts(&page), json!([start_in("slot-1", REVIEW_BOARD)]));
}

fn manage_prompts() {
    let page = open(With::Usual);
    picker(&page).click();
    expect(&option(&page, "release-project-a")).to_be_visible();
    option(&page, "manage").click();
    expect(&page.get_by_test_id("board-prompts-menu")).to_have_count(0);
    expect_prompt_settings(&page);
    assert_eq!(starts(&page), json!([]));

    // The menu of a task ends in the same row, which opens the same tab.
    send_escape(&page);
    expect(&page.get_by_test_id("settings-panel")).to_have_count(0);
    open_task(&page, IDLE_TASK);
    open_prompts_of_task_menu(&page);
    page.get_by_test_id("kebab-prompt-manage").click();
    expect_prompt_settings(&page);
    assert_eq!(task_sends(&page), json!([]));
}

fn empty_list() {
    let page = open(With::EmptyList);
    picker(&page).click();
    let menu = page.get_by_test_id("board-prompts-menu");
    expect(&option(&page, "empty")).to_have_text("No prompts yet");
    expect(&menu.get_by_role(&Role::of("menuitem"))).to_have_count(1);
    // The arrow in the toolbar has no words, so its menu says what it is.
    expect(&page.get_by_test_id("board-prompts-menu-heading")).to_have_text("Prompts");
    expect(&option(&page, "manage")).to_be_visible();
    page.press("Escape");
    expect(&menu).to_have_count(0);

    // The menu of a task keeps its Prompts row for an empty list.
    open_task(&page, IDLE_TASK);
    open_prompts_of_task_menu(&page);
    expect(&page.get_by_test_id("kebab-prompt-empty")).to_have_text("No prompts yet");
    expect(&page.get_by_test_id("kebab-prompt-manage")).to_be_visible();
}

fn panel_at_once() {
    let page = open(With::HeldStart);
    // Notices the button for a new conversation, which an empty panel has, even if it is there for one frame.
    page.evaluate(
        r#"() => {
          window.__sawStartTarget = false;
          new MutationObserver(() => {
            if (document.querySelector('[data-testid="command-terminal-start-new"]')) window.__sawStartTarget = true;
          }).observe(document.body, { childList: true, subtree: true });
        }"#,
    );
    pick(&page, "release-project-a");
    // Nobody has answered the start yet, so only the choice itself can have opened these.
    expect(&terminals(&page)).to_have_attribute("data-command-slot", "slot-1");
    expect(&page.get_by_text(STARTING)).to_be_visible();
    assert_eq!(starts(&page), json!([]));
    release_start(&page);
    expect_running(&page, "1");
    assert_eq!(
        starts(&page),
        json!([start_in("slot-1", "release-project-a")])
    );
    assert_eq!(page.evaluate("() => window.__sawStartTarget"), false);
}

fn pressed_twice_in_toolbar() {
    let page = open(With::Usual);
    picker(&page).click();
    option(&page, "release-project-a").dblclick();
    expect_running(&page, "1");
    settle_frames(&page, 2);
    // The second press can land beside the panel and hide it. The start then goes on without a window, and names no slot.
    assert_matches(
        &starts(&page),
        &json!([start_in_background("release-project-a")]),
    );
    expect_running(&page, "1");
}

fn still_delivered() {
    let page = open(With::HeldDelivery);
    pick(&page, "release-project-a");
    let terminal = terminals(&page);
    let cover = page.get_by_text(STARTING);
    expect(&cover).to_be_visible();
    // The terminal is there under its cover, so that it has its size before the agent draws.
    expect(&terminal.locator(".xterm")).to_have_count(1);
    show_agent_in_first_slot(&page);
    expect(&cover).to_have_count(0);

    // The user stops it meanwhile. The core then refuses the start, and nothing may call that a failure.
    terminal.get_by_role(&Role::named("button", "Stop")).click();
    expect(&panel(&page)).to_have_count(0);
    // What the page does with the refusal comes before this timer.
    page.evaluate(
        "async () => {
          window.__failPromptDelivery('The Command Terminal closed before its prompt could be confirmed.');
          await new Promise((resolve) => setTimeout(resolve, 0));
        }",
    );
    settle_frames(&page, 2);
    assert_eq!(toast_count_right_now(&page, START_FAILED), 0);
}

fn failed_start() {
    let page = open(With::Usual);
    fail_starts(&page);
    pick(&page, "release-project-a");
    expect(&page.get_by_text(START_FAILED)).to_be_visible();
    expect(&terminals(&page)).to_have_count(0);
    expect(&panel(&page)).to_have_count(0);
}

fn slot_just_taken() {
    let page = open(With::Usual);
    refuse_first_slot(&page);
    pick(&page, "release-project-a");
    expect(&terminals(&page)).to_have_attribute("data-command-slot", "slot-2");
    poll(|| starts(&page)).to_be(json!([start_in("slot-2", "release-project-a")]));
    settle_frames(&page, 2);
    assert_eq!(toast_count_right_now(&page, START_FAILED), 0);
}

fn switch_while_waiting() {
    let page = open(With::Usual);
    // The panel waits for the terminals of the last run, so the switch comes before it can take the prompt.
    page.evaluate(
        "() => {
          window.electronAPI.sessions.waitForCommandTerminalRestore = () => new Promise(() => {});
        }",
    );
    pick(&page, "release-project-a");
    assert_eq!(starts(&page), json!([]));
    switch_to_project_b(&page);
    poll(|| starts(&page)).to_be(json!([start_in_background("release-project-a")]));
    expect(&panel(&page)).to_have_count(0);
    expect_running(&page, "0");
}

fn panel_never_comes_up() {
    let page = open(With::Usual);
    hold_restore(&page);
    let panel = panel(&page);
    let release = start_in_background("release-project-a");
    let dependencies = start_in_background("deps-project-a");

    // The panel is hidden in the same project while it waits.
    pick(&page, "release-project-a");
    assert_eq!(starts(&page), json!([]));
    hide_panel(&page);
    poll(|| starts(&page)).to_be(json!([release]));
    release_restore(&page);
    expect_running(&page, "1");
    settle_frames(&page, 2);
    expect(&panel).to_have_count(0);
    assert_eq!(start_count(&page), 1);

    // A page over all projects opens while it waits. The answer comes in the same call, so the panel itself has to see that page,
    // before the page asks to hide it once it is drawn.
    pick(&page, "deps-project-a");
    page.evaluate(
        "() => {
          window.__zustandStores.usageDashboard.getState().open();
          window.__releaseRestore();
        }",
    );
    poll(|| starts(&page)).to_be(json!([release, dependencies]));
    settle_frames(&page, 2);
    let statistics = page.get_by_test_id("stats-page");
    expect(&statistics).to_be_visible();
    expect(&panel).to_have_count(0);
    assert_eq!(start_count(&page), 2);
    page.get_by_test_id("app-rail-projects").click();
    expect(&statistics).to_have_count(0);

    // The Command Terminal gets a window of its own while it waits.
    pick(&page, REVIEW_BOARD);
    page.evaluate("() => { window.__mockFirePopOutChanged(['command-terminal:project-a']); }");
    release_restore(&page);
    let review = start_in_background(REVIEW_BOARD);
    poll(|| starts(&page)).to_be(json!([release, dependencies, review]));
    settle_frames(&page, 2);
    expect(&panel).to_have_count(0);
    assert_eq!(start_count(&page), 3);
}

fn second_prompt() {
    let page = open(With::Usual);
    hold_restore(&page);
    pick(&page, "release-project-a");
    pick(&page, "deps-project-a");
    assert_eq!(starts(&page), json!([]));
    release_restore(&page);
    expect(&terminals(&page)).to_have_count(2);
    expect_running(&page, "2");
    settle_frames(&page, 2);
    assert_eq!(
        starts(&page),
        json!([
            start_in("slot-1", "release-project-a"),
            start_in("slot-2", "deps-project-a"),
        ])
    );
}

fn waiting_prompts_count() {
    let page = open(With::LiveTerminals(3));
    hold_restore(&page);
    pick(&page, "release-project-a");
    pick(&page, "deps-project-a");
    // Refused as it was chosen, while the panel still waits.
    expect(&page.get_by_text("Stop a terminal first.")).to_be_visible();
    release_restore(&page);
    expect_running(&page, "4");
    settle_frames(&page, 2);
    assert_eq!(
        starts(&page),
        json!([start_in("slot-4", "release-project-a")])
    );
}

fn no_free_slot() {
    let page = open(With::LiveTerminals(3));
    hold_restore(&page);
    pick(&page, "release-project-a");
    // Three run as it is chosen, so it is taken. The notice below is that of the panel.
    settle_frames(&page, 2);
    assert_eq!(toast_count_right_now(&page, "Stop a terminal first."), 0);
    // A terminal that a phone started takes the last slot while the panel waits.
    page.evaluate(
        "() => {
          const session = {
            id: 'from-phone', taskId: 'from-phone', projectId: 'project-a', pid: 4242, status: 'running', shell: 'bash',
            cwd: '/mock/project-a', startedAt: new Date().toISOString(), exitCode: null, resuming: false,
            transient: true, commandTerminalSlot: 'slot-4', commandTerminalBranch: 'main',
          };
          window.__mockPreConfigure((state) => { state.sessions.push(session); });
          window.__zustandStores.session.getState().upsertSession(session);
        }",
    );
    release_restore(&page);
    expect(&page.get_by_text("Stop a terminal first.")).to_be_visible();
    expect(&terminals(&page)).to_have_count(4);
    settle_frames(&page, 2);
    assert_eq!(starts(&page), json!([]));
}

/// Chooses a prompt and asks for an earlier conversation in the slot that it will take, both before the panel is there.
#[track_caller]
fn pick_with_conversation_waiting(page: &Page) {
    hold_restore(page);
    pick(page, "release-project-a");
    page.evaluate(
        "() => {
          window.__zustandStores.session.getState()
            .requestCommandTerminalResume('project-a', 'slot-1', 'earlier-conversation');
        }",
    );
    release_restore(page);
}

/// A start of that conversation in a slot.
fn conversation_in(slot: &str) -> Value {
    json!({ "projectId": "project-a", "slot": slot, "resumeAgentSessionId": "earlier-conversation" })
}

fn ahead_of_conversation() {
    let page = open(With::Usual);
    pick_with_conversation_waiting(&page);
    expect(&terminals(&page)).to_have_count(2);
    poll(|| starts(&page)).to_be(json!([
        start_in("slot-1", "release-project-a"),
        conversation_in("slot-2"),
    ]));
}

fn refused_slot_keeps_both() {
    let page = open(With::Usual);
    refuse_first_slot(&page);
    pick_with_conversation_waiting(&page);
    poll(|| starts(&page)).to_be(json!([
        start_in("slot-2", "release-project-a"),
        conversation_in("slot-3"),
    ]));
    expect(&terminals(&page)).to_have_count(2);
}

fn delivered_after_branch_switch() {
    let page = open(With::HeldDelivery);
    pick(&page, "release-project-a");
    let pane = page.get_by_test_id("command-bar-terminal-pane");
    // It is there once the window has the terminal that the core announced.
    expect(&pane).to_have_count(1);
    show_agent_in_first_slot(&page);
    let first = first_slot(&page).expect("the first slot has a terminal");

    page.get_by_test_id("branch-picker-chip").click();
    page.locator(r#"button:has-text("develop")"#).click();
    let is_another =
        || first_slot(&page).is_some_and(|slot| slot["sessionId"] != first["sessionId"]);
    poll(is_another).to_be(true);
    let switched = first_slot(&page).expect("the first slot has a new terminal");
    assert_eq!(switched["branch"], "develop");
    let session = switched["sessionId"].as_str().expect("a session has an id");
    expect(&pane).to_have_attribute("data-session-id", session);

    release_start(&page);
    settle_frames(&page, 2);
    assert_eq!(first_slot(&page).as_ref(), Some(&switched));
    expect(&pane).to_have_attribute("data-session-id", session);
    let sessions: Vec<Value> = page.read(
        "() => window.__zustandStores.session.getState().sessions.map((session) => session.id)",
        (),
    );
    assert!(
        !sessions.contains(&first["sessionId"]),
        "the first terminal is still among {sessions:?}"
    );
}

fn partly_right() {
    let page = open(With::Usual);
    // Each start waits. Then the one prompt may not have arrived, and the other one's branch could not be checked out.
    page.evaluate(
        "() => {
          const spawn = window.electronAPI.sessions.spawnTransient;
          window.__holdStarts = true;
          window.__heldStarts = [];
          window.electronAPI.sessions.spawnTransient = async (input) => {
            if (window.__holdStarts) await new Promise((resolve) => { window.__heldStarts.push(resolve); });
            const result = await spawn(input);
            return input.boardPromptId?.startsWith('release-')
              ? { ...result, promptDeliveryError: true }
              : { ...result, checkoutError: 'The branch has uncommitted changes.' };
          };
        }",
    );
    let uncertain = "Prompt delivery uncertain";
    let checkout = "Couldn't check out branch";

    // Both are answered after a switch to another project.
    hold_restore(&page);
    pick(&page, "release-project-a");
    pick(&page, "deps-project-a");
    release_restore(&page);
    poll(|| page.evaluate("() => window.__heldStarts.length")).to_be(2);
    switch_to_project_b(&page);
    // What the page does with both answers comes before this timer.
    page.evaluate(
        "async () => {
          window.__holdStarts = false;
          for (const release of window.__heldStarts) release();
          await new Promise((resolve) => setTimeout(resolve, 0));
        }",
    );
    settle_frames(&page, 2);
    assert_eq!(start_count(&page), 2);
    assert_eq!(toast_count_right_now(&page, uncertain), 0);
    assert_eq!(toast_count_right_now(&page, checkout), 0);
    page.evaluate(
        "() => {
          window.electronAPI.sessions.waitForCommandTerminalRestore = async () => true;
        }",
    );

    // In the project where it was chosen, each one warns.
    let toasts = page.get_by_test_id("toast");
    pick(&page, "release-project-b");
    expect(&toasts.having_text(uncertain)).to_be_visible();
    hide_panel(&page);
    expect(&panel(&page)).to_have_count(0);
    pick(&page, "deps-project-b");
    expect(&toasts.having_text(checkout)).to_contain_text("The branch has uncommitted changes.");
}

fn refused_after_hiding() {
    let page = open(With::Usual);
    page.evaluate(
        r#"() => {
          const spawn = window.electronAPI.sessions.spawnTransient;
          window.electronAPI.sessions.spawnTransient = (input) => {
            if (!input.slot) return spawn(input);
            return new Promise((_resolve, reject) => {
              window.__refuseStart = () => reject(new Error("Error invoking remote method 'session:spawnTransient': "
                + 'CommandTerminalSlotTakenError: Command Terminal 1 is already running.'));
            });
          };
        }"#,
    );
    pick(&page, "release-project-a");
    expect(&terminals(&page)).to_be_visible();
    hide_panel(&page);
    expect(&panel(&page)).to_have_count(0);
    page.evaluate("() => { window.__refuseStart(); }");
    poll(|| starts(&page)).to_be(json!([start_in_background("release-project-a")]));
    expect_running(&page, "1");
    settle_frames(&page, 2);
    expect(&panel(&page)).to_have_count(0);
    assert_eq!(start_count(&page), 1);
    assert_eq!(toast_count_right_now(&page, START_FAILED), 0);
}

fn start_keeps_project() {
    let page = open(With::HeldStart);
    pick(&page, "release-project-a");
    expect(&terminals(&page)).to_be_visible();
    switch_to_project_b(&page);
    release_start(&page);
    poll(|| starts(&page)).to_be(json!([start_in("slot-1", "release-project-a")]));
    expect(&panel(&page)).to_have_count(0);
    expect_running(&page, "0");
}

fn detached_window_gets_session() {
    let page = open(With::Detached);
    pick(&page, "release-project-a");
    let brought_forward = || {
        page.evaluate(
            "() => window.__mockPopOut.getCalls()
              .filter((call) => call.kind === 'command-terminal' && call.type === 'focus')",
        )
    };
    // The choice brings the window forward at once, and the start then names its terminal.
    let in_project = json!({ "params": { "projectId": "project-a" } });
    let wanted = json!([in_project, in_project]);
    poll(brought_forward)
        .until(|calls| matches(calls, &wanted) && calls[1]["params"]["focusSessionId"].is_string());
    expect(&panel(&page)).to_have_count(0);
    assert_eq!(
        starts(&page),
        json!([start_in_background("release-project-a")])
    );
}

fn failed_start_without_panel() {
    let page = open(With::Detached);
    fail_starts(&page);
    pick(&page, "release-project-a");
    expect(&page.get_by_test_id("toast").having_text(START_FAILED))
        .to_contain_text("That prompt is no longer saved in this project.");
    expect(&panel(&page)).to_have_count(0);
}

fn reveal_is_cleared() {
    let page = open(With::Detached);
    // The window has closed a moment ago, so it cannot come forward, and the store still has it. The start then asks for the panel,
    // which finds that the Command Terminal is in a window of its own.
    page.evaluate(
        "() => {
          window.__focusAttempts = 0;
          window.electronAPI.popOut.focus = async () => {
            window.__focusAttempts += 1;
            return false;
          };
        }",
    );
    pick(&page, "release-project-a");
    // One from the choice, one from the start, and one from the panel that opens.
    poll(|| page.evaluate("() => window.__focusAttempts")).to_be(3);
    // Nobody takes what the panel should show while there is no panel. Left there, it would open the panel once the window is back.
    let is_cleared = page
        .evaluate("() => window.__zustandStores.session.getState().commandTerminalReveal === null");
    assert_eq!(is_cleared, true);
    expect(&panel(&page)).to_have_count(0);
}

fn detached_host_adds_slot() {
    let page = open(With::DetachedWindow);
    // Nothing runs, so the window opens with New conversation and starts nothing by itself.
    page.get_by_test_id("command-terminal-start-new").click();
    let wanted = json!([{ "projectId": "project-a", "slot": "slot-1" }]);
    poll(|| starts(&page)).until(|starts| matches(starts, &wanted));
    let slot = page.evaluate(
        "async () => {
          const result = await window.electronAPI.sessions.spawnTransient({
            projectId: 'project-a', boardPromptId: 'release-project-a',
          });
          await window.electronAPI.popOut.focus('command-terminal', {
            projectId: 'project-a', projectName: 'Board Alpha', focusSessionId: result.session.id,
          });
          return result.slot;
        }",
    );
    assert_eq!(slot, "slot-2");
    let chosen =
        page.locator(r#"[data-testid="command-terminal-window"][data-command-slot="slot-2"]"#);
    expect(&chosen).to_be_visible();
    expect(&chosen.locator(".xterm-helper-textarea")).to_be_focused();
    assert_eq!(start_count(&page), 2);
}

fn full_project() {
    let page = open(With::LiveTerminals(4));
    pick(&page, "release-project-a");
    expect(&page.get_by_text(START_FAILED)).to_be_visible();
    expect_running(&page, "4");
    expect(&panel(&page)).to_have_count(0);
    assert_eq!(starts(&page), json!([]));
}

fn send_to_task() {
    let page = open(With::Usual);
    let held = page.get_by_text("Held for the next agent");
    open_wide_task(&page, RUNNING_TASK);
    page.get_by_test_id("task-prompts-button").click();
    let menu = page.get_by_test_id("task-prompts-menu");
    let is_in_body = menu.evaluate("(element) => element.parentElement === document.body");
    assert_eq!(is_in_body, true);
    // The button says Prompts already, so its menu has no heading.
    expect(&page.get_by_test_id("task-prompts-menu-heading")).to_have_count(0);
    page.get_by_test_id("task-prompt-option-deps-project-a")
        .click();
    expect(&menu).to_have_count(0);
    poll(|| task_sends(&page)).to_be(json!([task_send(RUNNING_TASK, "deps-project-a")]));
    expect(&held).to_have_count(0);

    open_task(&page, IDLE_TASK);
    open_prompts_of_task_menu(&page);
    page.get_by_test_id("kebab-prompt-release-project-a")
        .click();
    expect(&held).to_be_visible();
    let last_send = || {
        let sends = task_sends(&page);
        sends.as_array().and_then(|sends| sends.last().cloned())
    };
    poll(last_send).to_be(Some(task_send(IDLE_TASK, "release-project-a")));

    // The core refuses to send to a task in Done, so its window offers it nowhere.
    let done = open_task(&page, DONE_TASK);
    expect(&done).to_contain_text("Finished task");
    expect(&done.get_by_test_id("task-prompts-button")).to_have_count(0);
    done.locator(r#"[aria-label="Actions"]"#).click();
    let any_other_row = page
        .get_by_test_id("kebab-commands-button")
        .or(&page.get_by_test_id("kebab-toggle-workflow"))
        .or(&page.get_by_role(&Role::named("button", "Move to")))
        .first();
    expect(&any_other_row).to_be_visible();
    expect(&page.get_by_test_id("kebab-prompts")).to_have_count(0);
}

fn pressed_twice_in_header() {
    let page = open(With::Usual);
    open_wide_task(&page, RUNNING_TASK);
    page.get_by_test_id("task-prompts-button").click();
    page.get_by_test_id("task-prompt-option-deps-project-a")
        .dblclick();
    poll(|| task_sends(&page)).until(|sends| *sends != json!([]));
    settle_frames(&page, 2);
    assert_eq!(
        task_sends(&page),
        json!([task_send(RUNNING_TASK, "deps-project-a")])
    );
    expect(&page.get_by_test_id("task-prompts-menu")).to_have_count(0);
}

fn flyout_scrolls() {
    let page = open_in(WINDOW_FLOOR, With::Usual);
    add_extra_prompts(&page);
    open_task(&page, RUNNING_TASK);
    page.get_by_test_id("task-detail-dialog")
        .locator(r#"[aria-label="Actions"]"#)
        .click();
    // The menu itself, and not the list of prompts in it.
    let menu = page.locator(r#"internal:role=menu >> internal:and="[data-dismissable-layer]""#);
    page.get_by_test_id("kebab-prompts").hover();
    let flyout = page.get_by_test_id("kebab-prompts-menu");
    let last = flyout.get_by_test_id("kebab-prompt-extra-8");
    expect(&last).to_be_attached();
    poll(|| stays_inside_its_menu(&flyout)).to_be(true);

    // About five of the fourteen rows can be seen, and Manage prompts stays below them.
    let rows = last.locator("..").evaluate(
        "(element) => ({
          shown: element.clientHeight / element.firstElementChild.offsetHeight,
          scrolls: element.scrollHeight > element.clientHeight,
        })",
    );
    assert_eq!(rows["scrolls"], true);
    let shown = rows["shown"].as_f64().expect("a number of rows");
    assert!(shown >= 3.0, "it shows {shown} rows");
    assert!(shown < 5.5, "it shows {shown} rows");
    expect(&flyout.get_by_test_id("kebab-prompt-manage")).to_be_in_viewport();

    last.click();
    poll(|| task_sends(&page)).to_be(json!([task_send(RUNNING_TASK, "extra-8")]));
    expect(&menu).to_have_count(0);
}

fn failed_send() {
    let page = open(With::Usual);
    page.evaluate(
        "() => {
          window.__mockSendBoardPromptResult = () => {
            throw new Error('That prompt is no longer saved in this project.');
          };
        }",
    );
    open_wide_task(&page, RUNNING_TASK);
    page.get_by_test_id("task-prompts-button").click();
    page.get_by_test_id("task-prompt-option-deps-project-a")
        .click();
    expect(&page.get_by_text("Couldn't send the prompt")).to_be_visible();
    expect(&page.get_by_text("That prompt is no longer saved in this project.")).to_be_visible();
}

fn starting_terminal() {
    let page = open(With::QueuedTerminal);
    open_command_terminal(&page);
    let terminal =
        page.locator(r#"[data-testid="command-terminal-window"][data-command-slot="slot-1"]"#);
    let cover = terminal.get_by_test_id("launch-overlay");
    expect(&cover).to_be_visible();
    let row =
        page.locator(r#"[data-testid="command-terminal-running-row"][data-command-slot="slot-1"]"#);
    let actions = terminal.locator(r#"[aria-label="Actions"]"#);
    let commands = page.get_by_test_id("command-bar-kebab-commands");
    let prompts = page.get_by_test_id("command-bar-kebab-prompts");
    let row_commands = page.get_by_test_id("command-terminal-row-menu-commands");
    let row_prompts = page.get_by_test_id("command-terminal-row-menu-prompts");

    // The menu of the window and that of its row have the same list. Another row of it shows that each is open.
    actions.click();
    expect(&commands).to_be_visible();
    expect(&prompts).to_have_count(0);
    send_escape(&page);
    expect(&commands).to_have_count(0);
    row.right_click();
    expect(&row_commands).to_be_visible();
    expect(&row_prompts).to_have_count(0);
    send_escape(&page);
    expect(&row_commands).to_have_count(0);

    // The core starts the agent: the session runs, and its first output arrives.
    page.evaluate(
        "() => {
          const store = window.__zustandStores.session;
          const { sessions, sessionFirstOutput } = store.getState();
          store.setState({
            sessions: sessions.map((one) => (one.id === 'queued-terminal' ? { ...one, status: 'running' } : one)),
            sessionFirstOutput: { ...sessionFirstOutput, 'queued-terminal': true },
          });
        }",
    );
    expect(&cover).to_have_count(0);
    actions.click();
    expect(&prompts).to_be_visible();
    send_escape(&page);
    expect(&commands).to_have_count(0);
    row.right_click();
    expect(&row_prompts).to_be_visible();
}

fn open_menu_follows() {
    let page = open(With::Usual);
    picker(&page).click();
    let release = option(&page, "release-project-a");
    let fresh = option(&page, "fresh-project-a");
    expect(&release).to_be_visible();
    expect(&fresh).to_have_count(0);

    // As the settings or an agent's tool save it: into the board's files, and the core tells the page.
    page.evaluate(
        "async () => {
          await window.electronAPI.boardConfig.applyPromptChange('/mock/project-a', {
            kind: 'create',
            prompt: { id: 'fresh-project-a', name: 'Fresh prompt', body: 'Newly saved.', icon: 'layers' },
            scope: 'team',
          });
        }",
    );
    expect(&fresh).to_be_visible();
    expect(&release).to_be_visible();
}

fn shut_menu_reads_nothing() {
    let page = open(With::Usual);
    let release = option(&page, "release-project-a");
    picker(&page).click();
    expect(&release).to_be_visible();

    // Counts what the menu reads from now on. Nothing else in the page reads the prompts of a project.
    page.evaluate(
        "() => {
          const boardConfig = window.electronAPI.boardConfig;
          const read = boardConfig.getPrompts.bind(boardConfig);
          window.__promptReads = 0;
          boardConfig.getPrompts = (projectPath) => {
            window.__promptReads += 1;
            return read(projectPath);
          };
        }",
    );
    let reads = || page.evaluate("() => window.__promptReads");

    page.press("Escape");
    expect(&release).to_have_count(0);
    // Two changes while the menu is shut. A read that one of them began would come after the page has drawn, so two frames pass.
    page.evaluate(
        "async () => {
          for (const id of ['quiet-one', 'quiet-two']) {
            await window.electronAPI.boardConfig.applyPromptChange('/mock/project-a', {
              kind: 'create', prompt: { id, name: id, body: 'Quiet.', icon: 'layers' }, scope: 'team',
            });
          }
          await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
        }",
    );
    assert_eq!(reads(), 0);

    picker(&page).click();
    expect(&release).to_be_visible();
    poll(reads).to_be(1);
}

fn send_to_terminal() {
    let page = open(With::Usual);
    add_extra_prompts(&page);
    pick(&page, REVIEW_BOARD);
    let terminal = terminals(&page);
    expect(&terminal).to_be_visible();
    let session = page.evaluate(
        "async () => (await window.electronAPI.sessions.list()).find((session) => session.transient)?.id",
    );
    assert!(
        session.as_str().is_some_and(|id| !id.is_empty()),
        "the terminal's session is {session}"
    );
    show_agent_in_first_slot(&page);
    terminal.locator(r#"[aria-label="Actions"]"#).click();
    page.get_by_test_id("command-bar-kebab-prompts").hover();
    expect(&page.get_by_test_id("command-bar-kebab-prompt-manage")).to_be_visible();
    expect(&page.get_by_test_id("command-bar-kebab-prompt-extra-8")).to_be_attached();
    let flyout = page.get_by_test_id("command-bar-kebab-prompts-menu");
    poll(|| stays_inside_its_menu(&flyout)).to_be(true);
    page.get_by_test_id("command-bar-kebab-prompt-deps-project-a")
        .click();
    let wanted = json!([{ "sessionId": session, "promptId": "deps-project-a" }]);
    poll(|| terminal_sends(&page)).to_be(wanted);
    expect(&page.get_by_text("Couldn't send the prompt")).to_have_count(0);
}

fn pressed_twice_in_terminal() {
    let page = open(With::LiveTerminals(1));
    open_command_terminal(&page);
    let terminal = terminals(&page);
    expect(&terminal).to_be_visible();
    show_agent_in_first_slot(&page);
    terminal.locator(r#"[aria-label="Actions"]"#).click();
    page.get_by_test_id("command-bar-kebab-prompts").hover();
    page.get_by_test_id("command-bar-kebab-prompt-deps-project-a")
        .dblclick();
    poll(|| terminal_sends(&page)).until(|sends| *sends != json!([]));
    settle_frames(&page, 2);
    assert_eq!(
        terminal_sends(&page),
        json!([{ "sessionId": "existing-1", "promptId": "deps-project-a" }])
    );
}
