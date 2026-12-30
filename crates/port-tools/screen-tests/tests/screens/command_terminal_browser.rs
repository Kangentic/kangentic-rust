//! The Browser of a Command Terminal. Its page has to live on while the panel is hidden, while its terminal starts again on another branch,
//! and while its window closes. Else a user or an agent loses what they were doing in it.
//!
//! The pane lies outside the window of the terminal, over an empty place that the window keeps for it. `<webview>` is an unknown element
//! here, so a test plays the page that comes to it, the guest. That a pane is there does not say that it is the same one, so the tests
//! read which guests came and went.
use serde::Deserialize;
use serde_json::{Value, json};

use super::command_terminal_rail::{PROJECT, WIDE, WITH_BROWSER, launch_project, terminal_of};
use crate::app::{fill, open_app, settle_frames};
use crate::counted::present;
use crate::expect::{expect, expect_title, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::terminal::open_command_terminal;

pub const FILE: File = File::free(&[
    (
        "Command Terminal Browser pane > the Globe pill opens a half-width slot with the hosted pane over it, exclusive with Changes",
        opens_beside_the_terminal,
    ),
    (
        "Command Terminal Browser pane > hiding and reopening the panel keeps the same guest, and the pane stays mounted but hidden",
        hiding_the_panel,
    ),
    (
        "Command Terminal Browser pane > a for-user open_pane leaves a hidden panel hidden, and the user opening it shows the pane",
        opened_for_the_user,
    ),
    (
        "Command Terminal Browser pane > an own-work open_pane mounts the pane held behind a hidden panel, and the pill shows that same guest",
        opened_for_the_agent,
    ),
    (
        "Command Terminal Browser pane > an own-work open_pane with the panel showing mounts the pane held, and the terminal keeps the row",
        opened_for_the_agent_beside_the_user,
    ),
    (
        "Command Terminal Browser pane > hiding the pane with the pill, and by opening Changes over it, keeps the same guest",
        hiding_the_pane,
    ),
    (
        "Command Terminal Browser pane > Stop on the terminal ends a held pane",
        stop_ends_a_held_pane,
    ),
    (
        "Command Terminal Browser pane > a start that fails takes with it a pill press made while it was starting",
        failed_start,
    ),
    (
        "Command Terminal Browser pane > the Running row globe follows a registered guest and goes away on Close browser",
        marks_of_a_page,
    ),
    (
        "Command Terminal Browser pane > a branch switch keeps the same guest bound through the respawn",
        branch_switch,
    ),
    (
        "Command Terminal Browser pane > Expand on another terminal hides the pane at opacity 0, and Restore shows it over its slot",
        behind_another_terminal,
    ),
    (
        "Command Terminal Browser pane > a hidden pane takes no clicks, with the panel hidden or behind an Expand",
        hidden_takes_no_clicks,
    ),
    (
        "Command Terminal Browser pane > Stop ends the pane: it unmounts, the guest unregisters, and the saved layout is cleared",
        stop_ends_the_pane,
    ),
    (
        "Command Terminal Browser pane > a Browser pop-out of a Command Terminal owner mounts the pane and registers under the owner key",
        window_of_its_own,
    ),
    (
        "Command Terminal Browser pane > the detached window hosts the saved pane over its slot",
        saved_pane_in_a_detached_window,
    ),
    (
        "Command Terminal Browser pane > in the detached window an open_pane request opens a closed pane",
        opened_for_the_user_in_a_detached_window,
    ),
    (
        "Command Terminal Browser pane > in the detached window an own-work open_pane request mounts the pane behind the terminal",
        opened_for_the_agent_in_a_detached_window,
    ),
    (
        "Command Terminal Browser pane > closing the detached window keeps its pane mounted when the guest dies first",
        closing_a_detached_window,
    ),
    (
        "Command Terminal Browser pane > Stop on the last terminal keeps the pane mounted when main closes it after the window",
        stop_closes_a_detached_window,
    ),
    (
        "Command Terminal Browser pane > an unload keeps the pane mounted and unsaved when the store drops it",
        unload_of_a_detached_window,
    ),
    (
        "Command Terminal Browser pane > Escape closes the detached window and keeps the pane through the guest dying",
        escape_closes_a_detached_window,
    ),
    (
        "Command Terminal Browser pane > closing the main window keeps its pane mounted when the guest dies first",
        closing_the_main_window,
    ),
    (
        "Command Terminal Browser pane > a guest that dies while the main window stays open closes its pane and saves it closed",
        guest_dies,
    ),
    (
        "Command Terminal Browser pane > a saved layout reopens the pane on first mount of its slot",
        saved_layout,
    ),
]);

/// The name of the pane: its project and the slot of its terminal.
const OWNER: &str = "command-terminal::project-panel::slot-1";
/// The key under which the core keeps whether the pane is open, and how wide.
const LAYOUT: &str = "project-panel::slot-1";
const GUEST: u32 = 4343;
/// A script for a pane that was open when the app last ended.
const SAVED_OPEN: &str =
    "window.__mockBrowser.seedCommandTerminalState('project-panel', 'slot-1', { open: true });";
const SESSION: &str = "() => window.__zustandStores.session.getState()";

/// What the page has noted about the pane.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
struct Pane {
    open: bool,
    /// Its page is kept, and nothing of it shows.
    held: bool,
}

const SHOWN: Pane = Pane {
    open: true,
    held: false,
};
const HELD: Pane = Pane {
    open: false,
    held: true,
};
const GONE: Pane = Pane {
    open: false,
    held: false,
};

struct App {
    page: Page,
    pane: Locator,
    /// The place that the window keeps for the pane.
    slot: Locator,
    webview: Locator,
    windows: Locator,
    /// Shows and hides the pane.
    toggle: Locator,
    changes: Locator,
}

impl App {
    fn on(page: Page) -> Self {
        Self {
            pane: page.locator(&format!(
                r#"[data-testid="command-terminal-browser-pane"][data-owner-key="{OWNER}"]"#
            )),
            slot: page.get_by_test_id("command-bar-browser-slot"),
            webview: page.get_by_test_id("browser-webview"),
            windows: page.get_by_test_id("command-terminal-window"),
            toggle: page.get_by_test_id("command-bar-browser-toggle"),
            changes: page.get_by_test_id("command-bar-changes-toggle"),
            page,
        }
    }

    /// The app with its panel still closed. It is so wide that the buttons never go into the menu.
    #[track_caller]
    fn launch(script: &str) -> Self {
        let how = Open {
            size: Some(WIDE),
            ..Open::default()
        };
        Self::on(launch_project(&how, &[WITH_BROWSER, &address(), script]))
    }

    #[track_caller]
    fn open() -> Self {
        let app = Self::launch("");
        app.open_panel();
        app
    }

    /// The pane shows, and its guest has come.
    #[track_caller]
    fn with_guest() -> Self {
        let app = Self::open();
        app.toggle.click();
        app.expect_pane("showing");
        app.attach_guest();
        app
    }

    /// Two terminals side by side, with the pane of the first one.
    #[track_caller]
    fn beside_another_terminal() -> Self {
        let app = Self::open();
        app.page.get_by_test_id("command-terminal-new").click();
        expect(&terminal_of(&app.page, "slot-2"))
            .timeout(10_000)
            .to_be_visible();
        terminal_of(&app.page, "slot-1")
            .get_by_test_id("command-bar-browser-toggle")
            .click();
        app.expect_pane("showing");
        app
    }

    /// Puts the second terminal over the first, or back beside it.
    #[track_caller]
    fn expand_the_other(&self) {
        terminal_of(&self.page, "slot-2")
            .get_by_test_id("command-bar-expand")
            .click();
    }

    /// The Command Terminal in a window of its own.
    #[track_caller]
    fn detached(script: &str) -> Self {
        let shown = json!({
            "kind": "command-terminal",
            "params": { "projectId": PROJECT, "projectName": "Panel Project" },
        });
        let app = Self::on(open_other_window((1600, 900), &Value::Null, &shown, script));
        expect(&app.page.get_by_test_id("command-terminal-detached"))
            .timeout(15_000)
            .to_be_visible();
        expect(&app.windows).timeout(10_000).to_have_count(1);
        app
    }

    /// The same, with its pane open and a guest in it.
    #[track_caller]
    fn detached_with_guest(script: &str) -> Self {
        let app = Self::detached(&format!("{SAVED_OPEN}{script}"));
        expect(&app.pane)
            .timeout(10_000)
            .to_have_attribute("data-visibility", "showing");
        app.attach_guest();
        app.page
            .evaluate("() => { window.__mockWindowControls.reset(); }");
        app
    }

    #[track_caller]
    fn open_panel(&self) {
        open_command_terminal(&self.page);
        expect(&self.windows).timeout(10_000).to_be_visible();
    }

    #[track_caller]
    fn hide_panel(&self) {
        self.page.press("Control+Shift+P");
        expect(&self.windows).to_have_count(0);
    }

    /// Waits until the pane is `showing` or `hidden`. One that is hidden is still there.
    #[track_caller]
    fn expect_pane(&self, visibility: &str) {
        expect(&self.pane).to_have_attribute("data-visibility", visibility);
    }

    /// Whether the pane lies over its place, but for a few pixels.
    #[track_caller]
    fn expect_pane_over(&self, slot: &Locator) {
        let lies_over = || {
            let areas = (self.pane.try_bounding_box(), slot.try_bounding_box());
            let (Some(pane), Some(slot)) = areas else {
                return false;
            };
            let is_near = |one: f64, other: f64| (one - other).abs() < 6.0;
            is_near(pane.x, slot.x)
                && is_near(pane.y, slot.y)
                && is_near(pane.width, slot.width)
                && is_near(pane.height, slot.height)
        };
        poll(lies_over).to_be(true);
    }

    fn row(&self) -> Locator {
        self.slot.locator("xpath=..")
    }

    /// How much of the row of the terminal the pane's place takes. Zero as long as one of them is not drawn.
    #[track_caller]
    fn part_of_row(&self) -> f64 {
        match (self.slot.try_bounding_box(), self.row().try_bounding_box()) {
            (Some(slot), Some(row)) if row.width > 0.0 => slot.width / row.width,
            _ => 0.0,
        }
    }

    /// Plays the page that comes into the pane, and waits until the core has heard of it.
    #[track_caller]
    fn attach_guest(&self) {
        self.webview.wait_attached(10_000);
        self.webview.evaluate_with(
            "(element, guest) => {
              element.getWebContentsId = () => guest;
              element.getURL = () => 'http://localhost:5173/';
              element.dispatchEvent(new Event('dom-ready'));
            }",
            GUEST,
        );
        poll(|| self.guests().contains(&GUEST)).to_be(true);
    }

    /// The guest dies while its element is still there, as it does when its window closes.
    #[track_caller]
    fn end_guest(&self) {
        self.page.evaluate(
            r#"() => {
              document.querySelector('[data-testid="browser-webview"]')?.dispatchEvent(new Event('destroyed'));
            }"#,
        );
    }

    /// Each guest that the core has heard of. A pane that was built anew has a second one.
    #[track_caller]
    fn guests(&self) -> Vec<u32> {
        self.page.read(
            "() => [...new Set(window.__mockBrowser.getPaneCalls()
              .filter((call) => call.type === 'register').map((call) => call.input.webContentsId))]",
            (),
        )
    }

    /// How often the core heard that this guest has gone. A pane can also say so before it ever had one, which does not count.
    #[track_caller]
    fn farewells(&self) -> usize {
        self.page.read(
            "(guest) => window.__mockBrowser.getPaneCalls()
              .filter((call) => call.type === 'unregister' && call.webContentsId === guest).length",
            GUEST,
        )
    }

    /// Whether the pane is open, each time that this was saved with another answer.
    #[track_caller]
    fn saved_open(&self) -> Vec<bool> {
        let mut saved: Vec<bool> = self.page.read(
            "() => window.__mockBrowser.getPaneCalls()
              .filter((call) => call.type === 'command-terminal-state').map((call) => call.state.open)",
            (),
        );
        saved.dedup();
        saved
    }

    #[track_caller]
    fn has_saved_layout(&self) -> bool {
        self.page.read(
            "(layout) => layout in window.__mockBrowser.getCommandTerminalStates()",
            LAYOUT,
        )
    }

    /// How many messages about panes the core has got.
    #[track_caller]
    fn messages(&self) -> usize {
        self.page
            .read("() => window.__mockBrowser.getPaneCalls().length", ())
    }

    #[track_caller]
    fn noted(&self) -> Pane {
        self.page.read(
            &format!(
                "(owner) => {{
                  const state = ({SESSION})();
                  return {{ open: state.browserOpenTasks.has(owner), held: state.browserHeldTasks.has(owner) }};
                }}"
            ),
            OWNER,
        )
    }

    /// An agent opens the pane with its tool. `own-work` is for itself, and without a purpose it is for the user.
    #[track_caller]
    fn open_by_agent(&self, purpose: Option<&str>) {
        self.page.evaluate_with(
            "([project, owner, purpose]) => {
              window.__mockBrowser.emitPaneOpenRequest(project, owner, purpose ?? undefined);
            }",
            json!([PROJECT, OWNER, purpose]),
        );
    }

    #[track_caller]
    fn expect_window_closes(&self) {
        let asked = || -> Vec<String> {
            self.page
                .read("() => window.__mockWindowControls.getCalls()", ())
        };
        poll(asked).until(|calls| calls.iter().any(|call| call == "close"));
    }

    #[track_caller]
    fn announce_unload(&self) {
        self.page
            .evaluate("() => { window.dispatchEvent(new Event('beforeunload')); }");
    }

    /// A window that closes must not take its pane out, because the page would then leave a window that is half gone, and the program can
    /// fail. It must not save the pane as closed either, or the main window would not bring it back.
    #[track_caller]
    fn expect_pane_kept(&self, messages_before: usize, is_noted_open: bool) {
        settle_frames(&self.page, 2);
        let state = self.page.evaluate_with(
            &format!(
                r#"(owner) => ({{
                  isInPage: document.querySelector('[data-testid="browser-webview"]')?.isConnected === true,
                  isOpen: ({SESSION})().browserOpenTasks.has(owner),
                }})"#
            ),
            OWNER,
        );
        assert_eq!(state, json!({ "isInPage": true, "isOpen": is_noted_open }));
        assert_eq!(self.farewells(), 0);
        let saved_closed = self.page.evaluate_with(
            "(before) => window.__mockBrowser.getPaneCalls().slice(before)
              .filter((call) => call.type === 'command-terminal-state' && call.state.open === false).length",
            messages_before,
        );
        assert_eq!(saved_closed, 0);
    }
}

