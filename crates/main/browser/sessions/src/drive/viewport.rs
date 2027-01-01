//! The size a page is laid out at, set by an agent. A pane in a task window is told to act as if it had another
//! size, and a page with a window of its own gets a larger or smaller window.
//!
//! What an agent reads back is what the page measured, never what was asked for.

use std::sync::Arc;
use std::time::Duration;

use kangentic_browser_cdp::capture_bounds::{
    BELOW_ONE_TO_ONE, GuestCaptureSurface, PageCaptureState, Size, WidgetSource, current_pane_dip,
};
use kangentic_browser_cdp::{
    DeviceMetrics, EvaluateOptions, ViewportCaptureDescription, viewport_capture_of,
};
use kangentic_shared_domain::browser::{MAX_ZOOM, MIN_ZOOM};
use kangentic_shared_domain::js;
use serde::{Deserialize, Serialize};
use tokio::time::{Instant, sleep, timeout};

use crate::drive::pane_driver::BodyError;
use crate::drive::passkeys::PasskeyGuard;
use crate::host::app_windows::{AppWindow, Display, PanePlaces, ScreenRect};
use crate::lanes::hidden_pages::HiddenPage;
use crate::lanes::{DEFAULT_LANE_HEIGHT, DEFAULT_LANE_WIDTH, LaneManager};
use crate::pane::pop_out::{PopOutOwner, PopOutWindow, PopOutWindows};
use crate::registry::guest_stores::{
    ViewportMechanism, ViewportOverride, ViewportOverrides, ViewportSize,
};
use crate::registry::guests::{Guest, Guests};
use crate::registry::{BrowserPaneEntry, BrowserSurfaceKind};

pub const MAX_VIEWPORT_DIMENSION: f64 = 8192.0;
pub const MIN_VIEWPORT_DIMENSION: f64 = 128.0;

/// How long a page has to lay itself out after a change.
const RESIZE_SETTLE_TIMEOUT: Duration = Duration::from_millis(800);
const RESIZE_POLL_INTERVAL: Duration = Duration::from_millis(40);
const RESIZE_MAX_PASSES: u32 = 3;

/// How long a screenshot waits for the pane's size of this moment.
pub const CURRENT_PANE_READ_TIMEOUT: Duration = Duration::from_millis(250);

/// A layout that fills less of the pane's height than this is pointed out.
const PANE_HEIGHT_FILL_NOTE_BELOW: f64 = 0.5;

/// Where on its display a window goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WindowAnchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

pub const WINDOW_ANCHORS: [WindowAnchor; 9] = [
    WindowAnchor::TopLeft,
    WindowAnchor::Top,
    WindowAnchor::TopRight,
    WindowAnchor::Left,
    WindowAnchor::Center,
    WindowAnchor::Right,
    WindowAnchor::BottomLeft,
    WindowAnchor::Bottom,
    WindowAnchor::BottomRight,
];

