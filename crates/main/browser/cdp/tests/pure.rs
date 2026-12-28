//! The parts that decide without a page, against what the original answered.
#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

use std::sync::Arc;
use std::time::Duration;

use kangentic_browser_cdp::ambiguous_selector::{
    AmbiguousSelectorError, SelectorCandidate, ambiguous_selector_detail, parse_selector_candidates,
};
use kangentic_browser_cdp::capture_bounds::{
    CaptureTarget, CssRect, GuestCaptureSurface, PageCaptureState, Point, Size, ViewportOverride,
    WidgetSource, current_pane_dip, current_pane_pixel_bound, page_has_zoom, plan_capture,
    planned_pixel_bound, surface_pixel_bound,
};
use kangentic_browser_cdp::key_combo::{chord_key_identity, parse_key_combo};
use kangentic_browser_cdp::page_read::{ReadDeadline, answer_or_none_before, answered_before};
use kangentic_browser_cdp::selector::{
    actionable_matches_expression, parse_selector_spec, selector_all_expression,
    selector_expression,
};
use kangentic_browser_cdp::{
    CaptureHoldDiagnostics, CommandError, DevTools, DriveTier, EventListener, FocusedFrame,
    FrameOptions, FrameReply, Host, HostGapMark, KeyboardFocusNotInGuestError, Page, Reply,
    ScreenshotNotCompositedError, Subscription, Surface, WindowState, assert_may_act_on_page,
    decode_image_dimensions, keyboard_focus_is_in_host, run_with_drive_tier, start,
    viewport_capture_of,
};
use kangentic_port_fixtures::{Case, load};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::time::{Instant, sleep};