/// A script for the address that the pane opens on.
fn address() -> String {
    format!("window.__mockBrowser.seedTaskUrl('{OWNER}', 'http://localhost:5173/');")
}

/// A window that shows only `shown`, with a terminal that runs already. It has no board.
#[track_caller]
fn open_other_window(size: (u32, u32), label: &Value, shown: &Value, script: &str) -> Page {
    let how = Open {
        size: Some(size),
        ..Open::default()
    };
    let seed = fill(
        include_str!("seeds/command_terminal_browser.js"),
        &[("LABEL", &label.to_string()), ("SHOWN", &shown.to_string())],
    );
    let project = include_str!("seeds/command_terminal_rail.js");
    open_app(&how, &[project, WITH_BROWSER, &seed, &address(), script])
}

fn opens_beside_the_terminal() {
    let app = App::open();
    // Nothing is open before the user asks.
    expect(&app.slot).to_have_count(0);
    expect(&app.pane).to_have_count(0);

    app.toggle.click();
    expect(&app.slot).to_be_visible();
    let place = format!(r#"[data-command-terminal-browser-slot="{OWNER}"]"#);
    expect(&app.page.locator(&place)).to_be_visible();
    app.expect_pane("showing");
    // It takes about half of the row.
    poll(|| app.part_of_row()).until(|part| *part > 0.4);
    let slot = present(app.slot.try_bounding_box(), "the place of the pane");
    let row = present(app.row().try_bounding_box(), "the row of the terminal");
    assert!(slot.width / row.width < 0.6);
    app.expect_pane_over(&app.slot);

    // Only one of the Browser and the changes is in the row.
    let changes_open = || {
        app.page
            .evaluate(&format!("() => ({SESSION})().changesOpenTasks.size"))
    };
    app.changes.click();
    expect(&app.slot).to_have_count(0);
    assert_eq!(changes_open(), 1);
    app.toggle.click();
    expect(&app.slot).to_be_visible();
    assert_eq!(changes_open(), 0);
}

fn hiding_the_panel() {
    let app = App::with_guest();
    // The window goes away, and the pane does not.
    app.hide_panel();
    expect(&app.pane).to_have_count(1);
    app.expect_pane("hidden");
    assert_eq!(app.farewells(), 0);

    app.open_panel();
    app.expect_pane("showing");
    expect(&app.slot).to_be_visible();
    assert_eq!(app.guests(), [GUEST]);
    assert_eq!(app.farewells(), 0);
    expect(&app.webview).to_have_count(1);
}

fn opened_for_the_user() {
    // Only an agent whose terminal runs can open a pane.
    let app = App::open();
    app.hide_panel();

    app.open_by_agent(None);
    // The page loads out of sight, and the panel stays away.
    app.expect_pane("hidden");
    expect(&app.windows).to_have_count(0);
    assert_eq!(app.noted(), SHOWN);

    app.open_panel();
    app.expect_pane("showing");
}

fn opened_for_the_agent() {
    let app = App::open();
    app.hide_panel();

    app.open_by_agent(Some("own-work"));
    app.expect_pane("hidden");
    assert_eq!(app.noted(), HELD);
    app.attach_guest();
    // The app looks for pages that nobody needs when one comes, and this one has to stay.
    assert_eq!(app.noted(), HELD);
    expect(&app.windows).to_have_count(0);

    // The user sees only the terminal, until they ask for the page. It is the one that the agent has used.
    app.open_panel();
    expect(&app.slot).to_have_count(0);
    app.expect_pane("hidden");
    app.toggle.click();
    app.expect_pane("showing");
    assert_eq!(app.noted(), SHOWN);
    assert_eq!(app.guests(), [GUEST]);
    assert_eq!(app.farewells(), 0);
    expect(&app.webview).to_have_count(1);
}

fn opened_for_the_agent_beside_the_user() {
    let app = App::open();
    expect(&app.pane).to_have_count(0);

    app.open_by_agent(Some("own-work"));
    app.expect_pane("hidden");
    assert_eq!(app.noted(), HELD);
    app.attach_guest();
    assert_eq!(app.noted(), HELD);
    // The user sees nothing of it.
    expect(&app.slot).to_have_count(0);
    expect(&app.windows).to_be_visible();
}

fn hiding_the_pane() {
    let app = App::with_guest();
    for hides_it in [&app.toggle, &app.changes] {
        hides_it.click();
        expect(&app.slot).to_have_count(0);
        expect(&app.pane).to_have_count(1);
        app.expect_pane("hidden");
        assert_eq!(app.noted(), HELD);
        assert_eq!(app.farewells(), 0);
        expect(&app.webview).to_have_count(1);

        app.toggle.click();
        expect(&app.slot).to_be_visible();
        app.expect_pane("showing");
        assert_eq!(app.noted(), SHOWN);
        assert_eq!(app.guests(), [GUEST]);
        assert_eq!(app.farewells(), 0);
        expect(&app.webview).to_have_count(1);
    }
}

fn stop_ends_a_held_pane() {
    // Nothing on screen could close the page once its terminal has gone.
    let app = App::with_guest();
    app.toggle.click();
    app.expect_pane("hidden");
    assert_eq!(app.noted(), HELD);

    app.page
        .locator(r#"[data-testid="command-terminal-running-row"][data-command-slot="slot-1"]"#)
        .get_by_test_id("command-terminal-running-stop")
        .click();
    expect(&app.pane).to_have_count(0);
    expect(&app.webview).to_have_count(0);
    assert_eq!(app.noted(), GONE);
    poll(|| app.farewells()).until(|count| *count > 0);
}

fn failed_start() {
    // No terminal ever runs here, so none ends and takes the pane along. What is noted of it would wait for the next terminal in this
    // place, which would open with a pane that nobody asked for.
    let app = App::launch(
        "window.electronAPI.sessions.spawnTransient = () => new Promise((_, reject) => {
          window.__failStart = () => { reject(new Error('The shell did not start')); };
        });",
    );
    open_command_terminal(&app.page);
    expect(&app.windows).timeout(10_000).to_have_count(1);
    for noted in [SHOWN, HELD] {
        app.toggle.click();
        poll(|| app.noted()).to_be(noted);
    }

    app.page.evaluate("() => { window.__failStart(); }");
    expect(&app.windows).to_have_count(0);
    poll(|| app.noted()).to_be(GONE);
}