impl WindowAnchor {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TopLeft => "top-left",
            Self::Top => "top",
            Self::TopRight => "top-right",
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
            Self::BottomLeft => "bottom-left",
            Self::Bottom => "bottom",
            Self::BottomRight => "bottom-right",
        }
    }

    /// How much of the free space is to its left and above it.
    const fn shares(self) -> (f64, f64) {
        let across = match self {
            Self::TopLeft | Self::Left | Self::BottomLeft => 0.0,
            Self::Top | Self::Center | Self::Bottom => 0.5,
            Self::TopRight | Self::Right | Self::BottomRight => 1.0,
        };
        let down = match self {
            Self::TopLeft | Self::Top | Self::TopRight => 0.0,
            Self::Left | Self::Center | Self::Right => 0.5,
            Self::BottomLeft | Self::Bottom | Self::BottomRight => 1.0,
        };
        (across, down)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ViewportRequest {
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub device_scale_factor: Option<f64>,
    pub zoom: Option<f64>,
    pub position: Option<WindowAnchor>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyViewportOutcome {
    pub mechanism: ViewportMechanism,
    pub requested: ViewportSize,
    /// What the page measured.
    pub viewport: ViewportSize,
    /// The page's own `devicePixelRatio`. 0 when it did not say.
    pub device_scale_factor: f64,
    pub zoom: f64,
    /// The free space of the display it is on.
    pub display: Option<ViewportSize>,
    /// The largest page a window on that display can hold.
    pub max_window_viewport: Option<ViewportSize>,
    pub exact: bool,
    /// How much of the layout the user's pane shows.
    pub visible_fraction: f64,
    /// How much of the pane's height the layout covers.
    pub pane_height_fill: f64,
    pub note: Option<String>,
}

/// A window whose page is given a size.
enum Resized {
    /// Nobody sees it, so no display limits it.
    Lane(Arc<dyn HiddenPage>),
    PopOut(Arc<dyn PopOutWindow>),
}

impl Resized {
    fn content_size(&self) -> ViewportSize {
        match self {
            Self::Lane(window) => window.size(),
            Self::PopOut(window) => window.content_size(),
        }
    }

    /// A window on the screen is then made small enough for its display, and moved onto it.
    fn resize(&self, size: ViewportSize) {
        match self {
            Self::Lane(window) => window.resize(size),
            Self::PopOut(window) => {
                window.set_content_size(size);
                fit_on_display(window.as_ref());
            }
        }
    }
}

fn clamp_dimension(value: f64) -> f64 {
    js::round(value.clamp(MIN_VIEWPORT_DIMENSION, MAX_VIEWPORT_DIMENSION))
}

fn clamp_fit_zoom(zoom: f64) -> f64 {
    zoom.clamp(MIN_ZOOM, 1.0)
}

/// The zoom at which the whole layout shows in the pane.
fn fit_zoom_for(target: ViewportSize, widget: ViewportSize) -> f64 {
    clamp_fit_zoom((widget.width / target.width).min(widget.height / target.height))
}

/// The height at which a layout this wide fills the pane.
fn fill_height_for(width: f64, widget: ViewportSize, explicit_zoom: Option<f64>) -> f64 {
    let zoom_for_width = explicit_zoom.unwrap_or_else(|| clamp_fit_zoom(widget.width / width));
    (widget.height / zoom_for_width).floor()
}

fn is_within(size: ViewportSize, target: ViewportSize) -> bool {
    (size.width - target.width).abs() <= 2.0 && (size.height - target.height).abs() <= 2.0
}

fn smaller(size: ViewportSize, limit: ViewportSize) -> ViewportSize {
    ViewportSize {
        width: size.width.min(limit.width),
        height: size.height.min(limit.height),
    }
}

const fn to_size(size: ViewportSize, zoom: f64) -> Size {
    Size {
        width: size.width * zoom,
        height: size.height * zoom,
    }
}

/// The free space of the display a window is on.
#[must_use]
pub fn display_for_window(window: &dyn AppWindow) -> Option<ViewportSize> {
    let display = (!window.is_destroyed()).then(|| window.display())?;
    Some(display?.work_area.size())
}

/// The window's own bounds and its display's free space. `None` when it is gone.
fn placed(window: &dyn AppWindow) -> Option<(ScreenRect, ScreenRect)> {
    if window.is_destroyed() {
        return None;
    }
    Some((window.bounds(), window.display()?.work_area))
}

fn fit_on_display(window: &dyn AppWindow) {
    shrink_to_fit_display(window);
    keep_within_display(window);
}

fn shrink_to_fit_display(window: &dyn AppWindow) {
    let Some((bounds, area)) = placed(window) else {
        return;
    };
    let overflow_width = (bounds.width - area.width).max(0.0);
    let overflow_height = (bounds.height - area.height).max(0.0);
    if overflow_width == 0.0 && overflow_height == 0.0 {
        return;
    }
    let content = window.content_size();
    window.set_content_size(ViewportSize {
        width: (content.width - overflow_width).max(MIN_VIEWPORT_DIMENSION),
        height: (content.height - overflow_height).max(MIN_VIEWPORT_DIMENSION),
    });
}

#[expect(
    clippy::float_cmp,
    reason = "a side that needs no move keeps exactly its number"
)]
fn keep_within_display(window: &dyn AppWindow) {
    let Some((bounds, area)) = placed(window) else {
        return;
    };
    let within = |at: f64, size: f64, area_at: f64, area_size: f64| {
        at.max(area_at).min(area_at.max(area_at + area_size - size))
    };
    let x = within(bounds.x, bounds.width, area.x, area.width);
    let y = within(bounds.y, bounds.height, area.y, area.height);
    if x != bounds.x || y != bounds.y {
        window.set_position(js::round(x), js::round(y));
    }
}

/// Never where its own title bar is off the screen.
fn position_window_at(window: &dyn AppWindow, anchor: WindowAnchor) {
    let Some((bounds, area)) = placed(window) else {
        return;
    };
    let (across, down) = anchor.shares();
    let place = |area_at: f64, area_size: f64, size: f64, share: f64| {
        let free = area_size - size;
        js::round((area_at + free * share).min(area_at + free).max(area_at))
    };
    window.set_position(
        place(area.x, area.width, bounds.width, across),
        place(area.y, area.height, bounds.height, down),
    );
}

