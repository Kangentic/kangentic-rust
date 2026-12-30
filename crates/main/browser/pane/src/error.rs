use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Why a pane did not do what it was asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum PaneError {
    #[error("browser panes are not available on this system yet")]
    Unavailable,
    #[error("the browser pane is closed")]
    Closed,
    #[error("the page's process ended")]
    PageCrashed,
    #[error("the browser's process ended")]
    BrowserCrashed,
    #[error("the window is gone, or belongs to another thread")]
    BadWindow,
    #[error("no answer in {} ms", .limit.as_millis())]
    NoAnswer { limit: Duration },
    /// The page's browser refused a DevTools command. The text is the browser's own.
    #[error("{message}")]
    Command { code: Option<i64>, message: String },
    #[error("cannot read the browser's answer: {message}")]
    Unreadable { message: String },
    #[error("cannot list the browser profiles: {message}")]
    ProfilesUnreadable { message: String },
    #[error("the system refused: {message} ({code:#010x})")]
    System { code: i32, message: String },
}