fn cases(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

/// A recorded number, `NaN` and the infinities included. The recorder tags those.
fn number(value: &Value) -> f64 {
    value
        .as_f64()
        .or_else(|| {
            value["value"]
                .as_str()?
                .replace("Infinity", "inf")
                .parse()
                .ok()
        })
        .unwrap_or_else(|| panic!("not a number: {value}"))
}

fn size(value: &Value) -> Size {
    Size {
        width: number(&value["width"]),
        height: number(&value["height"]),
    }
}

fn surface(value: &Value) -> GuestCaptureSurface {
    GuestCaptureSurface {
        widget: size(&value["widget"]),
        widget_source: WidgetSource::Reported,
        display_scale: number(&value["displayScale"]),
        current: value.get("current").map(size),
    }
}

fn page_state(value: &Value) -> PageCaptureState {
    PageCaptureState {
        zoom: number(&value["zoom"]),
        device_pixel_ratio: number(&value["devicePixelRatio"]),
        viewport: size(&value["viewport"]),
        scroll: Point {
            x: number(&value["scroll"]["x"]),
            y: number(&value["scroll"]["y"]),
        },
        content: size(&value["content"]),
        emulated: value["emulated"] == true,
    }
}

fn target(value: &Value) -> CaptureTarget {
    match value["kind"].as_str() {
        Some("viewport") => CaptureTarget::Viewport,
        Some("fullPage") => CaptureTarget::FullPage,
        Some("element") => {
            let Size { width, height } = size(&value["box"]);
            CaptureTarget::Element {
                bounds: CssRect {
                    x: number(&value["box"]["x"]),
                    y: number(&value["box"]["y"]),
                    width,
                    height,
                },
            }
        }
        _ => panic!("not a target: {value}"),
    }
}

#[test]
fn reads_the_candidates_a_page_described() {
    for case in cases("parse-selector-candidates") {
        let described: Option<Value> = case.argument(0);
        case.assert_returns(&parse_selector_candidates(described.as_ref()));
    }
}

#[test]
fn words_a_refusal_to_pick() {
    for case in cases("ambiguous-selector-refusal") {
        let candidates: Vec<SelectorCandidate> = parse_selector_candidates(case.raw_argument(2));
        let error = AmbiguousSelectorError {
            selector: case.argument(0),
            total: case.argument(1),
            candidates,
        };
        case.assert_returns(&json!({
            "message": error.to_string(),
            "detail": ambiguous_selector_detail(&error),
        }));
    }
}

#[test]
fn reads_a_selector() {
    for case in cases("parse-selector-spec") {
        case.assert_returns(&parse_selector_spec(&case.argument::<String>(0)));
    }
}

/// The page runs this text, so it is the original's to the last character.
#[test]
fn writes_the_expressions_the_page_runs() {
    for case in cases("selector-expression") {
        case.assert_returns(&selector_expression(&case.argument(0)));
    }
    for case in cases("actionable-matches-expression") {
        case.assert_returns(&actionable_matches_expression(
            &case.argument(0),
            case.argument(1),
        ));
    }
    for case in cases("selector-all-expression") {
        case.assert_returns(&selector_all_expression(
            &case.argument(0),
            &case.argument(1),
        ));
    }
}

#[test]
fn reads_a_key_chord() {
    for case in cases("parse-key-combo") {
        case.assert_returns(&parse_key_combo(&case.argument::<String>(0)));
    }
}

#[test]
fn names_the_key_behind_a_character() {
    for case in cases("chord-key-identity") {
        case.assert_returns(&chord_key_identity(&case.argument::<String>(0)));
    }
}

#[test]
fn bounds_a_capture_by_the_pane() {
    for case in cases("pane-bounds") {
        let surface = surface(case.raw_argument(0).unwrap());
        let state = page_state(case.raw_argument(1).unwrap());
        case.assert_returns(&json!({
            "recorded": surface_pixel_bound(&surface),
            "current": current_pane_pixel_bound(&surface),
            "dip": current_pane_dip(&surface),
            "planned": planned_pixel_bound(&surface, &state),
        }));
    }
}

#[test]
fn plans_a_capture() {
    for case in cases("plan-capture") {
        let state = page_state(case.raw_argument(0).unwrap());
        let surface = case
            .raw_argument(2)
            .filter(|value| !value.is_null())
            .map(surface);
        let density_scale = case
            .raw_argument(3)
            .map_or(1.0, |options| number(&options["densityScale"]));
        let target = target(case.raw_argument(1).unwrap());
        case.assert_returns(&plan_capture(
            &state,
            &target,
            surface.as_ref(),
            density_scale,
        ));
    }
}

#[test]
fn knows_when_the_page_took_its_zoom() {
    for case in cases("page-has-zoom") {
        let viewport_override =
            case.raw_argument(1)
                .filter(|value| !value.is_null())
                .map(|value| ViewportOverride {
                    width: number(&value["width"]),
                    device_scale_factor: number(&value["deviceScaleFactor"]),
                });
        case.assert_returns(&page_has_zoom(
            &page_state(case.raw_argument(0).unwrap()),
            viewport_override,
            number(case.raw_argument(2).unwrap()),
        ));
    }
}

#[test]
fn describes_a_viewport_screenshot() {
    for case in cases("viewport-capture") {
        let surface: Option<GuestCaptureSurface> = case.argument(1);
        case.assert_returns(&viewport_capture_of(&case.argument(0), surface.as_ref()));
    }
}

#[test]
fn reads_the_size_of_an_image() {
    for case in cases("image-dimensions") {
        let image: Vec<u8> = case.argument(1);
        case.assert_returns(&decode_image_dimensions(case.argument(0), &image));
    }
}

/// The agent reads this and decides whether to retry, to wait, or to go another way.
#[test]
fn says_why_no_frame_came() {
    for case in cases("screenshot-timeout") {
        let diagnostics: CaptureHoldDiagnostics = case.argument(0);
        let error = ScreenshotNotCompositedError {
            diagnostics,
            host_gap_mark: HostGapMark(Arc::new(())),
        };
        case.assert_returns(&json!({
            "message": error.to_string(),
            "isCpuLimited": diagnostics.is_cpu_limited(),
        }));
    }
}

#[tokio::test(start_paused = true)]
async fn gives_up_on_a_read_at_its_deadline() {
    for case in cases("raced-read") {
        let (asks, read_ms, outcome): (String, Option<u64>, String) =
            (case.argument(0), case.argument(1), case.argument(2));
        let began = Instant::now();
        let deadline = ReadDeadline::from_now();
        sleep(Duration::from_millis(case.argument(3))).await;
        let read = start(&Handle::current(), async move {
            match read_ms {
                None => std::future::pending().await,
                Some(0) => {}
                Some(after) => sleep(Duration::from_millis(after)).await,
            }
            if outcome == "refused" {
                Err(outcome)
            } else {
                Ok(outcome)
            }
        });
        let answer = if asks == "answer" {
            answered_before(deadline, read)
                .await
                .map_err(|late| late.to_string())
                .and_then(|answer| answer)
                .map(Some)
        } else {
            answer_or_none_before(deadline, read).await.transpose()
        };
        let at_ms = u64::try_from(began.elapsed().as_millis()).unwrap();
        case.assert_returns(&match answer {
            Ok(value) => json!({ "value": value, "atMs": at_ms }),
            Err(error) => json!({ "error": error, "atMs": at_ms }),
        });
    }
}

#[tokio::test]
async fn refuses_to_act_for_an_observe_tool() {
    for case in cases("acting-under-a-tier") {
        let primitive: &'static str = match case.argument::<String>(1).as_str() {
            "typeText" => "typeText",
            "scrollNodeIntoView" => "scrollNodeIntoView",
            other => panic!("no such call: {other}"),
        };
        let body = async {
            tokio::task::yield_now().await;
            assert_may_act_on_page(primitive).map(|()| "allowed")
        };
        case.assert_result(&match case.argument::<Option<DriveTier>>(0) {
            Some(tier) => run_with_drive_tier(tier, body).await,
            None => body.await,
        });
    }
}

