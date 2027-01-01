//! `browser-tools.ts`: an agent drives the Browser pane of its own task.
//!
//! Every call that drives a page goes through [`PaneDriver::with_guest`], and says how far it reaches with a
//! [`DriveTier`]. A target is always looked for in the caller's own project. These tools take no `project`,
//! and get no resolver that could find another one.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use jiff::Timestamp;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_browser_cdp::capture_bounds::Point;
use kangentic_browser_cdp::key_combo::parse_key_combo;
use kangentic_browser_cdp::page_read::{PageNotAnsweringError, ReadDeadline, answered_before};
use kangentic_browser_cdp::selector::{QueryAllFields, SelectorMatch};
use kangentic_browser_cdp::{
    BoxModel, ClickButton, CommandError, DEFAULT_INLINE_BYTE_CEILING, DialogResponse, DriverError,
    ElementScreenshot, ImageFormat, KeyPress, Screenshot, ScreenshotImage, ScreenshotOptions,
    SelectChoice, SelectOutcome, start,
};
use kangentic_browser_sessions::drive::dev_server_error::{
    describe_dev_server_error, detect_dev_server_error,
};
use kangentic_browser_sessions::drive::drive_queue::GUEST_DRIVE_WAIT_TIMEOUT;
use kangentic_browser_sessions::drive::engine::BrowserEngine;
use kangentic_browser_sessions::drive::navigation::{navigate_guest, validate_navigation_url};
use kangentic_browser_sessions::drive::pane_driver::{
    BodyError, DriveRefusal, DriveRequest, DriveTier, PaneDriver,
};
use kangentic_browser_sessions::drive::targets::TargetSelector;
use kangentic_browser_sessions::drive::throttle::{
    MAX_CPU_SLOWDOWN, MAX_NETWORK_KBPS, MAX_NETWORK_LATENCY_MS, MAX_REQUEST_HOLD_MS,
    MAX_REQUEST_HOLD_RULES, ThrottleRequest, Throttles, describe_throttle,
};
use kangentic_browser_sessions::drive::viewport::{
    MAX_VIEWPORT_DIMENSION, MIN_VIEWPORT_DIMENSION, ViewportRequest, Viewports, WindowAnchor,
};
use kangentic_browser_sessions::pane::pane_detach::{
    DetachPaneData, DetachPaneInput, PaneDetacher,
};
use kangentic_browser_sessions::pane::pane_opener::{
    ClosePaneInput, OpenPaneInput, PaneCaller, PaneOpener,
};
use kangentic_browser_sessions::registry::guests::Guest;
use kangentic_browser_sessions::registry::surface_reach::{
    caller_may_reach_surface, surface_is_listed_for,
};
use kangentic_browser_sessions::registry::{BrowserPaneEntry, PaneRegistry};
use kangentic_mcp_server::{ToolCall, ToolResult};
use kangentic_shared_domain::browser::ResolvedBrowserAutomationConfig;
use kangentic_shared_domain::js::{compare_units, to_iso_string};
use kangentic_shared_types::{BrowserPaneOpenPurpose, Number, ValueLocation};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::runtime::Handle;
use tokio::time::{Instant, sleep, timeout_at};

use crate::error::ToolError;
use crate::js::filled;
use crate::request::caller_task::CallerSessions;
use crate::request::tool_result::{
    as_json, driver_tool_result, error_tool_result, screenshot_tool_result,
};
use crate::request::toolbox::Answer;
use crate::tools::browser_capture_file::{
    CaptureCopy, CaptureFileFields, CapturePrefix, Captures, evaluated_value_text,
};

mod definitions;

pub use definitions::{PANE_FREE_NOTE, PANE_LOCK_NOTE, register};

/// The longest one call waits, because a client gives up on a call that takes longer.
const WAIT_MAX_TIMEOUT_MS: u32 = 45_000;
const WAIT_DEFAULT_TIMEOUT_MS: f64 = 30_000.0;
const WAIT_DEFAULT_INTERVAL_MS: f64 = 250.0;
const HISTORY_NAVIGATE_TIMEOUT: Duration = Duration::from_secs(3);
/// `Number.MAX_SAFE_INTEGER`
const NO_CEILING: u64 = 9_007_199_254_740_991;
const DEFAULT_SCREENSHOT_QUALITY: i64 = 80;

const IMPLICIT_COORD_SPACE_WARNING: &str = "x and y were read as viewport CSS pixels because coordSpace was not \
    passed. If they came from a kangentic_browser_screenshot, pass coordSpace: \"image\" when that screenshot \
    reported scale 1, or divide them by its pixelsPerCssPixel and pass viewport coordinates when its scale was \
    below 1. Pass coordSpace: \"viewport\" to say these are viewport coordinates and silence this warning.";

/// Which way to go through the pages a pane has shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HistoryDirection {
    Back,
    Forward,
}

impl HistoryDirection {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Back => "back",
            Self::Forward => "forward",
        }
    }
}

/// The pages a pane has shown, as its browser keeps them.
pub trait PageHistory: Send + Sync {
    fn can_go(&self, guest: &Guest, direction: HistoryDirection) -> bool;
    /// Starts to go there.
    fn go(&self, guest: &Guest, direction: HistoryDirection);
}

/// What the browser tools of one caller work with.
pub struct BrowserToolParts {
    pub registry: Arc<PaneRegistry>,
    pub driver: Arc<PaneDriver>,
    pub viewports: Arc<Viewports>,
    pub throttles: Arc<Throttles>,
    pub opener: Arc<PaneOpener>,
    pub detacher: Arc<PaneDetacher>,
    pub history: Arc<dyn PageHistory>,
    /// Asked only when an answer names it.
    pub engine: fn() -> BrowserEngine,
    /// The settings, read at each call.
    pub config: Arc<dyn Fn() -> ResolvedBrowserAutomationConfig + Send + Sync>,
    pub sessions: Option<Arc<dyn CallerSessions>>,
    pub captures: Captures,
    pub clock: Arc<dyn Clock>,
    pub platform: Platform,
    pub project_id: String,
    pub caller_session_id: Option<String>,
    /// Whose pane the caller drives: [`caller_browser_owner`](crate::request::caller_task::caller_browser_owner).
    pub caller_owner: Option<String>,
}

#[derive(Clone)]
pub struct BrowserTools(Arc<BrowserToolParts>, DriverNote);

/// What the driver says to the agent beside the answer of one call. A call that drives the page more than once says
/// it once.
type DriverNote = Arc<OnceLock<&'static str>>;

