//! What the core asks of the window's program, and what that program says of its windows. The core has no window,
//! no dialog and no clipboard of its own.
//!
//! The core puts each question on one line, [`WindowAsks`], and the answer comes back as a message. In the test
//! container `crates/port-tools/box-window` stands at the other end.
//!
//! [`with_computer`], [`script_with`] and [`locale_argument`] make what a window's page is told when it opens.

mod arguments;

use kangentic_browser_pane_link::{Decision, PaneAsked, PaneNews};
use kangentic_core_link::{Request, Topic};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use arguments::{locale_argument, script_with, with_computer};

/// The line of questions, in their order.
pub struct WindowAsks;

impl Topic for WindowAsks {
    const NAME: &'static str = "window.asks";
    type State = OpenAsks;
    type Change = WindowAsk;
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenAsks {
    /// Which core asks. The windows that another one opened mean nothing to it.
    pub run: String,
    /// What has no answer yet, for a window's program that fell behind.
    pub waiting: Vec<WindowAsk>,
}

/// One question. The numbers go up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowAsk {
    pub id: u64,
    pub call: WindowCall,
}

/// What the window's program can do. Each line says what it answers. Without a remark that is nothing. A window goes by
/// the number of its page, and the main one by none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", content = "with", rename_all = "camelCase")]
pub enum WindowCall {
    /// The paths that were chosen.
    PickPath(PickPath),
    WriteText(String),
    /// The clipboard's picture as a PNG in base64, or nothing.
    ReadPicture,
    /// A PNG in base64.
    WritePicture(String),
    /// Why it did not open, and an empty text when it did.
    OpenPath(String),
    RevealPath(String),
    OpenLink(String),
    /// A [`NoticeEnd`], once somebody clicks the notice or it is gone.
    ShowNotice(ShownNotice),
    /// Whether the desktop shows a number on the app's icon. Not on Windows.
    SetBadge(u32),
    SetOverlay(Overlay),
    /// For each of these keys whether they were free, and nothing where the system cannot read them. They are given back
    /// at once.
    TryKeys(Vec<String>),
    /// What the script gives.
    RunScript {
        page: Option<u32>,
        script: String,
    },
    /// A JPEG in base64, or nothing.
    Capture {
        page: Option<u32>,
        place: Place,
    },
    OnWindow {
        page: Option<u32>,
        act: WindowAct,
    },
    /// Opens a window beside the main one. It stays hidden until it is shown.
    OpenWindow(OpenedWindow),
    /// On the window's button of the taskbar: up to 1 how much of a download is there, above 1 that nobody knows how
    /// much there is, and below 0 no bar.
    SetProgress {
        page: Option<u32>,
        progress: f64,
    },
    SetTitle {
        page: u32,
        title: String,
    },
    /// `#rrggbb`, behind the page.
    SetBackground {
        page: u32,
        color: String,
    },
    SetPlace {
        page: u32,
        place: Place,
    },
    /// The [`Desks`].
    Displays,
    /// The index of the button that was pressed.
    ShowMessage(ShownMessage),
    /// What the core asks of the Browser panes. The answer comes back as a [`PanesSaid`], and here only that it was heard.
    Pane(PaneAsked),
    /// Once this program has answered, it waits for the core to end, starts the app again and ends.
    StartAgain,
    /// The core ends with the session of Windows. From here on this program looks for no core, and so it starts none.
    SessionEnds,
    /// Closes the system's menu that is open, so that a tool's right click leaves none on the screen.
    #[cfg(feature = "devtools")]
    CloseMenu,
}