/// The largest page this window can hold on its display: what is left beside its frame and the pane's toolbars.
fn reachable_viewport(window: &dyn AppWindow, measured: ViewportSize) -> Option<ViewportSize> {
    let (bounds, area) = placed(window)?;
    let content = window.content_size();
    let side = |outer: f64, inner: f64, page: f64, area: f64| {
        let chrome = (outer - inner) + (inner - page);
        (area - chrome.max(0.0)).max(MIN_VIEWPORT_DIMENSION)
    };
    Some(ViewportSize {
        width: side(bounds.width, content.width, measured.width, area.width),
        height: side(bounds.height, content.height, measured.height, area.height),
    })
}

/// The page is asked first, because the browser's own numbers leave the scrollbar out.
async fn read_viewport(guest: &Guest) -> Option<ViewportSize> {
    const READ: &str = "({ width: window.innerWidth, height: window.innerHeight })";
    let read = guest
        .driver
        .evaluate(READ, EvaluateOptions::default())
        .await
        .unwrap_or_default();
    if let (Some(width), Some(height)) = (read["width"].as_f64(), read["height"].as_f64()) {
        return Some(ViewportSize { width, height });
    }
    let metrics = guest.driver.layout_metrics().await?;
    Some(ViewportSize {
        width: metrics.viewport_width,
        height: metrics.viewport_height,
    })
}

/// The first size that `matches`, or the last one read when time is up.
async fn wait_for_viewport(
    guest: &Guest,
    matches: impl Fn(ViewportSize) -> bool,
) -> Option<ViewportSize> {
    let deadline = Instant::now() + RESIZE_SETTLE_TIMEOUT;
    loop {
        let last = read_viewport(guest).await;
        if last.is_some_and(&matches) || Instant::now() >= deadline {
            return last;
        }
        sleep(RESIZE_POLL_INTERVAL).await;
    }
}

/// Gives the window the content size at which its page has the `target` size.
///
/// A window may ignore the first resize, and what its frame and the toolbars take is known only afterwards. So it
/// measures and corrects, three times at most.
async fn resize_window_to_viewport(
    window: &Resized,
    guest: &Guest,
    target: ViewportSize,
) -> Option<ViewportSize> {
    let on_screen = match window {
        Resized::Lane(_) => None,
        Resized::PopOut(window) => Some(window.as_ref() as &dyn AppWindow),
    };
    if let Some(window) = on_screen {
        if window.is_full_screen() {
            window.leave_full_screen();
        }
        if window.is_maximized() {
            window.unmaximize();
        }
    }
    let bounded = on_screen
        .and_then(display_for_window)
        .map_or(target, |area| smaller(target, area));
    let mut measured = read_viewport(guest).await;
    if measured == Some(bounded) {
        // Setting the content to the page's size would take the toolbars off it.
        let before = window.content_size();
        if let Some(window) = on_screen {
            fit_on_display(window);
        }
        if window.content_size() == before {
            return measured;
        }
    }
    let mut goal = bounded;
    for pass in 0..RESIZE_MAX_PASSES {
        let content = window.content_size();
        let next = if pass == 0 {
            goal
        } else {
            let page = measured.unwrap_or(goal);
            ViewportSize {
                width: (content.width + (goal.width - page.width)).max(MIN_VIEWPORT_DIMENSION),
                height: (content.height + (goal.height - page.height)).max(MIN_VIEWPORT_DIMENSION),
            }
        };
        if pass > 0 && next == content {
            break;
        }
        let prior_reading = measured;
        window.resize(next);
        // The display can have taken the whole change back, and then no new layout comes.
        let content_changed = window.content_size() != content;
        measured = wait_for_viewport(guest, |size| {
            !content_changed || prior_reading.is_some_and(|prior| size != prior)
        })
        .await;
        let size = measured?;
        if let Some(reachable) = on_screen.and_then(|window| reachable_viewport(window, size)) {
            goal = smaller(bounded, reachable);
        }
        if is_within(size, goal) {
            return measured;
        }
    }
    measured
}

/// Electron's words for a page or a window that is gone.
fn destroyed() -> BodyError {
    BodyError::Other("Object has been destroyed".to_owned())
}

/// Wherever the original reads or sets the zoom, which fails once the page is gone.
fn still_there(guest: &Guest) -> Result<(), BodyError> {
    if guest.is_destroyed() {
        return Err(destroyed());
    }
    Ok(())
}

