//! A click on a link in a terminal opens the browser that the settings name, and a Ctrl click the other one. The agent does not hear of
//! such a click, or it would open the link too. A drag, and the click that only brings the terminal forward, open nothing.
//!
//! The terminal hears the mouse itself, and what listens first decides who gets a click. So this needs a real pointer.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::written_to_session;
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Area, Click, Find, Locator, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::terminal::{
    Setup, fire_session_data, launch_with_transient, open_transient, usual_window,
};
use crate::terminal_replies::{draw_and_wait, wait_for_first_reply};

pub const FILE: File = File::free(&[
    (
        "a plain click on a printed URL in a focused terminal opens the default browser and sends the TUI nothing",
        click_on_an_address,
    ),
    (
        "a drag that starts on a printed URL opens nothing and the TUI gets the press",
        drag_over_an_address,
    ),
    (
        "a click on a printed URL in a terminal that does not hold the keyboard opens nothing",
        click_that_brings_it_forward,
    ),
    (
        "a Shift click on a printed URL opens nothing, and a Ctrl+click after it opens it once",
        shift_click_on_an_address,
    ),
    (
        "a Ctrl+click on an OSC 8 link opens the other browser once and sends the TUI nothing",
        ctrl_click_on_a_named_link,
    ),
    (
        "a printed path links only when it exists, and a Ctrl+click reveals the printed path",
        ctrl_click_on_a_path,
    ),
    (
        "hovering a URL shows both clicks, the plain click first, and the click closes the tip",
        tip_of_an_address,
    ),
    (
        "a click into a Kangentic browser already showing a page loads the link through the page, not a new one",
        browser_with_a_page,
    ),
    (
        "a plain Shift+click on text that is not a link still extends the selection",
        shift_click_on_text,
    ),
    (
        "with the Kangentic browser off, an OSC 8 link whose text is not its URL stacks its destination over one row",
        named_link_with_one_browser,
    ),
    (
        "with the terminal's Kangentic browser popped out, the tip has both rows and Ctrl+click sends the link to that window",
        browser_in_its_own_window,
    ),
    (
        "an OSC 8 link whose text is not its URL shows the URL above its clicks",
        tip_of_a_named_link,
    ),
    (
        "with the Kangentic browser off, the tip has one row and Ctrl+click opens the default browser too",
        one_browser,
    ),
    (
        "with the setting on the Kangentic browser, a click loads it there and the tip lists it first",
        kangentic_browser_first,
    ),
    (
        "a link that was already printed opens where the setting says at the click",
        setting_changed_later,
    ),
    (
        "with the setting on the Kangentic browser, a Ctrl+click opens the default browser",
        default_browser_second,
    ),
    (
        "a plain click on an OSC 8 link in a focused terminal opens it once and sends the TUI nothing",
        click_on_a_named_link,
    ),
    (
        "a plain click on a printed path that exists reveals nothing and reaches the TUI",
        click_on_a_path,
    ),
    (
        "a link's tip still shows while the agent keeps repainting its row",
        tip_in_a_busy_terminal,
    ),
    (
        "a path link's tip says it shows the file, and moving off the link closes it",
        tip_of_a_path,
    ),
    (
        "a wheel report during a claimed click still reaches the TUI",
        wheel_while_pressed,
    ),
    (
        "a motion report during a claimed click still reaches the TUI",
        motion_while_pressed,
    ),
    (
        "a keystroke during a claimed click still reaches the TUI",
        key_while_pressed,
    ),
    (
        "a Ctrl+click on a path that does not exist reaches the TUI, which may handle it itself",
        path_that_is_not_there,
    ),
]);

