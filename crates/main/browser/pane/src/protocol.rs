//! What comes back from the DevTools protocol. The browser hands over text on the window's thread. It is
//! read as JSON by whoever waits for it, so a large answer never holds up the app's screen.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc;

use crate::{PaneError, Reply};

/// The answer to one DevTools command.
#[derive(Debug)]
pub struct Answer(Reply<String>);

impl Answer {
    /// An answer that is still JSON text, as the browser sends it.
    #[must_use]
    pub fn from_text(text: Reply<String>) -> Self {
        Self(text)
    }

    /// The JSON text as the browser sent it, for a caller that only passes it on.
    #[must_use]
    pub fn into_text(self) -> Reply<String> {
        self.0
    }
}

impl Future for Answer {
    type Output = Result<Value, PaneError>;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0)
            .poll(context)
            .map(|text| read_json(&text?))
    }
}

/// One DevTools event. `session` is the frame or worker it came from, and `None` for the page itself.
#[derive(Debug, Clone, PartialEq)]
pub struct CdpEvent {
    pub method: Arc<str>,
    pub session: Option<String>,
    pub params: Value,
}

/// An event whose parameters are still JSON text, for a caller that only passes it on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawCdpEvent {
    pub method: String,
    pub session: Option<String>,
    pub params: String,
}

struct RawEvent {
    method: Arc<str>,
    session: Option<String>,
    params: String,
}

/// The events a caller asked for, in the order the browser sent them. Dropping it ends the subscription.
/// It holds what the caller has not read yet, without a limit.
pub struct CdpEvents {
    events: mpsc::UnboundedReceiver<RawEvent>,
    on_drop: Option<Box<dyn FnOnce() + Send>>,
}

/// The sending end of a [`CdpEvents`]. The subscription is over when every copy is gone.
#[derive(Clone)]
pub struct CdpEventSender(mpsc::UnboundedSender<RawEvent>);

/// A subscription and its sending end. `on_drop` runs when the reader is done. Public so a fake pane can
/// send events too.
pub fn cdp_events(on_drop: impl FnOnce() + Send + 'static) -> (CdpEventSender, CdpEvents) {
    let (sender, events) = mpsc::unbounded_channel();
    let on_drop: Box<dyn FnOnce() + Send> = Box::new(on_drop);
    (
        CdpEventSender(sender),
        CdpEvents {
            events,
            on_drop: Some(on_drop),
        },
    )
}

impl CdpEventSender {
    /// Send one event, with its parameters as JSON text. A reader that is gone is not an error.
    pub fn send(&self, method: Arc<str>, session: Option<String>, params: String) {
        let _ = self.0.send(RawEvent {
            method,
            session,
            params,
        });
    }
}

impl CdpEvents {
    /// The next event, or `None` once the pane is closed and everything it sent has been read.
    pub async fn recv(&mut self) -> Option<CdpEvent> {
        self.events.recv().await.map(|event| CdpEvent {
            // The browser writes this JSON, so it parses. An event is still worth its name if it did not.
            params: read_json(&event.params).unwrap_or_default(),
            method: event.method,
            session: event.session,
        })
    }

    /// Like [`CdpEvents::recv`], without reading the parameters.
    pub fn poll_raw(&mut self, context: &mut Context<'_>) -> Poll<Option<RawCdpEvent>> {
        let event = self.events.poll_recv(context);
        event.map(|event| {
            event.map(|event| RawCdpEvent {
                method: event.method.to_string(),
                session: event.session,
                params: event.params,
            })
        })
    }
}

impl fmt::Debug for CdpEvents {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("CdpEvents").finish_non_exhaustive()
    }
}

impl Drop for CdpEvents {
    fn drop(&mut self) {
        if let Some(on_drop) = self.on_drop.take() {
            on_drop();
        }
    }
}

/// The error for a refused command, from the browser's own answer: `{"error":{"code":..,"message":..}}`.
#[cfg(any(windows, test))]
pub(crate) fn command_error(answer: &str, system_message: &str) -> PaneError {
    let answer = read_json(answer).unwrap_or_default();
    let refusal = &answer["error"];
    match refusal.get("message").and_then(Value::as_str) {
        Some(message) => PaneError::Command {
            code: refusal.get("code").and_then(Value::as_i64),
            message: message.to_owned(),
        },
        None => PaneError::Command {
            code: None,
            message: system_message.to_owned(),
        },
    }
}

fn read_json(text: &str) -> Result<Value, PaneError> {
    if text.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(text)
        .or_else(|_| read_deep(&replace_lone_surrogates(text)))
        .map_err(|error| PaneError::Unreadable {
            message: error.to_string(),
        })
}

