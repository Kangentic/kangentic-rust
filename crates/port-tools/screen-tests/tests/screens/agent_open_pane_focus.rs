//! Without these an agent that opens a Browser pane can put a window on top of what the user is doing, or take the keyboard away. Its
//! pane belongs in a parked window that nobody sees, until the user opens the task.
use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{WINDOW, open_app};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "an agent's open_pane shows nothing > a USER opening a task detail still focuses its terminal",
        user_opens,
    ),
    (
        "an agent's open_pane shows nothing > a closed task stays closed, and the task the user is in stays on top",
        stays_on_top,
    ),
    (
        "an agent's open_pane shows nothing > a task with no window at all opens nothing the user can see",
        no_window,
    ),
    (
        "an agent's open_pane shows nothing > a window already parked stays parked through repeated opens, on the same guest",
        repeated,
    ),
    (
        "an agent's open_pane shows nothing > the user's click on the task raises it, on the same guest, with its terminal focused",
        raised_by_click,
    ),
]);

const PROJECT: &str = "proj-agent-focus";
const TASK_A: &str = "task-focus-a";
const TASK_B: &str = "task-focus-b";
const GUEST: u32 = 8141;

/// The window of a task, as the store has it.
#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct TaskWindow {
    id: String,
    is_parked: bool,
    z_index: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Windows {
    by_task: BTreeMap<String, TaskWindow>,
    order: Vec<String>,
    focused_window_id: Option<String>,
    top_z_index: i64,
}

impl Windows {
    #[track_caller]
    fn of(&self, task: &str) -> &TaskWindow {
        match self.by_task.get(task) {
            Some(window) => window,
            None => panic!("{task} has no window: {self:?}"),
        }
    }
}

#[track_caller]
fn open() -> Page {
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = open_app(&how, &[include_str!("seeds/agent_open_pane_focus.js")]);
    page.wait_for_selector("text=Kangentic", 15_000);
    column(&page).wait_visible(10_000);
    // The core brings the app to the front each time it is asked to open a task, so the page keeps who asked.
    page.evaluate(
        "() => {
          window.__mockBrowser.reset();
          window.__mockBrowser.seedTaskUrl('task-focus-a', 'http://localhost:5173/');
          window.__mockBrowser.seedTaskUrl('task-focus-b', 'http://localhost:5173/');
          const ownership = window.electronAPI.taskDetailOwnership;
          const requestOpen = ownership.requestOpen;
          const asked = [];
          window.__detailRequests = asked;
          ownership.requestOpen = (project, task, host) => {
            asked.push(task);
            return requestOpen(project, task, host);
          };
        }",
    );
    page
}

fn column(page: &Page) -> Locator {
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
}

fn guest(page: &Page) -> Locator {
    page.get_by_test_id("browser-webview")
}

/// The title of the task window that has the keyboard.
#[track_caller]
fn focused_title(page: &Page) -> Option<String> {
    page.read(
        r#"() => {
          const active = document.activeElement;
          if (!active) return null;
          const dialog = active.closest('[data-testid="task-detail-dialog"]');
          if (!dialog) return 'OUTSIDE-ANY-WINDOW';
          return dialog.querySelector('[data-testid="task-detail-titlebar"]')?.textContent?.trim() ?? null;
        }"#,
        (),
    )
}

fn has(title: Option<&String>, words: &str) -> bool {
    title.is_some_and(|title| title.contains(words))
}

#[track_caller]
fn windows(page: &Page) -> Windows {
    page.read(
        "() => {
          const state = window.__zustandStores.window.getState();
          const byTask = {};
          for (const one of Object.values(state.windows)) {
            if (one.kind === 'task-detail') {
              byTask[one.anchor] = { id: one.id, isParked: one.parked === true, zIndex: one.zIndex };
            }
          }
          return { byTask, order: state.order, focusedWindowId: state.focusedWindowId, topZIndex: state.zCounter };
        }",
        (),
    )
}

/// The tasks that the core was asked to open.
#[track_caller]
fn detail_requests(page: &Page) -> Vec<String> {
    page.read("() => window.__detailRequests", ())
}

#[track_caller]
fn emit_agent_open(page: &Page, task: &str) {
    page.evaluate_with(
        "([project, task]) => { window.__mockBrowser.emitPaneOpenRequest(project, task); }",
        [PROJECT, task],
    );
}

/// Opens a task as a user does.
#[track_caller]
fn open_by_click(page: &Page, title: &str) {
    column(page)
        .locator(&format!("text={title}"))
        .first()
        .click();
    poll(|| focused_title(page))
        .timeout(10_000)
        .until(|seen| has(seen.as_ref(), title));
}

