//! An agent that is paused and comes back has its conversation again, and never starts from the beginning.
//!
//! A session at the end of its recording gets the recorded start of a real resume. One in the middle keeps the picture it was paused on,
//! because the recorded start prints the whole conversation, and the visitor has not seen all of that yet.
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use super::recordings_loaded::{PEEK, changes_of};
use crate::expect::{expect, poll};
use crate::frame::{Demo, Requests, expect_no_errors};
use crate::locator::{Find, Locator};
use crate::runner::File;
use crate::scenes::{id, list, text};
use crate::steps::pause;
use crate::terminals::{first_new_stream, mounted_grid, note_new_streams};

pub const FILE: File = File::free(&[
    (
        "a resuming card comes back in the live frame the way a Resume click does",
        comes_back,
    ),
    (
        "resuming a paused card keeps what its agent last said, and the card never reads Starting agent",
        keeps_its_words,
    ),
    (
        "pausing and resuming a working agent brings back the same session and view, not a fresh boot",
        in_the_middle,
    ),
    (
        "resuming a session paused at its recording's end replays the recorded resume boot",
        at_the_end,
    ),
    (
        "a second Pause then Resume on that same session replays the recorded resume boot again",
        at_the_end_twice,
    ),
    (
        "a second Pause then Resume on a working agent frozen mid-recording opens on the same frame, not a later one",
        in_the_middle_twice,
    ),
])
.lasting(Duration::from_secs(60));

/// The recorded starts of a resume.
const STARTS: &str = "/recordings/resume-";
/// The one card that is paused when the frame opens.
const PAUSED: &str = "[data-task-id=\"task-cw-empty-states\"]";

fn card(demo: &Demo, task: &str) -> Locator {
    demo.page.locator(&format!("[data-task-id=\"{task}\"]"))
}

fn session_of(id: &str) -> &'static Value {
    let mut all = list("sessions").iter();
    all.find(|session| session["id"] == id)
        .unwrap_or_else(|| panic!("the sample install has no {id}"))
}

/// The model and the context of a session, as the Monitor has them.
#[track_caller]
fn usage(demo: &Demo, session: &str) -> [Value; 2] {
    ["modelDisplayName", "contextPercent"].map(|field| demo.monitor_field(session, field))
}

/// The button in a task's window that pauses its agent and brings it back.
struct Toggle<'a> {
    demo: &'a Demo,
    task: &'static str,
}

impl Toggle<'_> {
    fn button(&self) -> Locator {
        self.demo.page.get_by_test_id("header-toggle-session-btn")
    }

    /// This closes the window too.
    #[track_caller]
    fn pause(&self, session: &str) {
        self.button().click();
        poll(|| self.demo.monitor_field(session, "status")).to_be(json!("suspended"));
    }

    /// Opens the window again and brings the agent back. The name of the button changes before that is done, and its state after.
    #[track_caller]
    fn resume(&self) {
        self.open_paused();
        self.press_resume();
    }

    #[track_caller]
    fn open_paused(&self) {
        card(self.demo, self.task).click();
        expect(&self.button()).to_have_accessible_name("Resume session");
    }

    #[track_caller]
    fn press_resume(&self) {
        self.button().click();
        expect(&self.button()).to_have_attribute("data-session-state", "active");
    }

    /// The one session that the task has now. The paused one is gone when its agent is back.
    #[track_caller]
    fn resumed(&self) -> Row {
        let mut rows: Vec<Row> = self.demo.page.read(
            "(task) => window.electronAPI.sessions.list().then((all) => all
              .filter((session) => session.taskId === task)
              .map(({ id, status, resuming }) => ({ id, status, resuming })))",
            self.task,
        );
        assert_eq!(rows.len(), 1, "{rows:?}");
        let row = rows.remove(0);
        assert!(row.id.contains("-resumed-"), "{row:?}");
        row
    }
}

#[derive(Debug, Deserialize)]
struct Row {
    id: String,
    status: String,
    #[serde(default)]
    resuming: bool,
}

/// The seed starts the resume when the frame is shown, as the app does when its window is up.
fn comes_back() {
    let demo = Demo::open();
    let asked = demo.requests();
    demo.goto_ready(&[("view", "session-resume"), ("embed", "1")]);
    let card = card(&demo, id("TASK_WEBSOCKET"));
    let bar = card.get_by_test_id("usage-bar");
    let opening = bar.text_content();
    assert!(opening.contains("Resuming agent..."), "{opening}");
    expect(&card.get_by_test_id("usage-bar-model"))
        .timeout(10_000)
        .to_be_visible();
    let session = id("SESSION_WEBSOCKET");
    let start = asked.containing(&format!("{STARTS}{session}-"));
    assert!(!start.is_empty(), "its recorded start was not loaded");
    expect(&bar).not().to_contain_text("Resuming agent...");
    let known = session_of(session);
    let wanted = [
        known["model"]["displayName"].clone(),
        known["contextPercent"].clone(),
    ];
    poll(|| usage(&demo, session)).to_be(wanted);
    // Somebody paused this one, so it does not come back by itself.
    let paused = demo.page.locator(PAUSED).get_by_test_id("status-bar");
    expect(&paused).to_contain_text("Paused");
    expect_no_errors();
}

