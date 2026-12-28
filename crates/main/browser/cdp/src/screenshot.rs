//! A screenshot an agent can use: planned to fit its pane, shrunk to fit a budget, and described.
//!
//! - Every capture is planned first (see [`crate::capture_bounds`]), so a pane is never asked for more
//!   pixels than it holds. An image that still comes back larger is refused, because Chromium filled it by
//!   repeating the pane.
//! - With a byte budget it is taken again with a lower quality, and then with fewer pixels, until it fits.
//! - One too big to hand over goes to a file.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use tokio::time::{Instant, sleep};

use crate::capture::{CaptureRequest, ImageDimensions, ImageFormat, decode_image_dimensions};
use crate::capture_bounds::{
    BELOW_ONE_TO_ONE, CaptureClip, CapturePlan, CaptureTarget, CssRect, GuestCaptureSurface,
    PageCaptureState, Point, SURFACE_BOUND_TOLERANCE_PX, Size, ViewportOverride, WidgetSource,
    current_pane_dip, current_pane_pixel_bound, page_has_zoom, plan_capture, planned_pixel_bound,
    surface_pixel_bound,
};
use crate::capture_hold::CaptureHoldOutcome;
use crate::driver::PageDriver;
use crate::elements::LayoutMetrics;
use crate::error::DriverError;
use crate::evaluate::EvaluateOptions;
use crate::js;
use crate::page::CommandError;
use crate::page_read::{PageNotAnsweringError, ReadDeadline, answered_before};
use crate::started::Started;

/// The largest image handed over inside a reply, in bytes. Claude reads images up to 5 MB, and the
/// wrapping takes room too.
pub const DEFAULT_INLINE_BYTE_CEILING: u64 = 3_500_000;

/// The quality a JPEG retry starts from when the caller named none.
const FIRST_RETRY_QUALITY: i64 = 70;
/// Below this, text in the image cannot be read.
const MIN_RETRY_QUALITY: i64 = 35;
const MIN_RETRY_SCALE: f64 = 0.5;

/// How long a capture waits for the page to take the zoom the browser reports for it. Past it the capture
/// goes ahead, and the second plan and the refusal answer.
const PAGE_ZOOM_SETTLE: Duration = Duration::from_millis(800);
const PAGE_ZOOM_POLL: Duration = Duration::from_millis(16);

/// Everything a plan needs from the page.
const READ_CAPTURE_STATE: &str = "(() => { const root = document.documentElement; const body = document.body; return { width: innerWidth, height: innerHeight, devicePixelRatio, scrollX, scrollY, contentWidth: Math.max(root ? root.scrollWidth : 0, body ? body.scrollWidth : 0), contentHeight: Math.max(root ? root.scrollHeight : 0, body ? body.scrollHeight : 0) }; })()";

/// How a screenshot is wanted.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenshotOptions {
    /// The pane the page renders into, or `None` for a page with a window of its own. It has no default,
    /// because a pane's capture planned with no bound comes back tiled.
    pub surface: Option<GuestCaptureSurface>,
    pub format: ImageFormat,
    /// Of a JPEG, 1 to 100.
    pub quality: Option<i64>,
    /// The most bytes the image may have. Past it the image is shrunk, and then written to a file.
    pub max_bytes: Option<u64>,
    /// Past this many bytes the image goes to a file whatever the budget says.
    pub inline_ceiling: u64,
}

impl ScreenshotOptions {
    /// A PNG of a page in `surface`, with no budget.
    #[must_use]
    pub fn new(surface: Option<GuestCaptureSurface>) -> Self {
        Self {
            surface,
            format: ImageFormat::Png,
            quality: None,
            max_bytes: None,
            inline_ceiling: DEFAULT_INLINE_BYTE_CEILING,
        }
    }
}

/// The element a screenshot was taken of, so an agent can tell.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ElementClip {
    pub selector: String,
    #[serde(rename = "box")]
    pub bounds: CssRect,
}

/// Why an image is in a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FileReason {
    OverInlineCeiling,
    OverMaxBytes,
    /// The caller asked for a file. Only the tools set this.
    Requested,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "mode",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum ScreenshotImage {
    Inline {
        base64: String,
    },
    File {
        file_path: String,
        file_uri: String,
        reason: FileReason,
    },
}