/// The window around a pane, as a recorded case describes it.
struct RecordedHost(Value);

impl Surface for RecordedHost {
    fn is_destroyed(&self) -> bool {
        self.0["destroyed"] == true
    }
    fn window(&self) -> Option<WindowState> {
        None
    }
    fn take_frame(&self, _: FrameOptions) -> FrameReply {
        Box::pin(async {})
    }
}

impl Host for RecordedHost {
    fn focused_frame(&self) -> Result<Option<FocusedFrame>, CommandError> {
        if self.0["throws"] == true {
            return Err(CommandError::new("gone"));
        }
        Ok(self.0["focused"].as_array().map(|ids| FocusedFrame {
            path: ids.iter().filter_map(Value::as_i64).collect(),
            host_main_frame: self.0["mainFrame"].as_i64().unwrap(),
        }))
    }
}

/// A page that is only asked for its window, and answers any command.
struct FocusPage(Option<Arc<RecordedHost>>);

impl DevTools for FocusPage {
    fn send(&self, _: &str, method: &str, _: Option<Value>) -> Reply {
        let answer = Ok(json!({ "sent": method }));
        Box::pin(async { answer })
    }
    fn listen(&self, _: EventListener) -> Result<Subscription, CommandError> {
        Ok(Subscription::new(()))
    }
}

impl Surface for FocusPage {
    fn is_destroyed(&self) -> bool {
        false
    }
    fn window(&self) -> Option<WindowState> {
        None
    }
    fn take_frame(&self, _: FrameOptions) -> FrameReply {
        Box::pin(async {})
    }
}

impl Page for FocusPage {
    fn host(&self) -> Option<Arc<dyn Host>> {
        self.0.clone().map(|host| host as Arc<dyn Host>)
    }
    fn zoom_factor(&self) -> f64 {
        1.0
    }
    fn is_loading_main_frame(&self) -> Result<bool, CommandError> {
        Ok(false)
    }
    fn on_document_commit(&self, _: Box<dyn Fn() + Send + Sync>) -> Subscription {
        Subscription::new(())
    }
}

/// A key is held back exactly when the original would hold it back, whatever the focus reads as.
#[tokio::test]
async fn holds_a_key_back_from_the_window_around_the_pane() {
    for case in cases("keyboard-focus-is-in-host") {
        let host: Option<Value> = case.argument(0);
        let page = FocusPage(host.map(|host| Arc::new(RecordedHost(host))));
        let in_host = keyboard_focus_is_in_host(&page);
        case.assert_returns(&in_host);
        assert_eq!(page.send_key(json!({})).await.is_err(), in_host);
    }
    for case in cases("keyboard-focus-refusal") {
        case.assert_returns(&KeyboardFocusNotInGuestError.to_string());
    }
}
