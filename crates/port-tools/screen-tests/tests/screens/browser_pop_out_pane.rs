//! A Browser pane or the changes of a task in a window of their own. Without these such a window says that the task has no agent or no
//! changes although it has, for a moment or for good, and a link the user clicked goes nowhere.
use serde::Serialize;
use serde_json::{Value, json};

use crate::app::{fill, open_app, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Detached Browser window > mounts the task's pane and registers its guest when the task's project is open",
        task_of_the_open_project,
    ),
    (
        "Detached Browser window > mouse back and forward inside the page navigate the detached pane",
        mouse_back_and_forward,
    ),
    (
        "Detached Browser window > mounts the pane from the task's own row when the open board does not hold it",
        task_of_another_project,
    ),
    (
        "Detached Browser window > shows a spinner, then the no-session text, for a task with no agent",
        no_agent,
    ),
    (
        "Detached Browser window > holds the spinner for a task with no agent until the session sync answers",
        no_agent_and_late_sessions,
    ),
    (
        "Detached Browser window > never flashes the no-session text while the session sync is in flight for a task that has an agent",
        agent_and_late_sessions,
    ),
    (
        "Detached Browser window > loads a relayed link through a pane already showing a page, and ignores another owner's",
        link_into_a_page,
    ),
    (
        "Detached Browser window > opens a relayed link as the first page of a pane with none",
        link_as_the_first_page,
    ),
    (
        "Detached Browser window for a Command Terminal > loads a relayed link through the slot's pane, and ignores another slot's",
        link_for_a_terminal,
    ),
    (
        "Detached Browser window for a Command Terminal > opens a relayed link as the first page of a slot's pane with none, and keeps another slot's out of the store",
        first_page_for_a_terminal,
    ),
    (
        "Detached Changes window > mounts the live task's panel rather than the empty state",
        changes_of_a_live_task,
    ),
    (
        "Detached Changes window > waits for the board before saying a live task it does not hold has no changes",
        changes_wait_for_the_board,
    ),
]);

const PROJECT: &str = "proj-popout-pane";
const OTHER_PROJECT: &str = "proj-popout-other";
const TASK: &str = "task-popout-pane";
const SESSION: &str = "sess-popout-pane";
/// A place of the Command Terminal. It has a pane as a task has one, and no card on the board.
const TERMINAL: &str = "command-terminal::proj-popout-pane::slot-1";
const OTHER_TERMINAL: &str = "command-terminal::proj-popout-pane::slot-2";
const TERMINAL_SESSION: &str = "sess-popout-command-terminal";
const URL: &str = "http://localhost:5173/";
const GUEST: u32 = 5151;

const HOLD_SESSIONS: &str = include_str!("seeds/browser_pop_out_pane_hold_sessions.js");
const COUNT_READS: &str = include_str!("seeds/browser_pop_out_pane_count_reads.js");
/// The mock keeps the next answer about the board until `__mockReleaseTaskList` is called.
const HOLD_BOARD: &str = "window.__mockHoldNextTaskList = true;";

/// A window of its own, and what is there as it starts.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Setup {
    /// `browser` or `changes`.
    kind: &'static str,
    owner: &'static str,
    /// The project that the main window shows.
    current_project_id: &'static str,
    has_agent: bool,
    /// Whether the pane has a page that it opens on.
    has_address: bool,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            kind: "browser",
            owner: TASK,
            current_project_id: PROJECT,
            has_agent: true,
            has_address: true,
        }
    }
}

#[track_caller]
fn open(setup: &Setup, scripts: &[&str]) -> Page {
    let how = Open {
        size: Some((1200, 800)),
        ..Open::default()
    };
    let seed = fill(
        include_str!("seeds/browser_pop_out_pane.js"),
        &[("SETUP", &json!(setup).to_string())],
    );
    let mut all = vec![
        seed.as_str(),
        include_str!("seeds/browser_pop_out_pane_watch.js"),
    ];
    all.extend(scripts);
    let page = open_app(&how, &all);
    // A window of its own does not draw the name of the app. Before it draws anything, "no spinner" would be true too.
    page.locator("#root > *").first().wait_attached(10_000);
    page
}