/// A screenshot, with what an agent needs to turn a place in it into a place on the page.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Screenshot {
    #[serde(flatten)]
    pub image: ScreenshotImage,
    /// As the original has it, this is what was asked for last. When a retry got no image, that is `jpeg`
    /// over the bytes of the PNG before it, and a file gets the name of a `.jpg`.
    pub format: ImageFormat,
    pub byte_length: usize,
    pub width: u32,
    pub height: u32,
    #[serde(serialize_with = "js::serialize")]
    pub viewport_width: f64,
    #[serde(serialize_with = "js::serialize")]
    pub viewport_height: f64,
    #[serde(serialize_with = "js::serialize")]
    pub device_scale_factor: f64,
    /// Divide a place in the image by this for the place on the page. A capture shrunk to fit its pane or a
    /// budget has fewer pixels than the page renders at.
    #[serde(serialize_with = "js::serialize")]
    pub pixels_per_css_pixel: f64,
    /// `false` when the page would not say its size, so the four numbers above are stand-ins.
    pub metrics_available: bool,
    /// How far the budget shrank it. 1 when it did not.
    #[serde(serialize_with = "js::serialize")]
    pub scale: f64,
    pub full_page: bool,
    pub element_clip: Option<ElementClip>,
    pub retries: u32,
    /// Why the image is smaller than the page, and where to go for more.
    pub note: Option<String>,
}

/// How a screenshot of one element ended.
#[derive(Debug, Clone, PartialEq)]
pub enum ElementScreenshot {
    Taken(Box<Screenshot>),
    /// The page sent no image.
    NoImage,
    SelectorNotFound,
}

/// Whether a viewport override was on when the capture was asked for. `Off` means the connection says so,
/// and with none there is no telling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptureEmulation {
    On,
    Off,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefusedTarget {
    Viewport,
    FullPage,
    Element,
}

/// How far past the pane a refused image was, on its worse side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptureOvershoot {
    #[serde(rename = "<1.1")]
    Under1_1,
    #[serde(rename = "1.1-1.6")]
    From1_1To1_6,
    #[serde(rename = "1.6-3")]
    From1_6To3,
    #[serde(rename = ">3")]
    Over3,
}

impl CaptureOvershoot {
    fn of(image: Size, bound: Size) -> Self {
        let ratio = js::max(image.width / bound.width, image.height / bound.height);
        if ratio < 1.1 {
            Self::Under1_1
        } else if ratio < 1.6 {
            Self::From1_1To1_6
        } else if ratio <= 3.0 {
            Self::From1_6To3
        } else {
            Self::Over3
        }
    }
}

/// What planning again did. `None` when there was no second image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptureReplan {
    Same,
    Changed,
    None,
}

/// What a refused capture's request looked like, for the driver's report. Nothing here is a size, a
/// selector, or anything the page wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureRefusalDiagnostics {
    pub target: RefusedTarget,
    /// The plan had a clip of its own.
    pub clipped: bool,
    pub emulation: CaptureEmulation,
    pub widget_source: WidgetSource,
    pub overshoot: CaptureOvershoot,
    pub replan: CaptureReplan,
}

/// An image came back larger than its pane, from a request that asked for a size. Chromium filled the
/// difference by repeating the pane, which an agent would read as a broken page.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
#[error(
    "The screenshot came back {}x{}, larger than the {}x{} pixels this pane can render, so Chromium tiled it and nothing was returned. Retry; if it happens again, kangentic_browser_set_viewport {{ reset: true }} clears any viewport override, and kangentic_browser_pop_out gives the page a real window.",
    js::number_text(.image.width),
    js::number_text(.image.height),
    js::number_text(.bound.width),
    js::number_text(.bound.height)
)]
pub struct CaptureExceedsSurfaceError {
    pub image: Size,
    pub bound: Size,
    pub diagnostics: CaptureRefusalDiagnostics,
}

/// A screenshot's size and density, known without taking one.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewportCaptureDescription {
    pub image: Size,
    #[serde(serialize_with = "js::serialize")]
    pub pixels_per_css_pixel: f64,
}