/// What the agent should know about screenshots of this layout.
fn capture_note_for(
    capture: ViewportCaptureDescription,
    surface: Option<&GuestCaptureSurface>,
    entry: &BrowserPaneEntry,
    requested_pixel_ratio: Option<f64>,
    device_pixel_ratio: f64,
) -> Option<String> {
    let mut sentences = Vec::new();
    if capture.pixels_per_css_pixel < BELOW_ONE_TO_ONE {
        let pane = surface
            .filter(|_| entry.widget_size.is_some())
            .map(current_pane_dip)
            .map_or_else(
                || " this pane".to_owned(),
                |pane| {
                    format!(
                        " this {}x{} pane",
                        js::round(pane.width),
                        js::round(pane.height)
                    )
                },
            );
        sentences.push(format!(
            "Screenshots of this viewport come back at {}x{} ({} image px per CSS px), the most{pane} can hold. \
             kangentic_browser_screenshot_element captures a region at up to 1:1, and kangentic_browser_pop_out gives \
             a real window for 1:1 captures.",
            capture.image.width,
            capture.image.height,
            js::to_fixed(capture.pixels_per_css_pixel, 2),
        ));
    }
    if requested_pixel_ratio.is_some() && device_pixel_ratio > capture.pixels_per_css_pixel + 0.01 {
        sentences.push(format!(
            "The page sees devicePixelRatio {} and loads its assets for it, but a screenshot still holds only the \
             pixels the pane has.",
            js::to_fixed(device_pixel_ratio, 2),
        ));
    }
    (!sentences.is_empty()).then(|| sentences.join(" "))
}

/// The parts a [`Viewports`] works with.
pub struct ViewportsParts {
    pub guests: Arc<Guests>,
    pub overrides: Arc<ViewportOverrides>,
    pub lanes: Arc<LaneManager>,
    pub pop_outs: Arc<dyn PopOutWindows>,
    pub places: Arc<dyn PanePlaces>,
    pub passkeys: Arc<PasskeyGuard>,
}

pub struct Viewports {
    guests: Arc<Guests>,
    overrides: Arc<ViewportOverrides>,
    lanes: Arc<LaneManager>,
    pop_outs: Arc<dyn PopOutWindows>,
    places: Arc<dyn PanePlaces>,
    passkeys: Arc<PasskeyGuard>,
}

/// What one mechanism gave a page.
struct Laid {
    measured: Option<ViewportSize>,
    window_max: Option<ViewportSize>,
}

impl Viewports {
    #[must_use]
    pub fn new(parts: ViewportsParts) -> Self {
        let ViewportsParts {
            guests,
            overrides,
            lanes,
            pop_outs,
            places,
            passkeys,
        } = parts;
        Self {
            guests,
            overrides,
            lanes,
            pop_outs,
            places,
            passkeys,
        }
    }

    fn pop_out_of(&self, entry: &BrowserPaneEntry) -> Option<(PopOutOwner, Arc<dyn PopOutWindow>)> {
        let owner = PopOutOwner {
            project_id: entry
                .project_id
                .clone()
                .filter(|project| !project.is_empty())?,
            owner_key: entry.task_id.clone(),
        };
        let window = self.pop_outs.window_for(&owner)?;
        (!window.is_destroyed()).then_some((owner, window))
    }

    /// A pane in a window of its own is still a pane, so its kind alone does not say.
    #[must_use]
    pub fn mechanism(&self, entry: &BrowserPaneEntry) -> ViewportMechanism {
        if entry.kind == BrowserSurfaceKind::Lane {
            ViewportMechanism::LaneResize
        } else if self.pop_out_of(entry).is_some() {
            ViewportMechanism::WindowResize
        } else {
            ViewportMechanism::DeviceEmulation
        }
    }

    fn live_window_of(&self, guest: &Guest) -> Option<Arc<dyn AppWindow>> {
        self.places
            .window_of(guest)
            .filter(|window| !window.is_destroyed())
    }

    fn display_of(&self, guest: &Guest) -> Option<Display> {
        match self.live_window_of(guest) {
            Some(window) => window.display(),
            None => self.places.primary_display(),
        }
    }

    /// The pane's reported size, or the whole window's before there is one.
    fn pane_widget_size(&self, guest: &Guest, entry: &BrowserPaneEntry) -> Option<ViewportSize> {
        if entry.widget_size.is_some() {
            return entry.widget_size;
        }
        let window = self.live_window_of(guest)?;
        if window.is_minimized() {
            // Its content size means nothing then. Windows says 1x1.
            return Some(window.normal_bounds().size());
        }
        Some(window.content_size())
    }

    fn host_zoom(&self, guest: &Guest) -> f64 {
        let zoom = self.places.host_zoom(guest);
        if zoom == 0.0 || zoom.is_nan() {
            1.0
        } else {
            zoom
        }
    }

    /// What limits a screenshot of this page. `None` for a hidden window, which can grow for one.
    #[must_use]
    pub fn guest_capture_surface(
        &self,
        guest: &Guest,
        entry: &BrowserPaneEntry,
    ) -> Option<GuestCaptureSurface> {
        if entry.kind == BrowserSurfaceKind::Lane {
            return None;
        }
        let widget = self.pane_widget_size(guest, entry)?;
        let scale = self.display_of(guest).map(|display| display.scale_factor);
        Some(GuestCaptureSurface {
            widget: to_size(widget, self.host_zoom(guest)),
            widget_source: if entry.widget_size.is_some() {
                WidgetSource::Reported
            } else {
                WidgetSource::Fallback
            },
            display_scale: scale.filter(|scale| *scale > 0.0).unwrap_or(1.0),
            current: None,
        })
    }

