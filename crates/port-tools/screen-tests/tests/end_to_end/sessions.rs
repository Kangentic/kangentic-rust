//! What the tests ask of the sessions of agents.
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