/// What a viewport screenshot of a page in this state returns, before any byte budget shrinks it.
#[must_use]
pub fn viewport_capture_of(
    state: &PageCaptureState,
    surface: Option<&GuestCaptureSurface>,
) -> ViewportCaptureDescription {
    let density = plan_capture(state, &CaptureTarget::Viewport, surface, 1.0).pixels_per_css_pixel;
    ViewportCaptureDescription {
        image: Size {
            width: js::round(state.viewport.width * density),
            height: js::round(state.viewport.height * density),
        },
        pixels_per_css_pixel: density,
    }
}

/// What the screenshot is of.
#[derive(Clone)]
enum Wanted {
    Viewport,
    FullPage,
    Element(String),
}

/// What a plan is made from, read together so its parts describe one moment.
struct Subject {
    page_state: Option<PageCaptureState>,
    layout: Option<LayoutMetrics>,
    target: CaptureTarget,
    element_clip: Option<ElementClip>,
}

struct Attempt {
    base64: String,
    bytes: Vec<u8>,
    dimensions: ImageDimensions,
}

impl Attempt {
    fn size(&self) -> Size {
        Size {
            width: self.dimensions.width.into(),
            height: self.dimensions.height.into(),
        }
    }
}

/// An image past its pane. It becomes an error with whatever planning again had done by then.
struct Refusal {
    image: Size,
    bound: Size,
    target: RefusedTarget,
    clipped: bool,
    emulation: CaptureEmulation,
    widget_source: WidgetSource,
}

impl Refusal {
    fn error(&self, replan: CaptureReplan) -> DriverError {
        Box::new(CaptureExceedsSurfaceError {
            image: self.image,
            bound: self.bound,
            diagnostics: CaptureRefusalDiagnostics {
                target: self.target,
                clipped: self.clipped,
                emulation: self.emulation,
                widget_source: self.widget_source,
                overshoot: CaptureOvershoot::of(self.image, self.bound),
                replan,
            },
        })
        .into()
    }
}

impl PageDriver {
    /// What the page says about itself, or `None` when it cannot answer. A capture then asks for exactly
    /// what it was asked for, and the refusal still catches an image past the pane.
    pub fn page_capture_state(&self) -> Started<Option<PageCaptureState>> {
        self.run(|driver| async move {
            let read = driver
                .evaluate(READ_CAPTURE_STATE, EvaluateOptions::default())
                .await
                .ok()?;
            let number = |name: &str| read[name].as_f64();
            let viewport = Size {
                width: number("width")?,
                height: number("height")?,
            };
            let content_side = |name: &str, viewport_side: f64| {
                js::max(viewport_side, number(name).unwrap_or(viewport_side))
            };
            let device_pixel_ratio = number("devicePixelRatio")?;
            let zoom = driver.page().zoom_factor();
            Some(PageCaptureState {
                zoom: if zoom == 0.0 || zoom.is_nan() {
                    1.0
                } else {
                    zoom
                },
                device_pixel_ratio,
                viewport,
                scroll: Point {
                    x: number("scrollX").unwrap_or(0.0),
                    y: number("scrollY").unwrap_or(0.0),
                },
                content: Size {
                    width: content_side("contentWidth", viewport.width),
                    height: content_side("contentHeight", viewport.height),
                },
                emulated: driver.device_metrics().is_some(),
            })
        })
    }