    /// The same, with the pane's size of this moment while the page has another size than its pane. The page
    /// itself cannot say then that the pane shrank.
    pub async fn capture_surface_at_capture_time(
        &self,
        guest: &Guest,
        entry: &BrowserPaneEntry,
    ) -> Option<GuestCaptureSurface> {
        let surface = self.guest_capture_surface(guest, entry)?;
        let has_live_host = || guest.page.host().is_some_and(|host| !host.is_destroyed());
        if guest.driver.device_metrics().is_none() || !has_live_host() {
            return Some(surface);
        }
        let measured = timeout(CURRENT_PANE_READ_TIMEOUT, self.places.measure_pane(guest)).await;
        let is_size = |side: f64| side.is_finite() && side > 0.0;
        let current = measured
            .ok()
            .flatten()
            .filter(|pane| is_size(pane.width) && is_size(pane.height) && has_live_host())
            .map(|pane| to_size(pane, self.host_zoom(guest)));
        Some(GuestCaptureSurface { current, ..surface })
    }

    async fn lay_out_in_window(
        &self,
        guest: &Guest,
        entry: &BrowserPaneEntry,
        target: ViewportSize,
        request: ViewportRequest,
    ) -> Result<Laid, BodyError> {
        let Some((owner, window)) = self.pop_out_of(entry) else {
            return Err(BodyError::Other(
                "The popped-out Browser window closed while its viewport was being set. Retry, and the docked pane \
                 will be used instead."
                    .to_owned(),
            ));
        };
        if request.zoom.is_none() {
            still_there(guest)?;
            guest.page.set_zoom_factor(1.0);
        }
        // The size an agent gave it is not the one the user left it at.
        let _held = self.pop_outs.suppress_bounds_save(&owner);
        let resized = Resized::PopOut(Arc::clone(&window));
        let measured = resize_window_to_viewport(&resized, guest, target).await;
        if window.is_destroyed() {
            // The original asks it for its size, too.
            return Err(destroyed());
        }
        if let Some(anchor) = request.position {
            position_window_at(window.as_ref(), anchor);
        }
        Ok(Laid {
            window_max: measured.and_then(|measured| reachable_viewport(window.as_ref(), measured)),
            measured,
        })
    }

    async fn lay_out_in_pane(
        &self,
        guest: &Guest,
        entry: &BrowserPaneEntry,
        target: ViewportSize,
        explicit_zoom: Option<f64>,
        pixel_ratio: Option<f64>,
    ) -> Result<Laid, BodyError> {
        let zoom = if let Some(zoom) = explicit_zoom {
            zoom
        } else {
            let widget = self.pane_widget_size(guest, entry).unwrap_or(target);
            let zoom = fit_zoom_for(target, widget);
            still_there(guest)?;
            guest.page.set_zoom_factor(zoom);
            zoom
        };
        // A page lays itself out at this size divided by its zoom.
        let metrics = DeviceMetrics {
            width: js::round(target.width * zoom).max(1.0),
            height: js::round(target.height * zoom).max(1.0),
            device_scale_factor: pixel_ratio.map_or(0.0, |ratio| ratio / zoom),
        };
        if !guest.driver.set_device_metrics(metrics).await {
            return Err(BodyError::Other(
                "Chromium refused the viewport override for this pane. The debugger may have been detached (opening \
                 DevTools on the pane does that)."
                    .to_owned(),
            ));
        }
        // A pane nobody can see keeps its old layout until something draws it.
        let _hold = guest.driver.hold_guest_rendering();
        let is_wide_enough = |size: ViewportSize| (size.width - target.width).abs() <= 2.0;
        Ok(Laid {
            measured: wait_for_viewport(guest, is_wide_enough).await,
            window_max: None,
        })
    }

