//! What the app and the helper program say to each other, over the helper's standard input and output.
//!
//! A message is a head in JSON and a body of plain bytes. DevTools messages travel in the body, so a picture of
//! several megabytes is never written as a text inside a text.

use std::path::PathBuf;

use kangentic_browser_pane::{
    DialogKind, KeyPress, NavigationError, PaneEvent, PermissionKind, ProcessFailure,
    ProcessFailureReason, ProcessKind,
};
use serde::{Deserialize, Serialize};

use crate::own_page::Word;

/// On macOS the app holds Chromium itself, and nothing is written to a pipe.
#[cfg(any(not(all(target_os = "macos", feature = "engine")), test))]
mod pipe;
#[cfg(any(not(all(target_os = "macos", feature = "engine")), test))]
pub(crate) use pipe::{read, write_all};

pub(crate) type PaneId = u64;
pub(crate) type AskId = u64;
pub(crate) type FileId = u64;

/// From the app to the helper.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) enum ToHelper {
    /// The first message. Nothing of Chromium starts before it.
    Start {
        data_dir: PathBuf,
    },
    Create(NewPage),
    /// The pane's window has a new size.
    Size {
        pane: PaneId,
        width: i32,
        height: i32,
    },
    /// The window around the pane moved on the screen.
    Moved {
        pane: PaneId,
    },
    Focus {
        pane: PaneId,
    },
    /// Nobody sees the page, so it draws nothing.
    Rest {
        pane: PaneId,
        rests: bool,
    },
    Close {
        pane: PaneId,
    },
    /// The body is one DevTools command.
    DevTools {
        pane: PaneId,
    },
    /// The DevTools events the app wants from this pane. The others stay in the helper.
    Listen {
        pane: PaneId,
        methods: Vec<String>,
    },
    Navigate {
        pane: PaneId,
        url: String,
    },
    Reload {
        pane: PaneId,
    },
    Stop {
        pane: PaneId,
    },
    Back {
        pane: PaneId,
    },
    Forward {
        pane: PaneId,
    },
    Zoom {
        pane: PaneId,
        factor: f64,
    },
    Mute {
        pane: PaneId,
        is_muted: bool,
    },
    UserAgent {
        pane: PaneId,
        user_agent: String,
    },
    /// The person answers the boxes of this page from now on, and the app is not asked.
    ShowBoxes {
        pane: PaneId,
    },
    /// Clear a profile through a page of it in this window, which is never shown.
    ClearProfile {
        clear: u64,
        folder: String,
        window: isize,
    },
    Answer {
        ask: AskId,
        answer: Answer,
    },
    /// To the app's own page. The body is a text or bytes.
    Say {
        pane: PaneId,
        word: Word,
        is_text: bool,
    },
    /// A file of the app's own page, in the body. It has no head when there is no such file.
    File {
        file: FileId,
        head: Option<FileHead>,
    },
    /// Close every page and end.
    Quit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct NewPage {
    pub(crate) pane: PaneId,
    /// The name of its profile's folder.
    pub(crate) folder: String,
    /// The window the page fills.
    pub(crate) window: isize,
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) url: Option<String>,
    pub(crate) user_agent: Option<String>,
    pub(crate) start_scripts: Vec<String>,
    pub(crate) own: Option<NewOwnPage>,
}

/// What the app's own page has beside the rest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct NewOwnPage {
    pub(crate) bridge: String,
    pub(crate) background: Option<[u8; 3]>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FileHead {
    pub(crate) mime_type: String,
    pub(crate) headers: Vec<(String, String)>,
}

/// From the helper to the app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) enum ToApp {
    Created {
        pane: PaneId,
    },
    NotCreated {
        pane: PaneId,
        message: String,
    },
    /// The page and its window are gone.
    Gone {
        pane: PaneId,
    },
    Event {
        pane: PaneId,
        #[serde(with = "PaneEventWire")]
        event: PaneEvent,
    },
    /// The body is one DevTools message, an answer or an event.
    DevTools {
        pane: PaneId,
    },
    Ask {
        ask: AskId,
        pane: PaneId,
        question: Question,
    },
    Cleared {
        clear: u64,
        error: Option<String>,
    },
    /// The app's own page called. The body is its text.
    Called {
        pane: PaneId,
    },
    /// One of the app's own pages needs a file.
    File {
        file: FileId,
        path: String,
    },
    /// Chromium starts a process for the graphics card. Only Windows says so.
    GraphicsStarts,
    /// The app's own page has a title bar.
    TitleBar {
        pane: PaneId,
        areas: Vec<TitleArea>,
        /// How many pixels of the main screen one of the page's is.
        scale: f64,
    },
    /// Files are dragged over the app's own page. The page itself hears no path of them.
    Dragged {
        pane: PaneId,
        files: Vec<PathBuf>,
    },
}