fn marks_of_a_page() {
    let app = App::open();
    let page = &app.page;
    let globe = page.get_by_test_id("command-terminal-running-browser");
    let badge = page.get_by_test_id("command-bar-browser-toggle-alive");
    // The badge says that an agent drives for some 5 s after it has stopped.
    let expect_rest = || {
        expect(&badge)
            .timeout(10_000)
            .to_have_attribute("data-badge", "idle");
    };
    let expect_driving = || expect(&badge).to_have_attribute("data-badge", "running");
    let expect_described = |words: &str| {
        expect(&app.toggle).to_have_accessible_description(pattern(words, ""));
    };
    expect(&page.get_by_test_id("command-terminal-running-row")).to_be_visible();
    // Without a page there is no mark of one.
    expect(&globe).to_have_count(0);
    expect(&badge).to_have_count(0);

    // A page that an agent has without a pane. Only the core knows whether it is driven.
    let have_page = |surfaces: Value| {
        page.evaluate_with(
            "(surfaces) => { window.__mockBrowser.emitOffscreenSurfaces(surfaces); }",
            surfaces,
        );
    };
    have_page(json!([{ "taskId": OWNER, "driving": false }]));
    expect(&badge).to_have_attribute("data-badge", "idle");
    expect_described("Page kept");
    have_page(json!([{ "taskId": OWNER, "driving": true }]));
    expect_driving();
    expect_described("Agent is driving");
    have_page(json!([{ "taskId": OWNER, "driving": false }]));
    expect_rest();
    expect_described("Page kept");
    have_page(json!([]));
    expect(&badge).to_have_count(0);

    // The same for a page in the pane.
    app.toggle.click();
    app.attach_guest();
    expect(&globe).to_be_visible();
    expect(&badge).to_have_attribute("data-badge", "idle");
    let drive = |is_driving: bool| {
        page.evaluate_with(
            "([guest, isDriving]) => { window.__mockBrowser.emitAgentInput(guest, isDriving); }",
            json!([GUEST, is_driving]),
        );
    };
    drive(true);
    expect_driving();
    drive(false);
    expect_rest();

    app.windows
        .get_by_role(&Role::named("button", "Actions"))
        .click();
    page.get_by_test_id("command-bar-kebab-close-browser")
        .click();
    expect(&globe).to_have_count(0);
    expect(&badge).to_have_count(0);
    expect(&app.slot).to_have_count(0);
    poll(|| app.saved_open()).to_be([true, false]);
}

