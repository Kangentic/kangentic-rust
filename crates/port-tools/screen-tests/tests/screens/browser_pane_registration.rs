//! The Browser pane tells the core which page belongs to which task, and takes it back when that page goes. Without these an agent
//! drives a page that is dead or another task's, or loses its page although the user still sees it.
use serde_json::{Value, json};

use crate::app::settle_frames;
use crate::browser_pane::{
    GUEST, PROJECT, SESSION, TASK, URL, attach_guest, calls, guest, open, open_registered,
    request_close, reset_with_url, show_pane,
};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "BrowserPaneActive - webContents registration > sends the pane widget size at registration, in the same turn and before any resize",
        size_with_the_registration,
    ),
    (
        "BrowserPaneActive - webContents registration > calls registerPane on dom-ready with correct payload and unregisterPane on unmount",
        registers_and_unregisters,
    ),
    (
        "BrowserPaneActive - webContents registration > a mounted pane keeps its webContentsId across a repeat dom-ready, and ignores another pane's zoom broadcast",
        ready_again,
    ),
    (
        "BrowserPaneActive - webContents registration > a session rotation re-registers the same guest under the new owner without unregistering it",
        another_session,
    ),
    (
        "BrowserPaneActive - webContents registration > a guest destroyed under a mounted pane closes the pane, keeps the URL, and is never re-sent",
        guest_dies,
    ),
    (
        "BrowserPaneActive - webContents registration > a page that closes itself before it registers closes the pane and forgets its URL",
        page_closes_itself,
    ),
    (
        "BrowserPaneActive - webContents registration > a second destroyed for the same dead guest has no further effect",
        guest_dies_twice,
    ),
    (
        "BrowserPaneActive - webContents registration > closing the main window keeps a task pane mounted through main's close push and the guest dying",
        window_closes,
    ),
    (
        "BrowserPaneActive - webContents registration > a new guest in the same element lets the old one go and registers",
        another_guest,
    ),
    (
        "BrowserPaneActive - project of a live pane > a project switch never re-registers the pane under the open board's project",
        project_switch,
    ),
]);

const OTHER_GUEST: u32 = GUEST + 1;

/// The task with its pane open. The element for the guest is there, and the guest is not.
#[track_caller]
fn open_with_pane() -> Page {
    let page = open(&[]);
    reset_with_url(&page);
    show_pane(&page);
    guest(&page).wait_attached(5_000);
    page
}

/// The same with a guest that the core knows.
#[track_caller]
fn open_with_guest() -> Page {
    let page = open(&[]);
    open_registered(&page);
    page
}

/// Events of the guest, all in one turn of the page.
#[track_caller]
fn guest_says(page: &Page, events: &[&str]) {
    page.evaluate_with(
        r#"(names) => {
          const element = document.querySelector('[data-testid="browser-webview"]');
          if (!element) throw new Error('the pane has no webview');
          for (const name of names) element.dispatchEvent(new Event(name));
        }"#,
        events,
    );
}

/// All that the pane told the core, in its order.
#[track_caller]
fn pane_calls(page: &Page) -> Vec<Value> {
    page.read("() => window.__mockBrowser.getPaneCalls()", ())
}

fn is_register(call: &Value, guest: u32) -> bool {
    call["type"] == "register" && call["input"]["webContentsId"] == guest
}

fn is_unregister(call: &Value, guest: u32) -> bool {
    call["type"] == "unregister" && call["webContentsId"] == guest
}

fn size_with_the_registration() {
    let page = open_with_pane();
    // The guest is ready and the calls are read in one turn. A later size comes from the observer of the element, and not here.
    let calls: Vec<Value> = page.read(
        r#"([guest, url]) => {
          const element = document.querySelector('[data-testid="browser-webview"]');
          if (!element) throw new Error('the pane has no webview');
          element.getWebContentsId = () => guest;
          element.getURL = () => url;
          element.dispatchEvent(new Event('dom-ready'));
          return window.__mockBrowser.getPaneCalls();
        }"#,
        json!([GUEST, URL]),
    );
    let sizes: Vec<&Value> = calls
        .iter()
        .filter(|call| call["type"] == "widget-size" && call["webContentsId"] == GUEST)
        .collect();
    assert_eq!(sizes.len(), 1, "{calls:?}");
    let is_positive = |side: &str| sizes[0][side].as_f64().is_some_and(|size| size > 0.0);
    assert!(is_positive("width"), "{sizes:?}");
    assert!(is_positive("height"), "{sizes:?}");
    // The size is that of a guest which the core has to know already.
    let place = |kind: &str| calls.iter().position(|call| call["type"] == kind);
    assert!(place("register").is_some(), "{calls:?}");
    assert!(place("widget-size") > place("register"), "{calls:?}");
}

