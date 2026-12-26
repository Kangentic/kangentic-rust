//! What the core asks of the window's program, and what that program says of its windows. The core has no window,
//! no dialog and no clipboard of its own.
//!
//! The core puts each question on one line, [`WindowAsks`], and the answer comes back as a message. In the test
//! container `crates/box-window` stands at the other end.

use kangentic_core_link::{Request, Topic};
use serde::{Deserialize, Serialize};
use serde_json::Value;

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
    /// Whether these keys were free. They are given back at once.
    TryKeys(String),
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
    Focus,
    Close,
    Flash,
    StopFlashing,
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
}
