//! What the tests ask of the sessions of agents.
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::page::Page;
use crate::steps::left;

/// Asks again until there is an answer. No claim of a test, so it is not counted as one.
#[track_caller]
fn wait_for<T>(what: &str, limit: u64, pause: u64, mut look: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_millis(limit).min(left());
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(
            Instant::now() < end,
            "after {limit} ms there is still no {what}"
        );
        std::thread::sleep(Duration::from_millis(pause));
    }
}

/// Waits until a terminal of some session has this text, and gives back the text of all.
#[track_caller]
pub fn wait_for_scrollback(page: &Page, marker: &str, limit: u64) -> String {
    wait_for(&format!("{marker} in a terminal"), limit, 200, || {
        let text: String = page.read(
            "async () => {
              const texts = [];
              for (const session of await window.electronAPI.sessions.list()) {
                texts.push(await window.electronAPI.sessions.getScrollback(session.id));
              }
              return texts.join('\\n---SESSION_BOUNDARY---\\n');
            }",
            Value::Null,
        );
        text.contains(marker).then_some(text)
    })
}

/// The session of a task, and what its terminal shows.
pub struct Terminal {
    pub session: String,
    pub text: String,
}

/// Waits until the terminal of this task has this text. No other session can answer for it.
#[track_caller]
pub fn wait_for_task_scrollback(page: &Page, task: &str, marker: &str, limit: u64) -> Terminal {
    wait_for(
        &format!("{marker} in the task's terminal"),
        limit,
        200,
        || {
            let found: Option<(String, String)> = page.read(
            "async (id) => {
              const session = (await window.electronAPI.sessions.list()).find((session) => session.taskId === id);
              return session ? [session.id, await window.electronAPI.sessions.getScrollback(session.id)] : null;
            }",
            task,
        );
            let (session, text) = found?;
            text.contains(marker).then_some(Terminal { session, text })
        },
    )
}

/// The first session of this task, whatever has become of it.
#[track_caller]
pub fn session_of_task(page: &Page, task: &str) -> Option<Value> {
    page.read(
        "async (id) => (await window.electronAPI.sessions.list()).find((session) => session.taskId === id) ?? null",
        task,
    )
}

/// Waits until the task with this title has a session, and gives back the id of the last one. A terminal can have words before the
/// session is in the list.
#[track_caller]
pub fn wait_for_session_of(page: &Page, title: &str, limit: u64) -> String {
    wait_for("session of the task", limit, 200, || {
        page.read(
            "async (title) => {
              const task = (await window.electronAPI.tasks.list()).find((task) => task.title === title);
              return (await window.electronAPI.sessions.list()).findLast((session) => session.taskId === task?.id)?.id ?? null;
            }",
            title,
        )
    })
}

/// Waits until no session of this task runs. Any of them counts, because one that has ended can stand before one that came back.
#[track_caller]
pub fn wait_for_task_to_stop(page: &Page, task: &str, limit: u64) {
    wait_for("end of the task's session", limit, 100, || {
        let runs = page.evaluate_with(
            "async (id) => (await window.electronAPI.sessions.list())
              .some((session) => session.taskId === id && session.status === 'running')",
            task,
        );
        (runs == false).then_some(())
    });
}

/// What each session does: `thinking`, `idle` or `permission`.
#[track_caller]
pub fn activity(page: &Page) -> BTreeMap<String, String> {
    page.read(
        "() => window.electronAPI.sessions.getActivity()",
        Value::Null,
    )
}

/// Model, tokens and cost of each session.
#[track_caller]
pub fn usage(page: &Page) -> BTreeMap<String, Value> {
    page.read("() => window.electronAPI.sessions.getUsage()", Value::Null)
}

/// Whether some session does this.
#[track_caller]
pub fn some_session_is(page: &Page, state: &str) -> bool {
    activity(page).values().any(|now| now == state)
}

/// The events that the program has kept, by session.
#[track_caller]
pub fn events(page: &Page) -> BTreeMap<String, Vec<Value>> {
    page.read(
        "() => window.electronAPI.sessions.getEventsCache()",
        Value::Null,
    )
}

/// The events of all sessions.
#[track_caller]
pub fn all_events(page: &Page) -> Vec<Value> {
    events(page).into_values().flatten().collect()
}

/// Waits until some session runs.
#[track_caller]
pub fn wait_for_running_session(page: &Page) {
    wait_for("session that runs", 15_000, 100, || {
        let runs = page.evaluate(
            "async () => (await window.electronAPI.sessions.list()).some((session) => session.status === 'running')",
        );
        (runs == true).then_some(())
    });
}

/// Waits until the session of this task runs, and gives back its id.
#[track_caller]
pub fn wait_for_task_session(page: &Page, task: &str, limit: u64) -> String {
    wait_for("session of the task that runs", limit, 100, || {
        page.read(
            "async (id) => (await window.electronAPI.sessions.list())
              .find((session) => session.taskId === id && session.status === 'running')?.id ?? null",
            task,
        )
    })
}
