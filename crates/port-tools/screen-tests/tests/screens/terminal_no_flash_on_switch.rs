//! The terminal panel under the board does not flash. Without these it opens for a moment when somebody goes to a project whose task
//! windows are still to come, slides where it should be there at once, or forgets that the user had folded it.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{WINDOW, fill, open_app_after};
use crate::expect::{expect, poll};
use crate::locator::{Click, Find, Locator, pattern};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "terminal panel - no flash on project switch > a project whose task window comes back late never shows an open panel before it",
        window_comes_late,
    ),
    (
        "terminal panel - no flash on project switch > a switch to a project with no agent shuts the panel in one step and does not slide it",
        project_without_an_agent,
    ),
    (
        "terminal panel - no flash on project switch > a running agent's terminal comes back from another project without its cover",
        terminal_without_its_cover,
    ),
    (
        "terminal panel - no flash on project switch > cold switch to a project with persisted detail windows arms then clears the collapse flag",
        project_with_a_window,
    ),
    (
        "terminal panel - no flash on project switch > cold switch to a project with NO persisted windows never arms the flag",
        project_without_a_window,
    ),
    (
        "terminal panel - no flash on project switch > cold switch to a project whose persisted workspace has ONLY a conversation window never arms the flag",
        project_with_a_conversation,
    ),
    (
        "terminal panel - no flash on project switch > AppLayout collapses the panel when the flag is armed for the current project, ignores a stale arm",
        wait_of_another_project,
    ),
    (
        "terminal panel - no-session hold > the toggle shortcut does nothing without a session, and the first session lifts the hold to the saved height",
        shortcut_without_a_session,
    ),
    (
        "terminal panel - no-session hold > the user's own collapse survives the no-session hold: the next session opens the 36px strip, not the saved height",
        fold_of_the_user_stays,
    ),
    (
        "terminal panel - no-session hold > a slow first session list snaps the panel open instead of sliding it",
        slow_list_of_sessions,
    ),
]);

/// The project that is open first. The seeds have the names.
const A: &str = "proj-flash-a";
/// It has a task window from last time.
const B: &str = "proj-flash-b";
/// It has nothing.
const C: &str = "proj-flash-c";
/// It has only the window of an earlier conversation, which shows no agent's terminal.
const D: &str = "proj-flash-d";
/// A folded panel is a strip of 36 pixels, and an open one is far higher.
const STRIP: f64 = 36.0;
const HIGHEST_STRIP: f64 = 42.0;
/// The height that the seed of the cases without a session has saved.
const SAVED_HEIGHT: f64 = 320.0;
/// Rounding, and the place that the column has, can take some pixels.
const TOLERANCE: f64 = 6.0;
const FOLD_KEYS: &str = "ControlOrMeta+Shift+J";

/// What the panel was in one frame.
#[derive(Debug, Deserialize)]
struct Frame {
    collapsed: Option<String>,
    height: f64,
    /// Those that have a tab.
    sessions: Vec<String>,
    /// How many task windows were there.
    windows: usize,
}

#[derive(Deserialize)]
struct Recording {
    frames: Vec<Frame>,
    /// How often its height began to slide.
    slides: u32,
}

/// The windows that a project had when it was last open, as the app saves them.
fn saved_windows(window: &Value) -> Value {
    json!({
        "version": 1,
        "windows": [window],
        "tileTree": null,
        "tileTreeRect": { "x": 0, "y": 0, "w": 1, "h": 1 },
        "focusedTaskId": null,
    })
}

/// The app with the four projects, once the panel can be seen.
#[track_caller]
fn launch(script: Option<&str>) -> Page {
    let task = json!({
        "taskId": "task-flash-b",
        "title": "Flash B Window",
        "geometry": { "x": 0.1, "y": 0.1, "w": 0.5, "h": 0.5 },
        "restoreGeometry": null,
        "state": "floating",
    });
    let conversation = json!({
        "taskId": "sess-flash-d",
        "kind": "conversation",
        "title": "Flash D Conversation",
        "geometry": { "x": 0.2, "y": 0.2, "w": 0.4, "h": 0.4 },
        "restoreGeometry": null,
        "state": "floating",
    });
    let overrides = json!({
        "workspaceByProject": { B: saved_windows(&task), D: saved_windows(&conversation) },
    });
    let first = format!("window.__mockConfigOverrides = {overrides};");
    let seed = include_str!("seeds/terminal_no_flash_on_switch.js");
    let scripts: Vec<&str> = std::iter::once(seed).chain(script).collect();
    let page = open(&[&first], &scripts);
    panel(&page).wait_visible(15_000);
    page
}