/// How many there were as the page drew a frame.
#[derive(Debug, Deserialize)]
struct Frame {
    panes: usize,
    webviews: usize,
    farewells: usize,
}

fn branch_switch() {
    let app = App::with_guest();
    let running = || -> String {
        app.page.read(
            &format!(
                "() => ({SESSION})().sessions
                  .filter((session) => session.transient && session.status === 'running')
                  .map((session) => session.id).join(',')"
            ),
            (),
        )
    };
    let before = running();
    // For a moment the old terminal has gone and the new one is not there. A look now and then could miss it, so this looks at each frame.
    app.page.evaluate_with(
        r#"(guest) => {
          const count = (id) => document.querySelectorAll('[data-testid="' + id + '"]').length;
          window.__frames = [];
          window.__isWatching = true;
          const look = () => {
            window.__frames.push({
              panes: count('command-terminal-browser-pane'),
              webviews: count('browser-webview'),
              farewells: window.__mockBrowser.getPaneCalls()
                .filter((call) => call.type === 'unregister' && call.webContentsId === guest).length,
            });
            if (window.__isWatching) requestAnimationFrame(look);
          };
          look();
        }"#,
        GUEST,
    );

    app.page.get_by_test_id("branch-picker-chip").click();
    let develop = app.page.locator(r#"button:has-text("develop")"#);
    develop.wait_visible(15_000);
    develop.click();
    let has_another = || {
        let current = running();
        !current.is_empty() && current != before
    };
    poll(has_another).timeout(10_000).to_be(true);
    app.expect_pane("showing");
    app.page.evaluate("() => { window.__isWatching = false; }");

    let frames: Vec<Frame> = app.page.read("() => window.__frames", ());
    assert!(!frames.is_empty());
    assert_eq!(frames.iter().map(|frame| frame.panes).min(), Some(1));
    assert_eq!(frames.iter().map(|frame| frame.webviews).min(), Some(1));
    assert_eq!(frames.iter().map(|frame| frame.webviews).max(), Some(1));
    assert_eq!(frames.iter().map(|frame| frame.farewells).max(), Some(0));

    // The guest may be told to the core again for the new terminal. Another guest may not.
    assert_eq!(app.guests(), [GUEST]);
    assert_eq!(app.farewells(), 0);
    expect(&app.webview).to_have_count(1);
}