/// A resume goes on with the conversation, so its last words are there at once.
fn keeps_its_words() {
    let demo = Demo::open();
    demo.goto_ready(&[("view", "session-resume"), ("embed", "1"), ("still", "1")]);
    let paused = demo.page.locator(PAUSED);
    let trail = paused.get_by_test_id("task-card-trail");
    expect(&trail).to_have_count(0);
    demo.page.evaluate_with(
        "(card) => {
          window.__footers = [];
          const read = () => document.querySelector(`${card} [data-testid=\"usage-bar\"]`)?.textContent ?? '';
          new MutationObserver(() => { window.__footers.push(read()); })
            .observe(document.body, { subtree: true, childList: true, characterData: true });
        }",
        PAUSED,
    );
    demo.page.evaluate(
        "() => window.electronAPI.sessions.resume('task-cw-empty-states').then(() => null)",
    );
    expect(&trail).timeout(10_000).to_be_visible();
    expect(&paused.get_by_test_id("usage-bar-model"))
        .timeout(10_000)
        .to_be_visible();
    let footers: Vec<String> = demo.page.read("() => window.__footers", Value::Null);
    let has = |words: &str| footers.iter().any(|footer| footer.contains(words));
    assert!(has("Resuming agent..."), "{footers:?}");
    assert!(!has("Starting agent..."), "{footers:?}");
    expect_no_errors();
}

/// The task's window with its working agent.
#[track_caller]
fn open_working(demo: &Demo) -> (Toggle<'_>, Requests) {
    let asked = demo.requests();
    demo.goto_ready(&[("view", "task"), ("embed", "1")]);
    let task = id("TASK_MIDDLEWARE");
    let toggle = Toggle { demo, task };
    expect(&toggle.button()).to_have_accessible_name("Pause session");
    (toggle, asked)
}

fn in_the_middle() {
    let demo = Demo::open();
    let (toggle, asked) = open_working(&demo);
    let session = id("SESSION_MIDDLEWARE");
    toggle.pause(session);
    // While its recording plays, these lines change every 2.5 to 6 seconds.
    assert_eq!(changes_of(&demo, PEEK, session, 7_000, None), 0);
    toggle.resume();
    let row = toggle.resumed();
    assert_eq!((row.status.as_str(), row.resuming), ("running", true));

    let handed = demo.painted(&row.id);
    assert!(handed.contains("routes file"), "{handed}");
    assert!(!handed.contains("Try \""), "a new prompt: {handed}");
    // It waits for the user, so nothing comes after it.
    assert_eq!(demo.painted(&row.id), handed);
    let wanted = [
        json!("running"),
        session_of(session)["contextPercent"].clone(),
    ];
    poll(|| ["status", "contextPercent"].map(|field| demo.monitor_field(&row.id, field)))
        .timeout(10_000)
        .to_be(wanted);
    assert_eq!(asked.containing(STARTS), [""; 0]);
    expect_no_errors();
}

/// Pauses the session that waits at the end of its recording, and brings it back.
#[track_caller]
fn resume_at_the_end(demo: &Demo) -> (Toggle<'_>, Row) {
    let asked = demo.requests();
    demo.goto_ready(&[("view", "board"), ("embed", "1")]);
    let (task, session) = (id("TASK_WEBSOCKET"), id("SESSION_WEBSOCKET"));
    let toggle = Toggle { demo, task };
    card(demo, task).click();
    expect(&toggle.button()).to_have_accessible_name("Pause session");
    toggle.pause(session);
    toggle.resume();
    poll(|| asked.containing(&format!("{STARTS}{session}-")))
        .timeout(10_000)
        .until(|all| !all.is_empty());
    let row = toggle.resumed();
    has_model(demo, task);
    (toggle, row)
}

#[track_caller]
fn has_model(demo: &Demo, task: &str) {
    expect(&card(demo, task).get_by_test_id("usage-bar-model"))
        .timeout(10_000)
        .to_be_visible();
}

/// The terminal has the conversation of this session, which the resumed agent prints again.
#[track_caller]
fn has_its_conversation(demo: &Demo, session: &str) {
    let handed = demo.painted(session);
    assert!(handed.contains("exponential"), "{handed}");
}

fn at_the_end() {
    let demo = Demo::open();
    let (_, row) = resume_at_the_end(&demo);
    has_its_conversation(&demo, &row.id);
    expect_no_errors();
}

/// Only the session of the sample install has a recorded start. The second time it is found over the first resumed one.
fn at_the_end_twice() {
    let demo = Demo::open();
    let (toggle, first) = resume_at_the_end(&demo);
    toggle.pause(&first.id);
    toggle.open_paused();
    // A picture that only stands there sends nothing, so what is sent shows that the start plays.
    note_new_streams(&demo);
    toggle.press_resume();
    let second = toggle.resumed();
    assert_ne!(second.id, first.id);
    assert_eq!(first_new_stream(&demo, 8_000), second.id);
    has_model(&demo, toggle.task);
    has_its_conversation(&demo, &second.id);
    let task = list("tasks").iter().find(|task| task["id"] == toggle.task);
    let description = text(&task.expect("the task")["description"]);
    assert_eq!(demo.monitor_field(&second.id, "description"), description);
    expect_no_errors();
}

fn in_the_middle_twice() {
    let demo = Demo::open();
    let (toggle, asked) = open_working(&demo);
    // Before the terminal has told its size, the text is not cut to it yet.
    let read = |session: &str| {
        poll(|| mounted_grid(&demo, session))
            .timeout(10_000)
            .until(Option::is_some);
        demo.painted(session)
    };
    toggle.pause(id("SESSION_MIDDLEWARE"));
    toggle.resume();
    let first = toggle.resumed();
    let first_view = read(&first.id);
    assert!(first_view.contains("routes file"), "{first_view}");
    // A wrong place in the recording would lie later by the time that has passed, so some has to.
    pause(4_000);
    toggle.pause(&first.id);
    toggle.resume();
    let second = toggle.resumed();
    assert_ne!(second.id, first.id);
    assert_eq!(read(&second.id), first_view);
    assert_eq!(asked.containing(STARTS), [""; 0]);
    expect_no_errors();
}
