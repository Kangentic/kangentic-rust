//! Pictures of the page, and a limit on every wait for it.
//!
//! A page that has not drawn yet, or that hangs, may never answer.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::{Pin, pin};
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use futures_util::FutureExt;
use futures_util::future::{Either, select};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_utils_text::page::{TimerId, Timers};

use crate::inspect_script::{MARK_CAPTURE_HOLD_SCRIPT, MARK_CAPTURE_RELEASE_SCRIPT};
use crate::webview_types::{GuestImage, Webview};

pub const GUEST_CALL_TIMEOUT_MS: f64 = 3000.0;
pub const CAPTURE_RETRY_DELAY_MS: f64 = 500.0;
const OUTLINE_HOLD_TIMEOUT_MS: f64 = 500.0;
pub(crate) const EMPTY_PNG_DATA_URL: &str = "data:image/png;base64,";

#[derive(Default)]
struct Ring {
    has_rung: Cell<bool>,
    waits: RefCell<Option<Waker>>,
}

/// Ends after a time. The timer starts with the call, and dropping it stops the timer.
struct Sleep {
    timers: Rc<dyn Timers>,
    timer: TimerId,
    ring: Rc<Ring>,
}

pub(crate) fn sleep(timers: &Rc<dyn Timers>, delay_ms: f64) -> impl Future<Output = ()> + use<> {
    let ring = Rc::new(Ring::default());
    let rings = Rc::clone(&ring);
    let timer = timers.set_timeout(
        delay_ms,
        Box::new(move || {
            rings.has_rung.set(true);
            if let Some(waits) = rings.waits.take() {
                waits.wake();
            }
        }),
    );
    let timers = Rc::clone(timers);
    Sleep {
        timers,
        timer,
        ring,
    }
}

impl Future for Sleep {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        if self.ring.has_rung.get() {
            return Poll::Ready(());
        }
        self.ring.waits.replace(Some(context.waker().clone()));
        Poll::Pending
    }
}

impl Drop for Sleep {
    fn drop(&mut self) {
        if !self.ring.has_rung.get() {
            self.timers.clear_timeout(self.timer);
        }
    }
}

/// What `work` gives, or `None` when that takes longer than `timeout_ms`.
pub async fn within_timeout<T>(
    timers: &Rc<dyn Timers>,
    work: impl Future<Output = T>,
    timeout_ms: f64,
) -> Option<T> {
    match select(pin!(work), pin!(sleep(timers, timeout_ms))).await {
        Either::Left((value, _)) => Some(value),
        Either::Right(_) => None,
    }
}

/// Starts a script of the outline Mark mode draws under the mouse. A page that cannot run it has no outline.
fn run_outline_script(
    webview: &dyn Webview,
    timers: &Rc<dyn Timers>,
    script: &str,
) -> impl Future<Output = ()> + use<> {
    let answer = webview.run_script(script);
    let timers = Rc::clone(timers);
    async move {
        within_timeout(&timers, answer, OUTLINE_HOLD_TIMEOUT_MS)
            .map(drop)
            .await
    }
}

/// One picture of the page, or `None` when it took too long or shows nothing.
///
/// # Errors
/// As the page fails.
pub async fn capture_guest_frame(
    webview: &dyn Webview,
    timers: &Rc<dyn Timers>,
) -> Result<Option<GuestImage>, CaughtError> {
    // The outline lies on the element that was just picked, and stays out of the picture of it.
    run_outline_script(webview, timers, MARK_CAPTURE_HOLD_SCRIPT).await;
    let image = within_timeout(timers, webview.capture_page(), GUEST_CALL_TIMEOUT_MS).await;
    // Nobody waits for this one. It has started all the same.
    drop(run_outline_script(
        webview,
        timers,
        MARK_CAPTURE_RELEASE_SCRIPT,
    ));
    let image = image.transpose()?;
    Ok(image.filter(|image| image.data_url.len() > EMPTY_PNG_DATA_URL.len()))
}

/// Tries again until there is a picture, or `None` after `attempts` tries without one. A failure ends it at once.
///
/// # Errors
/// As the page fails.
pub async fn capture_guest_frame_with_retry(
    webview: &dyn Webview,
    timers: &Rc<dyn Timers>,
    attempts: u32,
) -> Result<Option<GuestImage>, CaughtError> {
    for attempt in 1..=attempts {
        if attempt > 1 {
            sleep(timers, CAPTURE_RETRY_DELAY_MS).await;
        }
        let frame = capture_guest_frame(webview, timers).await?;
        if frame.is_some() {
            return Ok(frame);
        }
    }
    Ok(None)
}