fn registers_and_unregisters() {
    let page = open_with_pane();
    attach_guest(&page);
    poll(|| calls(&page, "register") > 0).to_be(true);

    let all = pane_calls(&page);
    let register = all.iter().find(|call| call["type"] == "register");
    assert!(register.is_some(), "{all:?}");
    let told = register.map_or(&Value::Null, |call| &call["input"]);
    assert_eq!(told["sessionId"], SESSION);
    assert_eq!(told["taskId"], TASK);
    assert_eq!(told["webContentsId"], GUEST);
    // The core looks for a page by its project, so the pane has to say it.
    assert_eq!(told["projectId"], PROJECT);

    // The user's own ways to close keep the guest while the agent runs. Only the close of an agent takes the pane away.
    request_close(&page);
    guest(&page).wait_detached(5_000);
    poll(|| calls(&page, "unregister") > 0).to_be(true);
}

fn ready_again() {
    let page = open_with_pane();
    attach_guest(&page);
    let registers = || {
        pane_calls(&page)
            .iter()
            .filter(|call| call["type"] == "register")
            .count()
    };
    poll(registers).until(|count| *count > 0);

    // A guest says this again at each page it loads. If the pane let it go and told it anew, the agent would lose it each time.
    guest_says(&page, &["dom-ready"]);

    let zoom = page.get_by_test_id("browser-zoom-reset");
    let before = zoom.text_content();
    let emit_zoom = |factor: f64, guest: u32| {
        page.evaluate_with(
            "([factor, guest]) => { window.__mockBrowser.emitZoomChanged(factor, guest); }",
            json!([factor, guest]),
        );
    };
    // Another number than the one below, so that a pane which takes it cannot look right.
    emit_zoom(2.0, OTHER_GUEST);
    settle_frames(&page, 2);
    poll(|| zoom.text_content())
        .timeout(2_000)
        .to_be(before.as_str());
    emit_zoom(1.5, GUEST);
    poll(|| zoom.text_content()).until(|text| *text != before);

    let all = pane_calls(&page);
    let registers: Vec<&Value> = all
        .iter()
        .filter(|call| call["type"] == "register")
        .collect();
    assert_eq!(registers.len(), 1, "{all:?}");
    assert_eq!(registers[0]["input"]["webContentsId"], GUEST);
    // A pane that never had a guest can say that it goes, so this counts only this guest.
    let gone = all.iter().filter(|call| is_unregister(call, GUEST)).count();
    assert_eq!(gone, 0, "{all:?}");
}

/// After `/clear` the task has another session and the same page. The agent keeps what it holds of the page only if the guest is
/// never taken back.
fn another_session() {
    let page = open_with_pane();
    attach_guest(&page);
    poll(|| calls(&page, "register") > 0).to_be(true);

    let rotated = format!("{SESSION}-rotated");
    page.evaluate_with(
        "([task, rotated]) => {
          const { session } = window.__zustandStores;
          const sessions = session.getState().sessions
            .map((one) => (one.taskId === task ? { ...one, id: rotated } : one));
          session.setState({ sessions, _sessionByTaskId: new Map(sessions.map((one) => [one.taskId, one])) });
        }",
        [TASK, rotated.as_str()],
    );
    let is_told = || {
        pane_calls(&page)
            .iter()
            .any(|call| is_register(call, GUEST) && call["input"]["sessionId"] == rotated)
    };
    poll(is_told).to_be(true);

    let all = pane_calls(&page);
    let mut guests: Vec<&Value> = all
        .iter()
        .filter(|call| call["type"] == "register")
        .map(|call| &call["input"]["webContentsId"])
        .collect();
    guests.dedup();
    assert_eq!(guests, [GUEST]);
    let gone = all.iter().filter(|call| is_unregister(call, GUEST)).count();
    assert_eq!(gone, 0, "{all:?}");
    expect(&guest(&page)).to_have_count(1);
}

/// The element of a dead guest stays, and still answers with the dead number. So the pane has to go, and the next one that opens gets
/// an element of its own.
fn guest_dies() {
    let page = open_with_guest();
    guest_says(&page, &["destroyed", "dom-ready"]);
    guest(&page).wait_detached(5_000);

    let after = page.evaluate_with(
        "async (task) => {
          const state = window.__zustandStores.session.getState();
          return {
            guest: state.browserGuestTasks.get(task) ?? null,
            open: state.browserOpenTasks.has(task),
            savedUrl: (await window.electronAPI.browser.getUrls(task)).taskOverride,
            registers: window.__mockBrowser.getPaneCalls().filter((call) => call.type === 'register').length,
          };
        }",
        TASK,
    );
    assert_eq!(
        after,
        json!({ "guest": null, "open": false, "savedUrl": URL, "registers": 1 })
    );
}