    /// The page's state once it has the zoom the browser reports for it.
    ///
    /// A page that has it already is read once. One that does not is held drawing, which is what brings the
    /// zoom to a pane nobody can see, and read until the two agree. Planned from the first reading, the image
    /// came back tiled or cropped. A reading that fails meanwhile changes nothing.
    ///
    /// Each reading has the deadline, and not the whole call, so a page that stops answering during the wait
    /// still lets go of the hold. With no deadline this never fails.
    pub fn settled_page_state(
        &self,
        surface: Option<GuestCaptureSurface>,
        deadline: Option<ReadDeadline>,
    ) -> Started<Result<Option<PageCaptureState>, PageNotAnsweringError>> {
        self.run(move |driver| async move {
            let read = || async {
                let reading = driver.page_capture_state();
                match deadline {
                    Some(deadline) => answered_before(deadline, reading).await,
                    None => Ok(reading.await),
                }
            };
            let Some(mut state) = read().await? else {
                return Ok(None);
            };
            let Some(surface) = surface else {
                return Ok(Some(state));
            };
            let has_zoom = |state: &PageCaptureState| {
                let applied = driver.device_metrics().map(|metrics| ViewportOverride {
                    width: metrics.width,
                    device_scale_factor: metrics.device_scale_factor,
                });
                page_has_zoom(state, applied, surface.display_scale)
            };
            if has_zoom(&state) {
                return Ok(Some(state));
            }
            let hold = driver.hold_guest_rendering();
            let settle_by = Instant::now() + PAGE_ZOOM_SETTLE;
            // When the hold cannot arm nothing will draw the page, so there is nothing to wait for.
            while hold.outcome == CaptureHoldOutcome::Armed
                && !has_zoom(&state)
                && Instant::now() < settle_by
            {
                sleep(PAGE_ZOOM_POLL).await;
                state = read().await?.unwrap_or(state);
            }
            Ok(Some(state))
        })
    }

    /// What a viewport screenshot of this page returns right now, or `None` when the page cannot answer. It
    /// can hold the page drawing and wait for its zoom. With a state in hand, ask [`viewport_capture_of`].
    ///
    /// As the original has it, nothing limits the reads. A page that goes silent during the wait is held
    /// drawing until its connection ends.
    pub fn describe_viewport_capture(
        &self,
        surface: Option<GuestCaptureSurface>,
    ) -> Started<Option<ViewportCaptureDescription>> {
        self.run(move |driver| async move {
            let state = driver.settled_page_state(surface, None).await.ok()??;
            Some(viewport_capture_of(&state, surface.as_ref()))
        })
    }

    /// Takes a screenshot of the viewport, or of the whole document. `None` when the page sent no image.
    pub fn screenshot(
        &self,
        full_page: bool,
        options: ScreenshotOptions,
    ) -> Started<Result<Option<Screenshot>, DriverError>> {
        let wanted = if full_page {
            Wanted::FullPage
        } else {
            Wanted::Viewport
        };
        self.run(move |driver| async move {
            match driver.read_subject(&wanted, options.surface).await? {
                Some(subject) => Shoot::new(driver, wanted, options, subject).run().await,
                None => Ok(None),
            }
        })
    }

    /// Takes a screenshot of the first element that matches. The box is measured after the page has its
    /// zoom, because a change of zoom moves everything.
    pub fn screenshot_element(
        &self,
        selector: &str,
        options: ScreenshotOptions,
    ) -> Started<Result<ElementScreenshot, DriverError>> {
        let wanted = Wanted::Element(selector.to_owned());
        self.run(move |driver| async move {
            let Some(subject) = driver.read_subject(&wanted, options.surface).await? else {
                return Ok(ElementScreenshot::SelectorNotFound);
            };
            let shot = Shoot::new(driver, wanted, options, subject).run().await?;
            Ok(shot.map_or(ElementScreenshot::NoImage, |shot| {
                ElementScreenshot::Taken(Box::new(shot))
            }))
        })
    }

    /// Reads what a plan is made from, all of it inside one deadline. `None` when the element is not there.
    async fn read_subject(
        &self,
        wanted: &Wanted,
        surface: Option<GuestCaptureSurface>,
    ) -> Result<Option<Subject>, DriverError> {
        let deadline = ReadDeadline::from_now();
        let page_state = self.settled_page_state(surface, Some(deadline)).await?;
        let (target, element_clip) = match wanted {
            Wanted::Viewport => (CaptureTarget::Viewport, None),
            Wanted::FullPage => (CaptureTarget::FullPage, None),
            Wanted::Element(selector) => {
                let Some(bounds) = answered_before(deadline, self.element_rect(selector)).await??
                else {
                    return Ok(None);
                };
                let selector = selector.clone();
                (
                    CaptureTarget::Element { bounds },
                    Some(ElementClip { selector, bounds }),
                )
            }
        };
        Ok(Some(Subject {
            page_state,
            layout: answered_before(deadline, self.layout_metrics()).await?,
            target,
            element_clip,
        }))
    }