fn guest(page: &Page) -> Locator {
    page.get_by_test_id("browser-webview")
}

fn spinner(page: &Page) -> Locator {
    page.get_by_test_id("popout-browser-loading")
}

fn no_session(page: &Page) -> Locator {
    page.get_by_text("No active session for this task")
}

/// The texts for an empty window that were there at any time.
#[track_caller]
fn empty_texts_seen(page: &Page) -> Vec<String> {
    page.read("() => window.__sawEmptyText", ())
}

/// `loading`, `empty` and `pane`, in the order in which they came.
#[track_caller]
fn states(page: &Page) -> Vec<String> {
    page.read("() => window.__browserStates", ())
}

/// Whether the board of the open project has the task.
#[track_caller]
fn is_on_the_board(page: &Page) -> bool {
    page.read(
        "async (id) => (await window.electronAPI.tasks.list()).some((task) => task.id === id)",
        TASK,
    )
}

/// Gives the pane its guest, waits until the core was told of it, and gives back whose it is.
#[track_caller]
fn register_guest(page: &Page) -> Value {
    guest(page).wait_attached(10_000);
    // This browser has no real `<webview>`, so the element gets what the app asks a guest for, and says that it is ready.
    page.evaluate_with(
        r#"([guest, url]) => {
          const element = document.querySelector('[data-testid="browser-webview"]');
          if (!element) throw new Error('the pane has no webview');
          element.getWebContentsId = () => guest;
          element.getURL = () => url;
          element.dispatchEvent(new Event('dom-ready'));
        }"#,
        json!([GUEST, URL]),
    );
    let is_told = || {
        page.evaluate_with(
            "(guest) => window.__mockBrowser.getPaneCalls()
              .some((call) => call.type === 'register' && call.input.webContentsId === guest)",
            GUEST,
        )
    };
    poll(is_told).to_be(true);
    page.evaluate(
        "() => {
          const { input } = window.__mockBrowser.getPaneCalls().find((call) => call.type === 'register');
          return { sessionId: input.sessionId, taskId: input.taskId, projectId: input.projectId };
        }",
    )
}

/// What the core has to be told of the guest.
fn belongs_to(owner: &str, session: &str) -> Value {
    json!({ "sessionId": session, "taskId": owner, "projectId": PROJECT })
}

/// Waits until the window has read its task, and has drawn what comes of it.
#[track_caller]
fn wait_for_task(page: &Page) {
    poll(|| page.read::<u32>("() => window.__taskReads", ()))
        .timeout(10_000)
        .until(|count| *count >= 1);
    settle_frames(page, 2);
}

/// Waits until only the answer about the sessions is missing.
#[track_caller]
fn wait_for_held_sessions(page: &Page) {
    poll(|| page.read::<u32>("() => window.__sessionsAsked", ()))
        .timeout(10_000)
        .until(|count| *count >= 1);
    wait_for_task(page);
}

#[track_caller]
fn release_sessions(page: &Page) {
    page.evaluate("() => { window.__releaseSessions(); }");
}

/// The core hands over a link that the user clicked in the main window. This window has a store of its own, so there is no other way.
#[track_caller]
fn relay(page: &Page, owner: &str, url: &str) {
    page.evaluate_with(
        "([owner, url]) => { window.__mockBrowser.emitNavigateRequest(owner, url); }",
        [owner, url],
    );
}

/// Has the guest keep each address it is told to load.
#[track_caller]
fn keep_loads(page: &Page) {
    page.evaluate(
        r#"() => {
          window.__loads = [];
          document.querySelector('[data-testid="browser-webview"]').loadURL = (url) => {
            window.__loads.push(url);
            return Promise.resolve();
          };
        }"#,
    );
}

#[track_caller]
fn loads(page: &Page) -> Value {
    page.evaluate("() => window.__loads")
}

fn task_of_the_open_project() {
    let page = open(&Setup::default(), &[]);
    assert!(is_on_the_board(&page), "the mock's board has no task");
    assert_eq!(register_guest(&page), belongs_to(TASK, SESSION));
    assert_eq!(empty_texts_seen(&page), Vec::<String>::new());
}