/// A box of the system, with something to read and buttons under it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShownMessage {
    /// The window it stands in front of. None is the main one.
    #[serde(default)]
    pub page: Option<u32>,
    /// Otherwise it is a warning.
    pub is_error: bool,
    pub title: String,
    pub message: String,
    pub detail: String,
    /// One or two.
    pub buttons: Vec<String>,
    /// `noLink`. Otherwise Windows shows the ones it has no word for as links.
    pub plain_buttons: bool,
    /// The button that Enter presses. The system chooses when there is none.
    pub default_button: Option<usize>,
    /// The button that Escape presses.
    pub cancel_button: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedWindow {
    /// The number its page has from now on, with which it finds the core.
    pub page: u32,
    pub title: String,
    /// The system chooses when there is none.
    pub position: Option<(f64, f64)>,
    pub size: (f64, f64),
    pub min_size: (f64, f64),
    pub background: String,
    /// See `window_arguments.rs`.
    pub arguments: Vec<String>,
    /// A window that a page in a Browser pane asked for. It has the system's frame and no page of the app: a pane fills
    /// it.
    #[serde(default)]
    pub popup: Option<PopupOver>,
}

/// Which window a popup stays in front of. It closes with that one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PopupOver {
    /// None is the main window.
    pub page: Option<u32>,
}

/// The displays, in one space where none covers another.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Desks {
    /// The primary one is the first.
    pub displays: Vec<DisplayPlace>,
    /// `x11` or `wayland` on Linux, and empty elsewhere.
    pub platform: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayPlace {
    pub bounds: Place,
    /// Without the taskbar, the Dock or the menu bar.
    pub work_area: Place,
    /// How many pixels of the glass one of these is wide.
    #[serde(default)]
    pub scale: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PickPath {
    pub folder: bool,
    pub title: Option<String>,
    pub start: Option<String>,
    /// A name, and how the names of the files end.
    pub filter: Option<(String, Vec<String>)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShownNotice {
    pub title: String,
    pub body: String,
    pub silent: Option<bool>,
    pub id: Option<String>,
    pub group: String,
}

/// How a notice ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "end", content = "why", rename_all = "camelCase")]
pub enum NoticeEnd {
    Clicked,
    Closed,
    Failed(String),
}

/// The number over the app's button on the taskbar of Windows. Without a picture it goes away.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Overlay {
    /// A `data:` address with a PNG of 32 by 32.
    pub picture: Option<String>,
    pub description: String,
}

/// A place, in the pixels of a display at scale 1.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Place {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WindowAct {
    Minimize,
    Maximize,
    Unmaximize,
    Restore,
    Show,
    /// Without the keyboard.
    ShowInactive,
    /// On the taskbar alone, without the keyboard.
    ShowMinimized,
    Focus,
    /// As the user would.
    Close,
    /// At once, and its page hears nothing of it.
    Destroy,
    /// Loads its page again, after the page has crashed.
    Reload,
    Flash,
    StopFlashing,
    LeaveFullScreen,
    /// The page of the app gets the keyboard back from a Browser pane in the same window.
    FocusPage,
}

/// The answer to a [`WindowAsk`]. What went wrong is a text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowAnswer {
    pub id: u64,
    pub answer: Result<Value, String>,
}

impl Request for WindowAnswer {
    const NAME: &'static str = "window.answer";
    type Answer = ();
}

/// How a window stands. The window's program says it when it finds the core, and after each change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowStands {
    /// The number of its page. The main window has none here, because the core counts that one.
    pub page: Option<u32>,
    pub now: Standing,
}

impl Request for WindowStands {
    const NAME: &'static str = "window.stands";
    type Answer = ();
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Standing {
    pub focused: bool,
    pub minimized: bool,
    pub maximized: bool,
    pub bounds: Place,
    /// Whether the system is set to dark colors.
    pub dark: bool,
    /// How many pixels of the glass one of `bounds` is wide. Zero until the window has said it.
    #[serde(default)]
    pub scale: f64,
    /// How wide and high the page is, without a frame of the system.
    #[serde(default)]
    pub content: (f64, f64),
    #[serde(default)]
    pub full_screen: bool,
}

/// Something that happened to a window. The window's program says it after how the window stands then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowHappened {
    /// None is the main window.
    pub page: Option<u32>,
    pub what: Happened,
}

