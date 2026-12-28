//! The record a window sends when something in it fails: an error nobody caught, a promise nobody waited
//! for, or a listener that failed on a push.
//!
//! The window's owner listens for the first two from before any screen runs, once, and sends each record to
//! the app without waiting for the answer.

use indexmap::IndexMap;
use kangentic_shared_types::{
    CrashRecord, CrashRecordKind, CrashRecordSource, CrashRecordVersions, Number,
};
use serde_json::Value;

/// What was thrown, as JavaScript lets anything be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Thrown {
    Null,
    Undefined,
    Error {
        name: String,
        message: String,
        stack: Option<String>,
    },
    /// Any other value: `String(value)`, and an object's `stack` when it has one that is text. A function's is
    /// left out.
    Other {
        text: String,
        stack: Option<String>,
    },
}

impl Thrown {
    /// `String(value)`.
    fn text(&self) -> String {
        match self {
            Self::Null => "null".to_owned(),
            Self::Undefined => "undefined".to_owned(),
            Self::Error { name, message, .. } if message.is_empty() => name.clone(),
            Self::Error { name, message, .. } if name.is_empty() => message.clone(),
            Self::Error { name, message, .. } => format!("{name}: {message}"),
            Self::Other { text, .. } => text.clone(),
        }
    }

    /// `String(value ?? missing)`.
    fn text_or(&self, missing: &str) -> String {
        match self {
            Self::Null | Self::Undefined => missing.to_owned(),
            _ => self.text(),
        }
    }

    fn stack(&self) -> Option<String> {
        match self {
            Self::Null | Self::Undefined => None,
            Self::Error { stack, .. } | Self::Other { stack, .. } => stack.clone(),
        }
    }
}

/// The browser's `error` event. A field it does not have is `None`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WindowError {
    pub message: Option<String>,
    pub filename: Option<String>,
    pub line: Number,
    pub column: Number,
}

/// The window at the moment it failed.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowNow {
    /// The time, as `new Date().toISOString()` writes it.
    pub time: String,
    /// The page's address.
    pub href: String,
    pub versions: CrashRecordVersions,
}

/// The versions a window knows. It never knows the app's own, which the app fills in. A window that is not
/// Electron's has none of the three.
#[must_use]
pub fn window_versions(
    electron: Option<&str>,
    node: Option<&str>,
    chrome: Option<&str>,
) -> CrashRecordVersions {
    let known = |version: Option<&str>| version.unwrap_or("unknown").to_owned();
    CrashRecordVersions {
        kangentic: known(None),
        electron: known(electron),
        node: known(node),
        chrome: known(chrome),
    }
}