    /// Lays the page out at a size. What the request leaves out stays, with one exception: a pane given only a
    /// width gets the height that fills it.
    ///
    /// # Errors
    /// When the page or its window is gone, or the browser refuses.
    pub async fn apply(
        &self,
        guest: &Guest,
        entry: &BrowserPaneEntry,
        request: ViewportRequest,
        owner_session_id: Option<&str>,
    ) -> Result<ApplyViewportOutcome, BodyError> {
        let existing = self.overrides.get(guest.id);
        still_there(guest)?;
        let zoom_before_this_call = guest.zoom();
        if let Some(zoom) = request.zoom {
            guest.page.set_zoom_factor(zoom.clamp(MIN_ZOOM, MAX_ZOOM));
        }
        let mechanism = self.mechanism(entry);
        let current = read_viewport(guest).await;
        let fallback = existing
            .as_ref()
            .map(|existing| existing.requested)
            .or(current);
        let width = request.width.or_else(|| fallback.map(|size| size.width));
        let width = clamp_dimension(width.unwrap_or(DEFAULT_LANE_WIDTH));
        let explicit_zoom = if request.zoom.is_some() {
            still_there(guest)?;
            Some(guest.zoom())
        } else {
            None
        };
        let fill = entry.widget_size.filter(|_| {
            mechanism == ViewportMechanism::DeviceEmulation
                && request.width.is_some()
                && request.height.is_none()
        });
        let height = fill
            .map(|widget| fill_height_for(width, widget, explicit_zoom))
            .or(request.height)
            .or_else(|| fallback.map(|size| size.height));
        let target = ViewportSize {
            width,
            height: clamp_dimension(height.unwrap_or(DEFAULT_LANE_HEIGHT)),
        };
        let pixel_ratio = request.device_scale_factor.filter(|ratio| *ratio > 0.0);

        let laid = match mechanism {
            ViewportMechanism::LaneResize => {
                let window = self.lanes.window(&entry.session_id).ok_or_else(|| {
                    BodyError::Other(
                        "This offscreen surface no longer has a window, so its viewport cannot be set. Call \
                         kangentic_browser_open_pane with a url, a purpose and a reason to bring your task's browser \
                         back."
                            .to_owned(),
                    )
                })?;
                Laid {
                    measured: resize_window_to_viewport(&Resized::Lane(window), guest, target)
                        .await,
                    window_max: None,
                }
            }
            ViewportMechanism::WindowResize => {
                self.lay_out_in_window(guest, entry, target, request)
                    .await?
            }
            ViewportMechanism::DeviceEmulation => {
                self.lay_out_in_pane(guest, entry, target, explicit_zoom, pixel_ratio)
                    .await?
            }
        };

        let viewport = laid.measured.unwrap_or(target);
        let exact = is_within(viewport, target);
        still_there(guest)?;
        let zoom = guest.zoom();
        let display = self
            .display_of(guest)
            .map(|display| display.work_area.size());
        let max_window_viewport = display.and(laid.window_max);
        let is_emulated = mechanism == ViewportMechanism::DeviceEmulation;
        let surface = is_emulated
            .then(|| self.guest_capture_surface(guest, entry))
            .flatten();
        let page_state = settled_state(guest, surface).await;
        let device_pixel_ratio = page_state.map_or(0.0, |state| state.device_pixel_ratio);

        let mut notes = Vec::new();
        let (mut visible_fraction, mut pane_height_fill) = (1.0, 1.0);
        if is_emulated {
            let pane = self.pane_widget_size(guest, entry).unwrap_or(viewport);
            (visible_fraction, pane_height_fill) = coverage(viewport, pane, zoom, entry);
            notes.extend(coverage_notes(visible_fraction, pane_height_fill, zoom));
            let surface = self.capture_surface_at_capture_time(guest, entry).await;
            let capture = page_state.map(|state| viewport_capture_of(&state, surface.as_ref()));
            notes.extend(capture.and_then(|capture| {
                capture_note_for(
                    capture,
                    surface.as_ref(),
                    entry,
                    pixel_ratio,
                    device_pixel_ratio,
                )
            }));
        } else if pixel_ratio.is_some() {
            notes.push(
                "`deviceScaleFactor` was ignored: it applies only to a docked pane. A real window renders at its \
                 display's own scale factor."
                    .to_owned(),
            );
        }
        notes.extend(
            request
                .position
                .and_then(|anchor| ignored_position_note(mechanism, anchor)),
        );
        if !exact {
            notes.push(clamped_note(target, viewport, display, max_window_viewport));
        }

        let record = ViewportOverride {
            session_id: owner_session_id.map(str::to_owned),
            mechanism,
            requested: target,
            measured: viewport,
            device_scale_factor: device_pixel_ratio,
            zoom_before: existing.map_or(zoom_before_this_call, |existing| existing.zoom_before),
            applied_at: js::to_iso_string(guest.now()),
        };
        self.overrides.remember(guest.id, record.clone());
        self.overrides.push(guest.id, Some(&record));
        Ok(ApplyViewportOutcome {
            mechanism,
            requested: target,
            viewport,
            device_scale_factor: device_pixel_ratio,
            zoom,
            display,
            max_window_viewport,
            exact,
            visible_fraction,
            pane_height_fill,
            note: (!notes.is_empty()).then(|| notes.join(" ")),
        })
    }

