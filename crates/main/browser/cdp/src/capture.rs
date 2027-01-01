//! One picture of the page, and why there is none when it does not come.
//!
//! `Page.captureScreenshot` waits for a frame, and never answers when none is drawn. The hold in
//! [`crate::GuestCaptureHold`] keeps a covered or minimized page drawing. The limit here answers for
//! whatever the hold does not reach, so a tool call always ends.
//!
//! A capture under way when the page commits a new document never answers either, and no hold cures that.
//! So the capture is sent again at each commit, all inside the one limit.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep_until};

use crate::capture_bounds::CaptureClip;
use crate::capture_hold::{CaptureHoldOutcome, CaptureHostState, GuestCaptureHold, HoldSettlement};
use crate::driver::PageDriver;
use crate::error::DriverError;
use crate::page::{CommandError, CpuSpeedLimit, HostGapMark};
use crate::page_read::WAIT_THEN_RETRY;

/// How long a capture waits for a frame.
pub const SCREENSHOT_TIMEOUT: Duration = Duration::from_millis(5000);

/// How many times one capture is sent again after a new document.
pub const MAX_CAPTURE_RESTARTS: u32 = 4;

/// How long the newest question to the page must have waited before its silence counts. A document that
/// came just before the limit gets its question then, and a slow computer needs longer to answer one.
pub const PAGE_ANSWER_MIN_WAIT: Duration = Duration::from_millis(1000);

/// The agent's pointer to what still works after a capture that timed out.
const NON_PIXEL_TOOLS: &str = "Tools that do not need pixels, such as query_dom, query_all and click, still work, so verify through them instead.";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    #[default]
    Png,
    Jpeg,
}

/// One request for a picture.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct CaptureRequest {
    pub format: ImageFormat,
    pub quality: Option<i64>,
    pub clip: Option<CaptureClip>,
    /// Paint what lies outside the viewport too.
    pub capture_beyond_viewport: bool,
}

/// How many new documents came while a capture that timed out waited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureDocumentCommits {
    None,
    /// Each one restarted the capture.
    Restarted,
    /// More than [`MAX_CAPTURE_RESTARTS`], so the last ones did not.
    OverCap,
}

impl CaptureDocumentCommits {
    fn of(commits: u32) -> Self {
        match commits {
            0 => Self::None,
            1..=MAX_CAPTURE_RESTARTS => Self::Restarted,
            _ => Self::OverCap,
        }
    }
}

/// A fact about the page of a capture that timed out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CapturePageFact {
    Yes,
    No,
    /// Nothing could say.
    Unknown,
}

/// What was going on when a capture timed out. It goes into the driver's report and never to the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureHoldDiagnostics {
    pub hold: CaptureHoldOutcome,
    pub host_state: CaptureHostState,
    pub host_hold: HoldSettlement,
    pub guest_hold: HoldSettlement,
    pub cpu_speed_limit: CpuSpeedLimit,
    pub document_commits: CaptureDocumentCommits,
    pub page_loading: CapturePageFact,
    /// Whether the page answered the newest question the capture asked it.
    pub page_answered: CapturePageFact,
}

impl CaptureHoldDiagnostics {
    /// A page that should have drawn, on a computer the system holds under half its speed.
    ///
    /// `hold: no_host` tells a page with a window of its own. `host_state: none` alone does not, since a
    /// pane whose window cannot be read says it too.
    #[must_use]
    pub fn is_cpu_limited(&self) -> bool {
        self.cpu_speed_limit == CpuSpeedLimit::Under50
            && (self.host_state == CaptureHostState::Visible
                || self.hold == CaptureHoldOutcome::NoHost)
    }

    /// A page that had not finished loading, and answered. It draws nothing while it waits for a stylesheet.
    ///
    /// Not behind a window hidden outright, where no page can draw. A page that did not answer is told apart
    /// first, because its own code is the likelier cause.
    #[must_use]
    pub fn is_loading_page(&self) -> bool {
        self.host_state != CaptureHostState::Hidden
            && self.page_answered != CapturePageFact::No
            && self.page_loading == CapturePageFact::Yes
    }