const SESSION: &str = "sess-link-click-1";
const LINK: &str = "https://example.com/docs";
/// A link as a program names it, OSC 8: other words stand for the address.
const NAMED_LINK: &str = "\u{1b}]8;;https://example.com/docs\u{1b}\\canvas\u{1b}]8;;\u{1b}\\";
const PATH: &str = "src/app.ts";
const IN_DEFAULT: &str = "Open in default browser";
const IN_KANGENTIC: &str = "Open in Kangentic browser";
/// What a program with a screen of its own says to hear of each press.
const TRACK_MOUSE: &str = "\u{1b}[?1000h\u{1b}[?1006h";
/// The same for each move.
const TRACK_MOTION: &str = "\u{1b}[?1003h";
const CLEAR: &str = "\u{1b}[2J\u{1b}[1;1H";
/// The buttons in the reports of the mouse, such as the 0 in `ESC[<0;5;1M`. From 32 it is a move, and from 64 the wheel. The end of a
/// press has a small `m` and is not in here.
fn mouse_reports(written: &str) -> Vec<u32> {
    let button = |rest: &str| {
        let (report, _) = rest.split_once('M')?;
        let numbers: Result<Vec<u32>, _> = report.split(';').map(str::parse).collect();
        match numbers.ok()?[..] {
            [button, _, _] => Some(button),
            _ => None,
        }
    };
    written
        .split("\u{1b}[<")
        .skip(1)
        .filter_map(button)
        .collect()
}

/// The Command Terminal of a project.
struct Terminal {
    page: Page,
}

impl Terminal {
    #[track_caller]
    fn open() -> Self {
        Self::open_with(None, None)
    }

    /// `None` leaves a setting as the app has it.
    #[track_caller]
    fn open_with(has_browser: Option<bool>, click_opens: Option<&'static str>) -> Self {
        let setup = Setup {
            browser_enabled: has_browser,
            link_click_target: click_opens,
            ..Setup::new("proj-link-click", "Link Click Project", SESSION)
        };
        let page = launch_with_transient(&usual_window(), &setup);
        open_transient(&page, SESSION);
        Self { page }
    }

    /// The part of the terminal with the text.
    fn screen(&self) -> Locator {
        self.page
            .get_by_test_id("command-terminal-window")
            .locator(".xterm-screen")
            .first()
    }

    fn tip(&self) -> Locator {
        self.page.get_by_test_id("terminal-link-tip")
    }

    /// What the tip says that each click does.
    #[track_caller]
    fn expect_clicks(&self, clicks: &[&str]) {
        expect(&self.tip().locator("[data-link-target]")).to_have_texts(clicks);
    }

    fn find_field(&self) -> Locator {
        self.page.get_by_test_id("terminal-find-input")
    }

    /// The page in the Kangentic browser.
    fn guest(&self) -> Locator {
        self.page.get_by_test_id("browser-webview")
    }

    #[track_caller]
    fn expect_address(&self) {
        expect(&self.page.get_by_test_id("browser-url-input"))
            .timeout(10_000)
            .to_have_value(LINK);
    }

    #[track_caller]
    fn say(&self, data: &str) {
        fire_session_data(&self.page, SESSION, data);
    }

    #[track_caller]
    fn written(&self) -> String {
        written_to_session(&self.page, SESSION)
    }

    /// Writes a text into the first row, as a program that hears of each press. The text is in a picture, so an answer says that it is
    /// drawn.
    #[track_caller]
    fn draw(&self, text: &str) {
        wait_for_first_reply(&self.page, SESSION);
        draw_and_wait(&self.page, SESSION, &format!("{TRACK_MOUSE}{CLEAR}{text}"));
    }

    /// The core knows of this one file.
    #[track_caller]
    fn draw_path(&self) {
        self.page
            .evaluate_with("(path) => { window.__mockLinkPaths = [path]; }", PATH);
        self.draw(&format!("{PATH}:42"));
    }

    #[track_caller]
    fn focus(&self) {
        self.page
            .get_by_test_id("command-terminal-window")
            .locator(".xterm-helper-textarea")
            .first()
            .focus();
    }