    /// The box around an element's content, in CSS pixels from the top of the viewport.
    fn element_rect(&self, selector: &str) -> Started<Result<Option<CssRect>, CommandError>> {
        let measured = self.bounding_box(selector);
        self.run(|_| async {
            let Some(model) = measured.await? else {
                return Ok(None);
            };
            let &[x0, y0, x1, y1, x2, y2, x3, y3, ..] = model.content.as_slice() else {
                return Ok(None);
            };
            let least = |sides: [f64; 4]| sides.into_iter().fold(f64::INFINITY, js::min);
            let most = |sides: [f64; 4]| sides.into_iter().fold(f64::NEG_INFINITY, js::max);
            let (x, y) = (least([x0, x1, x2, x3]), least([y0, y1, y2, y3]));
            Ok(Some(CssRect {
                x,
                y,
                width: most([x0, x1, x2, x3]) - x,
                height: most([y0, y1, y2, y3]) - y,
            }))
        })
    }

    fn emulation(&self) -> CaptureEmulation {
        if self.device_metrics().is_some() {
            CaptureEmulation::On
        } else if self.is_attached() {
            CaptureEmulation::Off
        } else {
            CaptureEmulation::Unknown
        }
    }
}

/// One screenshot being taken: what it asks for next, and what it knows about the page.
struct Shoot {
    driver: PageDriver,
    wanted: Wanted,
    options: ScreenshotOptions,
    /// Replaced by a second reading when a plan made from the first one was refused. Everything after that
    /// comes from the second.
    subject: Subject,
    /// Set once. A clip refused after that is not planned again.
    replan: CaptureReplan,
    format: ImageFormat,
    quality: Option<i64>,
    density_scale: f64,
}

impl Shoot {
    fn new(
        driver: PageDriver,
        wanted: Wanted,
        options: ScreenshotOptions,
        subject: Subject,
    ) -> Self {
        Self {
            driver,
            wanted,
            subject,
            replan: CaptureReplan::None,
            format: options.format,
            quality: options.quality,
            density_scale: 1.0,
            options,
        }
    }

    async fn run(mut self) -> Result<Option<Screenshot>, DriverError> {
        let inline_ceiling = self.options.inline_ceiling;
        let max_bytes = self.options.max_bytes.filter(|limit| *limit > 0);
        let budget = max_bytes.map_or(inline_ceiling, |limit| limit.min(inline_ceiling));
        let is_over = |attempt: &Attempt, limit: u64| attempt.bytes.len() as u64 > limit;

        let Some((mut attempt, mut plan)) = self.capture_planned().await? else {
            return Ok(None);
        };
        let mut retries = 0;
        while is_over(&attempt, budget) && self.ask_for_less() {
            retries += 1;
            let Some(next) = self.capture_planned().await? else {
                break;
            };
            (attempt, plan) = next;
        }

        let reason = if is_over(&attempt, inline_ceiling) {
            Some(FileReason::OverInlineCeiling)
        } else {
            max_bytes
                .filter(|limit| is_over(&attempt, *limit))
                .map(|_| FileReason::OverMaxBytes)
        };
        let note = self
            .options
            .surface
            .as_ref()
            .zip(self.subject.page_state.as_ref())
            .and_then(|(surface, state)| {
                capture_note(
                    &self.subject.target,
                    &plan,
                    state,
                    surface,
                    attempt.dimensions,
                )
            });
        let byte_length = attempt.bytes.len();
        let saved = match reason {
            Some(reason) => self.save(attempt.bytes).await.map(|saved| (saved, reason)),
            None => None,
        };
        let layout = self.subject.layout;
        Ok(Some(Screenshot {
            image: match saved {
                Some((saved, reason)) => ScreenshotImage::File {
                    file_path: saved.file_path,
                    file_uri: saved.file_uri,
                    reason,
                },
                // One that could not be written is handed over after all.
                None => ScreenshotImage::Inline {
                    base64: attempt.base64,
                },
            },
            format: self.format,
            byte_length,
            width: attempt.dimensions.width,
            height: attempt.dimensions.height,
            viewport_width: layout.map_or(0.0, |layout| layout.viewport_width),
            viewport_height: layout.map_or(0.0, |layout| layout.viewport_height),
            device_scale_factor: layout.map_or(1.0, |layout| layout.device_scale_factor),
            pixels_per_css_pixel: plan.pixels_per_css_pixel,
            metrics_available: layout.is_some(),
            scale: self.density_scale,
            full_page: matches!(self.wanted, Wanted::FullPage),
            element_clip: self.subject.element_clip,
            retries,
            note,
        }))
    }

