//! The files and the calls of the app's own page.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cef::*;

use super::{owned, page, say, say_with};
use crate::link::{FileHead, FileId, PaneId, ToApp};
use crate::own_page::{OWN_ORIGIN, Word, origin_of};

/// The page calls the app: one text.
pub(super) const CALLED: &str = "called";
/// The app says something to the page: the three numbers of a [`Word`], and a text or bytes.
pub(super) const SAID: &str = "said";

/// How long the page waits for a file. The app has them all in memory, and is only this slow when it hangs.
const LIMIT: Duration = Duration::from_secs(10);

/// A file the app gave. None when it has no such file.
type Given = Option<(FileHead, Vec<u8>)>;

static NEXT: AtomicU64 = AtomicU64::new(1);
static WAITING: LazyLock<Mutex<HashMap<FileId, Sender<Given>>>> = LazyLock::new(Mutex::default);

fn waiting() -> MutexGuard<'static, HashMap<FileId, Sender<Given>>> {
    WAITING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The app answered for a file. This runs on the thread that reads.
pub(super) fn file_given(file: FileId, given: Given) {
    if let Some(waits) = waiting().remove(&file) {
        // The page stopped waiting after LIMIT, and has its answer: no such file.
        let _ = waits.send(given);
    }
}

/// The app is gone, so nobody gives a file any more. On macOS the browser is in the app and ends with it.
#[cfg(not(target_os = "macos"))]
pub(super) fn let_go() {
    waiting().clear();
}

fn ask(path: String) -> Given {
    let file = NEXT.fetch_add(1, Ordering::Relaxed);
    let (sender, given) = channel();
    waiting().insert(file, sender);
    say(ToApp::File { file, path });
    let given = given.recv_timeout(LIMIT);
    waiting().remove(&file);
    given.ok().flatten()
}

/// The path of an address, without what is asked of it.
fn path_of(url: &str) -> String {
    let path = url.strip_prefix(OWN_ORIGIN).unwrap_or_default();
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let path = if path.is_empty() { "index.html" } else { path };
    format!("/{path}")
}

#[derive(Default)]
struct Reading {
    given: Given,
    at: usize,
}

wrap_scheme_handler_factory! {
    struct Files;

    impl SchemeHandlerFactory {
        fn create(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _scheme_name: Option<&CefString>,
            _request: Option<&mut Request>,
        ) -> Option<ResourceHandler> {
            Some(OneFile::new(Arc::default()))
        }
    }
}

wrap_resource_handler! {
    struct OneFile {
        reading: Arc<Mutex<Reading>>,
    }

    impl ResourceHandler {
        /// Not on Chromium's main thread, so it may wait.
        fn open(
            &self,
            request: Option<&mut Request>,
            handle_request: Option<&mut i32>,
            _callback: Option<&mut Callback>,
        ) -> i32 {
            let url = request.map(|request| owned(&request.url())).unwrap_or_default();
            let given = ask(path_of(&url));
            *self.reading.lock().unwrap_or_else(PoisonError::into_inner) = Reading { given, at: 0 };
            if let Some(handle_request) = handle_request {
                *handle_request = 1;
            }
            1
        }

        fn response_headers(
            &self,
            response: Option<&mut Response>,
            response_length: Option<&mut i64>,
            _redirect_url: Option<&mut CefString>,
        ) {
            let reading = self.reading.lock().unwrap_or_else(PoisonError::into_inner);
            let (status, mime_type, headers, length) = match &reading.given {
                Some((head, bytes)) => (200, &*head.mime_type, &*head.headers, bytes.len()),
                None => (404, "text/plain", Default::default(), 0),
            };
            if let Some(response) = response {
                response.set_status(status);
                response.set_mime_type(Some(&mime_type.into()));
                for (name, value) in headers {
                    let (name, value) = (name.as_str().into(), value.as_str().into());
                    response.set_header_by_name(Some(&name), Some(&value), 1);
                }
            }
            if let Some(response_length) = response_length {
                *response_length = i64::try_from(length).unwrap_or(-1);
            }
        }

        fn read(
            &self,
            data_out: *mut u8,
            bytes_to_read: i32,
            bytes_read: Option<&mut i32>,
            _callback: Option<&mut ResourceReadCallback>,
        ) -> i32 {
            let mut reading = self.reading.lock().unwrap_or_else(PoisonError::into_inner);
            let Reading { given, at } = &mut *reading;
            let rest = given.as_ref().and_then(|(_, bytes)| bytes.get(*at..)).unwrap_or_default();
            let room = usize::try_from(bytes_to_read).unwrap_or_default();
            let count = if data_out.is_null() { 0 } else { rest.len().min(room) };
            if count > 0 {
                // SAFETY: Chromium gives a buffer of `bytes_to_read` bytes for the time of this call, and `count` is
                // no more than that and no more than what is left of the file.
                unsafe { std::ptr::copy_nonoverlapping(rest.as_ptr(), data_out, count) };
            }
            *at += count;
            if let Some(bytes_read) = bytes_read {
                *bytes_read = i32::try_from(count).unwrap_or_default();
            }
            i32::from(count > 0)
        }
    }
}

/// Answer for the page's address in its profile.
pub(super) fn give_files(profile: &RequestContext) {
    let host = OWN_ORIGIN
        .trim_start_matches("http://")
        .trim_end_matches('/');
    profile.register_scheme_handler_factory(
        Some(&"http".into()),
        Some(&host.into()),
        Some(&mut Files::new()),
    );
}

/// Whether this is the page itself, and neither a frame in it nor another address.
fn is_own(pane: PaneId, frame: &Frame) -> bool {
    let url = owned(&frame.url());
    // A page's first call can come before Chromium has said here that the page is there. It has no address then, and only
    // the app's own page has the function that calls.
    let is_own = frame.is_main() != 0 && (url.is_empty() || page::is_at_home(pane, &url));
    if !is_own {
        eprintln!(
            "kangentic-chromium: a message for the app's page at {}",
            origin_of(&url)
        );
    }
    is_own
}

pub(super) fn called(pane: PaneId, frame: Option<&mut Frame>, message: &ProcessMessage) {
    if page::is_own(pane)
        && frame.is_some_and(|frame| is_own(pane, frame))
        && let Some(list) = message.argument_list()
    {
        #[cfg(windows)]
        page::begins(pane);
        say_with(ToApp::Called { pane }, owned(&list.string(0)).into_bytes());
    }
}

/// Hand the page what the app says.
pub(super) fn said(pane: PaneId, browser: &Browser, word: Word, is_text: bool, body: &[u8]) {
    let Some(frame) = browser.main_frame().filter(|frame| is_own(pane, frame)) else {
        return;
    };
    let mut message = process_message_create(Some(&SAID.into()));
    let Some(list) = message.as_ref().and_then(|message| message.argument_list()) else {
        return;
    };
    for (index, number) in [word.kind, word.number, word.index].into_iter().enumerate() {
        list.set_int(index, number);
    }
    if is_text {
        let text = String::from_utf8_lossy(body);
        list.set_string(3, Some(&text.as_ref().into()));
    } else {
        list.set_binary(3, binary_value_create(Some(body)).as_mut());
    }
    frame.send_process_message(ProcessId::RENDERER, message.as_mut());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_gives_the_path_of_its_file() {
        for (url, path) in [
            ("http://tauri.localhost/", "/index.html"),
            ("http://tauri.localhost/?page=2#x", "/index.html"),
            (
                "http://tauri.localhost/assets/app.wasm?v=1",
                "/assets/app.wasm",
            ),
        ] {
            assert_eq!(path_of(url), path);
        }
    }
}
