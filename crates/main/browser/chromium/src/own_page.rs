//! The app's own page in the same Chromium as the panes. It gets its files from the app and may call it, and no other page
//! can do either. Both go through the messages of the helper, so nothing listens on the network for them.

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Where the page lives. The same address as on Windows. No server has it: the app answers for it, in the page's own
/// profile alone.
pub const OWN_ORIGIN: &str = "http://tauri.localhost/";

/// The scheme, the host and the port of an address.
#[must_use]
pub fn origin_of(url: &str) -> &str {
    let host_at = url.find("://").map_or(0, |at| at + 3);
    let length = url[host_at..].find(['/', '?', '#']);
    length.map_or(url, |length| &url[..host_at + length])
}

/// What the app opens its own page with.
pub struct OwnPage {
    /// An address below [`OWN_ORIGIN`], or one of a server that the developer started. The page never leaves its origin.
    pub url: String,
    /// A script that is a function. It gets the function that calls the app with one text, and gives back the one that
    /// hears the app: `(kind, number, index, value)`, with a text or an `ArrayBuffer` as the value. It runs before the
    /// start scripts, and those run in the page alone and in no frame in it.
    pub bridge: String,
    /// What is there before the page has drawn: red, green and blue. White without it.
    pub background: Option<[u8; 3]>,
    pub client: Arc<dyn OwnPageClient>,
}

/// The app's end of its own page.
pub trait OwnPageClient: Send + Sync {
    /// The file at this path, such as `/index.html`. It has a thread of its own and may wait. With several pages open
    /// any of them is asked.
    fn file(&self, path: &str) -> Option<OwnFile>;

    /// The page called, with one text. Calls come in their order, and no pane does anything until this returns.
    fn called(&self, text: &str, speaker: &Speaker);

    /// Files came over the page with the mouse. The page gets them when they are dropped, and never hears where they are.
    fn dragged(&self, files: Vec<PathBuf>);
}

pub struct OwnFile {
    pub mime_type: String,
    /// The other headers, by name.
    pub headers: Vec<(String, String)>,
    pub bytes: Vec<u8>,
}

/// What the page's end of the bridge gets beside the value. The numbers are the app's own business.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Word {
    pub kind: i32,
    pub number: i32,
    pub index: i32,
}

/// Says something to the page, from any thread and without waiting. A page that is gone hears nothing.
#[derive(Clone)]
pub struct Speaker(pub(crate) Arc<dyn Fn(Word, bool, Vec<u8>) + Send + Sync>);

impl Speaker {
    /// `body` comes as a text when it is one, and else as bytes.
    pub fn say(&self, word: Word, is_text: bool, body: Vec<u8>) {
        (self.0)(word, is_text, body);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_has_the_origin_a_browser_gives_it() {
        for (url, origin) in [
            (OWN_ORIGIN, "http://tauri.localhost"),
            ("http://tauri.localhost?a=/", "http://tauri.localhost"),
            ("http://127.0.0.1:8123/a#b", "http://127.0.0.1:8123"),
            (
                "http://tauri.localhost.example/",
                "http://tauri.localhost.example",
            ),
            (
                "http://tauri.localhost@example.com/",
                "http://tauri.localhost@example.com",
            ),
            (
                "blob:http://tauri.localhost/1",
                "blob:http://tauri.localhost",
            ),
            ("about:blank", "about:blank"),
        ] {
            assert_eq!(origin_of(url), origin);
        }
    }
}