/// The app with one project, whose agent runs or not. The core takes so many milliseconds to say which sessions there are.
#[track_caller]
fn launch_hold(has_session: bool, list_takes: u32) -> Page {
    let seed = fill(
        include_str!("seeds/terminal_no_flash_on_switch_hold.js"),
        &[
            ("HAS_SESSION", &has_session.to_string()),
            ("LIST_TAKES", &list_takes.to_string()),
        ],
    );
    let page = open(&[], &[&seed]);
    // Without a session it has no height, so nobody can see it.
    panel(&page).wait_attached(15_000);
    page
}

#[track_caller]
fn open(first: &[&str], scripts: &[&str]) -> Page {
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = open_app_after(&how, first, scripts);
    page.wait_for_selector("text=Kangentic", 15_000);
    page
}

fn panel(page: &Page) -> Locator {
    page.get_by_test_id("terminal-panel-container")
}

#[track_caller]
fn expect_folded(page: &Page, is_folded: bool) {
    let value = if is_folded { "true" } else { "false" };
    expect(&panel(page)).to_have_attribute("data-collapsed", value);
}

/// Why the panel shows no terminal.
#[track_caller]
fn expect_empty_because(page: &Page, state: &str) {
    expect(&page.get_by_test_id("terminal-panel-empty")).to_have_attribute("data-state", state);
}

/// In whole pixels.
#[track_caller]
fn height(page: &Page) -> f64 {
    let height =
        panel(page).evaluate("(element) => Math.round(element.getBoundingClientRect().height)");
    height.as_f64().expect("a height is a number")
}

#[track_caller]
fn switch_to(page: &Page, project: &str) {
    page.evaluate_with("(id) => { window.__switchProject(id); }", project);
}

/// The same, and writes down what the panel is in each frame from then on. Both begin in one go, so no frame of the new project is missed.
#[track_caller]
fn switch_and_record(page: &Page, project: &str) {
    page.evaluate_with(
        r#"(id) => {
          const panel = '[data-testid="terminal-panel-container"]';
          const recording = { frames: [], slides: 0 };
          window.__recording = recording;
          document.addEventListener('transitionrun', (event) => {
            if (event.propertyName === 'height' && event.target instanceof Element && event.target.matches(panel)) recording.slides += 1;
          }, true);
          const look = () => {
            const container = document.querySelector(panel);
            if (container) {
              recording.frames.push({
                collapsed: container.getAttribute('data-collapsed'),
                height: Math.round(container.getBoundingClientRect().height),
                sessions: Array.from(container.querySelectorAll('[data-testid="terminal-session-tab"]'))
                  .map((tab) => tab.getAttribute('data-session-id') ?? ''),
                windows: document.querySelectorAll('[data-testid="task-detail-dialog"]').length,
              });
            }
            requestAnimationFrame(look);
          };
          requestAnimationFrame(look);
          window.__switchProject(id);
        }"#,
        project,
    );
}

#[track_caller]
fn recording(page: &Page) -> Recording {
    page.read("() => window.__recording", ())
}

/// The frames that `is_meant` says yes to.
#[track_caller]
fn frames(page: &Page, is_meant: impl Fn(&Frame) -> bool) -> Vec<Frame> {
    let mut frames = recording(page).frames;
    frames.retain(|frame| is_meant(frame));
    frames
}

/// Writes down, at each change of the store, for which project the panel waits. That is the one whose task windows are still to come, and
/// the panel stays shut until then.
#[track_caller]
fn log_waits(page: &Page) {
    page.evaluate(
        "() => {
          const { session } = window.__zustandStores;
          const note = () => { window.__waits.push(session.getState().pendingDetailWindowsProjectId); };
          window.__waits = [];
          note();
          session.subscribe(note);
        }",
    );
}

#[track_caller]
fn waits(page: &Page) -> Vec<Option<String>> {
    page.read("() => window.__waits", ())
}

/// The panel waited for no project but B.
#[track_caller]
fn assert_only_b_waited(waits: &[Option<String>]) {
    let mut others = waits.iter().flatten().filter(|project| *project != B);
    assert_eq!(others.next(), None);
}

#[track_caller]
fn set_wait(page: &Page, project: Option<&str>) {
    page.evaluate_with(
        "(id) => { window.__zustandStores.session.getState().setPendingDetailWindowsProjectId(id); }",
        project,
    );
}

/// Goes to a project and then to B. Once the panel has waited for B, all that the first one started is over.
#[track_caller]
fn expect_never_waits_for(project: &str) {
    let page = launch(None);
    log_waits(&page);
    switch_to(&page, project);
    switch_to(&page, B);
    poll(|| waits(&page).iter().flatten().any(|project| project == B))
        .timeout(8_000)
        .pauses(&[100, 200, 300])
        .to_be(true);
    assert_only_b_waited(&waits(&page));
}

