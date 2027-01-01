//! Pages in windows nobody sees.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use kangentic_browser_cdp::{CommandError, Subscription};

use crate::registry::guest_stores::ViewportSize;
use crate::registry::guests::GuestPage;

/// What a hidden window is for. The rest of its setup follows from that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HiddenPageUse {
    /// An agent's page while no pane shows it.
    Lane,
    /// One look at a page.
    Snapshot,
    /// A picture of an artifact.
    Still,
}

impl HiddenPageUse {
    /// The display's scale, so that a page sees no change when it moves out of its pane. A still is drawn at 1.
    #[must_use]
    pub const fn is_at_display_scale(self) -> bool {
        !matches!(self, Self::Still)
    }

    /// A still makes no sound and opens no window. It may also be larger than the screen.
    #[must_use]
    pub const fn is_picture_only(self) -> bool {
        matches!(self, Self::Still)
    }
}

/// A window to make.
#[derive(Debug, Clone, PartialEq)]
pub struct HiddenPageRequest {
    pub purpose: HiddenPageUse,
    /// The name of its cookie jar.
    pub jar: String,
    /// The size of the page, without a frame around it.
    pub size: ViewportSize,
}

/// A frame inside the page that did not load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailedFrame<'page> {
    pub url: &'page str,
    /// The browser's word for it, such as `net::ERR_ABORTED`.
    pub error: &'page str,
}

/// One hidden window with its page.
pub trait HiddenPage: Send + Sync {
    fn page(&self) -> Arc<dyn GuestPage>;

    /// The size of the page now. It never waits.
    fn size(&self) -> ViewportSize;

    fn resize(&self, size: ViewportSize);

    /// Closes the window. The page counts as destroyed when the call returns, and closing it again does nothing.
    fn close(&self);

    /// Calls `listener` for each frame inside the page that does not load, never for the page itself
    /// (`did-fail-load`).
    fn on_frame_failed(&self, listener: Box<dyn Fn(FailedFrame<'_>) + Send + Sync>)
    -> Subscription;
}

pub type HiddenPageReply =
    Pin<Box<dyn Future<Output = Result<Arc<dyn HiddenPage>, CommandError>> + Send>>;

/// Makes the windows. A page it hands out keeps the rules of the embedded browser, permissions and downloads
/// among them, from before its first load.
pub trait HiddenPages: Send + Sync {
    fn open(&self, request: HiddenPageRequest) -> HiddenPageReply;
}