    /// Gives a page its own size back. A window the user can see stays as it is.
    ///
    /// # Errors
    /// When the page is gone by then.
    pub async fn clear(
        &self,
        guest: &Guest,
        entry: &BrowserPaneEntry,
    ) -> Result<ApplyViewportOutcome, BodyError> {
        let existing = self.overrides.get(guest.id);
        let mechanism = self.mechanism(entry);
        let mut settled = None;
        let mut note = None;
        let measured = match mechanism {
            ViewportMechanism::LaneResize => match self.lanes.window(&entry.session_id) {
                Some(window) => {
                    let default = ViewportSize {
                        width: DEFAULT_LANE_WIDTH,
                        height: DEFAULT_LANE_HEIGHT,
                    };
                    resize_window_to_viewport(&Resized::Lane(window), guest, default).await
                }
                None => None,
            },
            ViewportMechanism::DeviceEmulation => {
                guest.driver.clear_device_metrics().await;
                if let Some(existing) = existing {
                    still_there(guest)?;
                    guest.page.set_zoom_factor(existing.zoom_before);
                }
                settled = settled_state(guest, self.guest_capture_surface(guest, entry)).await;
                read_viewport(guest).await
            }
            ViewportMechanism::WindowResize => {
                let measured = read_viewport(guest).await;
                let size = measured.map_or_else(
                    || "?x?".to_owned(),
                    |size| format!("{}x{}", size.width, size.height),
                );
                note = Some(format!(
                    "This surface is a detached window, so nothing was resized: the window is the user's to place and \
                     is still at {size}. The override is no longer tracked. Pass a width and height to resize it, or \
                     kangentic_browser_dock to put it back in the task."
                ));
                measured
            }
        };
        self.overrides.forget(guest.id);
        self.overrides.push(guest.id, None);
        let viewport = measured.unwrap_or(ViewportSize {
            width: 0.0,
            height: 0.0,
        });
        let state = match settled {
            Some(state) => Some(state),
            None => guest.driver.page_capture_state().await,
        };
        still_there(guest)?;
        Ok(ApplyViewportOutcome {
            mechanism,
            requested: viewport,
            viewport,
            device_scale_factor: state.map_or(0.0, |state| state.device_pixel_ratio),
            zoom: guest.zoom(),
            display: self
                .display_of(guest)
                .map(|display| display.work_area.size()),
            max_window_viewport: None,
            exact: true,
            visible_fraction: 1.0,
            pane_height_fill: 1.0,
            note,
        })
    }

    /// Takes an agent's size off a page, for the user's own button or because the agent's session ended.
    pub async fn release(&self, guest: &Arc<Guest>) {
        if guest.is_destroyed() {
            self.overrides.forget(guest.id);
            return;
        }
        if guest.driver.device_metrics().is_some() {
            guest.driver.clear_device_metrics().await;
        }
        if self.overrides.forget(guest.id) {
            self.overrides.push(guest.id, None);
        }
        // The size may be all that kept the driver on a page its user took back.
        self.passkeys.let_go_of_users_page(guest);
    }

    /// A pane outlives the agent that sized it.
    pub async fn release_for_session(&self, session_id: &str) {
        for id in self.overrides.guests_of_session(session_id) {
            if let Some(guest) = self.guests.live(id) {
                self.release(&guest).await;
            } else {
                self.overrides.forget(id);
            }
        }
    }
}

async fn settled_state(
    guest: &Guest,
    surface: Option<GuestCaptureSurface>,
) -> Option<PageCaptureState> {
    // With no deadline it never fails.
    guest
        .driver
        .settled_page_state(surface, None)
        .await
        .ok()
        .flatten()
}

/// How much of the layout the pane shows, and how much of the pane's height the layout covers.
fn coverage(
    viewport: ViewportSize,
    pane: ViewportSize,
    zoom: f64,
    entry: &BrowserPaneEntry,
) -> (f64, f64) {
    let has_area = viewport.width > 0.0 && viewport.height > 0.0;
    let visible = if has_area {
        (pane.width / zoom / viewport.width)
            .min(pane.height / zoom / viewport.height)
            .min(1.0)
    } else {
        1.0
    };
    let fill = if entry.widget_size.is_some() && pane.height > 0.0 {
        (viewport.height * zoom / pane.height).min(1.0)
    } else {
        1.0
    };
    (visible, fill)
}

fn coverage_notes(visible: f64, fill: f64, zoom: f64) -> impl Iterator<Item = String> {
    let crop = (visible < 0.999).then(|| {
        format!(
            "The USER's pane shows only about {}% of this layout at zoom {}. If they need to watch, \
             kangentic_browser_pop_out gives a real window at this size.",
            js::round(visible * 100.0),
            js::to_fixed(zoom, 2),
        )
    });
    let blank = (fill < PANE_HEIGHT_FILL_NOTE_BELOW).then(|| {
        format!(
            "The layout fills only about {}% of the height of the USER's pane, and the rest is blank. Omit height to \
             fill the pane at this width, or pass reset: true when you are done.",
            js::round(fill * 100.0),
        )
    });
    crop.into_iter().chain(blank)
}