fn behind_another_terminal() {
    let app = App::beside_another_terminal();
    expect(&app.pane).to_have_css("opacity", "1");

    app.expand_the_other();
    app.expect_pane("hidden");
    expect(&app.pane).to_have_css("opacity", "0");
    expect(&app.pane).to_have_count(1);

    app.expand_the_other();
    app.expect_pane("showing");
    expect(&app.pane).to_have_css("opacity", "1");
    let slot = terminal_of(&app.page, "slot-1").get_by_test_id("command-bar-browser-slot");
    app.expect_pane_over(&slot);
}

fn hidden_takes_no_clicks() {
    let app = App::beside_another_terminal();
    app.attach_guest();
    let area = present(app.pane.try_bounding_box(), "the pane");
    let middle = [area.x + area.width / 2.0, area.y + area.height / 2.0];
    let is_pane_there = || -> bool {
        app.page.read(
            r#"([x, y]) => {
              const hit = document.elementFromPoint(x, y);
              return hit !== null && hit.closest('[data-testid="command-terminal-browser-pane"]') !== null;
            }"#,
            middle,
        )
    };
    let expect_out_of_reach = || {
        app.expect_pane("hidden");
        expect(&app.pane).to_have_attribute("inert", "");
        assert!(!is_pane_there());
    };
    poll(is_pane_there).to_be(true);

    app.expand_the_other();
    expect_out_of_reach();
    app.expand_the_other();
    app.expect_pane("showing");
    poll(is_pane_there).to_be(true);

    app.hide_panel();
    expect_out_of_reach();
}

