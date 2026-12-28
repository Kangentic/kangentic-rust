//! Everything that can stop a browser tool, with the text the agent reads.

use crate::ambiguous_selector::AmbiguousSelectorError;
use crate::capture::ScreenshotNotCompositedError;
use crate::page::CommandError;
use crate::page_read::PageNotAnsweringError;
use crate::screenshot::CaptureExceedsSurfaceError;

/// An observe tool reached a call that acts on the page. That is a mistake in the tool, never the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "{primitive} was called from an observe-tier browser tool. Observe tools leave the pane to the user and must not act on the page."
)]
pub struct ObserveTierInputError {
    pub primitive: &'static str,
}

/// A key was held back, because the pane would not have received it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("Keyboard focus is outside the Browser pane, so the key was not sent.")]
pub struct KeyboardFocusNotInGuestError;

/// What a call of the driver failed with. A caller matches on it to pick the kind of error it reports.
#[derive(Debug, Clone, thiserror::Error)]
pub enum DriverError {
    /// The page or its browser refused a command.
    #[error(transparent)]
    Command(#[from] CommandError),
    #[error(transparent)]
    AmbiguousSelector(#[from] Box<AmbiguousSelectorError>),
    #[error(transparent)]
    ObserveTierInput(#[from] ObserveTierInputError),
    #[error(transparent)]
    KeyboardFocusNotInGuest(#[from] KeyboardFocusNotInGuestError),
    #[error(transparent)]
    PageNotAnswering(#[from] PageNotAnsweringError),
    /// No frame came in time.
    #[error(transparent)]
    ScreenshotNotComposited(#[from] Box<ScreenshotNotCompositedError>),
    /// The image was tiled, so it was thrown away.
    #[error(transparent)]
    CaptureExceedsSurface(#[from] Box<CaptureExceedsSurfaceError>),
}
