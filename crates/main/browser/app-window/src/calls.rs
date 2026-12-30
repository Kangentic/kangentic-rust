//! What the page's calls are on their way: the request Tauri takes, and the word that answers it.

use std::borrow::Cow;
use std::fmt::Write as _;

use http::header::{CONTENT_TYPE, HeaderName, HeaderValue, ORIGIN};
use http::{Request, Response};
use kangentic_chromium_pane::Word;
use serde::Deserialize;

/// Runs in the page before all else of the app's. It has the function that calls the app.
pub const BRIDGE: &str = include_str!("bridge.js");
/// For `tauri::Builder::invoke_system`.
pub const CALLS: &str = include_str!("calls.js");

/// What a word to the page is. `calls.js` has the same numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// An answer, in JSON.
    Json = 0,
    /// An answer as it is: bytes, or a text.
    Plain = 1,
    /// A channel's message, in JSON.
    ChannelJson = 2,
    /// A channel's message in bytes.
    ChannelBytes = 3,
    /// A script for the page.
    Script = 4,
}

impl Kind {
    /// `callback` is Tauri's number of a function of the page.
    pub const fn word(self, callback: u32, index: i32) -> Word {
        Word {
            kind: self as i32,
            number: callback.cast_signed(),
            index,
        }
    }
}

/// One call of the page. Its request waits for Tauri.
pub struct Call {
    pub request: Request<Vec<u8>>,
    /// The page's functions for the answer and for a refusal.
    callback: u32,
    error: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Head {
    cmd: String,
    callback: u32,
    error: u32,
    key: String,
    headers: Vec<(String, String)>,
    is_bytes: bool,
}

type Error = Box<dyn std::error::Error + Send + Sync>;

/// What comes before the command in Tauri's own protocol for calls.
const CALLS_AT: &str = "ipc://localhost/";

/// Tauri takes the name of a command out of an address.
fn address_of(command: &str) -> String {
    let mut address = CALLS_AT.to_owned();
    for byte in command.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_') {
            address.push(byte.into());
        } else {
            // Writing to a text cannot fail.
            let _ = write!(address, "%{byte:02X}");
        }
    }
    address
}

impl Call {
    /// The text is a head in JSON, a new line, and what the command gets. `origin` says whose page it is.
    pub fn read(text: &str, origin: &str) -> Result<Self, Error> {
        let (head, body) = text.split_once('\n').ok_or("a call has two lines")?;
        let head: Head = serde_json::from_str(head)?;
        let (body, content) = if head.is_bytes {
            (serde_json::from_str(body)?, "application/octet-stream")
        } else {
            (body.as_bytes().to_vec(), "application/json")
        };
        let mut request = Request::post(address_of(&head.cmd)).body(body)?;
        let headers = request.headers_mut();
        for (name, value) in head.headers {
            headers.insert(
                HeaderName::from_bytes(name.as_bytes())?,
                HeaderValue::from_str(&value)?,
            );
        }
        // After the page's own, which could name another page.
        headers.insert(CONTENT_TYPE, HeaderValue::from_static(content));
        headers.insert(ORIGIN, HeaderValue::from_str(origin)?);
        headers.insert("Tauri-Callback", head.callback.into());
        headers.insert("Tauri-Error", head.error.into());
        headers.insert("Tauri-Invoke-Key", HeaderValue::from_str(&head.key)?);
        Ok(Self {
            request,
            callback: head.callback,
            error: head.error,
        })
    }

    /// The two functions, for [`answer`].
    pub const fn functions(&self) -> (u32, u32) {
        (self.callback, self.error)
    }
}

/// What the page hears of Tauri's answer, and whether that is a text.
pub fn answer(
    (callback, error): (u32, u32),
    response: Response<Cow<'static, [u8]>>,
) -> (Word, bool, Vec<u8>) {
    let says = |name: &str| {
        let value = response.headers().get(name);
        value
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    };
    let function = if says("Tauri-Response") == "ok" {
        callback
    } else {
        error
    };
    let content = says(CONTENT_TYPE.as_str());
    let (kind, is_text) = if content.starts_with("application/json") {
        (Kind::Json, true)
    } else {
        (Kind::Plain, content.starts_with("text/plain"))
    };
    (
        kind.word(function, 0),
        is_text,
        response.into_body().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "tauri://localhost";

    fn call(head: &str, body: &str) -> Result<Call, Error> {
        Call::read(&format!("{head}\n{body}"), HOME)
    }

    #[test]
    fn a_call_becomes_the_request_of_tauri_s_protocol() {
        let head = r#"{"cmd":"plugin:event|listen","callback":4294967295,"error":7,"key":"k y",
            "headers":[["x-own","1"],["origin","http://elsewhere"]],"isBytes":false}"#
            .replace('\n', "");
        let call = call(&head, r#"{"name":"a\nb"}"#).unwrap();
        assert_eq!(call.functions(), (u32::MAX, 7));
        assert_eq!(call.request.method(), "POST");
        assert_eq!(
            call.request.uri(),
            "ipc://localhost/plugin%3Aevent%7Clisten"
        );
        assert_eq!(call.request.body(), br#"{"name":"a\nb"}"#);
        for (name, value) in [
            ("Tauri-Callback", "4294967295"),
            ("Tauri-Error", "7"),
            ("Tauri-Invoke-Key", "k y"),
            ("Content-Type", "application/json"),
            ("x-own", "1"),
            ("Origin", HOME),
        ] {
            assert_eq!(call.request.headers()[name], value, "{name}");
        }
        assert_eq!(call.request.headers().get_all("Origin").iter().count(), 1);
    }

    #[test]
    fn bytes_come_as_a_list_of_numbers() {
        let head = r#"{"cmd":"save","callback":1,"error":2,"key":"k","headers":[],"isBytes":true}"#;
        let call = call(head, "[0,255,10]").unwrap();
        assert_eq!(call.request.body(), &[0, 255, 10]);
        assert_eq!(
            call.request.headers()["Content-Type"],
            "application/octet-stream"
        );
    }

    #[test]
    fn a_text_that_is_no_call_is_refused() {
        assert!(Call::read("begins", HOME).is_err());
        assert!(call("{}", "{}").is_err());
        let head = r#"{"cmd":"save","callback":1,"error":2,"key":"k","headers":[],"isBytes":true}"#;
        assert!(call(head, "no list").is_err());
    }

    fn answered(status: &str, content: &str) -> (Word, bool, Vec<u8>) {
        let response = Response::builder()
            .header("Tauri-Response", status)
            .header("Content-Type", content)
            .body(Cow::Borrowed(b"[1]".as_slice()))
            .unwrap();
        answer((u32::MAX, 2), response)
    }

    #[test]
    fn an_answer_goes_to_the_function_that_waits_for_it() {
        let word = |kind: Kind, callback| kind.word(callback, 0);
        let body = b"[1]".to_vec();
        assert_eq!(
            answered("ok", "application/json"),
            (word(Kind::Json, u32::MAX), true, body.clone())
        );
        assert_eq!(
            answered("error", "application/json"),
            (word(Kind::Json, 2), true, body.clone())
        );
        assert_eq!(
            answered("ok", "application/octet-stream"),
            (word(Kind::Plain, u32::MAX), false, body.clone())
        );
        assert_eq!(
            answered("ok", "text/plain"),
            (word(Kind::Plain, u32::MAX), true, body)
        );
        assert_eq!(word(Kind::Json, u32::MAX).number, -1);
    }
}