fn ignored_position_note(mechanism: ViewportMechanism, anchor: WindowAnchor) -> Option<String> {
    match mechanism {
        ViewportMechanism::WindowResize => None,
        ViewportMechanism::DeviceEmulation => Some(format!(
            "`position` was ignored: this pane is docked inside the task window, so it has no position on the display \
             of its own. Call kangentic_browser_pop_out first, then set_viewport {{ position: \"{}\" }}.",
            anchor.as_str(),
        )),
        ViewportMechanism::LaneResize => Some(
            "`position` was ignored: a lane is offscreen, so it has nowhere to be placed."
                .to_owned(),
        ),
    }
}

fn clamped_note(
    target: ViewportSize,
    viewport: ViewportSize,
    display: Option<ViewportSize>,
    max: Option<ViewportSize>,
) -> String {
    match (display, max) {
        (Some(display), Some(max)) if target.width > max.width || target.height > max.height => {
            format!(
                "A window's viewport is its display's work area ({}x{}) minus the window frame and this pane's own \
             toolbars, so the largest viewport a window on this display can have is {}x{} - which is what you got. \
             That is `maxWindowViewport` in this response. For anything larger, kangentic_browser_dock and \
             set_viewport on the docked pane: device emulation is not bounded by a monitor.",
                display.width, display.height, max.width, max.height,
            )
        }
        _ => format!(
            "The surface clamped this request to {}x{}. Measurements are against that, not the request.",
            viewport.width, viewport.height,
        ),
    }
}

#[cfg(test)]
mod tests {
    use kangentic_browser_cdp::capture_bounds::Size;
    use kangentic_port_fixtures::{Case, load};
    use kangentic_shared_types::BrowserPaneVisibility;
    use serde_json::Value;

    use super::*;

    fn cases(name: &str) -> Vec<Case> {
        load(env!("CARGO_MANIFEST_DIR"), name)
    }

    fn size(case: &Case, index: usize) -> ViewportSize {
        let size: Value = case.argument(index);
        let side = |name: &str| size[name].as_f64().unwrap_or_default();
        ViewportSize {
            width: side("width"),
            height: side("height"),
        }
    }

    #[test]
    fn works_the_sizes_out_as_the_original() {
        for case in cases("viewport-clamp") {
            case.assert_returns(&clamp_dimension(case.argument(0)));
        }
        for case in cases("viewport-fit-zoom") {
            case.assert_returns(&fit_zoom_for(size(&case, 0), size(&case, 1)));
        }
        for case in cases("viewport-fill-height") {
            case.assert_returns(&fill_height_for(
                case.argument(0),
                size(&case, 1),
                case.argument(2),
            ));
        }
        for case in cases("viewport-is-within") {
            case.assert_returns(&is_within(size(&case, 0), size(&case, 1)));
        }
    }

    #[test]
    fn words_the_note_on_screenshots_as_the_original() {
        let to_size = |value: &Value| {
            Some(Size {
                width: value["width"].as_f64()?,
                height: value["height"].as_f64()?,
            })
        };
        for case in cases("viewport-capture-note") {
            let [capture, surface, entry]: [Value; 3] = [0, 1, 2].map(|index| case.argument(index));
            let capture = to_size(&capture["image"]).map(|image| ViewportCaptureDescription {
                image,
                pixels_per_css_pixel: capture["pixelsPerCssPixel"].as_f64().unwrap_or_default(),
            });
            let surface = to_size(&surface["widget"]).map(|widget| GuestCaptureSurface {
                widget,
                widget_source: WidgetSource::Reported,
                display_scale: 1.0,
                current: to_size(&surface["current"]),
            });
            let entry = BrowserPaneEntry {
                session_id: String::new(),
                owner_session_id: None,
                task_id: String::new(),
                project_id: None,
                guest: 1,
                url: None,
                registered_at: 0,
                last_used_at: 0,
                kind: BrowserSurfaceKind::Pane,
                widget_size: to_size(&entry["widgetSize"]).map(|size| ViewportSize {
                    width: size.width,
                    height: size.height,
                }),
                visibility: BrowserPaneVisibility::Showing,
                moves: 0,
            };
            case.assert_returns(&capture.and_then(|capture| {
                capture_note_for(
                    capture,
                    surface.as_ref(),
                    &entry,
                    case.argument(3),
                    case.argument(4),
                )
            }));
        }
    }
}