fn stop_ends_the_pane() {
    let app = App::with_guest();
    // It was saved while the terminal ran, so there is something to clear.
    poll(|| app.has_saved_layout()).to_be(true);
    assert_eq!(app.farewells(), 0);

    app.page
        .get_by_test_id("command-bar-terminate-button")
        .click();
    expect(&app.pane).timeout(10_000).to_have_count(0);
    poll(|| app.farewells()).until(|count| *count > 0);
    poll(|| app.has_saved_layout()).to_be(false);
}

fn window_of_its_own() {
    let shown = json!({ "kind": "browser", "params": { "projectId": PROJECT, "taskId": OWNER } });
    let page = open_other_window((1200, 800), &json!("Checkout flow"), &shown, "");
    let app = App::on(page);
    app.attach_guest();
    let registered = app.page.evaluate(
        "() => {
          const call = window.__mockBrowser.getPaneCalls().find((one) => one.type === 'register');
          return call ? { taskId: call.input.taskId, sessionId: call.input.sessionId, projectId: call.input.projectId } : null;
        }",
    );
    assert_eq!(
        registered,
        json!({ "taskId": OWNER, "sessionId": "session-running", "projectId": PROJECT })
    );
    expect(&app.page.get_by_text("No active session for this task")).to_have_count(0);
    // The window has the name of its terminal, as that of a task has the name of the task.
    expect_title(&app.page, "Checkout flow");
}

