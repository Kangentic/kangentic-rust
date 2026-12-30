//! A task whose agent runs, with a Browser pane.
//!
//! The page has no real `<webview>`: the element is there and can do nothing. A test gives it what the app asks a guest for, and lets
//! it say that it is ready. The core knows a guest by its number. So a guest that lives on is one that was told to the core once and
//! never taken back, which no look at the page can tell from a new one in its place.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::app::{WINDOW, open_app};
use crate::expect::poll;
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};

pub const PROJECT: &str = "proj-browser";
pub const TASK: &str = "task-browser";
pub const SESSION: &str = "sess-browser";
pub const TITLE: &str = "Browser Task";
/// The address of the pane. Nothing loads it.
pub const URL: &str = "http://localhost:5173/";
/// The number of the guest.
pub const GUEST: u32 = 7171;

/// One project that has the browser of Kangentic, and one task in Code Review with an agent that runs.
pub const SEED: &str = r"
window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  const path = '/mock/browser-pane';
  state.projects.push({
    id: 'proj-browser', name: 'Pane Origin', path, github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  state.projectConfigs[path] = { browser: { enabled: true } };
  state.DEFAULT_SWIMLANES.forEach((lane, position) => {
    const id = 'lane-' + lane.name.toLowerCase().replace(/\s+/g, '-');
    state.swimlanes.push({ ...lane, id, position, created_at: now });
  });
  state.sessions.push({
    id: 'sess-browser', taskId: 'task-browser', projectId: 'proj-browser', pid: 9100, status: 'running', shell: 'bash',
    cwd: path, startedAt: now, exitCode: null,
  });
  state.tasks.push({
    id: 'task-browser', title: 'Browser Task', description: 'It has a pane', swimlane_id: 'lane-code-review', position: 0,
    agent: 'claude', session_id: 'sess-browser', worktree_path: null, branch_name: null, pr_number: null, pr_url: null,
    base_branch: 'main', archived_at: null, created_at: now, updated_at: now,
  });
  return { currentProjectId: 'proj-browser' };
});
";

/// What the page keeps about the pane of the task.
#[derive(Debug, Deserialize, PartialEq)]
pub struct Flags {
    pub open: bool,
    /// Hidden, and its guest lives on.
    pub held: bool,
    pub guest: Option<u32>,
}

/// The board with that task. `more` runs after the seed.
#[track_caller]
pub fn open(more: &[&str]) -> Page {
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let mut scripts = vec![SEED];
    scripts.extend(more);
    let page = open_app(&how, &scripts);
    page.wait_for_selector("text=Kangentic", 15_000);
    column(&page).wait_visible(10_000);
    page
}

pub fn column(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
}

pub fn card(page: &Page) -> Locator {
    column(page).locator(&format!("text={TITLE}")).first()
}

pub fn pane(page: &Page) -> Locator {
    page.get_by_test_id("browser-pane")
}

pub fn guest(page: &Page) -> Locator {
    page.get_by_test_id("browser-webview")
}

/// The button of the task window that shows and hides the pane.
pub fn toggle(page: &Page) -> Locator {
    page.get_by_test_id("browser-toggle")
}

/// Where a hidden pane lies while its guest lives on.
pub fn held(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-browser-held")
}

/// The part of the task window beside the terminal.
pub fn right_panel(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-right-panel")
}

/// The style of an element as the page computes it.
#[track_caller]
pub fn style(element: &Locator, name: &str) -> Value {
    element.evaluate_with("(element, name) => getComputedStyle(element)[name]", name)
}

/// Opens the task and its pane.
#[track_caller]
pub fn show_pane(page: &Page) {
    card(page).click();
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(5_000);
    // The task remembers that its pane was open, and then the button would close it.
    let pane = pane(page);
    if !pane.is_visible() {
        toggle(page).click();
    }
    pane.wait_visible(5_000);
}

/// Gives the pane its guest, which says that it is ready.
#[track_caller]
pub fn attach_guest(page: &Page) {
    guest(page).wait_attached(5_000);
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
}

