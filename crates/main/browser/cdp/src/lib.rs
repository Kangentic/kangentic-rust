//! Drives a page over the Chrome DevTools protocol, for the browser tools agents use.
//!
//! It works on anything that implements [`Page`]. The Browser pane driver uses it on the user's own app,
//! and the inspection bridge on Kangentic's window.

pub mod ambiguous_selector;
mod capture;
pub mod capture_bounds;
mod capture_hold;
mod drive_tier;
mod driver;
mod elements;
mod error;
mod evaluate;
mod input;
mod js;
pub mod key_combo;
mod keyboard_focus;
mod let_go;
mod page;
pub mod page_read;
mod passkey;
mod screenshot;
pub mod selector;
mod session;
mod shots;
mod started;
mod throttle;
pub mod types;

pub use capture::{
    CaptureDocumentCommits, CaptureHoldDiagnostics, CapturePageFact, ImageDimensions, ImageFormat,
    MAX_CAPTURE_RESTARTS, PAGE_ANSWER_MIN_WAIT, SCREENSHOT_TIMEOUT, ScreenshotNotCompositedError,
    decode_image_dimensions,
};
pub use capture_hold::{
    CaptureHoldOutcome, CaptureHostState, GuestCaptureHold, HoldSettlement, HoldSettlements,
};
pub use drive_tier::{DriveTier, assert_may_act_on_page, run_with_drive_tier};
pub use driver::PageDriver;
pub use elements::{BoxModel, LayoutMetrics, NodeId};
pub use error::{DriverError, KeyboardFocusNotInGuestError, ObserveTierInputError};
pub use evaluate::{EvaluateOptions, EvaluationError};
pub use input::{ClickButton, KeyPress, SelectChoice, SelectOutcome};
pub use keyboard_focus::{FocusedFrame, keyboard_focus_is_in_host};
pub use page::{
    CommandError, CpuSpeedLimit, DevTools, EVENTS, EventListener, FrameOptions, FrameReply, Host,
    HostGapMark, KeyReply, Machine, PROTOCOL_VERSION, Page, PageEvent, Reply, Subscription,
    Surface, WindowState,
};
pub use screenshot::{
    CaptureEmulation, CaptureExceedsSurfaceError, CaptureOvershoot, CaptureRefusalDiagnostics,
    CaptureReplan, DEFAULT_INLINE_BYTE_CEILING, ElementClip, ElementScreenshot, FileReason,
    RefusedTarget, Screenshot, ScreenshotImage, ScreenshotOptions, ViewportCaptureDescription,
    viewport_capture_of,
};
pub use session::{
    ConsoleEntry, ConsoleLevel, DeviceMetrics, DialogEntry, DialogResponse, DialogType,
    NetworkEntry,
};
pub use shots::{DiskShotFiles, ShotFile, ShotFiles, ShotFolder, file_url, prune_shots};
pub use started::{Started, start};
pub use throttle::{
    NO_NETWORK_CONDITIONS, NetworkConditions, RequestHoldRule, ThrottleState,
    fetch_pattern_for_substring,
};