/// A page can call `window.close()` while it still loads. Then its guest is never ready, and the core has nothing it could close.
fn page_closes_itself() {
    let page = open_with_pane();
    guest_says(&page, &["close", "destroyed"]);
    guest(&page).wait_detached(5_000);

    let saved_url = || {
        page.evaluate_with(
            "async (task) => (await window.electronAPI.browser.getUrls(task)).taskOverride",
            TASK,
        )
    };
    poll(saved_url).to_be(Value::Null);
    let after = page.evaluate_with(
        "(task) => ({
          open: window.__zustandStores.session.getState().browserOpenTasks.has(task),
          registers: window.__mockBrowser.getPaneCalls().filter((call) => call.type === 'register').length,
        })",
        TASK,
    );
    assert_eq!(after, json!({ "open": false, "registers": 0 }));
}

/// The user can open the pane again between the two. The second one must not close that.
fn guest_dies_twice() {
    let page = open_with_guest();
    let result = page.evaluate_with(
        r#"(task) => {
          const { session } = window.__zustandStores;
          const element = document.querySelector('[data-testid="browser-webview"]');
          if (!element) throw new Error('the pane has no webview');
          element.dispatchEvent(new Event('destroyed'));
          const closedByFirst = !session.getState().browserOpenTasks.has(task);
          session.getState().setBrowserOpen(task, true);
          element.dispatchEvent(new Event('destroyed'));
          return {
            closedByFirst,
            openAfterSecond: session.getState().browserOpenTasks.has(task),
            unregisters: window.__mockBrowser.getPaneCalls().filter((call) => call.type === 'unregister').length,
          };
        }"#,
        TASK,
    );
    assert_eq!(
        result,
        json!({ "closedByFirst": true, "openAfterSecond": true, "unregisters": 0 })
    );
}

/// A real `<webview>` that is removed while its window closes throws. So from then on nothing may take the pane away.
fn window_closes() {
    let page = open_with_guest();
    let pane_state = || {
        // The pane would go in the draw after the change of the store.
        settle_frames(&page, 2);
        page.evaluate_with(
            r#"(task) => ({
              mounted: document.querySelector('[data-testid="browser-webview"]') !== null,
              open: window.__zustandStores.session.getState().browserOpenTasks.has(task),
            })"#,
            TASK,
        )
    };
    let kept = json!({ "mounted": true, "open": true });

    page.evaluate_with(
        "([project, task]) => {
          window.dispatchEvent(new Event('beforeunload'));
          window.__mockBrowser.emitPaneCloseRequest(project, [task]);
        }",
        [PROJECT, TASK],
    );
    assert_eq!(pane_state(), kept);

    guest_says(&page, &["destroyed"]);
    assert_eq!(pane_state(), kept);
}

fn another_guest() {
    let page = open_with_guest();
    page.evaluate_with(
        r#"(guest) => {
          const element = document.querySelector('[data-testid="browser-webview"]');
          if (!element) throw new Error('the pane has no webview');
          element.getWebContentsId = () => guest;
          element.dispatchEvent(new Event('dom-ready'));
        }"#,
        OTHER_GUEST,
    );
    let is_told = || {
        pane_calls(&page)
            .iter()
            .any(|call| is_register(call, OTHER_GUEST))
    };
    poll(is_told).to_be(true);

    let all = pane_calls(&page);
    let gone = all.iter().position(|call| is_unregister(call, GUEST));
    let came = all.iter().position(|call| is_register(call, OTHER_GUEST));
    assert!(gone.is_some(), "{all:?}");
    assert!(gone < came, "{all:?}");
    let known = page.evaluate_with(
        "(task) => window.__zustandStores.session.getState().browserGuestTasks.get(task) ?? null",
        TASK,
    );
    assert_eq!(known, OTHER_GUEST);
}

/// A window that stays while the board goes to another project has that project for a moment. The pane belongs to its task, whose
/// project does not change.
fn project_switch() {
    let page = open_with_guest();
    // The core is asked for the sign-ins of a project, so the page keeps for which one.
    let asked = page.evaluate(
        "() => {
          const { browser } = window.electronAPI;
          const ensureJar = browser.ensureJar;
          const asked = [];
          window.__jarProjects = asked;
          browser.ensureJar = (task, project) => {
            asked.push(project);
            return ensureJar.call(browser, task, project);
          };
          return asked.length;
        }",
    );
    assert_eq!(asked, 0);

    page.evaluate(
        "async () => {
          const { project } = window.__zustandStores;
          const { currentProject } = project.getState();
          if (!currentProject) throw new Error('no project is open');
          const frames = () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
          project.setState({ currentProject: { ...currentProject, id: 'proj-other-board' } });
          await frames();
          project.setState({ currentProject });
          await frames();
        }",
    );

    let all = pane_calls(&page);
    let told: Vec<&Value> = all
        .iter()
        .filter(|call| call["type"] == "register")
        .map(|call| &call["input"]["projectId"])
        .collect();
    assert!(!told.is_empty(), "{all:?}");
    assert!(told.iter().all(|project| **project == PROJECT), "{told:?}");
    let jars: Vec<Value> = page.read("() => window.__jarProjects", ());
    assert!(jars.iter().all(|project| *project == PROJECT), "{jars:?}");
}