impl Request for WindowHappened {
    const NAME: &'static str = "window.happened";
    type Answer = ();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Happened {
    /// Its page began to load, the first time or again.
    StartedLoading,
    /// Its page hears the core. The page says that itself, with `PageHears`.
    Hears,
    Moved,
    Resized,
    /// It has the keyboard no longer.
    Blurred,
    Closed,
}

/// A right click has opened a menu of the system, or that menu is gone again. No page can see such a menu, so the tools for
/// developers hear of it here.
#[cfg(feature = "devtools")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemMenuTold {
    pub is_open: bool,
    /// Otherwise it is the one for text.
    pub is_for_picture: bool,
    /// Without the lines between them.
    pub labels: Vec<String>,
    /// Milliseconds since 1970.
    pub opened_at: i64,
}

#[cfg(feature = "devtools")]
impl Request for SystemMenuTold {
    const NAME: &'static str = "window.systemMenu";
    type Answer = ();
}

/// A process of the browser is gone, and the app did not ask for that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessGone {
    /// Whose page it was. None is the main window.
    pub page: Option<u32>,
    pub what: BrowserProcess,
    /// Chromium's word for it, such as `crashed` or `oom`.
    pub reason: String,
    /// Not every system tells it.
    pub exit_code: Option<i32>,
    /// What the page showed.
    pub url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BrowserProcess {
    Page,
    /// The one that draws for all pages.
    Graphics,
    /// The browser itself, with every page. The window's program ends then.
    Browser,
}

impl Request for ProcessGone {
    const NAME: &'static str = "window.processGone";
    type Answer = ();
}

/// What a system tells every program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SystemEvent {
    /// Windows ends the session, and waits for nobody.
    SessionEnds,
    /// macOS or Linux shuts down.
    ShutsDown,
    Sleeps,
    Wakes,
    /// Linux does not say it.
    Unlocked,
}

/// macOS tells only a program with the loop of its windows, so there the window's program passes it on. The core hears
/// the other two by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemTold {
    pub event: SystemEvent,
}

impl Request for SystemTold {
    const NAME: &'static str = "window.systemTold";
    type Answer = ();
}

/// Somebody started the app a second time. The core shows the window that is open, and says whether there was one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecondStart {}

impl Request for SecondStart {
    const NAME: &'static str = "window.secondStart";
    type Answer = bool;
}

/// The start names this folder, and its project is the first one that is shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenNamed {
    pub path: String,
}

impl Request for OpenNamed {
    const NAME: &'static str = "window.openNamed";
    type Answer = ();
}

/// How a window was opened. One that waits stands in only for a start of its own kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenKind {
    /// Whether it leaves the keyboard where it is.
    pub unfocused: bool,
    /// Whether whoever opened it named the data folder. What the window starts gets that name too.
    pub names_folder: bool,
}

/// The window that a person opened wants the next one ready, once it is gone itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeepOneReady {
    pub kind: OpenKind,
}

impl Request for KeepOneReady {
    const NAME: &'static str = "window.keepOneReady";
    type Answer = ();
}

/// Somebody starts the app, and no window is open. The core shows the one that waits, and says whether it did. One that does not
/// fit ends, because its browser has the folder that the browser of the next window needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenWaiting {
    /// Of the program that was started. None for a start that no window fits, such as one that names a project.
    pub build: Option<String>,
    pub kind: OpenKind,
}

impl Request for OpenWaiting {
    const NAME: &'static str = "window.openWaiting";
    type Answer = bool;
}

/// What the Browser panes answer and tell. The answer to it is what the core decides, by the number of the question.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PanesSaid(pub PaneNews);

impl Request for PanesSaid {
    const NAME: &'static str = "window.panesSaid";
    type Answer = Vec<(u64, Decision)>;
}

/// The connection of a new window's page says with it which page it is. `run` is the one of [`OpenAsks`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimPage {
    pub run: String,
    pub page: u32,
}

impl Request for ClaimPage {
    const NAME: &'static str = "window.claimPage";
    type Answer = ();
}