fn saved_pane_in_a_detached_window() {
    let app = App::detached(SAVED_OPEN);
    let hosted = app
        .page
        .get_by_test_id("command-terminal-browser-host")
        .locator(app.pane.selector());
    expect(&hosted)
        .timeout(10_000)
        .to_have_attribute("data-visibility", "showing");
    let slot = app.page.locator(&format!(
        r#"[data-command-terminal-browser-slot="{OWNER}"]"#
    ));
    expect(&slot).to_be_visible();
    app.expect_pane_over(&slot);
}

/// The pane in the layer that a detached window has for it.
fn hosted_pane(app: &App) -> Locator {
    app.page
        .get_by_test_id("command-terminal-browser-host")
        .locator(&format!(r#"[data-owner-key="{OWNER}"]"#))
}

fn opened_for_the_user_in_a_detached_window() {
    let app = App::detached("");
    // Nothing was saved, so nothing is open.
    expect(&app.slot).to_have_count(0);
    expect(&app.pane).to_have_count(0);

    app.open_by_agent(None);
    expect(&app.slot).timeout(10_000).to_be_visible();
    expect(&hosted_pane(&app)).to_have_attribute("data-visibility", "showing");
}

fn opened_for_the_agent_in_a_detached_window() {
    let app = App::detached("");
    expect(&app.pane).to_have_count(0);

    app.open_by_agent(Some("own-work"));
    expect(&hosted_pane(&app))
        .timeout(10_000)
        .to_have_attribute("data-visibility", "hidden");
    expect(&app.slot).to_have_count(0);
}

fn closing_a_detached_window() {
    let app = App::detached_with_guest("");
    let messages = app.messages();
    app.page.get_by_test_id("popout-close").click();
    app.expect_window_closes();
    app.end_guest();
    app.expect_pane_kept(messages, true);
}

fn stop_closes_a_detached_window() {
    // The core closes the pane of a stopped terminal. In the mock that comes before the window closes, so this keeps it back and sends
    // it late.
    let app = App::detached_with_guest(
        "(() => {
          const { sessions } = window.electronAPI;
          const kill = sessions.killTransient;
          sessions.killTransient = (session, options) => kill(session, { ...options, respawn: true });
        })();",
    );
    let messages = app.messages();
    app.page
        .get_by_test_id("command-bar-terminate-button")
        .click();
    app.expect_window_closes();
    app.page.evaluate_with(
        "([project, owner]) => { window.__mockBrowser.emitPaneCloseRequest(project, [owner]); }",
        [PROJECT, OWNER],
    );
    app.expect_pane_kept(messages, true);
}

