//! The Command Terminal, and what a terminal says.
use serde::Serialize;
use serde_json::{Value, json};

use crate::app::{fill, mark_first_output, open_app_after};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};

/// One project, and the session that each Command Terminal gets. What is `None` stays as the app has it.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    pub project_id: &'static str,
    pub project_name: &'static str,
    pub session_id: &'static str,
    pub terminal_font_size: Option<u32>,
    /// Whether the project has the browser of Kangentic.
    pub browser_enabled: Option<bool>,
    /// `default` or `kangentic`.
    pub link_click_target: Option<&'static str>,
    /// The user's own keys, by the names of the app's list.
    pub hotkey_overrides: Option<Value>,
    /// A script that runs after the mock and before the app.
    pub before_load: Option<&'static str>,
}

impl Setup {
    pub fn new(
        project_id: &'static str,
        project_name: &'static str,
        session_id: &'static str,
    ) -> Self {
        Self {
            project_id,
            project_name,
            session_id,
            terminal_font_size: None,
            browser_enabled: None,
            link_click_target: None,
            hotkey_overrides: None,
            before_load: None,
        }
    }
}

/// The window that most tests of the Command Terminal use.
pub fn usual_window() -> Open {
    Open {
        size: Some((1600, 1000)),
        ..Open::default()
    }
}

/// The app with that project open. `open_transient` opens the terminal.
#[track_caller]
pub fn launch_with_transient(how: &Open, setup: &Setup) -> Page {
    let seed = fill(
        include_str!("terminal.js"),
        &[("SETUP", &json!(setup).to_string())],
    );
    let keys = setup.hotkey_overrides.as_ref().map(|keys| {
        let overrides = json!({ "hotkeyOverrides": keys });
        format!("window.__mockConfigOverrides = {overrides};")
    });
    let first: Vec<&str> = keys.iter().map(String::as_str).collect();
    let mut scripts = vec![seed.as_str()];
    scripts.extend(setup.before_load);
    let page = open_app_after(how, &first, &scripts);
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    page
}

fn windows(page: &Page) -> Locator {
    page.get_by_test_id("command-terminal-window")
}

/// Has a terminal in the Command Terminal that is opening. Those that run come back by themselves. With none it takes New
/// conversation, because to open the panel starts nothing.
#[track_caller]
pub fn ensure_command_terminal(page: &Page) {
    let start = page.get_by_test_id("command-terminal-start-new");
    expect(&start.or(&windows(page)).first())
        .timeout(10_000)
        .to_be_visible();
    if start.is_visible() {
        start.click();
    }
    expect(&windows(page).first())
        .timeout(10_000)
        .to_be_visible();
}

/// Opens the Command Terminal by its keys, with a terminal in it.
#[track_caller]
pub fn open_command_terminal(page: &Page) {
    page.press("Control+Shift+P");
    ensure_command_terminal(page);
}

/// The same, and gives its window once the terminal is there. The mock writes nothing to it, so this also takes its cover away.
#[track_caller]
pub fn open_transient(page: &Page, session: &str) -> Locator {
    open_command_terminal(page);
    mark_first_output(page, session);
    expect(&windows(page).locator(".xterm-helper-textarea").first())
        .timeout(8_000)
        .to_be_attached();
    windows(page)
}

/// Lets a session say this in its terminal.
#[track_caller]
pub fn fire_session_data(page: &Page, session: &str, data: &str) {
    page.evaluate_with(
        "([session, data]) => { window.__mockFireSessionData(session, data); }",
        json!([session, data]),
    );
}

/// Has the terminal inside `scope` take pasted text as an agent's does, between `ESC[200~` and `ESC[201~`. The page needs the
/// switches of `TERMINAL_TEXT`, because the words that show it are read as text.
///
/// The words are sent with each look. What comes while the terminal still loads what it said before is dropped.
#[track_caller]
pub fn enable_bracketed_paste(page: &Page, scope: &Locator, session: &str) {
    let ready = "MODE2004READY";
    let text = || {
        fire_session_data(page, session, &format!("\u{1b}[?2004h{ready}\r\n"));
        scope.locator(".xterm").first().inner_text()
    };
    poll(text)
        .timeout(10_000)
        .pauses(&[250])
        .until(|text| text.contains(ready));
}