    /// Makes the next request smaller: a JPEG first, then a lower quality, then fewer pixels. `false` when
    /// there is nothing left to give up.
    fn ask_for_less(&mut self) -> bool {
        let quality = self.quality.unwrap_or(FIRST_RETRY_QUALITY);
        if self.format != ImageFormat::Jpeg {
            self.format = ImageFormat::Jpeg;
            self.quality = Some(quality);
        } else if quality > MIN_RETRY_QUALITY {
            self.quality = Some(MIN_RETRY_QUALITY.max(quality - 15));
        } else if self.density_scale > MIN_RETRY_SCALE {
            self.density_scale = js::max(MIN_RETRY_SCALE, self.density_scale - 0.2);
        } else {
            return false;
        }
        true
    }

    async fn save(&self, image: Vec<u8>) -> Option<crate::shots::SavedShot> {
        let folder = self.driver.machine().shot_folder()?;
        let (now, format) = (self.driver.machine().now(), self.format);
        let writing = self
            .driver
            .runtime()
            .spawn_blocking(move || folder.save(now, &image, format));
        writing.await.ok().flatten()
    }

    fn plan(&self) -> CapturePlan {
        match &self.subject.page_state {
            Some(state) => plan_capture(
                state,
                &self.subject.target,
                self.options.surface.as_ref(),
                self.density_scale,
            ),
            None => unplanned_capture(
                &self.subject.target,
                self.density_scale,
                self.subject
                    .layout
                    .map_or(1.0, |layout| layout.device_scale_factor),
            ),
        }
    }

    /// Plans and captures. A clip that comes back past the pane was sized from a reading that was wrong by
    /// the time Chromium drew it, so the page is read again and the capture planned and taken once more.
    async fn capture_planned(&mut self) -> Result<Option<(Attempt, CapturePlan)>, DriverError> {
        let first_plan = self.plan();
        let Some((attempt, refusal)) = self.attempt(&first_plan).await? else {
            return Ok(None);
        };
        let Some(refusal) = refusal else {
            return Ok(Some((attempt, first_plan)));
        };
        if first_plan.clip.is_none() || self.replan != CaptureReplan::None {
            return Err(refusal.error(self.replan));
        }
        let again = self
            .driver
            .read_subject(&self.wanted, self.options.surface)
            .await?;
        // Without a reading there is no plan, only the request that planning replaced.
        let Some(again) = again.filter(|subject| subject.page_state.is_some()) else {
            return Err(refusal.error(self.replan));
        };
        self.subject = again;
        let second_plan = self.plan();
        let Some((attempt, second_refusal)) = self.attempt(&second_plan).await? else {
            return Err(refusal.error(self.replan));
        };
        self.replan = if asks_for_same_size(&first_plan, &second_plan) {
            CaptureReplan::Same
        } else {
            CaptureReplan::Changed
        };
        match second_refusal {
            Some(refusal) => Err(refusal.error(self.replan)),
            None => Ok(Some((attempt, second_plan))),
        }
    }

    /// One capture, and why its image has to be refused.
    async fn attempt(
        &self,
        plan: &CapturePlan,
    ) -> Result<Option<(Attempt, Option<Refusal>)>, DriverError> {
        // Read before the capture: the user can turn an override off during one, and a request that had a
        // size would then look like one that had none.
        let emulation = self.driver.emulation();
        let request = CaptureRequest {
            format: self.format,
            quality: self.quality,
            clip: plan.clip,
            capture_beyond_viewport: plan.capture_beyond_viewport,
        };
        let Some(base64) = self
            .driver
            .capture(request)
            .await?
            .filter(|text| !text.is_empty())
        else {
            return Ok(None);
        };
        // Chromium writes plain base64. The original reads other text as far as it can.
        let bytes = STANDARD.decode(&base64).unwrap_or_default();
        let attempt = Attempt {
            dimensions: decode_image_dimensions(self.format, &bytes).unwrap_or(ImageDimensions {
                width: 0,
                height: 0,
            }),
            base64,
            bytes,
        };
        let refusal = self.refusal(plan, &attempt, emulation);
        Ok(Some((attempt, refusal)))
    }