    /// Points at the first letters. These few pixels are on them with any size of the font.
    #[track_caller]
    fn point(&self) {
        let screen = present(self.screen().try_bounding_box(), "terminal on the screen");
        self.page.mouse_move(screen.x + 40.0, screen.y + 6.0);
        self.page.mouse_move(screen.x + 42.0, screen.y + 6.0);
    }

    /// The same, and waits until the terminal has found the link there.
    #[track_caller]
    fn point_at_link(&self) {
        self.point();
        expect(&self.screen()).to_have_class(pattern("xterm-cursor-pointer", ""));
    }

    /// Goes off the link and back. The terminal looks for a link only when the pointer comes to another letter.
    #[track_caller]
    fn point_at_link_again(&self) {
        let screen = self.area();
        self.page
            .mouse_move(screen.x + 20.0, screen.bottom() - 10.0);
        self.point_at_link();
    }

    #[track_caller]
    fn area(&self) -> Area {
        self.screen().bounding_box()
    }

    #[track_caller]
    fn click(&self) {
        self.page.mouse_down();
        self.page.mouse_up();
    }

    #[track_caller]
    fn click_with(&self, key: &str) {
        self.page.key_down(key);
        self.click();
        self.page.key_up(key);
    }

    #[track_caller]
    fn ctrl_click(&self) {
        self.click_with("Control");
    }

    /// Presses on the link with Ctrl, and lets go of Ctrl alone. The press is the link's, and it goes on.
    #[track_caller]
    fn hold_link(&self) {
        self.page.key_down("Control");
        self.page.mouse_down();
        self.page.key_up("Control");
    }

    /// The links that went to the default browser.
    #[track_caller]
    fn outside(&self) -> Vec<String> {
        self.page
            .read("() => window.__openedExternalUrls ?? []", ())
    }

    #[track_caller]
    fn expect_opens_outside(&self) {
        poll(|| self.outside()).to_be([LINK]);
    }

    #[track_caller]
    fn assert_nothing_outside(&self) {
        let outside = self.outside();
        assert!(outside.is_empty(), "{outside:?}");
    }

    #[track_caller]
    fn expect_agent_hears_press(&self) {
        poll(|| self.written()).until(|written| !mouse_reports(written).is_empty());
    }

    #[track_caller]
    fn assert_agent_heard_no_press(&self) {
        let written = self.written();
        assert!(mouse_reports(&written).is_empty(), "{written:?}");
    }

    #[track_caller]
    fn expect_no_browser(&self) {
        expect(&self.guest()).to_have_count(0);
    }

    /// The files that the core was told to show.
    #[track_caller]
    fn revealed(&self) -> Value {
        self.page
            .evaluate("() => window.__mockRevealedLinkPaths ?? []")
    }
}

fn click_on_an_address() {
    let terminal = Terminal::open();
    terminal.draw(LINK);
    terminal.focus();
    terminal.point_at_link();
    terminal.click();
    terminal.expect_opens_outside();
    terminal.assert_agent_heard_no_press();
}

fn drag_over_an_address() {
    let terminal = Terminal::open();
    terminal.draw(LINK);
    terminal.focus();
    terminal.point_at_link();

    // Much further than a click may move, and still on the link.
    let screen = terminal.area();
    terminal.page.mouse_down();
    terminal
        .page
        .mouse_move_in(screen.x + 90.0, screen.y + 6.0, 8);
    terminal.page.mouse_up();
    // The press was held back until it became a drag.
    terminal.expect_agent_hears_press();
    terminal.assert_nothing_outside();
}

fn click_that_brings_it_forward() {
    let terminal = Terminal::open();
    terminal.draw(LINK);
    // A new terminal takes the keyboard more than once, but never from its own search field.
    terminal
        .page
        .get_by_test_id("command-bar-find-toggle")
        .click();
    expect(&terminal.find_field()).to_be_focused();
    terminal.point_at_link();

    expect(&terminal.find_field()).to_be_focused();
    terminal.click();
    // The agent hears of it, so the click is over.
    terminal.expect_agent_hears_press();
    terminal.assert_nothing_outside();
}