fn not_empty(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

fn context<const COUNT: usize>(members: [(&str, Value); COUNT]) -> Option<IndexMap<String, Value>> {
    Some(members.map(|(name, value)| (name.to_owned(), value)).into())
}

/// An error nobody caught.
#[must_use]
pub fn window_error(event: &WindowError, error: &Thrown, now: WindowNow) -> CrashRecord {
    let filename = event.filename.as_deref().and_then(not_empty);
    CrashRecord {
        ts: now.time,
        kind: CrashRecordKind::RendererWindowError.into(),
        source: CrashRecordSource::Renderer.into(),
        message: event
            .message
            .clone()
            .unwrap_or_else(|| error.text_or("window error")),
        stack: error.stack(),
        origin: filename.or_else(|| not_empty(&now.href)),
        context: context([("line", number(event.line)), ("col", number(event.column))]),
        versions: now.versions,
    }
}

fn number(value: Number) -> Value {
    serde_json::to_value(value).unwrap_or_default()
}

/// A promise that failed with nobody waiting for it.
#[must_use]
pub fn unhandled_rejection(reason: &Thrown, now: WindowNow) -> CrashRecord {
    let message = match reason {
        Thrown::Error { message, .. } => message.clone(),
        other => other.text_or("unhandled rejection"),
    };
    CrashRecord {
        ts: now.time,
        kind: CrashRecordKind::RendererUnhandledRejection.into(),
        source: CrashRecordSource::Renderer.into(),
        message,
        stack: reason.stack(),
        origin: not_empty(&now.href),
        context: None,
        versions: now.versions,
    }
}

/// What the window's console says of a listener that failed on a push, before the error itself.
#[must_use]
pub fn push_listener_log(method: &str) -> String {
    format!("[preload] a {method} callback threw:")
}

/// A screen's listener that failed on a push. `method` is the one it was registered through. The window's
/// console gets [`push_listener_log`] as well.
#[must_use]
pub fn push_listener_failure(method: &str, error: &Thrown, now: WindowNow) -> CrashRecord {
    let (name, message) = match error {
        Thrown::Error { name, message, .. } => (name.as_str(), message.clone()),
        other => ("Error", other.text()),
    };
    CrashRecord {
        ts: now.time,
        kind: CrashRecordKind::RendererWindowError.into(),
        source: CrashRecordSource::Preload.into(),
        message,
        stack: error.stack(),
        origin: not_empty(&now.href),
        context: context([("pushCallback", method.into()), ("errorName", name.into())]),
        versions: now.versions,
    }
}

#[cfg(test)]
mod tests {
    use kangentic_port_fixtures::{Case, load};
    use serde::Deserialize;

    use super::*;

    /// A thrown value as the recording describes it, where `undefined` has no `text`.
    fn thrown(case: &Case, index: usize) -> Thrown {
        let described = case.raw_argument(index).unwrap();
        let text = |name: &str| {
            described
                .get(name)
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        if let Some(name) = text("error") {
            return Thrown::Error {
                name,
                message: text("message").unwrap(),
                stack: text("stack"),
            };
        }
        let value = described.get("value").unwrap_or(&Value::Null);
        match text("text") {
            None => Thrown::Undefined,
            Some(_) if value.is_null() => Thrown::Null,
            Some(text) => Thrown::Other {
                text,
                stack: value
                    .get("stack")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            },
        }
    }

    fn now(href: &str, versions: CrashRecordVersions) -> WindowNow {
        WindowNow {
            time: "2026-01-02T03:04:05.678Z".to_owned(),
            href: href.to_owned(),
            versions,
        }
    }

    #[test]
    fn writes_the_originals_records() {
        #[derive(Deserialize)]
        struct Event {
            message: Option<String>,
            filename: Option<String>,
            line: Number,
            column: Number,
        }

        for case in load(env!("CARGO_MANIFEST_DIR"), "preload-crash-records") {
            let error = thrown(&case, 2);
            let now = now(
                "app://window",
                window_versions(Some("45.0.0"), Some("24.0.0"), Some("148.0.0")),
            );
            let record = match case.argument::<String>(0).as_str() {
                "error" => {
                    let event: Event = case.argument(1);
                    let event = WindowError {
                        message: event.message,
                        filename: event.filename,
                        line: event.line,
                        column: event.column,
                    };
                    window_error(&event, &error, now)
                }
                "rejection" => unhandled_rejection(&error, now),
                _ => push_listener_failure(&case.argument::<String>(1), &error, now),
            };
            case.assert_returns(&record);
        }
    }

    #[test]
    fn reports_a_terminals_listener_and_leaves_the_others_their_output() {
        use std::cell::RefCell;
        use std::rc::Rc;

        use crate::bridge::pty_port::{PtyPort, PtyPortClient, SESSION_DATA_METHOD};
        use crate::bridge::push_guard::guard;

        struct NoPort;
        impl PtyPort for NoPort {
            fn send(&self, _: &kangentic_shared_domain::pty::ToPtyHostPortMessage) {}
            fn close(&self) {}
        }

        for case in load(env!("CARGO_MANIFEST_DIR"), "preload-data-listener") {
            let logged = Rc::new(RefCell::new(Vec::new()));
            let record = Rc::new(RefCell::new(None));
            let others = Rc::new(RefCell::new(Vec::new()));

            let log = Rc::clone(&logged);
            let client = PtyPortClient::new(
                |_, _| {},
                move |text| log.borrow_mut().push(text.to_owned()),
            );
            let (error, reported, log) = (thrown(&case, 0), Rc::clone(&record), Rc::clone(&logged));
            let _failing = client.on_data(move |_, _| {
                guard(
                    SESSION_DATA_METHOD,
                    || Err::<(), _>(error.clone()),
                    |method, error| {
                        log.borrow_mut().push(push_listener_log(method));
                        let versions =
                            window_versions(Some("45.0.0"), Some("24.0.0"), Some("148.0.0"));
                        let now = now("app://window", versions);
                        *reported.borrow_mut() = Some(push_listener_failure(method, &error, now));
                    },
                );
                Ok(())
            });
            let heard = Rc::clone(&others);
            let _other = client.on_data(move |session_id, data| {
                heard
                    .borrow_mut()
                    .push([session_id.to_owned(), data.to_owned()]);
                Ok(())
            });
            client.attach(NoPort).hear(
                serde_json::json!({ "type": "data", "sessionId": "session-1", "data": "text" }),
            );

            case.assert_returns(&serde_json::json!({
                "record": *record.borrow(),
                "logged": *logged.borrow(),
                "others": *others.borrow(),
            }));
        }
    }

    #[test]
    fn says_unknown_for_a_version_it_does_not_have() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "preload-crash-record-bare") {
            case.assert_returns(&unhandled_rejection(
                &thrown(&case, 0),
                now("", window_versions(None, None, None)),
            ));
        }
    }
}
