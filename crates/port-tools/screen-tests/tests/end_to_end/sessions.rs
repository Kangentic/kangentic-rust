//! What the tests ask of the sessions of agents.
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;

use crate::locator::Find;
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

/// What a session's terminal shows.
#[track_caller]
pub fn scrollback(page: &Page, session: &str) -> String {
    page.read(
        "async (id) => (await window.electronAPI.sessions.getScrollback(id)) ?? ''",
        session,
    )
}

/// What all terminals of a task show. A session that came back can stand behind the one that ended.
#[track_caller]
pub fn words_of_task(page: &Page, task: &str) -> String {
    page.read(
        "async (id) => {
          const texts = [];
          for (const session of await window.electronAPI.sessions.list()) {
            if (session.taskId === id) texts.push(await window.electronAPI.sessions.getScrollback(session.id));
          }
          return texts.join('\\n');
        }",
        task,
    )
}

/// One session in the list of the program.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: String,
    pub task_id: Option<String>,
    pub status: String,
    /// The agent's own name for its conversation.
    pub agent_session_id: Option<String>,
}

#[track_caller]
pub fn sessions(page: &Page) -> Vec<Row> {
    page.read("() => window.electronAPI.sessions.list()", Value::Null)
}

#[track_caller]
pub fn sessions_of(page: &Page, task: &str) -> Vec<Row> {
    let mut rows = sessions(page);
    rows.retain(|row| row.task_id.as_deref() == Some(task));
    rows
}

/// The sessions that run, by their ids.
#[track_caller]
pub fn running(page: &Page) -> Vec<String> {
    let rows = sessions(page).into_iter();
    rows.filter(|row| row.status == "running")
        .map(|row| row.id)
        .collect()
}

/// The sessions of a task that run, by their ids.
#[track_caller]
pub fn running_of(page: &Page, task: &str) -> Vec<String> {
    let rows = sessions_of(page, task).into_iter();
    rows.filter(|row| row.status == "running")
        .map(|row| row.id)
        .collect()
}

/// Waits until the program knows this name of the conversation that a task's agent has.
#[track_caller]
pub fn wait_for_conversation(page: &Page, task: &str, conversation: &str, limit: u64) {
    let what = format!("conversation {conversation} at the task's session");
    wait_for(&what, limit, 100, || {
        let mut rows = sessions_of(page, task).into_iter();
        rows.any(|row| row.agent_session_id.as_deref() == Some(conversation))
            .then_some(())
    });
}

/// Pauses the agent of a task, as its button does.
#[track_caller]
pub fn suspend(page: &Page, task: &str) {
    page.evaluate_with("(id) => window.electronAPI.sessions.suspend(id)", task);
}

/// Lets the agent of a task go on, as its button does.
#[track_caller]
pub fn resume(page: &Page, task: &str) {
    page.evaluate_with("(id) => window.electronAPI.sessions.resume(id)", task);
}

/// Ends a session.
#[track_caller]
pub fn kill(page: &Page, session: &str) {
    page.evaluate_with("(id) => window.electronAPI.sessions.kill(id)", session);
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

/// Waits until the card of this task shows its agent. A page that has just loaded draws its board before it has the list
/// of sessions, and a card clicked in between opens as one without an agent: on its edit form. Asking the core says
/// nothing about what the page has.
#[track_caller]
pub fn wait_for_agent_on_card(page: &Page, task: &str) {
    // The footer of a card with an agent is one of these two. A card without one has neither.
    let footer = |name: &str| format!("[data-task-id=\"{task}\"] [data-testid=\"{name}\"]");
    page.locator(&format!(
        "{}, {}",
        footer("usage-bar"),
        footer("status-bar")
    ))
    .wait_visible(15_000);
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