fn shift_click_on_an_address() {
    // Without the Kangentic browser every link that opens is in one list.
    let terminal = Terminal::open_with(Some(false), None);
    terminal.draw(LINK);
    terminal.focus();
    terminal.point_at_link();
    terminal.click_with("Shift");
    terminal.ctrl_click();
    terminal.expect_opens_outside();
}

fn ctrl_click_on_a_named_link() {
    let terminal = Terminal::open();
    terminal.draw(&NAMED_LINK.replace("canvas", "open the docs"));
    terminal.point_at_link();
    terminal.ctrl_click();
    terminal.expect_address();
    terminal.assert_nothing_outside();
    terminal.assert_agent_heard_no_press();
}

fn ctrl_click_on_a_path() {
    let terminal = Terminal::open();
    terminal.draw_path();
    terminal.point_at_link();
    terminal.ctrl_click();
    poll(|| terminal.revealed()).to_be(json!([{ "sessionId": SESSION, "printedPath": PATH }]));
}

fn tip_of_an_address() {
    let terminal = Terminal::open();
    terminal.draw(LINK);
    terminal.point_at_link();
    let tip = terminal.tip();
    expect(&tip).to_be_visible();
    terminal.expect_clicks(&[IN_DEFAULT, IN_KANGENTIC]);
    // The mock says that this is Windows.
    expect(&tip.locator("kbd")).to_have_texts(&["Click", "Ctrl", "Click"]);
    // It is above the pointer or below it, and never under it.
    let pointer = terminal.area().y + 6.0;
    let area = tip.bounding_box();
    assert!(
        area.bottom() <= pointer || area.y >= pointer,
        "{area:?} lies at {pointer}"
    );

    terminal.ctrl_click();
    expect(&tip).to_be_hidden();
    terminal.expect_address();
    expect(&terminal.guest()).to_have_attribute("src", LINK);
    terminal.assert_nothing_outside();
    terminal.assert_agent_heard_no_press();
}

fn browser_with_a_page() {
    let terminal = Terminal::open();
    terminal.draw(LINK);
    terminal.point_at_link();
    terminal.ctrl_click();
    let guest = terminal.guest();
    expect(&guest)
        .timeout(10_000)
        .to_have_attribute("src", LINK);

    // The page has no real webview, so it gets what the app asks one for, and says that it is ready.
    terminal.page.evaluate_with(
        r#"(url) => {
          const element = document.querySelector('[data-testid="browser-webview"]');
          window.__loads = [];
          element.getWebContentsId = () => 5151;
          element.getURL = () => url;
          element.loadURL = async (wanted) => { window.__loads.push(wanted); };
          element.dispatchEvent(new Event('dom-ready'));
        }"#,
        LINK,
    );
    let second = "https://example.com/second";
    terminal.draw(second);
    terminal.point_at_link_again();
    terminal.ctrl_click();
    let loads = || -> Vec<String> { terminal.page.read("() => window.__loads", ()) };
    poll(loads).to_be([second]);
    expect(&guest).to_have_count(1);
    expect(&guest).to_have_attribute("src", LINK);
}

fn shift_click_on_text() {
    let terminal = Terminal::open();
    let page = &terminal.page;
    wait_for_first_reply(&terminal.page, SESSION);
    // A plain shell, which does not ask for the mouse.
    terminal.say(&format!("{CLEAR}alpha beta gamma"));
    // Forced, because the mouse goes there whatever lies on top.
    terminal.screen().click_with(Click {
        count: 2,
        position: Some((12.0, 6.0)),
        force: true,
        ..Click::default()
    });
    page.press("Control+Shift+C");
    let copied =
        || -> Vec<String> { page.read("() => window.electronAPI.clipboard.__writeTextCalls", ()) };
    poll(copied).to_be(["alpha"]);

    // Further on in the row, and still on the text with any size of the font.
    let screen = terminal.area();
    page.mouse_move(screen.x + 100.0, screen.y + 6.0);
    terminal.click_with("Shift");
    page.press("Control+Shift+C");
    poll(copied).until(|copied| {
        copied
            .last()
            .is_some_and(|last| last.starts_with("alpha beta"))
    });
}

