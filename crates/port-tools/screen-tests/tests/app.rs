//! What many tests do with the app: open it, make a project, read what it sent.
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

pub use crate::board::wait_for_sessions;
use crate::expect::poll;
use crate::locator::Find;
use crate::page::{Open, Page};
pub use crate::steps::page_now;
use crate::steps::{from_script, root};

/// The window most tests use.
pub const WINDOW: (u32, u32) = (1920, 1080);
/// The smallest window the app can have.
pub const WINDOW_FLOOR: (u32, u32) = (964, 600);

/// The script that answers in place of the core.
fn mock() -> &'static str {
    static MOCK: OnceLock<String> = OnceLock::new();
    MOCK.get_or_init(|| {
        let file = root().join("tests/app/screens/mock-electron-api.js");
        std::fs::read_to_string(file).expect("the mock is there")
    })
}

/// Something no other case has, for a name or an id.
pub fn run_id() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the clock is right");
    now.as_micros().to_string()
}

/// Puts values into a seed, where it says `${NAME}`. What it writes small is its own, such as `lane-${index}`.
pub fn fill(seed: &str, values: &[(&str, &str)]) -> String {
    let filled = values.iter().fold(seed.to_owned(), |text, (name, value)| {
        text.replace(&format!("${{{name}}}"), value)
    });
    let mut names = filled.split("${").skip(1);
    assert!(
        !names.any(|rest| rest.starts_with(|first: char| first.is_ascii_uppercase())),
        "a seed has a name that got no value: {filled}"
    );
    filled
}

/// Opens the app. The scripts run after the mock and before the app, so they can seed it.
#[track_caller]
pub fn open_app(how: &Open, scripts: &[&str]) -> Page {
    open_app_after(how, &[], scripts)
}

/// The same, with scripts that run before the mock too. It reads its settings as it loads.
#[track_caller]
pub fn open_app_after(how: &Open, first: &[&str], scripts: &[&str]) -> Page {
    let page = mock_page(how, first, scripts);
    load_app(&page);
    page
}

/// The same page before it loads the app, for a test that gives it a clock or listens to its requests first.
#[track_caller]
pub fn mock_page(how: &Open, first: &[&str], scripts: &[&str]) -> Page {
    let page = Page::open(how);
    for script in first {
        page.add_init_script(script);
    }
    page.add_init_script(mock());
    for script in scripts {
        page.add_init_script(script);
    }
    page
}

#[track_caller]
pub fn load_app(page: &Page) {
    page.goto(&format!(
        "http://localhost:{}",
        from_script("PLAYWRIGHT_VITE_PORT")
    ));
}

#[track_caller]
fn launch(first: &[&str], scripts: &[&str]) -> Page {
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = open_app_after(&how, first, scripts);
    page.wait_for_selector("text=Kangentic", 15_000);
    page
}

/// The app without a project.
#[track_caller]
pub fn launch_page() -> Page {
    launch(&[], &[])
}

/// The app with what a seed puts into the mock.
#[track_caller]
pub fn launch_seeded(seed: &str) -> Page {
    launch(&[], &[seed])
}

/// The app with a value the mock reads as it loads, such as `__mockConfigOverrides`.
#[track_caller]
pub fn launch_with(name: &str, value: &Value) -> Page {
    launch(&[&format!("window[{}] = {value};", json!(name))], &[])
}

#[track_caller]
pub fn open_settings(page: &Page) {
    page.get_by_test_id("settings-button").click();
    page.locator(r#"h2:has-text("Settings")"#)
        .wait_visible(5_000);
}

#[track_caller]
pub fn close_settings(page: &Page) {
    page.press("Escape");
    page.locator(r#"h2:has-text("Settings")"#)
        .wait_hidden(3_000);
}

#[track_caller]
pub fn wait_for_board(page: &Page) {
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    page.locator(r#"[data-swimlane-name="Planning"]"#)
        .wait_visible(5_000);
}

/// Makes a project the way a user does. The folder's name becomes its name.
#[track_caller]
pub fn create_project(page: &Page, name: &str) {
    page.evaluate_with(
        "(name) => { window.__mockFolderPath = '/mock/projects/' + name; }",
        name,
    );
    // Without a project there is no project panel, and the first screen has the button. A page that does not know its projects yet has
    // neither.
    page.wait_for_function(
        "() => document.querySelector(
          '[data-testid=welcome-open-project], [data-testid=sidebar-new-project-button]',
        ) !== null",
        Value::Null,
        15_000,
    );
    let welcome = page.get_by_test_id("welcome-open-project");
    if welcome.is_visible() {
        welcome.click();
    } else {
        page.get_by_test_id("sidebar-new-project-button").click();
    }
    dismiss_onboarding_checklist(page);
    wait_for_board(page);
}

/// The first project of an install opens a checklist over the board, which takes every click. A later one never does, and the
/// store knows, so a test with several projects does not wait for it each time.
#[track_caller]
pub fn dismiss_onboarding_checklist(page: &Page) {
    let checklist = page.get_by_test_id("onboarding-checklist");
    if !checklist.is_visible() {
        let may_open = page.evaluate(
            "() => {
              const ids = window.__zustandStores?.config.getState().config.onboardedProjectIds;
              return !Array.isArray(ids) || ids.length === 0;
            }",
        );
        if may_open != true || !checklist.comes_to_be("visible", 1_500) {
            return;
        }
    }
    page.get_by_test_id("onboarding-skip").click();
    checklist.wait_hidden(5_000);
}

/// A color as the page computes it, so that a variable and the style of an element compare as one text.
#[track_caller]
pub fn computed_color(page: &Page, color: &str) -> Value {
    page.evaluate_with(
        "(color) => {
          const probe = document.createElement('span');
          probe.style.color = color;
          document.body.appendChild(probe);
          const resolved = getComputedStyle(probe).color;
          probe.remove();
          return resolved;
        }",
        color,
    )
}

/// Lets the page draw this many frames. Two are the least for a change of a store to be on screen, with all that it starts. For a
/// test that something does not appear, which would pass if it looked at once.
#[track_caller]
pub fn settle_frames(page: &Page, frames: u32) {
    page.evaluate_with(
        "(count) => new Promise((resolve) => {
          let remaining = count;
          const tick = () => {
            remaining -= 1;
            if (remaining <= 0) resolve();
            else requestAnimationFrame(tick);
          };
          requestAnimationFrame(tick);
        })",
        frames,
    );
}

/// All that the page has typed into the terminal of a session.
#[track_caller]
pub fn written_to_session(page: &Page, session: &str) -> String {
    page.read(
        "(id) => window.electronAPI.sessions.__writeCalls
          .filter((call) => call.sessionId === id).map((call) => call.payload).join('')",
        json!(session),
    )
}

/// Tells the page that the agent of a session is on screen. The mock writes nothing to a terminal, so without it the terminal
/// stays behind its cover and never opens.
///
/// The core says it too. The page asks it for all sessions as it starts, and an answer that comes after the mark replaces it.
#[track_caller]
pub fn mark_first_output(page: &Page, session: &str) {
    page.evaluate_with(
        "(id) => {
          window.__mockFirstOutputSessions = { ...window.__mockFirstOutputSessions, [id]: true };
          window.__zustandStores.session.getState().markFirstOutput(id);
        }",
        session,
    );
}

/// Waits until what was just asked for is drawn, and no animation that has an end still runs.
#[track_caller]
pub fn let_it_settle(page: &Page) {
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
