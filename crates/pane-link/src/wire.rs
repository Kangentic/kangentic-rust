//! What goes over the line.

use std::path::PathBuf;

use kangentic_browser_pane::{
    DialogAnswer, DialogRequest, DownloadRequest, KeyPress, NavigationRequest, PaneError, PaneEvent,
    PaneProcess, PermissionRequest, Place, ProfileName, RawCdpEvent, Rect, WindowHandle,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The main window, over the line.
pub const MAIN_WINDOW: WindowHandle = WindowHandle(0);

/// A window by the number of its page, over the line. The main one has none.
#[must_use]
pub fn window_of_page(page: Option<u32>) -> WindowHandle {
    // A window that cannot be named is one that is not there.
    page.map_or(MAIN_WINDOW, |page| {
        WindowHandle(isize::try_from(page).unwrap_or(isize::MAX))
    })
}

/// One call of the core, and the line it belongs to.
///
/// A line ends with its window's program, and every pane of it does. So the window's end closes what it still has of
/// another one, and the core does not listen to news of one that has ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaneAsked {
    pub line: String,
    pub ask: PaneAsk,
}

/// What the core asks. A `call` is the number its answer has, and `pane`, `popup` and `stream` are numbers too. All of
/// them come from one count, so none means two things.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PaneAsk {
    /// The line begins.
    Begin,
    Create {
        call: u64,
        pane: u64,
        profile: ProfileName,
        opening: Opening,
    },
    /// Takes the page of one of the app's own windows as a pane, which stays when the core lets go of it. Only a build
    /// for developers asks for it, and only its window's program takes it.
    Adopt {
        call: u64,
        pane: u64,
        window: WindowHandle,
    },
    ClearProfile {
        call: u64,
        profile: ProfileName,
    },
    DeleteProfile {
        call: u64,
        profile: ProfileName,
    },
    Processes {
        call: u64,
    },
    ShutDown {
        call: u64,
    },
    /// Opens the window that a page asked for.
    OpenPopup {
        call: u64,
        popup: u64,
        pane: u64,
        opening: Opening,
    },
    RefusePopup {
        popup: u64,
    },
    Act {
        call: u64,
        pane: u64,
        act: PaneAct,
    },
    /// Nobody reads this stream of events any more.
    StopEvents {
        stream: u64,
    },
    /// The core has let go of the pane, which closes it.
    Forget {
        pane: u64,
    },
}

/// A `PaneSetup` without the one who listens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Opening {
    pub place: Place,
    pub user_agent: Option<String>,
    pub start_scripts: Vec<String>,
    pub shows_dialogs: bool,
}

/// The methods of a `Pane`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PaneAct {
    Place(Rect),
    Cut(Vec<Rect>),
    Show,
    TakeInput(bool),
    Hide,
    Raise,
    Focus,
    TabInto {
        backward: bool,
    },
    MoveTo(Place),
    WindowMoved,
    Close,
    Send {
        session: Option<String>,
        method: String,
        params: Value,
    },
    Events {
        stream: u64,
        methods: Vec<String>,
    },
    Navigate(String),
    Reload,
    Stop,
    GoBack,
    GoForward,
    SetZoom(f64),
    SetMuted(bool),
    SetUserAgent(String),
}

/// What the panes said since the last news, in its order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaneNews {
    pub line: String,
    pub said: Vec<Said>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Said {
    Answered {
        call: u64,
        answer: Result<Answered, PaneError>,
    },
    Event {
        pane: u64,
        event: PaneEvent,
    },
    DevTools {
        stream: u64,
        event: RawCdpEvent,
    },
    StreamEnded {
        stream: u64,
    },
    Popup {
        pane: u64,
        popup: u64,
        url: String,
        is_user_initiated: bool,
        size: Option<(u32, u32)>,
    },
    /// The page waits for the answer.
    Asks {
        pane: u64,
        question: u64,
        what: Question,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Answered {
    Done,
    /// The JSON text of a DevTools answer.
    Text(String),
    Processes(Vec<PaneProcess>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Question {
    Navigation(NavigationRequest),
    Permission(PermissionRequest),
    Dialog(DialogRequest),
    Download(DownloadRequest),
    Key(KeyPress),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Decision {
    May(bool),
    Dialog(DialogAnswer),
    Download(Option<PathBuf>),
}

impl Question {
    /// What lets the page do the least. For a question that nobody answers.
    pub(crate) const fn least(&self) -> Decision {
        match self {
            Self::Navigation(_) | Self::Permission(_) | Self::Key(_) => Decision::May(false),
            Self::Dialog(_) => Decision::Dialog(DialogAnswer::Dismiss),
            Self::Download(_) => Decision::Download(None),
        }
    }
}
