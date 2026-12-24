//! The methods of the original's session manager, by name, on the port's.

use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_pty_host::request_errors::HostRequestError;
use serde::Serialize;
use serde_json::{Value, json};

use crate::manager::SessionManager;
use crate::testing::outside::Step;

/// What a call gave.
pub enum Reply {
    /// `undefined`, which the recorder does not note.
    Nothing,
    Now(Value),
    /// A promise. A failure has a name and a message.
    Later(LocalBoxFuture<'static, Result<Value, (String, String)>>),
}

fn now(value: impl Serialize) -> Reply {
    Reply::Now(serde_json::to_value(value).unwrap())
}

/// `undefined` when there is none.
fn some(value: Option<impl Serialize>) -> Reply {
    value.map_or(Reply::Nothing, now)
}

pub fn later<T: Serialize>(future: impl Future<Output = T> + 'static) -> Reply {
    Reply::Later(
        future
            .map(|value| Ok(serde_json::to_value(value).unwrap()))
            .boxed_local(),
    )
}

pub fn failure(error: &Caught) -> (String, String) {
    let error = error.error();
    (error.name.clone().unwrap_or_default(), error.message.clone())
}

fn asked<T: Serialize>(future: impl Future<Output = Result<T, HostRequestError>> + 'static) -> Reply {
    Reply::Later(
        future
            .map(|answer| match answer {
                Ok(value) => Ok(serde_json::to_value(value).unwrap()),
                Err(error) => Err((error.name().to_owned(), error.to_string())),
            })
            .boxed_local(),
    )
}

/// Calls the method that the step names at `at`, with the values after it.
pub fn call(manager: &Rc<SessionManager>, step: &Step, at: usize) -> Reply {
    let text = |index: usize| step.text(at + index);
    let (sessions, telemetry) = (manager.sessions(), manager.telemetry());
    match step.text(at) {
        "getSession" => some(sessions.session(text(1))),
        "listSessions" => now(manager.list_sessions()),
        "getActivityCache" => now(manager.activity_cache()),
        "getActivityReason" => now(manager.activity_reason(text(1))),
        "currentWorkSerial" => some(telemetry.work_serial(text(1))),
        "remove" => {
            manager.remove(text(1));
            Reply::Nothing
        }
        "kill" => {
            let options: Value = step.get(at + 2);
            if options["immediate"] == json!(true) {
                manager.kill_now(text(1));
            } else {
                manager.kill(text(1));
            }
            Reply::Nothing
        }
        "awaitExit" => later(manager.await_exit(text(1))),
        "hasAgentLeft" => later(manager.has_agent_left(text(1))),
        "getScrollback" => asked(manager.scrollback(text(1))),
        other => panic!("{other} is not mapped"),
    }
}
