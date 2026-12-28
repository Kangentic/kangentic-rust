//! What a finished task's window reads from the core: `useTaskReport.ts`.

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::{git, sessions};
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{GitTaskChangesInput, TaskLastMessage, TaskReport};
use kangentic_ui_hooks::ipc_error::{as_sentence_or, describe_ipc_error};
use kangentic_ui_hooks::reactive::{Live, use_live};
use kangentic_ui_pop_out::app::TaskChanges;
use kangentic_ui_stores::{Running, Shared};
use kangentic_ui_stores_board::screen::{Life, use_effect_after_children, use_effect_on};

use crate::app::{TaskDetailApp, use_task_detail_app};

pub(crate) type Asked<Answer> = Result<Answer, CaughtError>;

/// The project, the task, and how often the person asked again.
pub(crate) type Key = (String, String, u32);

/// When a component asks. In React what a tab reads is asked for before what the view around it reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Turn {
    InTab,
    AroundTabs,
}

/// The answer for `key`, or `None` until it is there. The one for another key never shows.
pub(crate) fn use_answer<Answer: Clone + PartialEq + 'static>(
    key: Key,
    enabled: bool,
    turn: Turn,
    what: &'static str,
    read: impl FnOnce(&TaskDetailApp, &Key) -> Running<Asked<Answer>> + 'static,
) -> Option<Asked<Answer>> {
    let app = use_task_detail_app();
    let known = use_hook(Live::<Option<(Key, Asked<Answer>)>>::default);
    let current = use_live(&known).filter(|(of, _)| *of == key);
    let ask = move |(key, enabled): &(Key, bool)| {
        if !enabled {
            return None;
        }
        let (life, key) = (Life::default(), key.clone());
        let (asked, waits) = (read(&app, &key), life.clone());
        drop(app.start(async move {
            let answer = asked.await;
            if let Err(error) = &answer {
                tracing::warn!("[completed-task] {what} read failed: {}", error.message);
            }
            if !waits.is_over() {
                known.set(|known| known.0 = Some((key, answer)));
            }
        }));
        Some(life.end_on_drop())
    };
    match turn {
        Turn::InTab => use_effect_on((key, enabled), ask),
        Turn::AroundTabs => use_effect_after_children((key, enabled), ask),
    }
    current.map(|(_, answer)| answer)
}

fn key(project_id: &str, task_id: &str, attempt: u32) -> Key {
    (project_id.to_owned(), task_id.to_owned(), attempt)
}

/// Something that is read once for a task.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskRead<Value> {
    /// `None` also when it could not be read.
    pub value: Option<Shared<Value>>,
    pub is_loading: bool,
}

#[must_use]
pub fn use_task_report(project_id: &str, task_id: &str) -> TaskRead<TaskReport> {
    let answer = use_answer(
        key(project_id, task_id, 0),
        true,
        Turn::AroundTabs,
        "report",
        |app, (project_id, task_id, _)| {
            let asked = app.ask(sessions::GetTaskReport {
                project_id: project_id.clone(),
                task_id: task_id.clone(),
            });
            app.start(async move { Ok(Shared::new(asked.await?)) })
        },
    );
    TaskRead {
        is_loading: answer.is_none(),
        value: answer.and_then(Result::ok),
    }
}

/// The files a finished task changed, and what reads them again.
#[must_use]
pub fn use_task_changes(project_id: &str, task_id: &str) -> (TaskChanges, Callback<()>) {
    let mut attempt = use_signal(|| 0);
    let key = key(project_id, task_id, attempt());
    let answer = use_answer(
        key,
        true,
        Turn::AroundTabs,
        "changes",
        |app, (project_id, task_id, _)| {
            let asked = app.ask(git::TaskChanges {
                input: GitTaskChangesInput {
                    project_id: project_id.clone(),
                    task_id: task_id.clone(),
                },
            });
            app.start(async move { Ok(Shared::new(asked.await?)) })
        },
    );
    let is_loading = answer.is_none();
    let (changes, error) = match answer {
        Some(Ok(changes)) => (Some(changes), None),
        Some(Err(error)) => (None, Some(error)),
        None => (None, None),
    };
    let error = error.map(|error| {
        let fallback = t!("The task's changes could not be read.");
        as_sentence_or(&describe_ipc_error(&error, Some("")), Some(&fallback))
    });
    let changes = TaskChanges {
        changes,
        is_loading,
        error,
    };
    (changes, use_callback(move |()| attempt += 1))
}

/// What the agent said last. It is read only once it is wanted.
#[must_use]
pub fn use_task_last_message(
    project_id: &str,
    task_id: &str,
    enabled: bool,
) -> TaskRead<TaskLastMessage> {
    let key = key(project_id, task_id, 0);
    let answer = use_answer(
        key,
        enabled,
        Turn::InTab,
        "last message",
        |app, (project_id, task_id, _)| {
            let asked = app.ask(sessions::GetTaskLastMessage {
                project_id: project_id.clone(),
                task_id: task_id.clone(),
            });
            app.start(async move { Ok(asked.await?.map(Shared::new)) })
        },
    );
    TaskRead {
        is_loading: enabled && answer.is_none(),
        value: answer.and_then(Result::ok).flatten(),
    }
}