/// The core sends these buttons to the window that has the guest. Nothing touches the pane here, because the number of the guest says
/// which one is meant.
fn mouse_back_and_forward() {
    let page = open(&Setup::default(), &[]);
    register_guest(&page);
    page.evaluate(
        r#"() => {
          window.__canGo = true;
          window.__went = [];
          Object.assign(document.querySelector('[data-testid="browser-webview"]'), {
            canGoBack: () => window.__canGo,
            canGoForward: () => window.__canGo,
            goBack: () => { window.__went.push('goBack'); },
            goForward: () => { window.__went.push('goForward'); },
          });
        }"#,
    );
    let went = || page.evaluate("() => window.__went");
    let tap = |button: &str| {
        page.evaluate_with(
            "([guest, button]) => {
              const now = Date.now();
              window.__mockBrowser.emitGuestMouseButton(guest, button, 'down', now);
              window.__mockBrowser.emitGuestMouseButton(guest, button, 'up', now + 40);
            }",
            json!([GUEST, button]),
        );
    };
    tap("back");
    tap("forward");
    poll(went).to_be(json!(["goBack", "goForward"]));

    // The page acts inside the call, so what is read after it is final.
    page.evaluate("() => { window.__canGo = false; }");
    tap("back");
    assert_eq!(went(), json!(["goBack", "goForward"]));
}

/// The board has the tasks of the open project only. So the window has to read its own task by itself.
fn task_of_another_project() {
    let setup = Setup {
        current_project_id: OTHER_PROJECT,
        ..Setup::default()
    };
    let page = open(&setup, &[]);
    assert!(!is_on_the_board(&page), "the mock's board has the task");
    assert_eq!(register_guest(&page), belongs_to(TASK, SESSION));
    assert_eq!(empty_texts_seen(&page), Vec::<String>::new());
}

fn without_agent() -> Setup {
    Setup {
        has_agent: false,
        ..Setup::default()
    }
}

fn no_agent() {
    let page = open(&without_agent(), &[]);
    expect(&no_session(&page)).timeout(10_000).to_be_visible();
    expect(&spinner(&page)).to_have_count(0);
    expect(&guest(&page)).to_have_count(0);

    assert_eq!(states(&page), ["loading", "empty"]);
    let registers = page.evaluate(
        "() => window.__mockBrowser.getPaneCalls().filter((call) => call.type === 'register').length",
    );
    assert_eq!(registers, 0);
}

fn no_agent_and_late_sessions() {
    let page = open(&without_agent(), &[HOLD_SESSIONS, COUNT_READS]);
    wait_for_held_sessions(&page);
    expect(&spinner(&page)).to_be_visible();
    assert_eq!(empty_texts_seen(&page), Vec::<String>::new());
    assert_eq!(states(&page), ["loading"]);

    release_sessions(&page);
    expect(&no_session(&page)).timeout(10_000).to_be_visible();
    expect(&spinner(&page)).to_have_count(0);
    expect(&guest(&page)).to_have_count(0);
    assert_eq!(states(&page), ["loading", "empty"]);
}

fn agent_and_late_sessions() {
    let page = open(&Setup::default(), &[HOLD_SESSIONS, COUNT_READS]);
    wait_for_held_sessions(&page);
    expect(&spinner(&page)).to_be_visible();
    expect(&guest(&page)).to_have_count(0);
    assert_eq!(empty_texts_seen(&page), Vec::<String>::new());

    release_sessions(&page);
    assert_eq!(register_guest(&page), belongs_to(TASK, SESSION));
    assert_eq!(empty_texts_seen(&page), Vec::<String>::new());
    assert_eq!(states(&page), ["loading", "pane"]);
}

fn link_into_a_page() {
    let page = open(&Setup::default(), &[]);
    register_guest(&page);
    keep_loads(&page);
    let linked = "http://localhost:5173/linked";
    relay(&page, "task-someone-else", linked);
    relay(&page, TASK, linked);

    // If the first one had come through, the link would be there twice.
    poll(|| loads(&page)).to_be(json!([linked]));
    expect(&guest(&page)).to_have_count(1);
    expect(&guest(&page)).to_have_attribute("src", URL);
}

