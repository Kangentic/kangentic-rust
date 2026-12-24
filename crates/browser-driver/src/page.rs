//! The page a driver works on, as traits. The Browser pane's crate will hold the real one for Windows.
//!
//! [`DevTools`] is the protocol: send a command, hear an event. [`Surface`], [`Host`] and [`Page`] are
//! the few things the original asked Electron for beside it. [`Machine`] is what it asked the rest of the
//! app and the clock.
//!
//! # What an implementation has to keep
//!
//! The driver changes its own state and sends commands in one step, holding a lock, the way the original
//! did both in one turn of its thread. That works only when
//!
//! - [`DevTools::send`] puts the command in line and returns. It never waits for the thread that owns the
//!   page, and never calls a listener from inside the call,
//! - commands go out in the order `send` was called, across sessions too, and one sent while the
//!   protocol is not connected is refused,
//! - a command goes out when `send` is called, whether or not anybody polls or keeps its [`Reply`],
//! - `send` may be called from inside a listener,
//! - neither [`DevTools::listen`] nor the drop of its [`Subscription`] calls the listener from inside the
//!   call. The driver holds a lock there that the listener takes,
//! - a [`Reply`] still pending when its connection ends, from either side or with the page, resolves with
//!   an error, as Electron's debugger does it. A [`FrameReply`] ends when its surface is destroyed. Work
//!   that waits for one holds the page, so an answer that never comes would keep it for good,
//! - the plain questions ([`Surface::is_destroyed`], [`Surface::window`], [`Page::zoom_factor`] and the
//!   rest) answer from values the page keeps up to date, and never wait for another thread.
//!
//! Events reach the listener in the order the page made them, and one that came before a reply is
//! delivered before that reply resolves.

use std::any::Any;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use jiff::Timestamp;
use serde_json::Value;

use crate::error::{DriverError, KeyboardFocusNotInGuestError};
use crate::keyboard_focus::{FocusedFrame, keyboard_focus_is_in_host};
use crate::shots::ShotFolder;

/// The protocol version the driver asks for.
pub const PROTOCOL_VERSION: &str = "1.3";

/// Every event the driver listens for, for a page that has to be asked for each by name.
pub const EVENTS: [&str; 8] = [
    "Console.messageAdded",
    "Page.javascriptDialogOpening",
    "Network.requestWillBeSent",
    "Network.responseReceived",
    "Network.loadingFailed",
    "Fetch.requestPaused",
    "Target.attachedToTarget",
    "Target.detachedFromTarget",
];

/// A command the page refused, or one that could not be sent. The text reaches the agent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct CommandError {
    pub message: String,
}

impl CommandError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

/// The answer to a command that is already on its way.
pub type Reply = Pin<Box<dyn Future<Output = Result<Value, CommandError>> + Send>>;

/// The answer to a key, which the pane may have refused to send.
pub type KeyReply = Pin<Box<dyn Future<Output = Result<Value, DriverError>> + Send>>;

/// Something the page said while the protocol is connected.
#[derive(Debug, Clone, PartialEq)]
pub enum PageEvent {
    /// `session` is empty for the page's own, and names a frame the driver attached to otherwise.
    Message {
        session: String,
        method: String,
        params: Value,
    },
    /// The connection ended from the other side: the user opened the developer tools, or the page is
    /// gone. Never sent because the driver dropped its own [`Subscription`].
    Detached,
}

pub type EventListener = Box<dyn Fn(PageEvent) + Send + Sync>;

/// Something the driver listens to. Dropping it stops the listening, and for [`DevTools::listen`] it
/// also closes the connection. The drop does not wait for a listener that is running.
#[must_use = "dropping it stops the listening at once"]
pub struct Subscription {
    _ended_by_drop: Box<dyn Any + Send + Sync>,
}

impl Subscription {
    /// `ended_by_drop` does the ending in its own `Drop`.
    pub fn new(ended_by_drop: impl Any + Send + Sync) -> Self {
        Self {
            _ended_by_drop: Box::new(ended_by_drop),
        }
    }
}

/// The Chrome DevTools protocol of one page.
pub trait DevTools: Send + Sync {
    /// Sends one command. `session` is empty for the page's own session.
    fn send(&self, session: &str, method: &str, params: Option<Value>) -> Reply;

    /// Connects, and hands every event to `listener` until the subscription is dropped. The driver drops
    /// the subscription of a connection that ended before it asks for the next one.
    ///
    /// # Errors
    /// When the page refuses the connection.
    fn listen(&self, listener: EventListener) -> Result<Subscription, CommandError>;
}