fn window_comes_late() {
    let late = include_str!("seeds/terminal_no_flash_on_switch_late.js");
    let page = launch(Some(late));
    expect_folded(&page, false);
    poll(|| height(&page)).until(|height| *height > HIGHEST_STRIP);
    page.evaluate(
        "() => { window.__heldBacklog = new Promise((resolve) => { window.__releaseBacklog = resolve; }); }",
    );

    switch_and_record(&page, B);
    let is_of_b = |frame: &Frame| frame.sessions.iter().any(|one| one == "sess-flash-b");
    // The agent has its tab, and its window is still to come. Only the wait for it keeps the panel shut.
    poll(|| frames(&page, |frame| is_of_b(frame) && frame.windows == 0).len())
        .until(|count| *count > 5);
    page.evaluate("() => { window.__releaseBacklog(); }");
    expect(&page.get_by_test_id("task-detail-dialog")).to_be_visible();
    expect_empty_because(&page, "detached");

    let is_open =
        |frame: &Frame| frame.collapsed.as_deref() != Some("true") || frame.height > HIGHEST_STRIP;
    let open = frames(&page, |frame| is_of_b(frame) && is_open(frame));
    assert!(open.is_empty(), "{open:?}");
}

fn project_without_an_agent() {
    let page = launch(None);
    // The panel slides when somebody folds it, but not in its first frame. From here on it could.
    let slides = || pattern(r"transition-\[height\]", "");
    expect(&panel(&page)).to_have_class(slides());
    poll(|| height(&page)).until(|height| *height > HIGHEST_STRIP);

    switch_and_record(&page, C);
    expect_empty_because(&page, "no-sessions");
    // The class comes back once the switch is over. By then a slide would have begun.
    expect(&panel(&page)).to_have_class(slides());

    let is_of_c = |frame: &Frame| frame.sessions.is_empty();
    poll(|| frames(&page, is_of_c).len()).until(|count| *count > 0);
    let high = frames(&page, |frame| is_of_c(frame) && frame.height > 1.0);
    assert!(high.is_empty(), "{high:?}");
    assert_eq!(recording(&page).slides, 0);
}

fn terminal_without_its_cover() {
    // The core has seen this agent on the screen, and says so with each list of sessions.
    let page = launch(Some(
        "window.__mockFirstOutputSessions = { 'sess-flash-a': true };",
    ));
    let pane =
        page.locator(r#"[data-testid="terminal-session-pane"][data-session-id="sess-flash-a"]"#);
    let screen = pane.locator(".xterm-screen");
    let cover = page.get_by_test_id("launch-overlay");
    expect(&screen).to_be_visible();
    expect(&cover).to_have_count(0);
    page.evaluate(
        r#"() => {
          const cover = '[data-testid="launch-overlay"]';
          window.__covers = 0;
          new MutationObserver((records) => {
            for (const added of records.flatMap((record) => Array.from(record.addedNodes))) {
              if (added instanceof Element && (added.matches(cover) || added.querySelector(cover))) window.__covers += 1;
            }
          }).observe(document.body, { childList: true, subtree: true });
        }"#,
    );

    switch_to(&page, C);
    expect(&pane).to_have_count(0);
    expect_empty_because(&page, "no-sessions");
    switch_to(&page, A);

    // The terminal is a new one, and it has shown what was said before.
    expect(&screen).to_be_visible();
    expect(&pane.get_by_test_id("terminal-replay-veil")).to_have_count(0);
    expect(&cover).to_have_count(0);
    assert_eq!(page.evaluate("() => window.__covers"), 0);
}

fn project_with_a_window() {
    let page = launch(None);
    log_waits(&page);
    switch_to(&page, B);
    // The wait is over once the window is back.
    poll(|| waits(&page).pop())
        .timeout(8_000)
        .pauses(&[100, 200, 300])
        .to_be(Some(None::<String>));

    let waits = waits(&page);
    assert!(
        waits.iter().flatten().any(|project| project == B),
        "{waits:?}"
    );
    assert_only_b_waited(&waits);
}

fn project_without_a_window() {
    expect_never_waits_for(C);
}

fn project_with_a_conversation() {
    expect_never_waits_for(D);
}

fn wait_of_another_project() {
    let page = launch(None);
    expect_folded(&page, false);
    set_wait(&page, Some(A));
    expect_folded(&page, true);
    // The wait for a project that is not open does nothing here.
    set_wait(&page, Some(B));
    expect_folded(&page, false);

    set_wait(&page, Some(A));
    expect_folded(&page, true);
    set_wait(&page, None);
    expect_folded(&page, false);
}