/// An area in the page's own pixels that moves the window, or one in it that does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TitleArea {
    pub(crate) moves: bool,
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: i32,
    pub(crate) height: i32,
}

/// What a page wants the app to decide.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) enum Question {
    Navigation {
        url: String,
        is_user_initiated: bool,
        is_redirect: bool,
    },
    /// The page's script opened a window, and waits.
    Popup {
        url: String,
        is_user_initiated: bool,
        size: Option<(u32, u32)>,
    },
    /// A link was opened in a new tab. Nothing waits, and nothing knows the page that asked.
    Link {
        url: String,
        is_user_initiated: bool,
    },
    Permission {
        url: String,
        #[serde(with = "PermissionKindWire")]
        kind: PermissionKind,
    },
    Dialog {
        url: String,
        #[serde(with = "DialogKindWire")]
        kind: DialogKind,
        message: String,
        default_text: String,
    },
    Download {
        url: String,
        file_name: String,
        mime_type: String,
        total: Option<u64>,
    },
    Key(#[serde(with = "KeyPressWire")] KeyPress),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) enum Answer {
    /// The least a page can get, whatever it asked.
    No,
    Yes,
    /// Accept a dialog. The text is what a `prompt` returns.
    Text(String),
    SaveTo(PathBuf),
    /// Open the popup as this pane, in this window that is not shown.
    Popup {
        pane: PaneId,
        window: isize,
        width: i32,
        height: i32,
        /// Missing when the app kept the popup and has not opened it yet.
        start: Option<PopupStart>,
    },
}

/// What the app opens a popup with.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct PopupStart {
    pub(crate) user_agent: Option<String>,
    pub(crate) start_scripts: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "PaneEvent")]
enum PaneEventWire {
    NavigationStarted {
        url: String,
    },
    NavigationCommitted {
        url: String,
        is_error_page: bool,
    },
    AddressChanged {
        url: String,
    },
    DomReady,
    NavigationFinished {
        url: String,
        #[serde(with = "navigation_error")]
        error: Option<NavigationError>,
        still_loading: bool,
    },
    TitleChanged {
        title: String,
    },
    HistoryChanged {
        can_go_back: bool,
        can_go_forward: bool,
    },
    ZoomChanged {
        factor: f64,
    },
    WheelZoomed {
        is_in: bool,
    },
    Focused,
    Blurred,
    TabbedOut {
        backward: bool,
    },
    CloseRequested,
    ProcessFailed(#[serde(with = "ProcessFailureWire")] ProcessFailure),
    DownloadProgress {
        path: PathBuf,
        received: u64,
        total: Option<u64>,
    },
    DownloadFinished {
        path: PathBuf,
        completed: bool,
    },
    Closed,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "NavigationError")]
enum NavigationErrorWire {
    Canceled,
    HostNotFound,
    CannotConnect,
    ConnectionLost,
    TimedOut,
    BadCertificate,
    SignInRequired,
    Other,
}

/// `serde` has no `remote` for a type inside an `Option`.
mod navigation_error {
    use super::{Deserialize, NavigationError, NavigationErrorWire, Serialize};

    #[derive(Serialize, Deserialize)]
    struct Wire(#[serde(with = "NavigationErrorWire")] NavigationError);

    pub(super) fn serialize<S: serde::Serializer>(
        error: &Option<NavigationError>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        error.map(Wire).serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<NavigationError>, D::Error> {
        Ok(Option::<Wire>::deserialize(deserializer)?.map(|wire| wire.0))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "ProcessFailure")]
struct ProcessFailureWire {
    #[serde(with = "ProcessKindWire")]
    kind: ProcessKind,
    #[serde(with = "ProcessFailureReasonWire")]
    reason: ProcessFailureReason,
    exit_code: Option<i32>,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "ProcessKind")]
enum ProcessKindWire {
    Browser,
    Page,
    Gpu,
    Utility,
    Other,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "ProcessFailureReason")]
enum ProcessFailureReasonWire {
    Unresponsive,
    Terminated,
    Crashed,
    LaunchFailed,
    OutOfMemory,
    Unexpected,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "PermissionKind")]
enum PermissionKindWire {
    Microphone,
    Camera,
    Geolocation,
    Notifications,
    OtherSensors,
    ClipboardRead,
    MultipleDownloads,
    FileAccess,
    Autoplay,
    LocalFonts,
    Midi,
    WindowManagement,
    CertificateBox,
    Unknown,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "DialogKind")]
enum DialogKindWire {
    Alert,
    Confirm,
    Prompt,
    BeforeUnload,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "KeyPress")]
struct KeyPressWire {
    virtual_key: u32,
    control: bool,
    shift: bool,
    alt: bool,
    meta: bool,
    is_repeat: bool,
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::pipe::{LONGEST, write};
    use super::*;