/// Forgets what the core was told, and gives the task its address. This also takes away the address of the project.
#[track_caller]
pub fn reset_with_url(page: &Page) {
    page.evaluate_with(
        "([task, url]) => {
          window.__mockBrowser.reset();
          window.__mockBrowser.seedTaskUrl(task, url);
        }",
        [TASK, URL],
    );
}

/// Opens the pane with a guest, and waits until the core knows it.
#[track_caller]
pub fn open_registered(page: &Page) {
    reset_with_url(page);
    show_pane(page);
    attach_guest(page);
    poll(|| calls(page, "register")).until(|count| *count > 0);
}

/// How often the core was told of the guest: `register`, `unregister` or `user-close`.
#[track_caller]
pub fn calls(page: &Page, kind: &str) -> usize {
    page.read(
        "([kind, guest]) => window.__mockBrowser.getPaneCalls().filter((call) => {
          if (call.type !== kind) return false;
          return (kind === 'register' ? call.input.webContentsId : call.webContentsId) === guest;
        }).length",
        json!([kind, GUEST]),
    )
}

/// Where the core was told that the guest is, in their order: `showing`, `hidden` or `parked`.
#[track_caller]
pub fn visibility_reports(page: &Page) -> Vec<String> {
    page.read(
        "(guest) => window.__mockBrowser.getPaneCalls().flatMap((call) => {
          if (call.type === 'register' && call.input.webContentsId === guest && call.input.visibility) {
            return [call.input.visibility];
          }
          return call.type === 'visibility' && call.webContentsId === guest ? [call.visibility] : [];
        })",
        GUEST,
    )
}

#[track_caller]
pub fn flags(page: &Page) -> Flags {
    page.read(
        "(task) => {
          const state = window.__zustandStores.session.getState();
          return {
            open: state.browserOpenTasks.has(task),
            held: state.browserHeldTasks.has(task),
            guest: state.browserGuestTasks.get(task) ?? null,
          };
        }",
        TASK,
    )
}

/// The `id` of the task's window and whether it is `parked`, or null without a window. To the browser a parked window is visible,
/// because it is only transparent.
#[track_caller]
pub fn task_window(page: &Page) -> Value {
    page.evaluate_with(
        "(task) => {
          const windows = Object.values(window.__zustandStores.window.getState().windows);
          const found = windows.find((one) => one.kind === 'task-detail' && one.anchor === task);
          return found ? { id: found.id, parked: found.parked === true } : null;
        }",
        TASK,
    )
}

/// Closes the window by Escape. The terminal has the keyboard, so the key goes to the document itself.
#[track_caller]
pub fn send_escape(page: &Page) {
    page.evaluate(
        "() => {
          document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
        }",
    );
}

/// The core says that an agent opens the pane: a project, a task, and perhaps `for-user` or `own-work`.
#[track_caller]
pub fn request_open(page: &Page, words: impl Serialize) {
    page.evaluate_with(
        "(words) => { window.__mockBrowser.emitPaneOpenRequest(...words); }",
        words,
    );
}

/// The core says that an agent closes the pane.
#[track_caller]
pub fn request_close(page: &Page) {
    page.evaluate_with(
        "([project, task]) => { window.__mockBrowser.emitPaneCloseRequest(project, [task]); }",
        [PROJECT, TASK],
    );
}

/// The agent of the task ends.
#[track_caller]
pub fn end_session(page: &Page) {
    page.evaluate_with(
        "(task) => {
          // The mock's core still has it as running, and a window that asks would bring it back.
          window.electronAPI.sessions.reconcile = async () => null;
          const { session } = window.__zustandStores;
          const sessions = session.getState().sessions
            .map((one) => (one.taskId === task ? { ...one, status: 'exited' } : one));
          session.setState({ sessions, _sessionByTaskId: new Map(sessions.map((one) => [one.taskId, one])) });
        }",
        TASK,
    );
}
