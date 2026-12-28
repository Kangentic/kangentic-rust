//! Reads just enough of a DevTools message to know who waits for it. What it carries stays text.

use std::borrow::Cow;

use kangentic_browser_pane::PaneError;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::value::RawValue;

#[derive(Debug, PartialEq)]
pub(super) enum Message {
    Answer {
        id: u64,
        answer: Result<String, PaneError>,
    },
    Event {
        method: String,
        session: Option<String>,
        params: String,
    },
}

#[derive(Deserialize)]
struct Received<'a> {
    id: Option<u64>,
    #[serde(borrow)]
    method: Option<Cow<'a, str>>,
    #[serde(borrow)]
    params: Option<&'a RawValue>,
    #[serde(borrow)]
    result: Option<&'a RawValue>,
    error: Option<Refusal>,
    #[serde(rename = "sessionId")]
    session: Option<String>,
}

#[derive(Deserialize)]
struct Refusal {
    code: Option<i64>,
    #[serde(default)]
    message: String,
}

/// One message from the browser, or `None` for something that is no DevTools message.
pub(super) fn read(message: &[u8]) -> Option<Message> {
    let received: Received = serde_json::from_slice(message).ok()?;
    let text = |part: Option<&RawValue>| part.map_or("{}", RawValue::get).to_owned();
    if let Some(id) = received.id {
        let answer = match received.error {
            Some(Refusal { code, message }) => Err(PaneError::Command { code, message }),
            None => Ok(text(received.result)),
        };
        return Some(Message::Answer { id, answer });
    }
    Some(Message::Event {
        method: received.method?.into_owned(),
        session: received.session,
        params: text(received.params),
    })
}

/// One command, as the browser wants it.
pub(super) fn command(id: u64, session: Option<&str>, method: &str, params: &Value) -> Vec<u8> {
    #[derive(Serialize)]
    struct Command<'a> {
        id: u64,
        method: &'a str,
        #[serde(skip_serializing_if = "Value::is_null")]
        params: &'a Value,
        #[serde(rename = "sessionId", skip_serializing_if = "Option::is_none")]
        session: Option<&'a str>,
    }
    let command = Command {
        id,
        method,
        params,
        session,
    };
    // A number, two texts and a JSON value always write.
    serde_json::to_vec(&command).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn answers_and_events_are_told_apart_and_keep_their_text() {
        let answer = read(br#"{"id":7,"result":{"value": 1.0}}"#);
        assert_eq!(
            answer,
            Some(Message::Answer {
                id: 7,
                answer: Ok(r#"{"value": 1.0}"#.into())
            })
        );
        let refused =
            read(br#"{"id":8,"error":{"code":-32601,"message":"'Foo.bar' wasn't found"}}"#);
        assert_eq!(
            refused,
            Some(Message::Answer {
                id: 8,
                answer: Err(PaneError::Command {
                    code: Some(-32601),
                    message: "'Foo.bar' wasn't found".into()
                })
            })
        );
        let event =
            read(br#"{"method":"Network.requestWillBeSent","params":{"a":[1]},"sessionId":"F1"}"#);
        assert_eq!(
            event,
            Some(Message::Event {
                method: "Network.requestWillBeSent".into(),
                session: Some("F1".into()),
                params: r#"{"a":[1]}"#.into()
            })
        );
        assert_eq!(read(b"no JSON"), None);
    }

    #[test]
    fn a_deep_value_and_half_a_surrogate_pair_pass_through() {
        let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
        let message = format!(r#"{{"id":1,"result":{{"value":{deep},"text":"\ud83d"}}}}"#);
        let Some(Message::Answer {
            answer: Ok(text), ..
        }) = read(message.as_bytes())
        else {
            panic!("not read");
        };
        assert!(text.contains(&deep) && text.contains(r"\ud83d"));
    }

    #[test]
    fn a_command_names_its_session_and_leaves_out_what_is_not_there() {
        let bare = command(1, None, "Page.enable", &Value::Null);
        assert_eq!(bare, br#"{"id":1,"method":"Page.enable"}"#);
        let full = command(
            2,
            Some("F1"),
            "Runtime.evaluate",
            &json!({"expression": "1"}),
        );
        assert_eq!(
            full,
            br#"{"id":2,"method":"Runtime.evaluate","params":{"expression":"1"},"sessionId":"F1"}"#
        );
    }
}