    /// Checks the image against what the pane was recorded to hold, and not against the bound the planner may
    /// have lowered.
    fn refusal(
        &self,
        plan: &CapturePlan,
        attempt: &Attempt,
        emulation: CaptureEmulation,
    ) -> Option<Refusal> {
        let surface = self.options.surface.as_ref()?;
        let (image, bound) = (attempt.size(), surface_pixel_bound(surface));
        let is_past = image.width > bound.width + SURFACE_BOUND_TOLERANCE_PX
            || image.height > bound.height + SURFACE_BOUND_TOLERANCE_PX;
        // A request with no clip, no full page and no override asks Chromium for no size, so nothing can have
        // tiled its image. The recorded size was wrong. A full page with no clip does ask for one, because
        // Chromium builds a clip of the whole page.
        let asked_for_no_size = plan.clip.is_none()
            && !plan.capture_beyond_viewport
            && emulation == CaptureEmulation::Off;
        if !is_past || asked_for_no_size {
            return None;
        }
        Some(Refusal {
            image,
            bound,
            target: match self.wanted {
                Wanted::Viewport => RefusedTarget::Viewport,
                Wanted::FullPage => RefusedTarget::FullPage,
                Wanted::Element(_) => RefusedTarget::Element,
            },
            clipped: plan.clip.is_some(),
            emulation,
            widget_source: surface.widget_source,
        })
    }
}

/// Whether two plans ask for one size. Scrolling moves a clip and never sizes it.
#[expect(clippy::float_cmp, reason = "the same reading gives the same number")]
fn asks_for_same_size(first: &CapturePlan, second: &CapturePlan) -> bool {
    match (first.clip, second.clip) {
        (Some(first), Some(second)) => {
            first.width == second.width
                && first.height == second.height
                && first.scale == second.scale
        }
        (None, None) => true,
        _ => false,
    }
}

/// What to ask for when the page could not describe itself.
fn unplanned_capture(
    target: &CaptureTarget,
    density_scale: f64,
    device_pixel_ratio: f64,
) -> CapturePlan {
    let clip = match target {
        CaptureTarget::Element { bounds } => Some(CaptureClip {
            x: bounds.x,
            y: bounds.y,
            width: bounds.width,
            height: bounds.height,
            scale: density_scale,
        }),
        _ => None,
    };
    CapturePlan {
        clip,
        capture_beyond_viewport: matches!(target, CaptureTarget::FullPage),
        // With no clip nothing scales the capture, so its density is the page's whatever was asked.
        pixels_per_css_pixel: if clip.is_some() {
            device_pixel_ratio * density_scale
        } else {
            device_pixel_ratio
        },
        limited_by_pane: false,
    }
}

/// Says once why an image is smaller than the page, in words the agent can act on. Only when the pane is
/// the reason: a page the user zoomed out comes back small too, and that was their choice.
fn capture_note(
    target: &CaptureTarget,
    plan: &CapturePlan,
    state: &PageCaptureState,
    surface: &GuestCaptureSurface,
    image: ImageDimensions,
) -> Option<String> {
    let shrunk_by_override = matches!(target, CaptureTarget::Viewport)
        && state.emulated
        && plan.pixels_per_css_pixel < BELOW_ONE_TO_ONE;
    if !plan.limited_by_pane && !shrunk_by_override {
        return None;
    }
    let ImageDimensions { width, height } = image;
    let density = js::two_decimals(plan.pixels_per_css_pixel);
    let pane = planned_pane_size(surface, state);
    let rounded = |size: Size| {
        format!(
            "{}x{}",
            js::number_text(js::round(size.width)),
            js::number_text(js::round(size.height))
        )
    };
    Some(match target {
        CaptureTarget::Element { .. } => {
            // What the plan aimed for: 1:1, or the page's own density above it.
            let wanted = js::max(1.0, state.device_pixel_ratio);
            let aimed_for = if wanted > 1.005 {
                format!(
                    "the page's own {} image px per CSS px",
                    js::two_decimals(wanted)
                )
            } else {
                "1:1".to_owned()
            };
            format!(
                "This element is larger than this {pane} pane can hold at {aimed_for}, so it came back at {width}x{height}, {density} image px per CSS px. Capture a smaller element inside it for detail, or use kangentic_browser_pop_out for a real window."
            )
        }
        CaptureTarget::FullPage => format!(
            "A screenshot can hold no more pixels than this {pane} pane has, so the {} page came back at {width}x{height}, {density} image px per CSS px. For detail, scroll and take viewport screenshots, or use kangentic_browser_screenshot_element on a section.",
            rounded(state.content)
        ),
        CaptureTarget::Viewport => format!(
            "A screenshot can hold no more pixels than this {pane} pane has, so the {} viewport came back at {width}x{height}, {density} image px per CSS px. kangentic_browser_screenshot_element captures a region at up to 1:1, and kangentic_browser_pop_out gives a real window for 1:1 captures.",
            rounded(state.viewport)
        ),
    })
}