fn unload_of_a_detached_window() {
    // The system closes a window without a button or a key, and the page hears of it only here. Whatever then drops the pane from the
    // store must not reach the page in it.
    let app = App::detached_with_guest("");
    let messages = app.messages();
    app.announce_unload();
    app.page.evaluate_with(
        &format!("(owner) => {{ ({SESSION})().setBrowserOpen(owner, false); }}"),
        OWNER,
    );
    app.expect_pane_kept(messages, false);
}

fn escape_closes_a_detached_window() {
    let app = App::detached_with_guest("");
    let messages = app.messages();
    // The key closes the window only when nothing else wants it, so the terminal gives up the keyboard first.
    app.page.evaluate(
        "() => {
          document.activeElement?.blur();
          window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
        }",
    );
    app.expect_window_closes();
    app.end_guest();
    app.expect_pane_kept(messages, true);
}

fn closing_the_main_window() {
    let app = App::with_guest();
    poll(|| app.saved_open()).to_be([true]);
    let messages = app.messages();
    app.announce_unload();
    app.end_guest();
    app.expect_pane_kept(messages, true);
}

fn guest_dies() {
    let app = App::with_guest();
    poll(|| app.saved_open()).to_be([true]);
    // No window closes here, so the pane has nothing left to show.
    app.end_guest();
    expect(&app.pane).to_have_count(0);
    poll(|| app.saved_open()).to_be([true, false]);
}

fn saved_layout() {
    let app = App::launch(
        "window.__mockBrowser.seedCommandTerminalState('project-panel', 'slot-1', { open: true, ratio: 0.6 });",
    );
    app.open_panel();
    // Nobody pressed the button.
    expect(&app.slot).timeout(10_000).to_be_visible();
    app.expect_pane("showing");
    // The terminal has 60 parts of 100, and the pane the rest.
    poll(|| app.part_of_row()).until(|part| *part < 0.47);
    let part = app.slot.bounding_box().width / app.row().bounding_box().width;
    assert!(part > 0.3, "{part}");
}
