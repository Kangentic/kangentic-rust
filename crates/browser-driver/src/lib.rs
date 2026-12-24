//! Drives a page over the Chrome DevTools protocol, for the browser tools agents use.
//!
//! It works on anything that implements [`Page`]. The Browser pane driver uses it on the user's own app,
//! and the inspection bridge on Kangentic's window.

pub mod ambiguous_selector;
pub mod capture_bounds;
mod drive_tier;
mod driver;
mod elements;
mod error;
mod evaluate;
mod input;
mod js;
pub mod key_combo;
mod keyboard_focus;
mod page;
pub mod page_read;
mod passkey;
pub mod selector;
mod session;
mod started;
mod throttle;
pub mod types;

pub use drive_tier::{DriveTier, assert_may_act_on_page, run_with_drive_tier};
pub use driver::PageDriver;
pub use elements::{BoxModel, LayoutMetrics, NodeId};
pub use error::{DriverError, KeyboardFocusNotInGuestError, ObserveTierInputError};
pub use evaluate::{EvaluateOptions, EvaluationError};
pub use input::{ClickButton, KeyPress, SelectChoice, SelectOutcome};
pub use keyboard_focus::{FocusedFrame, keyboard_focus_is_in_host};
pub use page::{
    CommandError, CpuSpeedLimit, DevTools, EVENTS, EventListener, FrameOptions, FrameReply, Host,
    HostGapMark, KeyReply, Machine, PROTOCOL_VERSION, Page, PageEvent, Reply, Subscription, Surface,
    WindowState,
};
pub use session::{
    ConsoleEntry, ConsoleLevel, DeviceMetrics, DialogEntry, DialogResponse, DialogType, NetworkEntry,
};
pub use started::{Started, start};
pub use throttle::{
    NO_NETWORK_CONDITIONS, NetworkConditions, RequestHoldRule, ThrottleState, fetch_pattern_for_substring,
};