/// `serde_json` stops at 128 levels, and a value a page returns can have more. Reading takes the stack, so
/// this has a limit too. The browser stops at about 200.
fn read_deep(text: &str) -> serde_json::Result<Value> {
    const DEEPEST: usize = 256;
    let mut depth: usize = 0;
    let mut deepest = 0;
    let (mut in_text, mut is_escaped) = (false, false);
    for byte in text.bytes() {
        if in_text {
            in_text = is_escaped || byte != b'"';
            is_escaped = !is_escaped && byte == b'\\';
            continue;
        }
        match byte {
            b'"' => in_text = true,
            b'[' | b'{' => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    let mut reader = serde_json::Deserializer::from_str(text);
    if deepest <= DEEPEST {
        reader.disable_recursion_limit();
    }
    let value = Value::deserialize(&mut reader)?;
    reader.end()?;
    Ok(value)
}

/// A page's text can hold half of a surrogate pair, which JavaScript allows and Rust text does not. The
/// character becomes U+FFFD, and the rest of the answer survives.
fn replace_lone_surrogates(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        let (before, escape) = rest.split_at(at);
        out.push_str(before);
        let taken = match (surrogate(escape), escape.get(6..).and_then(surrogate)) {
            (Some(0xD800..0xDC00), Some(0xDC00..0xE000)) => {
                out.push_str(&escape[..12]);
                12
            }
            (Some(0xD800..0xE000), _) => {
                out.push_str("\\ufffd");
                6
            }
            _ => {
                // Any other escape, `\\` and `\"` included, is copied with the character after it.
                let length = 1 + escape[1..].chars().next().map_or(0, char::len_utf8);
                out.push_str(&escape[..length]);
                length
            }
        };
        rest = &escape[taken..];
    }
    out.push_str(rest);
    out
}

/// The code unit a `\uXXXX` at the start of `text` stands for.
fn surrogate(text: &str) -> Option<u32> {
    let digits = text.strip_prefix("\\u")?.get(..4)?;
    digits
        .bytes()
        .all(|byte| byte.is_ascii_hexdigit())
        .then(|| u32::from_str_radix(digits, 16).ok())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[tokio::test]
    async fn an_answer_is_read_as_json() {
        let answer = Answer::from_text(Reply::ready(Ok(r#"{"result":{"value":1}}"#.to_owned())));
        assert_eq!(answer.await, Ok(json!({"result": {"value": 1}})));
        assert_eq!(
            Answer::from_text(Reply::ready(Ok(String::new()))).await,
            Ok(Value::Null)
        );
        let broken = Answer::from_text(Reply::ready(Ok("{".to_owned()))).await;
        assert!(
            matches!(broken, Err(PaneError::Unreadable { .. })),
            "{broken:?}"
        );
        assert_eq!(
            Answer::from_text(Reply::ready(Err(PaneError::Closed))).await,
            Err(PaneError::Closed)
        );
    }

    #[test]
    fn half_a_surrogate_pair_becomes_the_replacement_character() {
        for (text, expected) in [
            (r#""a\ud83db""#, "a\u{fffd}b"),
            (r#""\udc00""#, "\u{fffd}"),
            (r#""\ud83d\ud83d\ude00""#, "\u{fffd}\u{1f600}"),
            (r#""\ud83d\n\\ud83d \"""#, "\u{fffd}\n\\ud83d \""),
            ("\"\\ud83d\u{e9}\"", "\u{fffd}\u{e9}"),
        ] {
            assert_eq!(read_json(text), Ok(json!(expected)), "{text}");
        }
    }

    #[test]
    fn a_deep_value_is_read_and_one_without_end_is_refused() {
        let nested = |depth: usize| format!("{}{}", "[".repeat(depth), "]".repeat(depth));
        assert_eq!(read_json(&nested(256)).unwrap().to_string(), nested(256));
        // The page chooses its texts, so a bracket in one must not hide the depth.
        let hidden = |text: &str| {
            format!(
                "{}0{}",
                format!("[{text},").repeat(100_000),
                "]".repeat(100_000)
            )
        };
        for endless in [nested(100_000), hidden(r#""]""#), hidden(r#""\"]""#)] {
            assert!(matches!(
                read_json(&endless),
                Err(PaneError::Unreadable { .. })
            ));
        }
    }

    #[test]
    fn a_refused_command_keeps_the_browsers_code_and_words() {
        let refused = command_error(
            r#"{"error":{"code":-32601,"message":"'Foo.bar' wasn't found"},"id":8}"#,
            "E_INVALIDARG",
        );
        assert_eq!(refused.to_string(), "'Foo.bar' wasn't found");
        assert!(matches!(
            refused,
            PaneError::Command {
                code: Some(-32601),
                ..
            }
        ));
        assert_eq!(
            command_error("", "Unspecified error").to_string(),
            "Unspecified error"
        );
    }

    #[tokio::test]
    async fn events_keep_their_order_and_end_with_the_sender() {
        let done = Arc::new(AtomicBool::new(false));
        let on_drop = Arc::clone(&done);
        let (sender, mut events) = cdp_events(move || on_drop.store(true, Ordering::SeqCst));
        sender.send(
            "Page.loadEventFired".into(),
            None,
            r#"{"timestamp":1}"#.into(),
        );
        sender.send(
            "Network.dataReceived".into(),
            Some("frame".into()),
            "{}".into(),
        );
        drop(sender);
        let first = events.recv().await.unwrap();
        assert_eq!(
            (&*first.method, first.params),
            ("Page.loadEventFired", json!({"timestamp": 1}))
        );
        assert_eq!(
            events.recv().await.unwrap().session.as_deref(),
            Some("frame")
        );
        assert_eq!(events.recv().await, None);
        assert!(!done.load(Ordering::SeqCst));
        drop(events);
        assert!(done.load(Ordering::SeqCst));
    }
}