    /// What the agent reads. The page's own state comes ahead of its navigations, its window and the
    /// processor, because a page still waiting for a stylesheet draws nothing in a window that is on
    /// screen. Not behind a window hidden outright, where no page can draw.
    fn message(&self) -> String {
        let seconds = SCREENSHOT_TIMEOUT.as_secs();
        if self.host_state != CaptureHostState::Hidden && self.page_answered == CapturePageFact::No
        {
            // Names no tool as still working: each one that reads the page waits for it too.
            format!(
                "The page did not answer while the screenshot waited, so its own code is probably still running, and no frame came within {seconds}s. {WAIT_THEN_RETRY}"
            )
        } else if self.is_loading_page() {
            format!(
                "The page was still loading, and no frame came within {seconds}s. {WAIT_THEN_RETRY} {NON_PIXEL_TOOLS}"
            )
        } else if self.document_commits != CaptureDocumentCommits::None {
            format!(
                "The page kept loading new documents while the screenshot waited, and no frame came within {seconds}s. Retry once the page has finished navigating. {NON_PIXEL_TOOLS}"
            )
        } else if self.is_cpu_limited() {
            format!(
                "The Browser pane drew no frame within {seconds}s while the computer was limiting the processor to under half its speed. {NON_PIXEL_TOOLS}"
            )
        } else if matches!(
            self.host_state,
            CaptureHostState::Visible | CaptureHostState::None
        ) {
            // Says nothing about the window, which is in front of the user already or does not exist.
            format!("The Browser pane drew no frame within {seconds}s. {NON_PIXEL_TOOLS}")
        } else {
            format!(
                "The Browser pane produced no frame within {seconds}s, which means its window is not being composited. Retrying will not help until Kangentic is showing again. {NON_PIXEL_TOOLS}"
            )
        }
    }
}

/// No frame came in time.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{}", .diagnostics.message())]
pub struct ScreenshotNotCompositedError {
    pub diagnostics: CaptureHoldDiagnostics,
    /// Taken as the capture started, so the driver can ask whether the system left this app unrun inside
    /// the capture's own time.
    pub host_gap_mark: HostGapMark,
}

/// Whether the page answers at all. A capture never waits for it, and it changes nothing in the page.
struct Question {
    asked_at: Instant,
    /// Whether the page answered, or `false` when the question failed.
    answered: Arc<OnceLock<bool>>,
}

#[derive(Default)]
struct AttemptState {
    newest: u32,
    commits: u32,
    question: Option<Question>,
    ended: bool,
    /// Whatever still waits for the page to answer. It ends with the capture, because an attempt the page
    /// lost is never answered, and waiting on would keep the page for as long as its connection lasts.
    waiting: JoinSet<()>,
}

/// One capture, sent as often as the page starts over.
struct Attempts {
    driver: PageDriver,
    params: Value,
    outcomes: mpsc::UnboundedSender<Result<Value, CommandError>>,
    state: Mutex<AttemptState>,
}

impl Attempts {
    fn lock(&self) -> MutexGuard<'_, AttemptState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The first attempt to answer wins. A failure ends the capture only when it is the newest one's: one a
    /// newer attempt replaced failed with the document that went away.
    fn send(self: &Arc<Self>, state: &mut AttemptState) {
        state.newest += 1;
        let number = state.newest;
        let reply = self
            .driver
            .send("Page.captureScreenshot", Some(self.params.clone()));
        // Not a counted reference, because what waits belongs to the capture and must not keep it.
        let this = Arc::downgrade(self);
        let wait = async move {
            let outcome = reply.await;
            let Some(this) = this.upgrade() else { return };
            if outcome.is_ok() || this.lock().newest == number {
                let _ = this.outcomes.send(outcome);
            }
        };
        state.waiting.spawn_on(wait, self.driver.runtime());
        // After the capture, so the question never holds it up.
        self.ask_page(state);
    }

    fn ask_page(&self, state: &mut AttemptState) {
        let answered = Arc::new(OnceLock::new());
        let params = json!({ "expression": "1", "returnByValue": true });
        let reply = self.driver.send("Runtime.evaluate", Some(params));
        state.question = Some(Question {
            asked_at: Instant::now(),
            answered: Arc::clone(&answered),
        });
        let wait = async move {
            let _ = answered.set(reply.await.is_ok());
        };
        state.waiting.spawn_on(wait, self.driver.runtime());
    }

    fn document_committed(self: &Arc<Self>) {
        let mut state = self.lock();
        if state.ended {
            return;
        }
        state.commits += 1;
        // Past the cap the last attempt stands, and the limit answers.
        if state.commits <= MAX_CAPTURE_RESTARTS {
            self.send(&mut state);
        }
    }