/// The pane's size as the plan believed it, in the window's units. On a side the page's own pixels lowered,
/// that is the page's viewport times its zoom.
fn planned_pane_size(surface: &GuestCaptureSurface, state: &PageCaptureState) -> String {
    let from_current = current_pane_pixel_bound(surface);
    let planned = planned_pixel_bound(surface, state);
    let pane = current_pane_dip(surface);
    let zoom = if state.zoom > 0.0 { state.zoom } else { 1.0 };
    let side = |planned: f64, from_current: f64, viewport: f64, pane: f64| {
        let side = if planned < from_current {
            viewport * zoom
        } else {
            pane
        };
        js::number_text(js::round(side))
    };
    format!(
        "{}x{}",
        side(
            planned.width,
            from_current.width,
            state.viewport.width,
            pane.width
        ),
        side(
            planned.height,
            from_current.height,
            state.viewport.height,
            pane.height
        )
    )
}

#[cfg(test)]
mod tests {
    use kangentic_port_fixtures::{Case, load};
    use serde_json::json;

    use super::*;

    fn cases(fixture: &str) -> Vec<Case> {
        load(env!("CARGO_MANIFEST_DIR"), fixture)
    }

    /// The agent reads this and does what it says.
    #[test]
    fn says_why_an_image_is_smaller_than_the_page() {
        for case in cases("capture-note") {
            let target = case.argument(0);
            let state: PageCaptureState = case.argument(1);
            let surface: GuestCaptureSurface = case.argument(2);
            let [width, height] = case.argument(4);
            let plan = plan_capture(&state, &target, Some(&surface), case.argument(3));
            case.assert_returns(&json!({
                "pane": planned_pane_size(&surface, &state),
                "note": capture_note(&target, &plan, &state, &surface, ImageDimensions { width, height }),
            }));
        }
    }

    #[test]
    fn asks_for_what_was_wanted_when_the_page_says_nothing() {
        for case in cases("unplanned-capture") {
            case.assert_returns(&unplanned_capture(
                &case.argument(0),
                case.argument(1),
                case.argument(2),
            ));
        }
    }

    #[test]
    fn knows_two_plans_of_one_size() {
        for case in cases("asks-for-same-size") {
            case.assert_returns(&asks_for_same_size(&case.argument(0), &case.argument(1)));
        }
    }

    #[test]
    fn words_a_refused_image() {
        for case in cases("capture-refusal") {
            let (image, bound) = (case.argument(0), case.argument(1));
            let refusal = CaptureExceedsSurfaceError {
                image,
                bound,
                diagnostics: CaptureRefusalDiagnostics {
                    target: RefusedTarget::Viewport,
                    clipped: true,
                    emulation: CaptureEmulation::On,
                    widget_source: WidgetSource::Reported,
                    overshoot: CaptureOvershoot::of(image, bound),
                    replan: CaptureReplan::None,
                },
            };
            case.assert_returns(&json!({
                "message": refusal.to_string(),
                "overshoot": refusal.diagnostics.overshoot,
            }));
        }
    }
}
