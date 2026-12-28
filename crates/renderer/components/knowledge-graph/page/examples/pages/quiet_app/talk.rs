//! What a walk makes the main process say, by the names of `ElectronAPI`, and what that was asked.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::{pending, poll_fn};
use std::rc::Rc;
use std::task::{Poll, Waker};

use kangentic_artifact_viewer::bridge::messages::pop_out;
use kangentic_core_link::{Failure, Request};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::ipc;
use kangentic_ui_common::page::Timeout;
use kangentic_ui_kit::link::{Answer as RawAnswer, CoreLink, Following, RawUpdate};
use kangentic_ui_knowledge_graph::messages::TaskSummary;
use kangentic_ui_stores::window::Answer;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// An answer, so many milliseconds after it was asked for.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Given {
    #[serde(default)]
    after: i32,
    #[serde(flatten)]
    says: Says,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
enum Says {
    Ok { ok: Value },
    Error { error: String },
}

/// A question that has no answer waits for good.
#[derive(Default)]
pub struct Talk {
    says: RefCell<HashMap<String, Given>>,
    /// A name and its arguments each.
    asked: RefCell<Vec<Value>>,
}

/// Waits so many milliseconds, so the page draws first, as it does with a real main process. Where there is no page it
/// does not wait.
async fn wait(milliseconds: i32) {
    let waiting = Rc::new(RefCell::new(None::<Waker>));
    let is_due = Rc::new(Cell::new(false));
    let timeout = Timeout::new(milliseconds, {
        let (waiting, is_due) = (waiting.clone(), is_due.clone());
        move || {
            is_due.set(true);
            if let Some(waker) = waiting.take() {
                waker.wake();
            }
        }
    });
    poll_fn(|context| {
        if is_due.get() || timeout.is_none() {
            return Poll::Ready(());
        }
        waiting.replace(Some(context.waker().clone()));
        Poll::Pending
    })
    .await;
}

/// No main process answers before the one that asked goes on.
async fn a_turn() {
    let mut is_later = false;
    poll_fn(|context| {
        if std::mem::replace(&mut is_later, true) {
            return Poll::Ready(());
        }
        context.waker().wake_by_ref();
        Poll::Pending
    })
    .await;
}

impl Talk {
    /// Writes down what was asked or told. An argument that is not given counts for one that is nothing.
    pub fn note(&self, name: &'static str, mut told: Value) {
        // What a component tells keeps its null, as the original's stage writes it.
        if let Some(told) = told.as_array_mut().filter(|_| name != "told") {
            while told.last().is_some_and(Value::is_null) {
                told.pop();
            }
        }
        self.asked.borrow_mut().push(json!([name, told]));
    }

    /// What was noted since the last time.
    pub fn heard(&self) -> Vec<Value> {
        self.asked.take()
    }

    pub fn answers(&self, more: &Value) {
        match serde_json::from_value::<HashMap<String, Given>>(more.clone()) {
            Ok(more) => self.says.borrow_mut().extend(more),
            Err(error) => tracing::error!(%error, "the answers could not be read"),
        }
    }

    fn answer(
        &self,
        name: &'static str,
        asked: Value,
    ) -> impl Future<Output = Result<Value, String>> + use<> {
        self.note(name, asked);
        let given = self.says.borrow().get(name).cloned();
        async move {
            let Some(given) = given else {
                return pending().await;
            };
            if given.after > 0 {
                wait(given.after).await;
            } else {
                a_turn().await;
            }
            match given.says {
                Says::Ok { ok } => Ok(ok),
                Says::Error { error } => Err(error),
            }
        }
    }

    pub fn ask<T: DeserializeOwned + 'static>(
        &self,
        name: &'static str,
        asked: Value,
    ) -> Answer<T> {
        let answer = self.answer(name, asked);
        Box::pin(async move {
            let answer = answer.await;
            let answer = answer.and_then(|answer| {
                serde_json::from_value(answer).map_err(|error| error.to_string())
            });
            answer.map_err(|message| CaughtError {
                name: Some("Error".to_owned()),
                message,
                ..CaughtError::default()
            })
        })
    }
}

/// The core, which the page asks for the summary of a task, the header for a window of its own, and the window of a
/// conversation for what was said.
pub struct TalkingCore(pub Rc<Talk>);

impl CoreLink for TalkingCore {
    fn request(&self, name: &'static str, params: Value) -> RawAnswer {
        let window = &params["descriptor"];
        let (method, asked) = if name == TaskSummary::NAME {
            (
                "knowledgeGraph.taskSummary",
                json!([params["projectId"], params["taskId"]]),
            )
        } else if name == pop_out::Focus::NAME {
            ("popOut.focus", json!([window["kind"], window["params"]]))
        } else if name == pop_out::Open::NAME {
            ("popOut.open", json!([window["kind"], window["params"]]))
        } else if name == ipc::TRANSCRIPT_GET {
            ("transcripts.get", json!([params["input"]]))
        } else if name == ipc::SESSION_GET_TASK_ROUTE {
            (
                "sessions.getTaskRoute",
                json!([params["projectId"], params["taskId"]]),
            )
        } else {
            tracing::error!(name, "nothing answers this");
            return Box::pin(pending());
        };
        let answer = self.0.answer(method, asked);
        Box::pin(async move {
            answer
                .await
                .map_err(|message| Failure::new("Error", message))
        })
    }

    fn follow(&self, _: &'static str, _: Box<dyn FnMut(RawUpdate)>) -> Following {
        Following::new(|| {})
    }
}