    /// Read while the hold still runs, at the moment the capture is given up on.
    fn timed_out(
        &self,
        hold: &GuestCaptureHold,
        host_gap_mark: HostGapMark,
    ) -> ScreenshotNotCompositedError {
        let settlement = hold.settlement();
        let state = self.lock();
        let page_loading = match self.driver.page().is_loading_main_frame() {
            Ok(true) => CapturePageFact::Yes,
            Ok(false) => CapturePageFact::No,
            // A page being torn down cannot say. The agent still gets the timeout.
            Err(_) => CapturePageFact::Unknown,
        };
        let page_answered = state
            .question
            .as_ref()
            .map_or(CapturePageFact::Unknown, |question| {
                match question.answered.get() {
                    Some(true) => CapturePageFact::Yes,
                    Some(false) => CapturePageFact::Unknown,
                    None if question.asked_at.elapsed() >= PAGE_ANSWER_MIN_WAIT => {
                        CapturePageFact::No
                    }
                    None => CapturePageFact::Unknown,
                }
            });
        ScreenshotNotCompositedError {
            diagnostics: CaptureHoldDiagnostics {
                hold: hold.outcome,
                host_state: hold.host_state,
                host_hold: settlement.host,
                guest_hold: settlement.guest,
                cpu_speed_limit: self.driver.machine().cpu_speed_limit(),
                document_commits: CaptureDocumentCommits::of(state.commits),
                page_loading,
                page_answered,
            },
            host_gap_mark,
        }
    }
}

impl PageDriver {
    /// Takes one picture and answers with its base64 text, or `None` when the page sent none.
    pub(crate) async fn capture(
        &self,
        request: CaptureRequest,
    ) -> Result<Option<String>, DriverError> {
        let host_gap_mark = self.machine().host_gap_mark();
        let hold = self.hold_guest_rendering();
        let mut params = json!({ "format": request.format });
        if let Some(quality) = request.quality {
            params["quality"] = json!(quality);
        }
        if let Some(clip) = request.clip {
            params["clip"] = json!(clip);
        }
        params["captureBeyondViewport"] = json!(request.capture_beyond_viewport);
        let (outcomes, mut settled) = mpsc::unbounded_channel();
        let attempts = Arc::new(Attempts {
            driver: self.clone(),
            params,
            outcomes,
            state: Mutex::default(),
        });
        let listening = {
            let attempts = Arc::clone(&attempts);
            self.page()
                .on_document_commit(Box::new(move || attempts.document_committed()))
        };
        let began = Instant::now();
        attempts.send(&mut attempts.lock());

        let halfway = sleep_until(began + SCREENSHOT_TIMEOUT / 2);
        let limit = sleep_until(began + SCREENSHOT_TIMEOUT);
        tokio::pin!(halfway, limit);
        let mut asked_again = false;
        let outcome = loop {
            tokio::select! {
                biased;
                Some(outcome) = settled.recv() => break outcome.map_err(DriverError::from),
                // The reads before a capture mean the page has just answered when it starts, so the first
                // question alone reads as an answer from a page that stops answering during the wait.
                () = &mut halfway, if !asked_again => {
                    asked_again = true;
                    attempts.ask_page(&mut attempts.lock());
                }
                () = &mut limit => break Err(Box::new(attempts.timed_out(&hold, host_gap_mark)).into()),
            }
        };
        attempts.lock().ended = true;
        drop(listening);
        drop(hold);
        let mut answer = outcome?;
        Ok(match answer.get_mut("data").map(Value::take) {
            Some(Value::String(data)) => Some(data),
            _ => None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ImageDimensions {
    pub width: u32,
    pub height: u32,
}

/// The size of an image, read from its first bytes.
#[must_use]
pub fn decode_image_dimensions(format: ImageFormat, image: &[u8]) -> Option<ImageDimensions> {
    let two_bytes = |offset: usize| {
        let bytes = image.get(offset..offset + 2)?;
        Some(u16::from_be_bytes([bytes[0], bytes[1]]))
    };
    let four_bytes = |offset: usize| {
        Some((u32::from(two_bytes(offset)?) << 16) | u32::from(two_bytes(offset + 2)?))
    };
    if format == ImageFormat::Png {
        if !image.starts_with(&[0x89, b'P', b'N', b'G']) {
            return None;
        }
        return Some(ImageDimensions {
            width: four_bytes(16)?,
            height: four_bytes(20)?,
        });
    }
    if !image.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut offset = 2;
    while offset + 9 < image.len() && image[offset] == 0xFF {
        // Every marker from C0 to CF starts a frame, except these three.
        if matches!(image[offset + 1], 0xC0..=0xCF)
            && !matches!(image[offset + 1], 0xC4 | 0xC8 | 0xCC)
        {
            return Some(ImageDimensions {
                width: two_bytes(offset + 7)?.into(),
                height: two_bytes(offset + 5)?.into(),
            });
        }
        offset += 2 + usize::from(two_bytes(offset + 2)?);
    }
    None
}