fn link_as_the_first_page() {
    let setup = Setup {
        has_address: false,
        ..Setup::default()
    };
    let page = open(&setup, &[]);
    expect(&spinner(&page)).timeout(10_000).to_have_count(0);
    expect(&guest(&page)).to_have_count(0);

    let linked = "http://localhost:5173/linked";
    relay(&page, TASK, linked);
    expect(&guest(&page))
        .timeout(10_000)
        .to_have_attribute("src", linked);
}

fn link_for_a_terminal() {
    let setup = Setup {
        owner: TERMINAL,
        ..Setup::default()
    };
    let page = open(&setup, &[]);
    // The pane found its session by the terminal in this place, because no task has it.
    assert_eq!(
        register_guest(&page),
        belongs_to(TERMINAL, TERMINAL_SESSION)
    );
    keep_loads(&page);
    let linked = "http://localhost:5173/linked-from-command-terminal";
    relay(&page, OTHER_TERMINAL, linked);
    relay(&page, TERMINAL, linked);

    poll(|| loads(&page)).to_be(json!([linked]));
    settle_frames(&page, 2);
    assert_eq!(loads(&page), json!([linked]));
}

fn first_page_for_a_terminal() {
    let setup = Setup {
        owner: TERMINAL,
        has_address: false,
        ..Setup::default()
    };
    let page = open(&setup, &[]);
    expect(&spinner(&page)).timeout(10_000).to_have_count(0);
    expect(&no_session(&page)).to_have_count(0);

    let linked = "http://localhost:5173/linked-first-page";
    relay(&page, OTHER_TERMINAL, linked);
    settle_frames(&page, 2);
    let waiting: Vec<String> = page.read(
        "() => Object.keys(window.__zustandStores.session.getState().browserNavigateRequests ?? {})",
        (),
    );
    assert!(
        !waiting.iter().any(|owner| owner == OTHER_TERMINAL),
        "{waiting:?}"
    );
    expect(&guest(&page)).to_have_count(0);

    relay(&page, TERMINAL, linked);
    expect(&guest(&page))
        .timeout(10_000)
        .to_have_attribute("src", linked);
}

/// The choice between working, staged and branch, which only the changes of a live task have.
fn scope(page: &Page) -> Locator {
    page.get_by_test_id("changes-scope-select")
}

fn no_changes(page: &Page) -> Locator {
    page.get_by_test_id("popout-changes-none")
}

fn changes_of_a_live_task() {
    let setup = Setup {
        kind: "changes",
        ..Setup::default()
    };
    let page = open(&setup, &[]);
    assert!(is_on_the_board(&page), "the mock's board has no task");
    expect(&scope(&page)).timeout(10_000).to_be_visible();
    expect(&no_changes(&page)).to_have_count(0);
    assert_eq!(empty_texts_seen(&page), Vec::<String>::new());
}

/// The board of another project never has the task. The window may say that nothing has changed only once that board has answered.
fn changes_wait_for_the_board() {
    let setup = Setup {
        kind: "changes",
        current_project_id: OTHER_PROJECT,
        ..Setup::default()
    };
    let page = open(&setup, &[COUNT_READS, HOLD_BOARD]);
    let is_held = || page.evaluate("() => typeof window.__mockReleaseTaskList === 'function'");
    poll(is_held).timeout(10_000).to_be(true);
    wait_for_task(&page);
    // Only now, because the first one to ask for the board is the one that is held.
    assert!(!is_on_the_board(&page), "the mock's board has the task");

    let spinning = page.locator("svg.animate-spin");
    expect(&spinning).to_have_count(1);
    expect(&no_changes(&page)).to_have_count(0);
    expect(&scope(&page)).to_have_count(0);
    assert_eq!(empty_texts_seen(&page), Vec::<String>::new());

    page.evaluate("() => { window.__mockReleaseTaskList(); }");
    expect(&no_changes(&page)).timeout(10_000).to_be_visible();
    expect(&spinning).to_have_count(0);
    expect(&scope(&page)).to_have_count(0);
}