fn named_link_with_one_browser() {
    let terminal = Terminal::open_with(Some(false), None);
    terminal.draw(NAMED_LINK);
    terminal.point_at_link();
    let tip = terminal.tip();
    expect(&tip).to_be_visible();
    expect(&tip).to_have_attribute("data-shape", "stack");
    expect(&tip.locator(r#"[data-tooltip-part="destination"]"#)).to_have_text(LINK);
    terminal.expect_clicks(&[IN_DEFAULT]);
}

/// Such a window keeps its state for itself, so the core brings it the link.
fn browser_in_its_own_window() {
    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(rename_all = "camelCase")]
    struct Sent {
        project_id: String,
        owner_key: String,
        url: String,
    }
    let owner = "command-terminal::proj-link-click::slot-1";
    let terminal = Terminal::open();
    let page = &terminal.page;
    page.evaluate_with(
        "(key) => { window.__mockFirePopOutChanged([key]); }",
        format!("browser:proj-link-click:{owner}"),
    );
    terminal.draw(LINK);
    terminal.point_at_link();
    expect(&terminal.tip()).to_be_visible();
    terminal.expect_clicks(&[IN_DEFAULT, IN_KANGENTIC]);

    terminal.ctrl_click();
    let sent = || -> Vec<Sent> { page.read("() => window.__popOutNavigations ?? []", ()) };
    poll(sent).to_be([Sent {
        project_id: "proj-link-click".to_owned(),
        owner_key: owner.to_owned(),
        url: LINK.to_owned(),
    }]);
    terminal.assert_nothing_outside();
    terminal.expect_no_browser();
    terminal.assert_agent_heard_no_press();

    // The window can close before the click comes to the core, which then finds none. The link must not be lost.
    page.evaluate("() => { window.electronAPI.browser.navigatePopOut = async () => false; }");
    terminal.point_at_link_again();
    terminal.ctrl_click();
    terminal.expect_opens_outside();
    terminal.expect_no_browser();
}

fn tip_of_a_named_link() {
    let terminal = Terminal::open();
    terminal.draw(NAMED_LINK);
    terminal.point_at_link();
    let tip = terminal.tip();
    expect(&tip).to_be_visible();
    expect(&tip.locator(r#"[data-tooltip-part="destination"]"#)).to_have_text(LINK);
    terminal.expect_clicks(&[IN_DEFAULT, IN_KANGENTIC]);
}

fn one_browser() {
    let terminal = Terminal::open_with(Some(false), None);
    terminal.draw(LINK);
    terminal.point_at_link();
    expect(&terminal.tip()).to_be_visible();
    terminal.expect_clicks(&[IN_DEFAULT]);
    terminal.ctrl_click();
    terminal.expect_opens_outside();
    terminal.expect_no_browser();
}

fn kangentic_browser_first() {
    let terminal = Terminal::open_with(None, Some("kangentic"));
    terminal.draw(LINK);
    terminal.focus();
    terminal.point_at_link();
    terminal.expect_clicks(&[IN_KANGENTIC, IN_DEFAULT]);
    terminal.click();
    terminal.expect_address();
    terminal.assert_nothing_outside();
    terminal.assert_agent_heard_no_press();
}

fn setting_changed_later() {
    let terminal = Terminal::open();
    terminal.draw(LINK);
    terminal.focus();
    terminal.point_at_link();
    terminal.click();
    terminal.expect_opens_outside();

    terminal.page.evaluate(
        "async () => {
          await window.electronAPI.config.set({ linkClickTarget: 'kangentic' });
          await window.__zustandStores.config.getState().loadConfig();
        }",
    );
    terminal.focus();
    terminal.point_at_link();
    terminal.click();
    terminal.expect_address();
    // Only the first click went there.
    assert_eq!(terminal.outside(), [LINK]);
}

fn default_browser_second() {
    let terminal = Terminal::open_with(None, Some("kangentic"));
    terminal.draw(LINK);
    terminal.point_at_link();
    terminal.ctrl_click();
    terminal.expect_opens_outside();
    terminal.expect_no_browser();
}

fn click_on_a_named_link() {
    let terminal = Terminal::open();
    terminal.draw(&NAMED_LINK.replace("canvas", "open the docs"));
    terminal.focus();
    terminal.point_at_link();
    terminal.click();
    terminal.expect_opens_outside();
    terminal.assert_agent_heard_no_press();
}

fn click_on_a_path() {
    let terminal = Terminal::open();
    terminal.draw_path();
    terminal.focus();
    terminal.point_at_link();
    terminal.click();
    terminal.expect_agent_hears_press();
    assert_eq!(terminal.revealed(), json!([]));
}

/// An agent that works draws its screen many times a second. The terminal then leaves the link and finds it again at once, and a tip
/// that began its wait anew each time would never come.
fn tip_in_a_busy_terminal() {
    let terminal = Terminal::open();
    terminal.draw(LINK);
    terminal.point_at_link();
    terminal.page.evaluate_with(
        "([session, row]) => { setInterval(() => window.__mockFireSessionData(session, row), 100); }",
        json!([SESSION, format!("\u{1b}[1;1H{LINK}")]),
    );
    expect(&terminal.tip()).timeout(3_000).to_be_visible();
}

fn tip_of_a_path() {
    let terminal = Terminal::open();
    terminal.draw_path();
    terminal.point_at_link();
    let tip = terminal.tip();
    expect(&tip).to_be_visible();
    expect(&tip).to_have_text(pattern("Show in folder", ""));

    let screen = terminal.area();
    terminal.page.mouse_move(screen.x + 300.0, screen.y + 100.0);
    expect(&tip).to_be_hidden();
}

// A click on a link keeps only its own press and release from the agent. All else that comes while the button is down still goes there.

fn wheel_while_pressed() {
    let terminal = Terminal::open();
    terminal.draw(LINK);
    terminal.point_at_link();
    terminal.hold_link();
    terminal.page.mouse_wheel(0.0, 100.0);
    poll(|| mouse_reports(&terminal.written()))
        .until(|buttons| buttons.iter().any(|button| (64..128).contains(button)));
    terminal.page.mouse_up();
}

fn motion_while_pressed() {
    let terminal = Terminal::open();
    terminal.draw(LINK);
    terminal.say(TRACK_MOTION);
    terminal.point_at_link();
    terminal.hold_link();

    // The way to the link was told already, so only what comes from here on counts.
    let before = terminal.written().len();
    let screen = terminal.area();
    terminal
        .page
        .mouse_move_in(screen.x + 140.0, screen.y + 40.0, 8);
    poll(|| mouse_reports(&terminal.written()[before..]))
        .until(|buttons| buttons.iter().any(|button| (32..64).contains(button)));
    terminal.page.mouse_up();
}

fn key_while_pressed() {
    let terminal = Terminal::open();
    terminal.draw(LINK);
    terminal.point_at_link();
    terminal.hold_link();
    terminal.page.type_text("q");
    poll(|| terminal.written()).until(|written| written.contains('q'));
    terminal.page.mouse_up();
}

fn path_that_is_not_there() {
    let terminal = Terminal::open();
    terminal.draw("src/missing.ts");
    terminal.point();
    terminal.ctrl_click();
    terminal.expect_agent_hears_press();
}