/// Gives the only pane its guest, and waits until the pane has told the core of it. This browser has no real `<webview>`, so the
/// element gets what the app asks a guest for, and says that it is ready.
#[track_caller]
fn register_guest(page: &Page) {
    guest(page).wait_attached(10_000);
    page.evaluate_with(
        r#"(guest) => {
          const element = document.querySelector('[data-testid="browser-webview"]');
          if (!element) throw new Error('browser-webview element not found');
          element.getWebContentsId = () => guest;
          element.getURL = () => 'http://localhost:5173/';
          element.dispatchEvent(new Event('dom-ready'));
        }"#,
        GUEST,
    );
    poll(|| pane_calls(page, "register"))
        .timeout(10_000)
        .until(|count| *count > 0);
}

/// How often the guest was told to the core (`register`) or taken back (`unregister`).
#[track_caller]
fn pane_calls(page: &Page, kind: &str) -> usize {
    page.read(
        "([kind, guest]) => window.__mockBrowser.getPaneCalls().filter((call) => {
          if (call.type !== kind) return false;
          return (kind === 'register' ? call.input.webContentsId : call.webContentsId) === guest;
        }).length",
        json!([kind, GUEST]),
    )
}

#[track_caller]
fn frame_style(page: &Page, window: &str) -> Value {
    page.get_by_test_id(&format!("window-frame-{window}"))
        .evaluate(
            "(element) => ({
              opacity: getComputedStyle(element).opacity,
              visibility: getComputedStyle(element).visibility,
              inert: element.hasAttribute('inert'),
            })",
        )
}

/// A change that lets no window open and no terminal have the keyboard would pass all the others, and break the app.
fn user_opens() {
    let page = open();
    open_by_click(&page, "Focus Task A");
    poll(|| detail_requests(&page)).until(|asked| asked.iter().any(|task| task == TASK_A));
}

fn stays_on_top() {
    let page = open();
    open_by_click(&page, "Focus Task A");
    let before = windows(&page);
    let asked = detail_requests(&page).len();

    emit_agent_open(&page, TASK_B);
    register_guest(&page);

    let after = windows(&page);
    assert!(after.of(TASK_B).is_parked, "{after:?}");
    // The user's window keeps all it had: the keyboard, the place on top, and the only place in the order.
    let mine = before.of(TASK_A);
    assert_eq!(after.focused_window_id.as_ref(), Some(&mine.id));
    assert_eq!(after.order, [mine.id.as_str()]);
    assert_eq!(after.top_z_index, before.top_z_index);
    assert_eq!(after.of(TASK_A).z_index, mine.z_index);

    // Transparent and not `hidden`, so that its guest goes on drawing.
    assert_eq!(
        frame_style(&page, &after.of(TASK_B).id),
        json!({ "opacity": "0", "visibility": "visible", "inert": true })
    );
    assert_eq!(
        detail_requests(&page).len(),
        asked,
        "the core was asked to open a task"
    );
    poll(|| focused_title(&page))
        .timeout(3_000)
        .pauses(&[200])
        .until(|seen| has(seen.as_ref(), "Focus Task A"));
}

fn no_window() {
    let page = open();
    emit_agent_open(&page, TASK_B);
    register_guest(&page);

    let after = windows(&page);
    assert!(after.of(TASK_B).is_parked, "{after:?}");
    assert_eq!(after.focused_window_id, None);
    assert_eq!(after.order, Vec::<String>::new());
    assert_eq!(detail_requests(&page), Vec::<String>::new());
}

/// An agent also goes to another address by this push, so it comes again and again.
fn repeated() {
    let page = open();
    emit_agent_open(&page, TASK_B);
    register_guest(&page);
    let parked = windows(&page);

    emit_agent_open(&page, TASK_B);
    emit_agent_open(&page, TASK_B);

    assert_eq!(windows(&page).of(TASK_B), parked.of(TASK_B));
    assert_eq!(detail_requests(&page), Vec::<String>::new());
    assert_eq!(pane_calls(&page, "unregister"), 0);
    expect(&guest(&page)).to_have_count(1);
}

fn raised_by_click() {
    let page = open();
    emit_agent_open(&page, TASK_B);
    register_guest(&page);
    let before = windows(&page);
    let parked = &before.of(TASK_B).id;

    open_by_click(&page, "Focus Task B");

    let after = windows(&page);
    let raised = after.of(TASK_B);
    assert_eq!((&raised.id, raised.is_parked), (parked, false));
    assert_eq!(after.focused_window_id.as_ref(), Some(parked));
    assert_eq!(frame_style(&page, parked)["opacity"], "1");
    assert_eq!(pane_calls(&page, "register"), 1);
    assert_eq!(pane_calls(&page, "unregister"), 0);
    expect(&guest(&page)).to_have_count(1);
}
