//! Keeps a pane drawing while its window is covered or minimized, so a screenshot works with nothing on
//! the user's screen.
//!
//! `Page.captureScreenshot` waits for a frame, and Chromium draws none for a page nobody can see. Asking
//! for a frame makes it draw. Two sides have to be asked, and the real app needs both:
//!
//! - the page, counted as shown, so it draws,
//! - the window around it, counted as hidden, so its compositor runs and the page's frame has somewhere to
//!   land. Counted as shown it works too, and flips the window's own visibility in the middle of the
//!   user's work.
//!
//! The asking has to overlap the capture. One frame taken first was over before the capture needed it, so
//! the calls repeat until the capture ends. Each is one pixel of the last frame.
//!
//! Nothing is asked of a window that was hidden outright. There a frame never comes, and one that never
//! comes keeps its count until the window is back.
//!
//! A page with a window of its own is held only while that window is minimized, and then as the window side
//! of the pair. Any other one draws by itself.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::runtime::Handle;
use tokio::task::AbortHandle;
use tokio::time::{Instant, MissedTickBehavior, interval_at};

use crate::driver::PageDriver;
use crate::page::{FrameOptions, Surface};

/// Often enough that one frame is still under way when the next is asked for.
const HOLD_INTERVAL: Duration = Duration::from_millis(16);

/// How many frames one side is asked for at once. It stops a window that is hidden during a capture, where
/// none comes, from collecting one every 16 ms.
const MAX_FRAMES_IN_FLIGHT: usize = 2;

const GUEST_FRAME: FrameOptions = FrameOptions {
    stay_hidden: false,
    stay_awake: false,
};
const HOST_FRAME: FrameOptions = FrameOptions {
    stay_hidden: true,
    stay_awake: false,
};

/// What the hold did for one capture, for the report of one that timed out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureHoldOutcome {
    Armed,
    /// The window was hidden outright, or there was none to read. [`CaptureHostState`] tells which.
    SkippedHidden,
    /// A page that is not in a pane, and did not need holding.
    NoHost,
}

/// The window as it was when the hold started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptureHostState {
    Visible,
    Minimized,
    Hidden,
    /// No window to read, or a page that is not in a pane.
    None,
}

/// Whether any of one side's frames came, or failed to. Either way its compositor answered. `None` also
/// covers a side that was never asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HoldSettlement {
    Settled,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct HoldSettlements {
    pub host: HoldSettlement,
    pub guest: HoldSettlement,
}

/// A pane kept drawing. Dropping it lets go.
#[must_use = "dropping it lets go at once"]
pub struct GuestCaptureHold {
    pub outcome: CaptureHoldOutcome,
    pub host_state: CaptureHostState,
    host: Option<RepeatedFrames>,
    guest: Option<RepeatedFrames>,
}

impl GuestCaptureHold {
    fn nothing(outcome: CaptureHoldOutcome, host_state: CaptureHostState) -> Self {
        Self {
            outcome,
            host_state,
            host: None,
            guest: None,
        }
    }

    /// What has come so far. Read it when a capture times out, because at the start nothing had time to.
    #[must_use]
    pub fn settlement(&self) -> HoldSettlements {
        let of = |side: &Option<RepeatedFrames>| match side {
            Some(frames) if frames.progress.any_ended.load(Ordering::Relaxed) => {
                HoldSettlement::Settled
            }
            _ => HoldSettlement::None,
        };
        HoldSettlements {
            host: of(&self.host),
            guest: of(&self.guest),
        }
    }
}

#[derive(Default)]
struct Progress {
    in_flight: AtomicUsize,
    any_ended: AtomicBool,
}

/// One side, asked for a frame again and again.
struct RepeatedFrames {
    progress: Arc<Progress>,
    timer: AbortHandle,
}

impl Drop for RepeatedFrames {
    fn drop(&mut self) {
        self.timer.abort();
    }
}

impl RepeatedFrames {
    /// Asks for the first frame before it returns.
    fn start(runtime: &Handle, surface: Arc<dyn Surface>, options: FrameOptions) -> Self {
        let progress = Arc::new(Progress::default());
        ask_for_frame(runtime, &*surface, options, &progress);
        let mut ticks = {
            let _entered = runtime.enter();
            interval_at(Instant::now() + HOLD_INTERVAL, HOLD_INTERVAL)
        };
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let (on, repeated) = (runtime.clone(), Arc::clone(&progress));
        let timer = runtime.spawn(async move {
            loop {
                ticks.tick().await;
                ask_for_frame(&on, &*surface, options, &repeated);
            }
        });
        Self {
            progress,
            timer: timer.abort_handle(),
        }
    }
}

fn ask_for_frame(
    runtime: &Handle,
    surface: &dyn Surface,
    options: FrameOptions,
    progress: &Arc<Progress>,
) {
    if progress.in_flight.load(Ordering::Relaxed) >= MAX_FRAMES_IN_FLIGHT || surface.is_destroyed()
    {
        return;
    }
    progress.in_flight.fetch_add(1, Ordering::Relaxed);
    let frame = surface.take_frame(options);
    let progress = Arc::clone(progress);
    runtime.spawn(async move {
        frame.await;
        progress.in_flight.fetch_sub(1, Ordering::Relaxed);
        progress.any_ended.store(true, Ordering::Relaxed);
    });
}

fn window_state(surface: &dyn Surface) -> CaptureHostState {
    match surface.window() {
        None => CaptureHostState::None,
        Some(window) if window.minimized => CaptureHostState::Minimized,
        Some(window) if window.visible => CaptureHostState::Visible,
        Some(_) => CaptureHostState::Hidden,
    }
}

impl PageDriver {
    /// Starts keeping the page drawing.
    pub fn hold_guest_rendering(&self) -> GuestCaptureHold {
        let page: Arc<dyn Surface> = Arc::clone(self.page()) as _;
        let Some(host) = self.page().host() else {
            return self.hold_own_window(page);
        };
        let host_state = window_state(&*host);
        // With no window to read, nothing says a frame would ever come.
        if matches!(
            host_state,
            CaptureHostState::Hidden | CaptureHostState::None
        ) {
            return GuestCaptureHold::nothing(CaptureHoldOutcome::SkippedHidden, host_state);
        }
        GuestCaptureHold {
            outcome: CaptureHoldOutcome::Armed,
            host_state,
            host: Some(RepeatedFrames::start(self.runtime(), host, HOST_FRAME)),
            guest: Some(RepeatedFrames::start(self.runtime(), page, GUEST_FRAME)),
        }
    }

    fn hold_own_window(&self, page: Arc<dyn Surface>) -> GuestCaptureHold {
        if window_state(&*page) != CaptureHostState::Minimized {
            return GuestCaptureHold::nothing(CaptureHoldOutcome::NoHost, CaptureHostState::None);
        }
        GuestCaptureHold {
            outcome: CaptureHoldOutcome::Armed,
            host_state: CaptureHostState::Minimized,
            host: Some(RepeatedFrames::start(self.runtime(), page, HOST_FRAME)),
            guest: None,
        }
    }
}