/// The window a page is shown in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowState {
    pub minimized: bool,
    pub visible: bool,
}

/// How [`Surface::take_frame`] takes its picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameOptions {
    /// Take it without making the surface count as shown.
    pub stay_hidden: bool,
    /// Keep the computer awake for it. The driver never does.
    pub stay_awake: bool,
}

/// Ends when the surface gave its frame or failed to. The driver never looks at the picture.
pub type FrameReply = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Something that draws: a page, or the window around a pane.
pub trait Surface: Send + Sync {
    /// `webContents.isDestroyed()`.
    fn is_destroyed(&self) -> bool;

    /// `BrowserWindow.fromWebContents()`, with `isMinimized()` and `isVisible()`. `None` when there is
    /// no window.
    fn window(&self) -> Option<WindowState>;

    /// `webContents.capturePage()` of the one pixel at the top left corner. It starts at the call, like
    /// a command. While it runs the surface has to keep drawing.
    fn take_frame(&self, options: FrameOptions) -> FrameReply;
}

/// The window's own document around a pane.
pub trait Host: Surface {
    /// `webContents.focusedFrame`, with the ids that say whose it is. `Ok(None)` when nothing in the
    /// window has the keyboard.
    ///
    /// # Errors
    /// When it cannot be read.
    fn focused_frame(&self) -> Result<Option<FocusedFrame>, CommandError>;
}

/// One page an agent can drive.
pub trait Page: DevTools + Surface {
    /// `webContents.hostWebContents`: the window around a pane. `None` for a page with a window of its
    /// own.
    fn host(&self) -> Option<Arc<dyn Host>>;

    /// `webContents.getZoomFactor()`.
    fn zoom_factor(&self) -> f64;

    /// `webContents.isLoadingMainFrame()`.
    ///
    /// # Errors
    /// When the page is being torn down and cannot say.
    fn is_loading_main_frame(&self) -> Result<bool, CommandError>;

    /// `webContents.on('did-navigate')`: a new document took over the page's main frame. Never called
    /// for a move inside one document. It works with no protocol connected.
    fn on_document_commit(&self, listener: Box<dyn Fn() + Send + Sync>) -> Subscription;

    /// Sends one `Input.dispatchKeyEvent`, or holds it back when the keyboard is in the window around
    /// the pane.
    ///
    /// The focus must not be able to move between the check and the send. Here both happen in one call,
    /// which is enough where the focus is read and the key is sent in one place. A page whose focus
    /// moves on another thread does both on that thread, with [`keyboard_focus_is_in_host`].
    fn send_key(&self, params: Value) -> KeyReply {
        if keyboard_focus_is_in_host(self) {
            return Box::pin(async { Err(KeyboardFocusNotInGuestError.into()) });
        }
        let reply = self.send("", "Input.dispatchKeyEvent", Some(params));
        Box::pin(async move { Ok(reply.await?) })
    }
}

/// The speed limit the system last put on the processor, in steps. The original's type is
/// `CpuSpeedLimitBucket` in `cpu-speed-limit.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CpuSpeedLimit {
    #[serde(rename = "100")]
    None,
    #[serde(rename = "75-99")]
    From75To99,
    #[serde(rename = "50-74")]
    From50To74,
    #[serde(rename = "<50")]
    Under50,
    #[serde(rename = "unknown")]
    Unknown,
}

/// Where the terminal host's log of not being run stood when a capture started. Only the browser pane
/// driver reads it, so the type inside stays its own.
#[derive(Clone)]
pub struct HostGapMark(pub Arc<dyn Any + Send + Sync>);

impl fmt::Debug for HostGapMark {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("HostGapMark")
    }
}

/// What the driver asks of the computer and of the rest of the app.
pub trait Machine: Send + Sync {
    /// `Date.now()`. It can jump when the computer's clock is set, so nothing here waits by it.
    fn now(&self) -> Timestamp;

    /// `cpuSpeedLimitBucket()` in `cpu-speed-limit.ts`.
    fn cpu_speed_limit(&self) -> CpuSpeedLimit;

    /// `hostSchedulingGap.mark()` in `host-scheduling-gap.ts`.
    fn host_gap_mark(&self) -> HostGapMark;

    /// Where a screenshot too big to hand over goes: what `configureScreenshotProjectRoot` was given.
    /// `None` while there is no project root or an empty one, and the image is then handed over after all.
    fn shot_folder(&self) -> Option<ShotFolder>;
}