// Without a running agent the panel has no height at all. That is not the fold of the user, who finds the panel afterwards as it was.

/// A session as the core tells the page of it.
#[track_caller]
fn session_row(page: &Page) -> Value {
    page.evaluate(
        "() => ({
          id: 'sess-hold', taskId: 'task-hold', projectId: 'proj-hold', pid: 7001, status: 'running', shell: 'bash',
          cwd: '/mock/proj-hold', startedAt: new Date().toISOString(), exitCode: null,
        })",
    )
}

#[track_caller]
fn start_session(page: &Page, row: &Value) {
    page.evaluate_with("(row) => { window.__mockFireStatus(row.id, row); }", row);
}

#[track_caller]
fn end_session(page: &Page, row: &Value) {
    page.evaluate_with(
        "(row) => { window.__mockFireRemoved(row.id, row, row.projectId); }",
        row,
    );
}

/// Presses the keys that fold the panel, with the focus on nothing.
#[track_caller]
fn press_fold_keys(page: &Page) {
    page.locator("body").click_with(Click {
        position: Some((5.0, 5.0)),
        ..Click::default()
    });
    page.press(FOLD_KEYS);
}

/// What the app has saved of the user's own fold and height.
#[track_caller]
fn panel_saves(page: &Page) -> Vec<Value> {
    page.read(
        "() => window.__savedConfigs.filter(({ terminal }) => terminal && ('panelCollapsed' in terminal || 'panelHeight' in terminal))",
        (),
    )
}

#[track_caller]
fn expect_strip(page: &Page) {
    poll(|| height(page)).until(|height| (*height - STRIP).abs() <= TOLERANCE);
}

#[track_caller]
fn expect_saved_height(page: &Page) {
    poll(|| height(page)).until(|height| *height >= SAVED_HEIGHT - TOLERANCE);
}

fn shortcut_without_a_session() {
    let page = launch_hold(false, 0);
    expect_folded(&page, true);
    expect_empty_because(&page, "no-sessions");
    poll(|| height(&page)).to_be(0.0);
    expect(&page.get_by_test_id("terminal-resize-handle")).to_have_count(0);

    // The app answers a key at once, so what it saves would be in the list when the press is over.
    press_fold_keys(&page);
    assert_eq!(panel_saves(&page), Vec::<Value>::new());
    expect_folded(&page, true);

    let row = session_row(&page);
    start_session(&page, &row);
    expect_folded(&page, false);
    expect_saved_height(&page);
    let height = height(&page);
    assert!((height - SAVED_HEIGHT).abs() <= TOLERANCE, "{height}");
    assert_eq!(panel_saves(&page), Vec::<Value>::new());

    // The same keys do fold a panel with a session, so they had reached the app before.
    press_fold_keys(&page);
    expect_folded(&page, true);
    poll(|| panel_saves(&page)).until(|saves| !saves.is_empty());
}

fn fold_of_the_user_stays() {
    let page = launch_hold(true, 0);
    let row = session_row(&page);
    expect(&panel(&page))
        .timeout(10_000)
        .to_have_attribute("data-collapsed", "false");
    press_fold_keys(&page);
    expect_folded(&page, true);
    poll(|| panel_saves(&page).len()).until(|count| *count > 0);
    // One press can save it twice.
    let saves = panel_saves(&page);
    let fold = json!({ "terminal": { "panelCollapsed": true } });
    assert!(saves.iter().all(|save| *save == fold), "{saves:?}");
    expect_strip(&page);

    // The last session goes, and the strip with it.
    end_session(&page, &row);
    expect_empty_because(&page, "no-sessions");
    poll(|| height(&page)).to_be(0.0);

    start_session(&page, &row);
    expect_strip(&page);
    expect_folded(&page, true);
    // Only the user's own fold was saved.
    assert_eq!(panel_saves(&page), saves);
}

/// Until the core has said which sessions there are, a project looks like one without any.
fn slow_list_of_sessions() {
    // The app lets nothing slide for a quarter of a second after a project opens. This is far longer.
    let page = launch_hold(true, 900);
    expect(&panel(&page))
        .timeout(10_000)
        .to_have_attribute("data-collapsed", "false");
    expect_saved_height(&page);

    let heights = || -> Vec<f64> { page.read("() => window.__heights", ()) };
    // It had no height until the list came.
    assert!(heights()[0] <= 1.0, "{:?}", heights());
    // They are written down once a frame, so the last one can come after the height read above.
    let reached = || {
        let last = heights().last().copied();
        last.is_some_and(|last| last >= SAVED_HEIGHT - TOLERANCE)
    };
    poll(reached).to_be(true);
    assert_eq!(page.evaluate("() => window.__slides"), 0);
}