    #[test]
    fn messages_come_out_as_they_went_in_with_their_bodies() {
        let failure = ProcessFailure {
            kind: ProcessKind::Page,
            reason: ProcessFailureReason::Crashed,
            exit_code: Some(-1),
        };
        let ended = PaneEvent::NavigationFinished {
            url: "http://localhost/".into(),
            error: Some(NavigationError::CannotConnect),
            still_loading: true,
        };
        let key = KeyPress {
            virtual_key: 0x78,
            control: true,
            shift: false,
            alt: false,
            meta: true,
            is_repeat: true,
        };
        let messages = [
            (ToApp::DevTools { pane: 1 }, b"{\"id\":1}".to_vec()),
            (
                ToApp::Event {
                    pane: 2,
                    event: PaneEvent::ProcessFailed(failure),
                },
                Vec::new(),
            ),
            (
                ToApp::Event {
                    pane: 2,
                    event: ended,
                },
                Vec::new(),
            ),
            (
                ToApp::Ask {
                    ask: 3,
                    pane: 2,
                    question: Question::Key(key),
                },
                Vec::new(),
            ),
        ];
        let mut pipe = Vec::new();
        for (head, body) in &messages {
            write(&mut pipe, head, body).unwrap();
        }
        let mut pipe = pipe.as_slice();
        for message in messages {
            assert_eq!(read::<ToApp>(&mut pipe).unwrap(), Some(message));
        }
        assert_eq!(read::<ToApp>(&mut pipe).unwrap(), None);
    }

    #[test]
    fn what_the_app_says_comes_out_as_it_went_in() {
        let popup = Answer::Popup {
            pane: 7,
            window: -3,
            width: 300,
            height: 200,
            start: Some(PopupStart {
                user_agent: Some("One/1.0".into()),
                start_scripts: vec!["1".into()],
            }),
        };
        let page = NewPage {
            pane: 2,
            folder: "WV2Profile_one".into(),
            window: 9,
            width: 400,
            height: 300,
            url: Some("http://localhost/".into()),
            user_agent: None,
            start_scripts: Vec::new(),
            own: Some(NewOwnPage {
                bridge: "(call) => call".into(),
                background: Some([1, 2, 3]),
            }),
        };
        let messages = [
            (
                ToHelper::Start {
                    data_dir: "/data".into(),
                },
                Vec::new(),
            ),
            (ToHelper::Create(page), Vec::new()),
            (ToHelper::DevTools { pane: 2 }, b"{\"id\":1}".to_vec()),
            (
                ToHelper::Answer {
                    ask: 1,
                    answer: popup,
                },
                Vec::new(),
            ),
            (
                ToHelper::File {
                    file: 4,
                    head: Some(FileHead {
                        mime_type: "text/html".into(),
                        headers: vec![("x-one".into(), "1".into())],
                    }),
                },
                b"page".to_vec(),
            ),
            (ToHelper::Quit, Vec::new()),
        ];
        let mut pipe = Vec::new();
        write_all(&mut pipe, messages.clone());
        let mut pipe = pipe.as_slice();
        for message in messages {
            assert_eq!(read::<ToHelper>(&mut pipe).unwrap(), Some(message));
        }
        assert_eq!(read::<ToHelper>(&mut pipe).unwrap(), None);
    }

    /// A path no text can hold.
    fn broken_path() -> PathBuf {
        #[cfg(windows)]
        let name = <std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(&[0xD800]);
        #[cfg(unix)]
        let name = <std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(vec![0xFF]);
        name.into()
    }

    #[test]
    fn a_message_that_cannot_be_written_leaves_the_ones_after_it() {
        let data_dir = broken_path();
        let mut pipe = Vec::new();
        write_all(
            &mut pipe,
            [
                (ToHelper::Start { data_dir }, Vec::new()),
                (ToHelper::Quit, Vec::new()),
            ],
        );
        assert_eq!(
            read::<ToHelper>(&mut pipe.as_slice()).unwrap(),
            Some((ToHelper::Quit, Vec::new()))
        );
    }

    #[test]
    fn a_length_that_is_too_large_is_refused_before_it_is_read() {
        let error = |lengths: [u32; 2], rest: &[u8]| {
            let mut broken: Vec<u8> = lengths.into_iter().flat_map(u32::to_le_bytes).collect();
            broken.extend_from_slice(rest);
            read::<ToApp>(&mut broken.as_slice()).unwrap_err().kind()
        };
        for lengths in [[LONGEST + 1, 0], [u32::MAX, u32::MAX]] {
            assert_eq!(error(lengths, b""), io::ErrorKind::InvalidData);
        }
        // One that ends in the middle is no end of the messages.
        assert_eq!(error([4, 0], b"{}"), io::ErrorKind::UnexpectedEof);
    }
}