/// The page a call names. Naming none means the caller's own.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Target {
    session_id: Option<String>,
    task_id: Option<String>,
}

/// Why the work of a call stopped.
enum Stop {
    /// The page has not got what the call asks for. That is an answer and no failure of the driver.
    Refused(DriveRefusal),
    Failed(BodyError),
}

impl From<DriveRefusal> for Stop {
    fn from(refusal: DriveRefusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<BodyError> for Stop {
    fn from(error: BodyError) -> Self {
        Self::Failed(error)
    }
}

impl From<DriverError> for Stop {
    fn from(error: DriverError) -> Self {
        Self::Failed(error.into())
    }
}

impl From<CommandError> for Stop {
    fn from(error: CommandError) -> Self {
        DriverError::from(error).into()
    }
}

impl From<PageNotAnsweringError> for Stop {
    fn from(error: PageNotAnsweringError) -> Self {
        DriverError::from(error).into()
    }
}

fn no_match(selector: &str) -> DriveRefusal {
    DriveRefusal::new(
        "selector-not-found",
        format!("No element matched {selector}."),
    )
}

fn done() -> Value {
    json!({ "ok": true })
}

/// Unless a call says otherwise, a selector that matches more than one visible element does nothing.
fn which(strict: Option<bool>) -> SelectorMatch {
    if strict == Some(false) {
        SelectorMatch::First
    } else {
        SelectorMatch::Only
    }
}

fn answer<Data: Serialize>(outcome: Result<Data, DriveRefusal>) -> ToolResult {
    match outcome {
        Ok(data) => driver_tool_result(&data),
        Err(refusal) => error_tool_result(&refusal),
    }
}

/// An answer that names an address, which is one of the user's computer.
fn local_answer(outcome: Result<Value, DriveRefusal>) -> ToolResult {
    answer(outcome.map(|mut data| {
        data["location"] = json!(ValueLocation::Local);
        data
    }))
}

fn save_failed(subject: &str, error: &ToolError) -> ToolResult {
    error_tool_result(&DriveRefusal::new(
        "save-failed",
        format!("{subject} could not be written: {error}"),
    ))
}

/// The last `count` of them.
fn newest<Entry>(mut entries: Vec<Entry>, count: Option<Number>, default: usize) -> Vec<Entry> {
    let count = count.map_or(default, |count| count.get() as usize);
    entries.split_off(entries.len().saturating_sub(count))
}

fn is_given(text: Option<&String>) -> bool {
    text.is_some_and(|text| !text.is_empty())
}

/// Why a throttle cannot be set, or `None` when it can. The tool's schema checks the same limits.
#[must_use]
pub fn invalid_throttle_input(input: &ThrottleRequest) -> Option<String> {
    let in_range =
        |value: f64, low: f64, high: f64| value.is_finite() && value >= low && value <= high;
    let shown = |value: f64| Number::new(value).to_string();
    if let Some(latency) = input.latency_ms
        && !in_range(latency, 0.0, MAX_NETWORK_LATENCY_MS)
    {
        return Some(format!(
            "latencyMs must be between 0 and {MAX_NETWORK_LATENCY_MS}. Got {}.",
            shown(latency)
        ));
    }
    for (name, value) in [
        ("downloadKbps", input.download_kbps),
        ("uploadKbps", input.upload_kbps),
    ] {
        if let Some(value) = value
            && !(in_range(value, 0.0, MAX_NETWORK_KBPS) && value > 0.0)
        {
            return Some(format!(
                "{name} must be above 0 and at most {MAX_NETWORK_KBPS}. Got {}. Pass network: \"none\" to lift \
                the limit.",
                shown(value)
            ));
        }
    }
    if let Some(slowdown) = input.cpu_slowdown
        && !in_range(slowdown, 1.0, MAX_CPU_SLOWDOWN)
    {
        return Some(format!(
            "cpuSlowdown must be between 1 and {MAX_CPU_SLOWDOWN}. Got {}.",
            shown(slowdown)
        ));
    }
    let delays = input.delays.as_deref().unwrap_or_default();
    if delays.len() > MAX_REQUEST_HOLD_RULES {
        return Some(format!(
            "delays takes at most {MAX_REQUEST_HOLD_RULES} entries. Got {}.",
            delays.len()
        ));
    }
    delays.iter().find_map(|delay| {
        if delay.url_contains.is_empty() {
            return Some("Each delay needs a non-empty urlContains.".to_owned());
        }
        let is_valid =
            delay.delay_ms.fract() == 0.0 && in_range(delay.delay_ms, 1.0, MAX_REQUEST_HOLD_MS);
        (!is_valid).then(|| {
            format!(
                "delayMs must be a whole number of ms between 1 and {MAX_REQUEST_HOLD_MS}. Got {}.",
                shown(delay.delay_ms)
            )
        })
    })
}

/// Why a page cannot be laid out at a size, or `None` when it can. The tool's schema checks the same limits.
fn invalid_viewport_input(width: Option<f64>, height: Option<f64>) -> Option<String> {
    let limits = MIN_VIEWPORT_DIMENSION..=MAX_VIEWPORT_DIMENSION;
    [("width", width), ("height", height)]
        .into_iter()
        .find_map(|(name, value)| {
            let value = value.filter(|value| !limits.contains(value))?;
            Some(format!(
                "{name} must be a whole number of CSS pixels between {MIN_VIEWPORT_DIMENSION} and \
                {MAX_VIEWPORT_DIMENSION}. Got {}.",
                Number::new(value)
            ))
        })
}

/// The smallest rectangle around an element's content, or `null` when it has none.
fn content_rectangle(model: Option<&BoxModel>) -> Value {
    let Some(corners) = model
        .map(|model| &model.content)
        .filter(|corners| corners.len() >= 8)
    else {
        return Value::Null;
    };
    let span = |first: usize| {
        let along = corners[..8].iter().skip(first).step_by(2).copied();
        let low = along.clone().fold(f64::INFINITY, f64::min);
        (low, along.fold(f64::NEG_INFINITY, f64::max) - low)
    };
    let ((x, width), (y, height)) = (span(0), span(1));
    as_json(&json!({ "x": x, "y": y, "width": width, "height": height }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListPanes {
    include_other_projects: Option<bool>,
}

#[derive(Deserialize)]
struct OpenPane {
    url: Option<String>,
    purpose: BrowserPaneOpenPurpose,
    reason: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClosePane {
    #[serde(flatten)]
    target: Target,
    all: Option<bool>,
    include_other_projects: Option<bool>,
}

#[derive(Deserialize)]
struct Navigate {
    #[serde(flatten)]
    target: Target,
    url: String,
}

/// How a picture is wanted, for both screenshots.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Picture {
    format: Option<ImageFormat>,
    quality: Option<Number>,
    max_bytes: Option<Number>,
    save_to_file: Option<bool>,
}

impl Picture {
    fn is_saved(&self) -> bool {
        self.save_to_file == Some(true)
    }

    /// The surface is measured when the picture is taken.
    fn options(&self, default_format: ImageFormat) -> ScreenshotOptions {
        ScreenshotOptions {
            surface: None,
            format: self.format.unwrap_or(default_format),
            quality: self.quality.map(|quality| quality.get() as i64),
            max_bytes: self
                .max_bytes
                .filter(|_| !self.is_saved())
                .map(|most| most.get() as u64),
            inline_ceiling: if self.is_saved() {
                NO_CEILING
            } else {
                DEFAULT_INLINE_BYTE_CEILING
            },
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TakeScreenshot {
    #[serde(flatten)]
    target: Target,
    full_page: Option<bool>,
    #[serde(flatten)]
    picture: Picture,
}

#[derive(Deserialize)]
struct ScreenshotElement {
    #[serde(flatten)]
    target: Target,
    selector: String,
    #[serde(flatten)]
    picture: Picture,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueryDom {
    #[serde(flatten)]
    target: Target,
    selector: String,
    include_box: Option<bool>,
    save_to_file: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QueryAll {
    #[serde(flatten)]
    target: Target,
    selector: String,
    include_html: Option<bool>,
    limit: Option<Number>,
}

/// A call that names one element, and maybe whether it must be the only one.
#[derive(Deserialize)]
struct OneElement {
    #[serde(flatten)]
    target: Target,
    selector: String,
    strict: Option<bool>,
}

#[derive(Deserialize)]
struct Console {
    #[serde(flatten)]
    target: Target,
    since: Option<String>,
    level: Option<String>,
    limit: Option<Number>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wait {
    #[serde(flatten)]
    target: Target,
    selector: Option<String>,
    dom_text: Option<String>,
    timeout_ms: Option<Number>,
    interval_ms: Option<Number>,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum CoordSpace {
    Viewport,
    Image,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Click {
    #[serde(flatten)]
    target: Target,
    selector: Option<String>,
    x: Option<f64>,
    y: Option<f64>,
    coord_space: Option<CoordSpace>,
    button: Option<ClickButton>,
    strict: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TypeText {
    #[serde(flatten)]
    target: Target,
    text: String,
    selector: Option<String>,
    clear_first: Option<bool>,
    strict: Option<bool>,
}

#[derive(Deserialize)]
struct Keypress {
    #[serde(flatten)]
    target: Target,
    keys: String,
    selector: Option<String>,
    strict: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Drag {
    #[serde(flatten)]
    target: Target,
    from_selector: String,
    to_selector: String,
    steps: Option<Number>,
    strict: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Scroll {
    #[serde(flatten)]
    target: Target,
    delta_y: Option<f64>,
    delta_x: Option<f64>,
    selector: Option<String>,
    strict: Option<bool>,
}

#[derive(Deserialize)]
struct SelectOption {
    #[serde(flatten)]
    target: Target,
    selector: String,
    value: Option<String>,
    label: Option<String>,
    index: Option<Number>,
    strict: Option<bool>,
}

#[derive(Deserialize)]
struct DropFiles {
    #[serde(flatten)]
    target: Target,
    selector: String,
    paths: Vec<String>,
    strict: Option<bool>,
}

#[derive(Deserialize)]
struct History {
    #[serde(flatten)]
    target: Target,
    direction: HistoryDirection,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Network {
    #[serde(flatten)]
    target: Target,
    limit: Option<Number>,
    url_contains: Option<String>,
    failed_only: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HandleDialog {
    #[serde(flatten)]
    target: Target,
    accept: Option<bool>,
    prompt_text: Option<String>,
    persist: Option<bool>,
}

/// What a viewport and a throttle have in common: one call that also takes back what others set.
#[derive(Deserialize)]
struct Reset {
    #[serde(flatten)]
    target: Target,
    reset: Option<bool>,
}

#[derive(Deserialize)]
struct PopOut {
    width: Option<f64>,
    height: Option<f64>,
    maximized: Option<bool>,
    position: Option<WindowAnchor>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Evaluate {
    #[serde(flatten)]
    target: Target,
    expression: String,
    save_to_file: Option<bool>,
}

impl BrowserTools {
    #[must_use]
    pub fn new(parts: BrowserToolParts) -> Self {
        Self(Arc::new(parts), DriverNote::default())
    }

    /// The tools with a note of their own, for one call.
    fn for_one_call(&self) -> (Self, DriverNote) {
        let note = DriverNote::default();
        (Self(Arc::clone(&self.0), Arc::clone(&note)), note)
    }

    fn tell(&self, note: Option<&'static str>) {
        if let Some(note) = note {
            // The driver has one note, so a second one says the same.
            let _ = self.1.set(note);
        }
    }

    fn config(&self) -> ResolvedBrowserAutomationConfig {
        (self.0.config)()
    }

    /// Runs `body` on the page a call names, with the settings as they are now.
    async fn drive<Output, Work>(
        &self,
        capability: DriveTier,
        target: Target,
        body: impl FnOnce(Arc<Guest>, BrowserPaneEntry) -> Work + Send + 'static,
    ) -> Result<Output, DriveRefusal>
    where
        Output: Send + 'static,
        Work: Future<Output = Result<Output, Stop>> + Send + 'static,
    {
        self.drive_with(capability, target, self.config(), None, body)
            .await
    }

    async fn drive_with<Output, Work>(
        &self,
        capability: DriveTier,
        target: Target,
        config: ResolvedBrowserAutomationConfig,
        lock_wait: Option<Duration>,
        body: impl FnOnce(Arc<Guest>, BrowserPaneEntry) -> Work + Send + 'static,
    ) -> Result<Output, DriveRefusal>
    where
        Output: Send + 'static,
        Work: Future<Output = Result<Output, Stop>> + Send + 'static,
    {
        let request = DriveRequest {
            selector: TargetSelector {
                session_id: target.session_id,
                task_id: target.task_id,
                project_id: Some(self.0.project_id.clone()),
                caller_session_id: self.0.caller_session_id.clone(),
                caller_task_id: self.0.caller_owner.clone(),
            },
            capability,
            config,
            lock_wait,
        };
        let work = |guest, entry| {
            let work = body(guest, entry);
            async move {
                match work.await {
                    Ok(output) => Ok(Ok(output)),
                    Err(Stop::Refused(refusal)) => Ok(Err(refusal)),
                    Err(Stop::Failed(error)) => Err(error),
                }
            }
        };
        let driven = self.0.driver.with_guest(request, work).await?;
        self.tell(driven.note);
        driven.data
    }

    fn pane_caller(&self) -> PaneCaller {
        PaneCaller {
            project_id: self.0.project_id.clone(),
            session_id: self.0.caller_session_id.clone(),
            task_id: self.0.caller_owner.clone(),
            capability: DriveTier::Navigate,
            config: self.config(),
        }
    }

    async fn list_panes(self, call: ToolCall) -> Answer {
        let input: ListPanes = call.parse()?;
        let project_id = &self.0.project_id;
        let caller = self.0.caller_owner.as_deref();
        let scoped = self.0.registry.list_for_project(project_id, caller);
        let listed = if input.include_other_projects == Some(true) {
            self.0.registry.list()
        } else {
            scoped.panes
        };
        let panes = listed
            .iter()
            .filter(|pane| surface_is_listed_for(caller, &pane.task_id))
            .map(|pane| {
                let slot = filled(pane.command_terminal_slot.as_deref())
                    .zip(filled(pane.project_id.as_deref()));
                let sessions = self.0.sessions.as_ref();
                let name = slot.zip(sessions).and_then(|((slot, project), sessions)| {
                    sessions.command_terminal_name(project, slot)
                });
                let is_same_project = pane.project_id.as_ref() == Some(project_id);
                let mut listed = as_json(pane);
                listed["commandTerminalName"] = json!(name);
                listed["sameProject"] = json!(is_same_project);
                listed["driveable"] =
                    json!(is_same_project && caller_may_reach_surface(caller, &pane.task_id));
                listed
            });
        let panes: Vec<Value> = panes.collect();
        let mut result = driver_tool_result(&json!({
            "automationEnabled": self.config().enabled,
            "projectId": project_id,
            "location": ValueLocation::Local,
            "panes": panes,
            "otherProjectPaneCount": scoped.other_project_pane_count,
            "unknownProjectPaneCount": scoped.unknown_project_pane_count,
            "engine": (self.0.engine)(),
        }));
        if let Some(structured) = &mut result.structured {
            structured.insert("items".to_owned(), panes.into());
        }
        Ok(result)
    }

    async fn open_pane(self, call: ToolCall) -> Answer {
        let input: OpenPane = call.parse()?;
        let opened = self.0.opener.open(OpenPaneInput {
            caller: self.pane_caller(),
            url: input.url,
            purpose: input.purpose,
            reason: input.reason,
            for_capture: false,
        });
        Ok(local_answer(opened.await.map(|opened| {
            self.tell(opened.driver_note);
            let mut opened = as_json(&opened);
            opened["engine"] = json!((self.0.engine)());
            opened
        })))
    }

    async fn close_pane(self, call: ToolCall) -> Answer {
        let input: ClosePane = call.parse()?;
        let closed = self.0.opener.close(ClosePaneInput {
            project_id: self.0.project_id.clone(),
            caller_session_id: self.0.caller_session_id.clone(),
            caller_task_id: self.0.caller_owner.clone(),
            session_id: input.target.session_id,
            task_id: input.target.task_id,
            all: input.all == Some(true),
            include_other_projects: input.include_other_projects == Some(true),
            config: self.config(),
        });
        Ok(answer(closed.await))
    }

    async fn navigate(self, call: ToolCall) -> Answer {
        let input: Navigate = call.parse()?;
        let config = self.config();
        let url = match validate_navigation_url(&input.url, &config) {
            Ok(url) => url,
            Err(refusal) => return Ok(error_tool_result(&refusal)),
        };
        let navigated = self.drive_with(
            DriveTier::Navigate,
            input.target,
            config,
            None,
            |guest, _| async move {
                navigate_guest(&guest, &url).await?;
                Ok(json!({ "ok": true, "url": url }))
            },
        );
        Ok(local_answer(navigated.await))
    }

    /// Hands a picture to the agent: in the answer, or in a file when it asked for one or the picture is large.
    async fn hand_over(&self, shot: Screenshot, is_saved: bool, prefix: CapturePrefix) -> Answer {
        let captures = &self.0.captures;
        let is_inline = matches!(shot.image, ScreenshotImage::Inline { .. });
        if is_saved && is_inline {
            return Ok(match captures.save_screenshot(prefix, shot).await {
                Ok(saved) => screenshot_tool_result(saved, None),
                Err(error) => save_failed("The screenshot", &error),
            });
        }
        let (shot, copy) = captures.copy_and_name(prefix, shot).await?;
        Ok(screenshot_tool_result(shot.into(), copy.as_ref()))
    }

    async fn screenshot(self, call: ToolCall) -> Answer {
        let input: TakeScreenshot = call.parse()?;
        let is_saved = input.picture.is_saved();
        let mut options = input.picture.options(ImageFormat::Jpeg);
        if options.quality.is_none() && options.format == ImageFormat::Jpeg {
            options.quality = Some(DEFAULT_SCREENSHOT_QUALITY);
        }
        let is_full_page = input.full_page == Some(true);
        let viewports = Arc::clone(&self.0.viewports);
        let shot = self.drive(
            DriveTier::Observe,
            input.target,
            move |guest, entry| async move {
                let driver = guest.driver.clone();
                let detecting = start(&Handle::current(), async move {
                    detect_dev_server_error(&driver).await
                });
                if let Some(error) = answered_before(ReadDeadline::from_now(), detecting).await? {
                    return Err(DriveRefusal::new(
                        "dev-server-error",
                        describe_dev_server_error(&error),
                    )
                    .into());
                }
                options.surface = viewports
                    .capture_surface_at_capture_time(&guest, &entry)
                    .await;
                let shot = guest.driver.screenshot(is_full_page, options).await?;
                let missing = || {
                    DriveRefusal::new(
                        "screenshot-failed",
                        "Page.captureScreenshot returned no data.",
                    )
                };
                Ok(shot.ok_or_else(missing)?)
            },
        );
        match shot.await {
            Ok(shot) => {
                self.hand_over(shot, is_saved, CapturePrefix::Screenshot)
                    .await
            }
            Err(refusal) => Ok(error_tool_result(&refusal)),
        }
    }

    async fn screenshot_element(self, call: ToolCall) -> Answer {
        let input: ScreenshotElement = call.parse()?;
        let is_saved = input.picture.is_saved();
        let mut options = input.picture.options(ImageFormat::Png);
        let (viewports, selector) = (Arc::clone(&self.0.viewports), input.selector);
        let shot = self.drive(
            DriveTier::Observe,
            input.target,
            move |guest, entry| async move {
                options.surface = viewports
                    .capture_surface_at_capture_time(&guest, &entry)
                    .await;
                match guest.driver.screenshot_element(&selector, options).await? {
                    ElementScreenshot::Taken(shot) => Ok(*shot),
                    ElementScreenshot::NoImage => {
                        let detail = "Element clip capture returned no data.";
                        Err(DriveRefusal::new("screenshot-failed", detail).into())
                    }
                    ElementScreenshot::SelectorNotFound => Err(no_match(&selector).into()),
                }
            },
        );
        match shot.await {
            Ok(shot) => self.hand_over(shot, is_saved, CapturePrefix::Element).await,
            Err(refusal) => Ok(error_tool_result(&refusal)),
        }
    }

    /// Writes what a call found to a file, and answers `facts` with where it is.
    async fn save(
        &self,
        subject: &str,
        prefix: CapturePrefix,
        extension: &'static str,
        text: String,
        mut facts: Map<String, Value>,
    ) -> ToolResult {
        match self
            .0
            .captures
            .save(prefix, extension, text.into_bytes())
            .await
        {
            Ok(delivered) => {
                if let Value::Object(file) = json!(CaptureFileFields::from(delivered)) {
                    facts.extend(file);
                }
                driver_tool_result(&facts)
            }
            Err(error) => save_failed(subject, &error),
        }
    }

    async fn query_dom(self, call: ToolCall) -> Answer {
        let input: QueryDom = call.parse()?;
        let (selector, has_box) = (input.selector.clone(), input.include_box == Some(true));
        let found = self.drive(
            DriveTier::Observe,
            input.target,
            move |guest, _| async move {
                let html = guest.driver.outer_html(&selector).await?;
                let html = html.ok_or_else(|| no_match(&selector))?;
                let bounds = if has_box {
                    let model = guest.driver.bounding_box(&selector).await?;
                    Some(content_rectangle(model.as_ref()))
                } else {
                    None
                };
                Ok((html, bounds))
            },
        );
        let (html, bounds) = match found.await {
            Ok(found) => found,
            Err(refusal) => return Ok(error_tool_result(&refusal)),
        };
        let mut facts = Map::from_iter([("selector".to_owned(), Value::from(input.selector))]);
        let is_saved = input.save_to_file == Some(true);
        if !is_saved {
            facts.insert("outerHTML".to_owned(), html.as_str().into());
        }
        if let Some(bounds) = bounds {
            facts.insert("box".to_owned(), bounds);
        }
        if !is_saved {
            return Ok(driver_tool_result(&facts));
        }
        Ok(self
            .save("The HTML", CapturePrefix::Dom, "html", html, facts)
            .await)
    }

    async fn query_all(self, call: ToolCall) -> Answer {
        let input: QueryAll = call.parse()?;
        let fields = QueryAllFields {
            include_html: input.include_html == Some(true),
            include_attributes: true,
            limit: input.limit.map_or(100, |limit| limit.get() as u32),
            html_max_chars: 1024,
        };
        let selector = input.selector;
        let found = self.drive(
            DriveTier::Observe,
            input.target,
            move |guest, _| async move {
                let found = guest.driver.query_all(&selector, &fields).await;
                let found = found
                    .map_err(|error| DriveRefusal::new("evaluate-failed", error.to_string()))?;
                if found.is_null() {
                    return Err(
                        DriveRefusal::new("query-failed", "query-all returned no result.").into(),
                    );
                }
                Ok(found)
            },
        );
        Ok(answer(found.await))
    }

    async fn bounding_box(self, call: ToolCall) -> Answer {
        let OneElement {
            target, selector, ..
        } = call.parse()?;
        let measured = self.drive(DriveTier::Observe, target, |guest, _| async move {
            let model = guest.driver.bounding_box(&selector).await?;
            let model = model.ok_or_else(|| no_match(&selector))?;
            let mut measured = Map::from_iter([("selector".to_owned(), Value::from(selector))]);
            if let Value::Object(model) = json!(model) {
                measured.extend(model);
            }
            Ok(measured)
        });
        Ok(answer(measured.await))
    }

    async fn console(self, call: ToolCall) -> Answer {
        let input: Console = call.parse()?;
        let since = input.since.filter(|since| !since.is_empty());
        let level = input.level.filter(|level| level != "all");
        let entries = self.drive(
            DriveTier::Observe,
            input.target,
            move |guest, _| async move {
                let mut entries = guest.driver.console_entries();
                entries.retain(|entry| {
                    // The original compares the texts, so a time that is no ISO text hides or shows them all.
                    let is_late_enough = since
                        .as_ref()
                        .is_none_or(|since| compare_units(&to_iso_string(entry.ts), since).is_ge());
                    is_late_enough
                        && level
                            .as_ref()
                            .is_none_or(|level| json!(entry.level) == **level)
                });
                Ok(newest(entries, input.limit, 100))
            },
        );
        Ok(answer(entries.await))
    }

    /// Looks once whether the page shows what a call waits for. `None` when the page was still busy at the end.
    async fn poll(
        &self,
        target: Target,
        selector: Option<String>,
        text: Option<String>,
        lock_wait: Duration,
    ) -> Result<Option<String>, DriveRefusal> {
        let deadline = Instant::now() + lock_wait;
        let has_started = Arc::new(AtomicBool::new(false));
        let (started, clock) = (Arc::clone(&has_started), Arc::clone(&self.0.clock));
        let body = move |guest: Arc<Guest>, _| async move {
            started.store(true, Ordering::SeqCst);
            let read = guest
                .driver
                .outer_html(selector.as_deref().unwrap_or("body"));
            // A deadline already past still gives an answer in hand its chance.
            let deadline = deadline.max(Instant::now() + Duration::from_millis(1));
            let html = match timeout_at(deadline, read).await {
                Ok(html) => html?,
                Err(_) => None,
            };
            let is_there = html.is_some_and(|html| text.is_none_or(|text| html.contains(&text)));
            let now = Timestamp::from_millisecond(clock.now_ms()).unwrap_or_default();
            Ok(is_there.then(|| to_iso_string(now)))
        };
        let polled = self.drive_with(
            DriveTier::Observe,
            target,
            self.config(),
            Some(lock_wait),
            body,
        );
        match polled.await {
            // The queue times the work too, so at its end it says so of the very read that got no answer. A page too
            // busy to be made ready for the read is the same thing one step earlier.
            Err(refusal)
                if refusal.kind == "page-not-answering"
                    || (refusal.kind == "pane-busy" && has_started.load(Ordering::SeqCst)) =>
            {
                Ok(None)
            }
            polled => polled,
        }
    }

    async fn wait(self, call: ToolCall) -> Answer {
        let input: Wait = call.parse()?;
        if !is_given(input.selector.as_ref()) && !is_given(input.dom_text.as_ref()) {
            return Ok(error_tool_result(&DriveRefusal::new(
                "missing-condition",
                "Provide a selector or domText to wait for.",
            )));
        }
        let text = input.dom_text.filter(|text| !text.is_empty());
        let longest = input
            .timeout_ms
            .map_or(WAIT_DEFAULT_TIMEOUT_MS, Number::get);
        let interval = input
            .interval_ms
            .map_or(WAIT_DEFAULT_INTERVAL_MS, Number::get);
        let interval = Duration::from_millis(interval as u64);
        let deadline = Instant::now() + Duration::from_millis(longest as u64);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let lock_wait = left
                .max(Duration::from_millis(1))
                .min(GUEST_DRIVE_WAIT_TIMEOUT);
            let polled = self.poll(
                input.target.clone(),
                input.selector.clone(),
                text.clone(),
                lock_wait,
            );
            match polled.await {
                Err(refusal) => return Ok(error_tool_result(&refusal)),
                Ok(Some(matched_at)) => {
                    let matched = json!({ "matched": true, "matchedAt": matched_at });
                    return Ok(driver_tool_result(&matched));
                }
                Ok(None) => {}
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                let missed = json!({ "matched": false, "timedOutAfterMs": longest });
                return Ok(driver_tool_result(&missed));
            }
            sleep(interval.min(left)).await;
        }
    }

    async fn click(self, call: ToolCall) -> Answer {
        let input: Click = call.parse()?;
        let button = input.button.unwrap_or_default();
        let which = which(input.strict);
        let viewports = Arc::clone(&self.0.viewports);
        let clicked = self.drive(
            DriveTier::Interact,
            input.target,
            move |guest, entry| async move {
                let mut clicked = done();
                if button != ClickButton::Left {
                    clicked["button"] = json!(button);
                }
                if let Some(selector) = input.selector {
                    if !guest.driver.click(&selector, which, button).await? {
                        return Err(no_match(&selector).into());
                    }
                    return Ok(clicked);
                }
                let (Some(mut x), Some(mut y)) = (input.x, input.y) else {
                    let detail = "Provide either selector or both x and y.";
                    return Err(DriveRefusal::new("missing-target", detail).into());
                };
                if input.coord_space == Some(CoordSpace::Image) {
                    let surface = viewports.capture_surface_at_capture_time(&guest, &entry).await;
                    let density = match guest.driver.describe_viewport_capture(surface).await {
                        Some(capture) => Some(capture.pixels_per_css_pixel),
                        None => {
                            let metrics = guest.driver.layout_metrics().await;
                            metrics.map(|metrics| metrics.device_scale_factor)
                        }
                    };
                    let Some(density) = density.filter(|density| *density != 0.0 && !density.is_nan()) else {
                        let detail =
                            "Could not read the screenshot density for image-space coordinate mapping.";
                        return Err(DriveRefusal::new("coord-mapping-failed", detail).into());
                    };
                    (x, y) = (x / density, y / density);
                }
                guest.driver.press_and_release(Point { x, y }, button).await?;
                clicked["dispatched"] = json!({ "x": x, "y": y });
                if input.coord_space.is_none() {
                    clicked["warning"] = IMPLICIT_COORD_SPACE_WARNING.into();
                }
                Ok(clicked)
            },
        );
        Ok(answer(clicked.await))
    }

    async fn type_text(self, call: ToolCall) -> Answer {
        let input: TypeText = call.parse()?;
        let which = which(input.strict);
        let select_all = if self.0.platform == Platform::MacOs {
            "Meta+a"
        } else {
            "Ctrl+a"
        };
        let typed = self.drive(
            DriveTier::Interact,
            input.target,
            move |guest, _| async move {
                if let Some(selector) = input.selector {
                    if !guest
                        .driver
                        .click(&selector, which, ClickButton::Left)
                        .await?
                    {
                        return Err(no_match(&selector).into());
                    }
                    if input.clear_first == Some(true) {
                        guest.driver.press_chord(select_all).await?;
                        let backspace = KeyPress {
                            key: "Backspace".into(),
                            code: Some("Backspace".into()),
                            windows_virtual_key_code: Some(8),
                            ..KeyPress::default()
                        };
                        guest.driver.press_key(backspace).await?;
                    }
                }
                guest.driver.type_text(&input.text).await?;
                Ok(done())
            },
        );
        Ok(answer(typed.await))
    }

    async fn keypress(self, call: ToolCall) -> Answer {
        let input: Keypress = call.parse()?;
        let which = which(input.strict);
        if parse_key_combo(&input.keys).is_none() {
            let detail = format!("Could not parse key combo: {}.", input.keys);
            return Ok(error_tool_result(&DriveRefusal::new("unknown-key", detail)));
        }
        let pressed = self.drive(
            DriveTier::Interact,
            input.target,
            move |guest, _| async move {
                if let Some(selector) = input.selector
                    && !guest
                        .driver
                        .click(&selector, which, ClickButton::Left)
                        .await?
                {
                    return Err(no_match(&selector).into());
                }
                // Never `false`: the chord was read above.
                guest.driver.press_chord(&input.keys).await?;
                Ok(done())
            },
        );
        Ok(answer(pressed.await))
    }

    async fn drag(self, call: ToolCall) -> Answer {
        let input: Drag = call.parse()?;
        let which = which(input.strict);
        let steps = input.steps.map(|steps| steps.get() as u32);
        let dragged = self.drive(
            DriveTier::Interact,
            input.target,
            move |guest, _| async move {
                let (from, to) = (&input.from_selector, &input.to_selector);
                if guest.driver.drag(from, to, steps, which).await? {
                    return Ok(done());
                }
                let detail = "Drag source or target selector did not match.";
                Err(DriveRefusal::new("selector-not-found", detail).into())
            },
        );
        Ok(answer(dragged.await))
    }

    async fn hover(self, call: ToolCall) -> Answer {
        let input: OneElement = call.parse()?;
        let hovered = self.drive(
            DriveTier::Interact,
            input.target,
            move |guest, _| async move {
                let hovering = guest.driver.hover(&input.selector, which(input.strict));
                if hovering.await? {
                    Ok(done())
                } else {
                    Err(no_match(&input.selector).into())
                }
            },
        );
        Ok(answer(hovered.await))
    }

    async fn scroll(self, call: ToolCall) -> Answer {
        let input: Scroll = call.parse()?;
        let (delta_x, delta_y) = (input.delta_x.unwrap_or(0.0), input.delta_y.unwrap_or(0.0));
        if delta_x == 0.0 && delta_y == 0.0 {
            return Ok(error_tool_result(&DriveRefusal::new(
                "invalid-scroll",
                "Pass deltaY (or deltaX) - a scroll of zero would do nothing. Positive deltaY scrolls down.",
            )));
        }
        let which = which(input.strict);
        let scrolled = self.drive(DriveTier::Interact, input.target, move |guest, _| async move {
            let selector = input.selector.as_deref();
            let scrolling = guest.driver.scroll_by(selector, which, delta_x, delta_y);
            if !scrolling.await? {
                return Err(no_match(selector.unwrap_or_default()).into());
            }
            let metrics = guest.driver.layout_metrics().await;
            let viewport = metrics
                .map(|metrics| json!({ "width": metrics.viewport_width, "height": metrics.viewport_height }));
            Ok(json!({ "ok": true, "viewport": viewport }))
        });
        Ok(answer(scrolled.await))
    }

    async fn select_option(self, call: ToolCall) -> Answer {
        let input: SelectOption = call.parse()?;
        if input.value.is_none() && input.label.is_none() && input.index.is_none() {
            return Ok(error_tool_result(&DriveRefusal::new(
                "missing-target",
                "Pass one of value, label or index to say which option to choose.",
            )));
        }
        let choice = SelectChoice {
            value: input.value,
            label: input.label,
            index: input.index.map(|index| index.get() as u32),
        };
        let (selector, which) = (input.selector, which(input.strict));
        let chosen = self.drive(DriveTier::Interact, input.target, move |guest, _| async move {
            let refusal = match guest.driver.select_option(&selector, choice, which).await? {
                SelectOutcome::Chosen(value) => return Ok(json!({ "ok": true, "value": value })),
                SelectOutcome::NotASelect => DriveRefusal::new(
                    "not-a-select",
                    format!(
                        "{selector} matched an element that is not a <select>. A custom dropdown built from divs \
                        is ordinary UI - use kangentic_browser_click on the control and then on the option."
                    ),
                ),
                SelectOutcome::NoMatch => DriveRefusal::new(
                    "no-match",
                    format!(
                        "{selector} is a <select>, but no option matched. Read its options with \
                        kangentic_browser_query_all on \"{selector} option\" and pass one of their values."
                    ),
                ),
                SelectOutcome::NotFound => no_match(&selector),
            };
            Err(refusal.into())
        });
        Ok(answer(chosen.await))
    }

    async fn drop_files(self, call: ToolCall) -> Answer {
        let input: DropFiles = call.parse()?;
        let paths = match self.0.captures.fetch_files_from_host(&input.paths).await? {
            Some(fetched) if !fetched.failures.is_empty() => {
                let detail = format!("Nothing was dropped. {}", fetched.failures.join("; "));
                return Ok(error_tool_result(&DriveRefusal::new(
                    "drop-files-unavailable",
                    detail,
                )));
            }
            Some(fetched) => fetched.local_paths,
            None => input.paths,
        };
        let files: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        let (selector, which) = (input.selector, which(input.strict));
        let dropped = self.drive(
            DriveTier::Interact,
            input.target,
            move |guest, _| async move {
                if !guest.driver.drop_files(&selector, &files, which).await? {
                    return Err(no_match(&selector).into());
                }
                Ok(json!({ "ok": true, "dropped": files.len() }))
            },
        );
        Ok(answer(dropped.await))
    }

    async fn history(self, call: ToolCall) -> Answer {
        let History { target, direction } = call.parse()?;
        let history = Arc::clone(&self.0.history);
        let moved = self.drive(DriveTier::Navigate, target, move |guest, _| async move {
            if !history.can_go(&guest, direction) {
                let detail = format!(
                    "There is nothing to go {} to in this pane's history.",
                    direction.as_str()
                );
                return Err(DriveRefusal::new("no-history", detail).into());
            }
            let arrival = Arc::new(tokio::sync::Notify::new());
            let arrived = Arc::clone(&arrival);
            let listening = guest
                .page
                .on_document_commit(Box::new(move || arrived.notify_one()));
            history.go(&guest, direction);
            // A page that went back inside its own document says nothing, and its address is new by then.
            let _ = tokio::time::timeout(HISTORY_NAVIGATE_TIMEOUT, arrival.notified()).await;
            drop(listening);
            Ok(json!({ "ok": true, "url": guest.page.url()? }))
        });
        Ok(local_answer(moved.await))
    }

    async fn network(self, call: ToolCall) -> Answer {
        let input: Network = call.parse()?;
        let requests = self.drive(
            DriveTier::Observe,
            input.target,
            move |guest, _| async move {
                let mut entries = guest.driver.network_entries();
                if let Some(part) = &input.url_contains {
                    entries.retain(|entry| entry.url.contains(part));
                }
                if input.failed_only == Some(true) {
                    entries.retain(|entry| {
                        entry.error_text.is_some()
                            || entry.status.is_some_and(|status| status >= 400.0)
                    });
                }
                let total = entries.len();
                let requests = newest(entries, input.limit, 50);
                let mut listed = json!({
                    "requests": requests,
                    "returned": requests.len(),
                    "total": total,
                });
                if let Some(throttle) = describe_throttle(&guest) {
                    listed["throttle"] = json!(throttle);
                }
                Ok(listed)
            },
        );
        Ok(local_answer(requests.await))
    }

    async fn handle_dialog(self, call: ToolCall) -> Answer {
        let input: HandleDialog = call.parse()?;
        let armed = DialogResponse {
            accept: input.accept == Some(true),
            prompt_text: input.prompt_text,
            once: input.persist != Some(true),
        };
        let seen = self.drive(DriveTier::Interact, input.target, |guest, _| async move {
            guest.set_dialog_response(armed.clone());
            Ok(json!({ "armed": armed, "seen": guest.driver.dialog_entries() }))
        });
        Ok(answer(seen.await))
    }

    async fn set_viewport(self, call: ToolCall) -> Answer {
        let request: ViewportRequest = call.parse()?;
        let Reset { target, reset } = call.parse()?;
        if let Some(detail) = invalid_viewport_input(request.width, request.height) {
            return Ok(error_tool_result(&DriveRefusal::new(
                "invalid-viewport",
                detail,
            )));
        }
        let (viewports, owner) = (
            Arc::clone(&self.0.viewports),
            self.0.caller_session_id.clone(),
        );
        let laid_out = self.drive(
            DriveTier::Interact,
            target,
            move |guest, entry| async move {
                if reset == Some(true) {
                    return Ok(viewports.clear(&guest, &entry).await?);
                }
                Ok(viewports
                    .apply(&guest, &entry, request, owner.as_deref())
                    .await?)
            },
        );
        Ok(answer(laid_out.await))
    }

    async fn throttle(self, call: ToolCall) -> Answer {
        let request: ThrottleRequest = call.parse()?;
        let Reset { target, reset } = call.parse()?;
        if let Some(detail) = invalid_throttle_input(&request) {
            return Ok(error_tool_result(&DriveRefusal::new(
                "invalid-throttle",
                detail,
            )));
        }
        let (throttles, owner) = (
            Arc::clone(&self.0.throttles),
            self.0.caller_session_id.clone(),
        );
        let slowed = self.drive(DriveTier::Interact, target, move |guest, _| async move {
            if reset == Some(true) {
                return Ok(throttles.clear(&guest).await?);
            }
            Ok(throttles.apply(&guest, request, owner.as_deref()).await?)
        });
        Ok(answer(slowed.await))
    }

    async fn pop_out(self, call: ToolCall) -> Answer {
        let input: PopOut = call.parse()?;
        let moved = self.0.detacher.pop_out(DetachPaneInput {
            caller: self.pane_caller(),
            width: input.width,
            height: input.height,
            maximized: input.maximized == Some(true),
            position: input.position,
        });
        Ok(self.moved(moved.await))
    }

    async fn dock(self, _call: ToolCall) -> Answer {
        Ok(self.moved(self.0.detacher.dock(&self.pane_caller()).await))
    }

    fn moved(&self, moved: Result<DetachPaneData, DriveRefusal>) -> ToolResult {
        if let Ok(moved) = &moved {
            self.tell(moved.driver_note);
        }
        answer(moved)
    }

    async fn evaluate(self, call: ToolCall) -> Answer {
        let input: Evaluate = call.parse()?;
        let value = self.drive(DriveTier::Eval, input.target, |guest, _| async move {
            let value = guest.driver.bounded_evaluate(&input.expression).await;
            Ok(value.map_err(|error| DriveRefusal::new("evaluate-failed", error.to_string()))?)
        });
        let value = match value.await {
            Ok(value) => value,
            Err(refusal) => return Ok(error_tool_result(&refusal)),
        };
        if input.save_to_file != Some(true) {
            return Ok(driver_tool_result(&json!({ "value": value })));
        }
        let (text, extension) = evaluated_value_text(&value);
        Ok(self
            .save(
                "The value",
                CapturePrefix::Eval,
                extension,
                text,
                Map::new(),
            )
            .await)
    }
}

impl Captures {
    /// Copies a picture to where the agent may read it, and answers with the picture as the agent is told of it.
    ///
    /// # Errors
    /// When the caller cannot be looked up.
    pub async fn copy_and_name(
        &self,
        prefix: CapturePrefix,
        shot: Screenshot,
    ) -> Result<(Screenshot, Option<CaptureCopy>), ToolError> {
        let copy = self.copy_screenshot(prefix, &shot).await?;
        Ok((named_by_its_copy(shot, copy.as_ref()), copy))
    }
}

/// A picture in a file is named by its copy, which the agent may open. A picture in the answer stays as it is.
fn named_by_its_copy(mut shot: Screenshot, copy: Option<&CaptureCopy>) -> Screenshot {
    if let (
        ScreenshotImage::File {
            file_path,
            file_uri,
            ..
        },
        Some(copy),
    ) = (&mut shot.image, copy)
    {
        file_path.clone_from(&copy.file_path);
        file_uri.clone_from(&copy.file_uri);
    }
    shot
}

#[cfg(test)]
mod tests {
    use kangentic_browser_cdp::{FileReason, ImageFormat, Screenshot, ScreenshotImage};

    use super::{invalid_viewport_input, named_by_its_copy};
    use crate::tools::browser_capture_file::CaptureCopy;

    fn shot_in(image: ScreenshotImage) -> Screenshot {
        Screenshot {
            image,
            format: ImageFormat::Png,
            byte_length: 0,
            width: 0,
            height: 0,
            viewport_width: 0.0,
            viewport_height: 0.0,
            device_scale_factor: 1.0,
            pixels_per_css_pixel: 1.0,
            metrics_available: true,
            scale: 1.0,
            full_page: false,
            element_clip: None,
            retries: 0,
            note: None,
        }
    }

    fn in_file(path: &str) -> ScreenshotImage {
        ScreenshotImage::File {
            file_path: path.to_owned(),
            file_uri: format!("file://{path}"),
            reason: FileReason::Requested,
        }
    }

    /// The driver's own folder is one an agent needs approval for, so the answer names the copy.
    #[test]
    fn a_picture_in_a_file_is_named_by_its_copy() {
        let copy = CaptureCopy {
            file_path: "/tmp/copies/b.png".to_owned(),
            file_uri: "file:///tmp/copies/b.png".to_owned(),
        };
        let named = named_by_its_copy(shot_in(in_file("/shots/a.png")), Some(&copy));
        assert_eq!(named.image, in_file("/tmp/copies/b.png"));
        let kept = named_by_its_copy(shot_in(in_file("/shots/a.png")), None);
        assert_eq!(kept.image, in_file("/shots/a.png"));
        let inline = ScreenshotImage::Inline {
            base64: "aGk=".to_owned(),
        };
        let kept = named_by_its_copy(shot_in(inline.clone()), Some(&copy));
        assert_eq!(kept.image, inline);
    }

    /// The schema refuses these first. This is the second look, with the words of the original: a size outside
    /// the limits becomes a surface of the compositor and no error.
    #[test]
    fn refuses_a_size_outside_the_limits_of_a_viewport() {
        assert_eq!(invalid_viewport_input(Some(128.0), Some(8192.0)), None);
        assert_eq!(invalid_viewport_input(None, None), None);
        assert_eq!(
            invalid_viewport_input(Some(127.0), None).as_deref(),
            Some("width must be a whole number of CSS pixels between 128 and 8192. Got 127.")
        );
        assert_eq!(
            invalid_viewport_input(Some(200.0), Some(8193.0)).as_deref(),
            Some("height must be a whole number of CSS pixels between 128 and 8192. Got 8193.")
        );
    }
}
