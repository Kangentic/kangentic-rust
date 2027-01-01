//! The size and the speed an agent gives a page: recordings for the throttle, and the cases of
//! `tests/unit/browser-viewport-override.test.ts` and `browser-throttle.test.ts`.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_browser_cdp::capture_bounds::WidgetSource;
use kangentic_browser_cdp::{DeviceMetrics, NetworkConditions};
use kangentic_browser_sessions::drive::pane_driver::BodyError;
use kangentic_browser_sessions::drive::throttle::{
    NetworkChange, ThrottleRequest, describe_throttle, resolve_network_conditions,
};
use kangentic_browser_sessions::drive::viewport::{
    ApplyViewportOutcome, CURRENT_PANE_READ_TIMEOUT, ViewportRequest, WINDOW_ANCHORS, WindowAnchor,
};
use kangentic_browser_sessions::registry::guest_stores::{
    ViewportMechanism, ViewportOverride, ViewportSize,
};
use kangentic_browser_sessions::registry::guests::Guest;
use kangentic_browser_sessions::registry::{BrowserPaneEntry, BrowserSurfaceKind};
use kangentic_shared_types::BrowserPaneVisibility;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::app_windows::{FakeAppWindow, SCREEN, rect, size};
use crate::cases;
use crate::fakes::{Answer, FakePage, World};

#[test]
fn puts_a_request_on_top_of_the_network_in_force() {
    for case in cases("resolve-network-conditions") {
        let request: ThrottleRequest = case.argument(0);
        let current: Option<NetworkConditions> = case.argument(1);
        case.assert_returns(&match resolve_network_conditions(&request, current) {
            NetworkChange::Keep => json!("keep"),
            NetworkChange::Lift => json!("lift"),
            NetworkChange::Set(conditions) => json!(conditions),
        });
    }
}

#[derive(Deserialize)]
struct Step {
    apply: Option<ThrottleRequest>,
    clear: Option<bool>,
    refuse: Option<Vec<String>>,
    session: Option<String>,
}

const LIFTS: [&str; 3] = [
    "Network.emulateNetworkConditions",
    "Emulation.setCPUThrottlingRate",
    "Fetch.enable",
];

#[tokio::test(start_paused = true)]
async fn slows_a_page_and_says_what_is_in_force() {
    for case in cases("throttle-steps") {
        let world = World::new();
        let (guest, page) = world.page("http://localhost/");
        assert!(guest.driver.attach());
        let mut answers = Vec::new();
        for step in case.argument::<Vec<Step>>(0) {
            for method in LIFTS {
                let is_refused = step
                    .refuse
                    .iter()
                    .flatten()
                    .any(|refused| refused == method);
                page.answer(
                    method,
                    if is_refused {
                        Answer::Refuse("refused")
                    } else {
                        Answer::Value(json!({}))
                    },
                );
            }
            let outcome = if step.clear == Some(true) {
                world.slowing.clear(&guest).await
            } else {
                let request = step.apply.unwrap_or_default();
                world
                    .slowing
                    .apply(&guest, request, step.session.as_deref())
                    .await
            };
            let mut answer = outcome.map_or_else(
                |error| json!({ "error": error.to_string() }),
                |outcome| json!({ "outcome": outcome }),
            );
            // The page of 0.74.0 was slowed until its agent said so. Now its user ends that too.
            let note = answer["outcome"]["note"].as_str().unwrap_or_default();
            if note.starts_with("In force") {
                let (ends, before) = (
                    "your session ends, the page moves to a new surface (kangentic_browser_pop_out and \
                     kangentic_browser_dock start one with no throttle), or the user clicks or types in the page.",
                    "your session ends, or the page moves to a new surface (kangentic_browser_pop_out and \
                     kangentic_browser_dock start one with no throttle).",
                );
                assert!(note.contains(ends), "{note}");
                answer["outcome"]["note"] = json!(note.replace(ends, before));
            }
            answer["inForce"] = json!(describe_throttle(&guest));
            let owned = |session: &&str| {
                world
                    .throttles
                    .guests_of_session(session)
                    .contains(&guest.id)
            };
            answer["ownedBy"] = json!(["a", "b"].iter().copied().filter(owned).collect::<Vec<_>>());
            answers.push(answer);
        }
        case.assert_returns(&answers);
    }
}

#[tokio::test(start_paused = true)]
async fn lifts_what_an_ended_session_slowed_down() {
    let world = World::new();
    let [mine, theirs, gone, stubborn] = [1, 2, 3, 4].map(|_| world.page("http://localhost/"));
    let slower = |rate| ThrottleRequest {
        cpu_slowdown: Some(rate),
        ..ThrottleRequest::default()
    };
    for ((guest, _), session) in [(&mine, "a"), (&theirs, "b"), (&gone, "a"), (&stubborn, "a")] {
        assert!(guest.driver.attach());
        let applied = world.slowing.apply(guest, slower(4.0), Some(session)).await;
        assert!(applied.is_ok());
    }
    gone.1.destroy();
    let sent = |page: &FakePage| page.sent("Emulation.setCPUThrottlingRate").len();
    stubborn
        .1
        .answer("Emulation.setCPUThrottlingRate", Answer::Refuse("no"));
    world.slowing.release_for_session("a").await;
    assert!(describe_throttle(&mine.0).is_none());
    assert_eq!(describe_throttle(&theirs.0).unwrap().cpu_slowdown, 4.0);
    assert_eq!(sent(&gone.1), 1);
    assert!(world.throttles.guests_of_session("a").is_empty());
    assert_eq!(world.throttles.guests_of_session("b"), [theirs.0.id]);
}

const PANE: ViewportSize = size(740.0, 749.0);

/// A page and the pane it is in.
struct Sized {
    world: World,
    guest: Arc<Guest>,
    page: FakePage,
    entry: BrowserPaneEntry,
}

fn measured(width: f64, height: f64) -> Value {
    json!({ "result": { "value": { "width": width, "height": height } } })
}

/// A page that also says how many device pixels it has to one of its own.
fn with_ratio(width: f64, height: f64, ratio: f64) -> Value {
    json!({ "result": { "value": {
        "width": width, "height": height, "devicePixelRatio": ratio, "scrollX": 0, "scrollY": 0,
        "contentWidth": width, "contentHeight": height,
    } } })
}

fn docked() -> Sized {
    let world = World::new();
    let (guest, page) = world.page("http://localhost:5173");
    assert!(guest.driver.attach());
    let entry = BrowserPaneEntry {
        session_id: "pane_abc12345".to_owned(),
        owner_session_id: Some("agent-1".to_owned()),
        task_id: "task-1".to_owned(),
        project_id: Some("project-1".to_owned()),
        guest: guest.id,
        url: Some("http://localhost:5173".to_owned()),
        registered_at: 0,
        last_used_at: 0,
        kind: BrowserSurfaceKind::Pane,
        widget_size: Some(PANE),
        visibility: BrowserPaneVisibility::Showing,
        moves: 0,
    };
    let sized = Sized {
        world,
        guest,
        page,
        entry,
    };
    sized.shows(measured(PANE.width, PANE.height));
    sized
}

/// A pane in `window`, whose toolbars are `chrome` high.
fn popped_out(window: &Arc<FakeAppWindow>, chrome: f64) -> Sized {
    let sized = docked();
    sized.world.pop_outs.add("project-1", "task-1", window);
    *sized.world.places.window.lock().unwrap() = Some(Arc::clone(window));
    let window = Arc::clone(window);
    sized.reads(move || {
        let content = window.change(|window| window.content);
        measured(content.width, (content.height - chrome).max(0.0))
    });
    sized
}

impl Sized {
    fn shows(&self, value: Value) {
        self.page.answer("Runtime.evaluate", Answer::Value(value));
    }

    fn reads(&self, read: impl Fn() -> Value + Send + Sync + 'static) {
        self.page
            .answer("Runtime.evaluate", Answer::Read(Arc::new(move |_| read())));
    }

    /// One after another, and the last one for good.
    fn shows_in_turn(&self, sizes: &[(f64, f64)]) {
        let left = Mutex::new(sizes.iter().copied().collect::<VecDeque<_>>());
        self.reads(move || {
            let mut left = left.lock().unwrap();
            let next = *left.front().unwrap();
            if left.len() > 1 {
                left.pop_front();
            }
            measured(next.0, next.1)
        });
    }

    async fn try_apply(&self, request: ViewportRequest) -> Result<ApplyViewportOutcome, BodyError> {
        let sizes = &self.world.sizes;
        sizes
            .apply(&self.guest, &self.entry, request, Some("agent-1"))
            .await
    }

    async fn apply(&self, request: ViewportRequest) -> ApplyViewportOutcome {
        self.try_apply(request)
            .await
            .unwrap_or_else(|error| panic!("{error}"))
    }

    async fn try_clear(&self) -> Result<ApplyViewportOutcome, BodyError> {
        self.world.sizes.clear(&self.guest, &self.entry).await
    }

    async fn clear(&self) -> ApplyViewportOutcome {
        self.try_clear()
            .await
            .unwrap_or_else(|error| panic!("{error}"))
    }

    fn overrides_sent(&self) -> Vec<DeviceMetrics> {
        let sent = self.page.sent("Emulation.setDeviceMetricsOverride");
        sent.into_iter()
            .map(|params| serde_json::from_value(params).unwrap())
            .collect()
    }

    fn zoom(&self) -> f64 {
        self.page.change(|page| page.zoom)
    }
}

fn to(width: f64, height: f64) -> ViewportRequest {
    ViewportRequest {
        width: Some(width),
        height: Some(height),
        ..ViewportRequest::default()
    }
}

fn wide(width: f64) -> ViewportRequest {
    ViewportRequest {
        width: Some(width),
        ..ViewportRequest::default()
    }
}

fn at_zoom(zoom: f64, request: ViewportRequest) -> ViewportRequest {
    ViewportRequest {
        zoom: Some(zoom),
        ..request
    }
}

fn placed_at(position: WindowAnchor, request: ViewportRequest) -> ViewportRequest {
    ViewportRequest {
        position: Some(position),
        ..request
    }
}

fn note(outcome: &ApplyViewportOutcome) -> &str {
    outcome.note.as_deref().unwrap_or_default()
}

async fn in_lane() -> (Sized, Arc<crate::fakes::FakeWindow>) {
    let sized = docked();
    let opened = sized
        .world
        .lanes
        .open(kangentic_browser_sessions::lanes::OpenLane {
            task_id: "task-1".to_owned(),
            project_id: "project-1".to_owned(),
            owner_session_id: None,
            url: "http://localhost:5173".to_owned(),
        });
    let opened = opened.await.ok().unwrap();
    let window = sized.world.windows.at(0);
    let entry = sized.world.registry.get(&opened.lane_id).unwrap();
    let sized = Sized {
        guest: opened.guest,
        page: window.page.clone(),
        entry,
        world: sized.world,
    };
    let of = Arc::clone(&window);
    sized.reads(move || {
        let size = of.sizes.lock().unwrap().last().copied();
        let size = size.unwrap_or(of.request.size);
        measured(size.width, size.height)
    });
    (sized, window)
}

#[tokio::test(start_paused = true)]
async fn sizes_a_hidden_page_by_its_window() {
    let (lane, window) = in_lane().await;
    // No display limits it.
    for (width, height) in [(1920.0, 1080.0), (5000.0, 4000.0)] {
        let outcome = lane.apply(to(width, height)).await;
        assert_eq!(outcome.mechanism, ViewportMechanism::LaneResize);
        assert_eq!(
            (outcome.viewport, outcome.exact),
            (size(width, height), true)
        );
        assert_eq!(outcome.max_window_viewport, None);
        assert_eq!(outcome.note, None);
    }
    // It has a real size, so a width alone keeps the height.
    lane.apply(wide(1900.0)).await;
    assert_eq!(
        *window.sizes.lock().unwrap().last().unwrap(),
        size(1900.0, 4000.0)
    );
    let ignored = lane
        .apply(ViewportRequest {
            device_scale_factor: Some(2.0),
            ..placed_at(WindowAnchor::Left, to(800.0, 600.0))
        })
        .await;
    assert_eq!(
        note(&ignored),
        "`deviceScaleFactor` was ignored: it applies only to a docked pane. A real window renders at its display's \
         own scale factor. `position` was ignored: a lane is offscreen, so it has nowhere to be placed."
    );
    assert!(lane.overrides_sent().is_empty());
    let cleared = lane.clear().await;
    assert_eq!(cleared.viewport, size(1280.0, 800.0));
    assert_eq!(
        *window.sizes.lock().unwrap().last().unwrap(),
        size(1280.0, 800.0)
    );

    let mut unknown = docked();
    unknown.entry.kind = BrowserSurfaceKind::Lane;
    let refused = unknown.try_apply(wide(1920.0)).await.unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("Call kangentic_browser_open_pane with a url")
    );
    lane.world.lanes.destroy_all();
    let refused = lane.try_apply(wide(1920.0)).await.unwrap_err();
    assert_eq!(refused.to_string(), "Object has been destroyed");
}

#[tokio::test(start_paused = true)]
async fn says_what_the_page_measured_not_what_was_asked() {
    let (lane, window) = in_lane().await;
    lane.shows(measured(1264.0, 761.0));
    let outcome = lane.apply(to(1280.0, 800.0)).await;
    assert_eq!(outcome.requested, size(1280.0, 800.0));
    assert_eq!(
        (outcome.viewport, outcome.exact),
        (size(1264.0, 761.0), false)
    );
    assert_eq!(
        note(&outcome),
        "The surface clamped this request to 1264x761. Measurements are against that, not the request."
    );
    assert_eq!(window.sizes.lock().unwrap().len(), 3);
    let kept = lane.world.viewports.get(lane.guest.id).unwrap();
    assert_eq!(kept.measured, size(1264.0, 761.0));
    assert_eq!(kept.session_id.as_deref(), Some("agent-1"));
}

#[tokio::test(start_paused = true)]
async fn adds_what_the_toolbars_take_to_the_window() {
    let window = FakeAppWindow::sized(1600.0, 800.0);
    let popped = popped_out(&window, 70.0);
    let outcome = popped.apply(to(1600.0, 900.0)).await;
    assert_eq!(outcome.mechanism, ViewportMechanism::WindowResize);
    assert_eq!(window.did(), ["size 1600x900", "size 1600x970"]);
    assert_eq!(
        (outcome.viewport, outcome.exact),
        (size(1600.0, 900.0), true)
    );
    assert_eq!((outcome.visible_fraction, outcome.note), (1.0, None));
    assert_eq!(outcome.display, Some(size(2560.0, 1392.0)));
    assert_eq!(outcome.max_window_viewport, Some(size(2560.0, 1322.0)));
    assert!(popped.overrides_sent().is_empty());
    // An agent's size is not the one the user left the window at.
    assert_eq!(popped.world.pop_outs.did(), ["hold task-1"]);
    assert_eq!(popped.world.pop_outs.held.load(Ordering::SeqCst), 0);

    // The window has its own height, so a width alone keeps that.
    let outcome = popped.apply(wide(1900.0)).await;
    assert_eq!(outcome.viewport, size(1900.0, 900.0));
}

#[tokio::test(start_paused = true)]
async fn is_not_misled_by_an_old_layout() {
    // The page still shows the old one for a moment after the resize.
    let window = FakeAppWindow::sized(2096.0, 1200.0);
    let popped = popped_out(&window, 78.0);
    let (of, last) = (
        Arc::clone(&window),
        Mutex::new((size(2096.0, 1200.0), false)),
    );
    popped.reads(move || {
        let content = of.change(|window| window.content);
        let mut last = last.lock().unwrap();
        if content != last.0 && !last.1 {
            last.1 = true;
        } else {
            last.0 = content;
        }
        measured(last.0.width, last.0.height - 78.0)
    });
    let outcome = popped.apply(to(1280.0, 720.0)).await;
    assert_eq!(
        (outcome.viewport, outcome.exact),
        (size(1280.0, 720.0), true)
    );
    assert_eq!(window.did(), ["size 1280x720", "size 1280x798"]);

    // Or the window takes no notice at all.
    let window = FakeAppWindow::sized(1280.0, 720.0);
    let popped = popped_out(&window, 0.0);
    popped.shows_in_turn(&[
        (2483.0, 1273.0),
        (2483.0, 1273.0),
        (1203.0, 601.0),
        (1280.0, 720.0),
    ]);
    let outcome = popped.apply(to(1280.0, 720.0)).await;
    assert_eq!(
        (outcome.viewport, outcome.exact),
        (size(1280.0, 720.0), true)
    );
    assert!(window.did().len() > 1);
}

#[tokio::test(start_paused = true)]
async fn keeps_a_window_on_its_display() {
    let window = FakeAppWindow::sized(1280.0, 800.0);
    let popped = popped_out(&window, 0.0);
    let outcome = popped.apply(to(5000.0, 3000.0)).await;
    assert_eq!(window.did(), ["size 2560x1392"]);
    assert_eq!(
        note(&outcome),
        "A window's viewport is its display's work area (2560x1392) minus the window frame and this pane's own \
         toolbars, so the largest viewport a window on this display can have is 2560x1392 - which is what you got. \
         That is `maxWindowViewport` in this response. For anything larger, kangentic_browser_dock and set_viewport \
         on the docked pane: device emulation is not bounded by a monitor."
    );

    // A window partly off the edge is pulled back, and one that fits stays where the user put it.
    for (bounds, moves) in [
        (rect(925.0, 40.0, 2560.0, 1392.0), vec!["move 0,0"]),
        (rect(300.0, 100.0, 800.0, 600.0), vec![]),
    ] {
        let window = FakeAppWindow::sized(bounds.width, bounds.height);
        window.change(|window| window.bounds = bounds);
        let popped = popped_out(&window, 0.0);
        popped.apply(to(bounds.width, bounds.height)).await;
        assert_eq!(window.did(), moves);
    }

    // The frame counts too.
    let window = FakeAppWindow::sized(1280.0, 1392.0);
    window.change(|window| {
        window.frame = size(0.0, 40.0);
        window.bounds.height = 1432.0;
    });
    let popped = popped_out(&window, 78.0);
    popped.apply(to(1280.0, 1392.0)).await;
    assert!(window.change(|window| window.bounds.height) <= 1392.0);
}

#[tokio::test(start_paused = true)]
async fn puts_a_window_where_it_was_asked() {
    let places = [
        (0.0, 0.0),
        (780.0, 0.0),
        (1560.0, 0.0),
        (0.0, 296.0),
        (780.0, 296.0),
        (1560.0, 296.0),
        (0.0, 592.0),
        (780.0, 592.0),
        (1560.0, 592.0),
    ];
    for (anchor, (x, y)) in WINDOW_ANCHORS.into_iter().zip(places) {
        let window = FakeAppWindow::sized(1000.0, 800.0);
        let popped = popped_out(&window, 0.0);
        popped.apply(placed_at(anchor, to(1000.0, 800.0))).await;
        assert_eq!(window.did(), [format!("move {x},{y}")], "{anchor:?}");
        assert_eq!(json!(anchor), anchor.as_str());
    }

    // A window taller than the screen keeps its title bar on it.
    let window = FakeAppWindow::sized(1280.0, 1392.0);
    window.change(|window| window.bounds = rect(600.0, 0.0, 1280.0, 1432.0));
    let popped = popped_out(&window, 0.0);
    popped
        .apply(placed_at(WindowAnchor::Left, to(1280.0, 1392.0)))
        .await;
    assert!(window.change(|window| window.bounds.y) >= 0.0);

    // A place alone changes no size.
    let window = FakeAppWindow::sized(1280.0, 1352.0);
    window.change(|window| window.bounds = rect(900.0, 200.0, 1280.0, 1392.0));
    let popped = popped_out(&window, 78.0);
    let outcome = popped
        .apply(placed_at(WindowAnchor::TopLeft, ViewportRequest::default()))
        .await;
    assert_eq!(window.did().last().unwrap(), "move 0,0");
    assert!(!window.did().iter().any(|did| did.starts_with("size")));
    assert_eq!(outcome.viewport, size(1280.0, 1274.0));
}

#[tokio::test(start_paused = true)]
async fn stops_at_what_the_display_can_hold() {
    // A size the window already shows changes nothing.
    let window = FakeAppWindow::sized(2560.0, 1352.0);
    let popped = popped_out(&window, 78.0);
    let shown = popped.apply(to(2560.0, 1274.0)).await;
    assert_eq!(window.did(), Vec::<String>::new());
    assert_eq!((shown.viewport, shown.exact), (size(2560.0, 1274.0), true));
    // The most there is reads the same whether the request fits or not.
    let capped = popped.apply(to(2560.0, 1392.0)).await;
    assert!(!capped.exact);
    assert_eq!(shown.max_window_viewport, Some(size(2560.0, 1314.0)));
    assert_eq!(shown.max_window_viewport, capped.max_window_viewport);
    assert!(note(&capped).contains("`maxWindowViewport`") && note(&capped).contains("2560x1314"));

    // The display takes a resize back whole, and then no new layout is waited for.
    let window = FakeAppWindow::sized(2560.0, 1352.0);
    window.change(|window| {
        window.frame = size(0.0, 40.0);
        window.bounds.height = 1392.0;
    });
    let popped = popped_out(&window, 78.0);
    let began = Instant::now();
    let outcome = popped.apply(to(6000.0, 4000.0)).await;
    assert_eq!(
        (outcome.viewport, outcome.exact),
        (size(2560.0, 1274.0), false)
    );
    assert_eq!(began.elapsed(), Duration::ZERO);

    // Without a known display there is no limit to name.
    let window = FakeAppWindow::sized(1280.0, 800.0);
    window.change(|window| window.display = None);
    let popped = popped_out(&window, 0.0);
    let outcome = popped
        .apply(placed_at(WindowAnchor::Left, to(5000.0, 3000.0)))
        .await;
    assert_eq!(window.did(), ["size 5000x3000"]);
    assert_eq!((outcome.display, outcome.max_window_viewport), (None, None));
}

#[tokio::test(start_paused = true)]
async fn restores_a_window_before_it_is_sized() {
    let window = FakeAppWindow::sized(2560.0, 1352.0);
    window.change(|window| (window.is_maximized, window.is_full_screen) = (true, true));
    let popped = popped_out(&window, 0.0);
    popped.apply(to(1280.0, 720.0)).await;
    assert_eq!(
        window.did(),
        ["leave full screen", "unmaximize", "size 1280x720"]
    );

    let window = FakeAppWindow::sized(2560.0, 1352.0);
    window.change(|window| window.is_maximized = true);
    let docked = docked();
    *docked.world.places.window.lock().unwrap() = Some(Arc::clone(&window));
    docked.apply(to(1920.0, 1080.0)).await;
    assert_eq!(window.did(), Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn fits_the_layout_into_the_pane() {
    let fit = 740.0 / 1920.0;
    let pane = docked();
    pane.shows(measured(1920.0, 1080.0));
    let outcome = pane.apply(to(1920.0, 1080.0)).await;
    assert_eq!(outcome.mechanism, ViewportMechanism::DeviceEmulation);
    assert_eq!(pane.zoom(), fit);
    let sent = DeviceMetrics {
        width: 740.0,
        height: 416.0,
        device_scale_factor: 0.0,
    };
    assert_eq!(pane.overrides_sent(), [sent]);
    assert!((outcome.visible_fraction - 1.0).abs() < 0.01);
    assert!((outcome.pane_height_fill - 0.555).abs() < 0.005);
    // The page did not say its ratio, so there is none, and nothing about screenshots either.
    assert_eq!((outcome.device_scale_factor, outcome.note), (0.0, None));

    let ratio = pane
        .apply(ViewportRequest {
            device_scale_factor: Some(2.0),
            ..to(1920.0, 1080.0)
        })
        .await;
    assert!(ratio.exact);
    assert_eq!(pane.overrides_sent()[1].device_scale_factor, 2.0 / fit);

    // One that fits keeps its size, and an unreported pane counts as large as its window.
    for (entry_size, request) in [(Some(PANE), to(600.0, 400.0)), (None, to(1920.0, 1080.0))] {
        let mut pane = docked();
        pane.entry.widget_size = entry_size;
        pane.apply(request).await;
        assert_eq!(pane.page.did(), ["zoom 1"]);
        assert_eq!(Some(pane.overrides_sent()[0].width), request.width);
    }

    // A given zoom wins, within what the user's own keys can reach.
    let pane = docked();
    pane.apply(at_zoom(1.0, to(1920.0, 1080.0))).await;
    assert_eq!(pane.overrides_sent()[0].width, 1920.0);
    pane.apply(at_zoom(99.0, wide(1920.0))).await;
    assert_eq!(pane.zoom(), 5.0);
}

#[tokio::test(start_paused = true)]
async fn fills_the_pane_when_only_a_width_is_given() {
    for (width, zoom, height) in [
        (1900.0, None, 1923.0),
        (600.0, None, 749.0),
        (8192.0, None, 2996.0),
        (1900.0, Some(1.0), 749.0),
        (1900.0, Some(0.5), 1498.0),
    ] {
        let pane = docked();
        // The height it has now is another one.
        pane.shows_in_turn(&[(740.0, 600.0), (width, height)]);
        let outcome = pane
            .apply(ViewportRequest {
                zoom,
                ..wide(width)
            })
            .await;
        assert_eq!(outcome.requested, size(width, height));
        if zoom.is_none() {
            assert!((outcome.pane_height_fill - 1.0).abs() < 0.01);
        }
    }

    // Over a height that was asked for earlier, too.
    let pane = docked();
    pane.shows(measured(1900.0, 200.0));
    let strip = pane.apply(to(1900.0, 200.0)).await;
    assert!((strip.pane_height_fill - 0.104).abs() < 0.001);
    assert_eq!(strip.visible_fraction, 1.0);
    assert_eq!(
        note(&strip),
        "The layout fills only about 10% of the height of the USER's pane, and the rest is blank. Omit height to \
         fill the pane at this width, or pass reset: true when you are done."
    );
    pane.shows(measured(1900.0, 1923.0));
    let filled = pane.apply(wide(1900.0)).await;
    assert_eq!(filled.requested, size(1900.0, 1923.0));
    // A later call with no width keeps what was asked for, not what was measured.
    pane.shows_in_turn(&[(760.0, 300.0), (1900.0, 1923.0)]);
    let zoomed = pane.apply(at_zoom(1.0, ViewportRequest::default())).await;
    assert_eq!(zoomed.requested, size(1900.0, 1923.0));
    assert_eq!(pane.overrides_sent().last().unwrap().width, 1900.0);

    // Before the pane reported its size nothing is filled, and nothing is said about it.
    let mut pane = docked();
    pane.entry.widget_size = None;
    pane.shows_in_turn(&[(740.0, 200.0), (1900.0, 200.0)]);
    let outcome = pane.apply(wide(1900.0)).await;
    assert_eq!(outcome.requested, size(1900.0, 200.0));
    assert_eq!((outcome.pane_height_fill, outcome.note), (1.0, None));
}

/// The user makes the pane wider, and the agent asks for the same size again.
#[tokio::test(start_paused = true)]
async fn fits_the_layout_into_the_pane_as_it_is_now() {
    let mut pane = docked();
    pane.shows(measured(1920.0, 1080.0));
    pane.apply(to(1920.0, 1080.0)).await;
    assert_eq!(pane.zoom(), 740.0 / 1920.0);

    pane.entry.widget_size = Some(size(960.0, 749.0));
    pane.apply(to(1920.0, 1080.0)).await;
    assert_eq!(pane.zoom(), 960.0 / 1920.0);
}

#[tokio::test(start_paused = true)]
async fn says_when_the_user_sees_only_a_part() {
    let pane = docked();
    pane.shows(with_ratio(1920.0, 1080.0, 0.3));
    let outcome = pane.apply(at_zoom(1.0, to(1920.0, 1080.0))).await;
    assert!(outcome.visible_fraction < 0.5);
    assert!(note(&outcome).starts_with(
        "The USER's pane shows only about 39% of this layout at zoom 1.00. If they need to watch, \
         kangentic_browser_pop_out gives a real window at this size. Screenshots of this viewport come back at "
    ));

    // Taller than the pane is a part as well.
    let pane = docked();
    pane.shows(measured(600.0, 2000.0));
    let outcome = pane.apply(at_zoom(1.0, to(600.0, 2000.0))).await;
    assert!((outcome.visible_fraction - 749.0 / 2000.0).abs() < 0.01);
    assert!(note(&outcome).contains("shows only about 37%"));

    // A pane closed to nothing gives no number at all.
    let mut pane = docked();
    pane.entry.widget_size = Some(size(740.0, 0.0));
    pane.shows(measured(1900.0, 0.0));
    let outcome = pane.apply(to(1900.0, 200.0)).await;
    assert_eq!(outcome.visible_fraction, 1.0);
    assert!(!outcome.exact);

    let pane = self::docked();
    pane.shows(measured(1920.0, 1080.0));
    let outcome = pane
        .apply(placed_at(WindowAnchor::TopLeft, to(1920.0, 1080.0)))
        .await;
    assert_eq!(
        note(&outcome),
        "`position` was ignored: this pane is docked inside the task window, so it has no position on the display of \
         its own. Call kangentic_browser_pop_out first, then set_viewport { position: \"top-left\" }."
    );
}

#[tokio::test(start_paused = true)]
async fn says_what_a_screenshot_will_hold() {
    let fit = 740.0 / 1920.0;
    // The pane as the note names it: as reported, through the window's own zoom, and as measured now.
    for (host_zoom, now, named) in [
        (1.0, None, "740x749"),
        (1.25, None, "925x936"),
        (1.0, Some(size(500.0, 600.0)), "500x600"),
    ] {
        let pane = docked();
        pane.shows(with_ratio(1920.0, 1080.0, fit));
        *pane.world.places.zoom.lock().unwrap() = host_zoom;
        *pane.world.places.pane.lock().unwrap() = (0, now);
        let outcome = pane.apply(to(1920.0, 1080.0)).await;
        assert!(
            note(&outcome).contains(&format!("the most this {named} pane can hold.")),
            "{}",
            note(&outcome)
        );
        if now.is_none() {
            assert!(
                note(&outcome).starts_with(
                    "Screenshots of this viewport come back at 740x416 (0.39 image px"
                )
            );
        }
    }

    let pane = docked();
    pane.shows(with_ratio(1920.0, 1080.0, 2.0));
    let request = ViewportRequest {
        device_scale_factor: Some(2.0),
        ..to(1920.0, 1080.0)
    };
    let outcome = pane.apply(request).await;
    assert_eq!(outcome.device_scale_factor, 2.0);
    assert!(
        note(&outcome).contains("The page sees devicePixelRatio 2.00 and loads its assets for it")
    );
}

#[tokio::test(start_paused = true)]
async fn puts_back_what_the_user_had() {
    let pane = docked();
    pane.page.change(|page| page.zoom = 0.9);
    pane.apply(to(1920.0, 1080.0)).await;
    pane.apply(to(1600.0, 900.0)).await;
    pane.shows(with_ratio(740.0, 749.0, 1.25));
    let outcome = pane.clear().await;
    assert_eq!(pane.zoom(), 0.9);
    assert_eq!(
        pane.page.sent("Emulation.clearDeviceMetricsOverride").len(),
        1
    );
    assert_eq!(pane.world.viewports.get(pane.guest.id), None);
    assert_eq!(
        (outcome.viewport, outcome.device_scale_factor),
        (PANE, 1.25)
    );
    assert_eq!(
        (outcome.pane_height_fill, outcome.exact, outcome.note),
        (1.0, true, None)
    );

    // Nothing was set, so the zoom is the user's own.
    let pane = docked();
    pane.shows(json!({ "exceptionDetails": {} }));
    let outcome = pane.clear().await;
    assert_eq!(outcome.device_scale_factor, 0.0);
    assert_eq!(pane.page.did(), Vec::<String>::new());

    let window = FakeAppWindow::sized(1600.0, 900.0);
    let popped = popped_out(&window, 0.0);
    let outcome = popped.clear().await;
    assert_eq!(window.did(), Vec::<String>::new());
    assert_eq!(
        note(&outcome),
        "This surface is a detached window, so nothing was resized: the window is the user's to place and is still at \
         1600x900. The override is no longer tracked. Pass a width and height to resize it, or kangentic_browser_dock \
         to put it back in the task."
    );
}

// The original's page is a new one in the other window, so it has none of this.
#[tokio::test(start_paused = true)]
async fn a_page_that_moves_leaves_behind_what_an_agent_had_set() {
    let pane = docked();
    pane.page.change(|page| page.zoom = 0.9);
    pane.apply(to(1920.0, 1080.0)).await;
    assert!(pane.guest.driver.device_metrics().is_some());
    assert!(pane.guest.driver.set_cpu_throttling_rate(4.0).await);
    pane.world
        .throttles
        .remember(pane.guest.id, Some("agent-1"));
    pane.world.registry.move_page(&pane.guest).await;
    assert!(pane.guest.driver.device_metrics().is_none());
    assert_eq!(describe_throttle(&pane.guest), None);
    assert_eq!(pane.zoom(), 0.9);
    assert_eq!(pane.world.viewports.get(pane.guest.id), None);
    assert!(pane.world.throttles.guests_of_session("agent-1").is_empty());
}

#[tokio::test(start_paused = true)]
async fn refuses_when_the_browser_does() {
    let pane = docked();
    pane.page
        .answer("Emulation.setDeviceMetricsOverride", Answer::Refuse("no"));
    let refused = pane.try_apply(to(1920.0, 1080.0)).await.unwrap_err();
    assert_eq!(
        refused.to_string(),
        "Chromium refused the viewport override for this pane. The debugger may have been detached (opening DevTools \
         on the pane does that)."
    );
    assert_eq!(pane.world.viewports.get(pane.guest.id), None);
}

#[tokio::test(start_paused = true)]
async fn fails_when_the_page_goes_meanwhile() {
    const GONE: &str = "Object has been destroyed";
    let soon = async |act: &dyn Fn()| {
        tokio::time::sleep(Duration::from_millis(100)).await;
        act();
    };
    for request in [to(1920.0, 1080.0), at_zoom(1.0, to(1920.0, 1080.0))] {
        // The layout never comes, so it waits.
        let pane = docked();
        let destroy = || pane.page.destroy();
        let (applied, ()) = tokio::join!(pane.try_apply(request), soon(&destroy));
        assert_eq!(applied.unwrap_err().to_string(), GONE);
        assert_eq!(pane.world.viewports.get(pane.guest.id), None);
        assert_eq!(pane.try_apply(request).await.unwrap_err().to_string(), GONE);
    }
    let window = FakeAppWindow::sized(1280.0, 800.0);
    let popped = popped_out(&window, 0.0);
    popped.shows(measured(1.0, 1.0));
    let close = || window.change(|window| window.is_destroyed = true);
    let (applied, ()) = tokio::join!(popped.try_apply(to(1920.0, 1080.0)), soon(&close));
    assert_eq!(applied.unwrap_err().to_string(), GONE);

    let pane = docked();
    pane.apply(to(1920.0, 1080.0)).await;
    pane.page.destroy();
    assert_eq!(pane.try_clear().await.unwrap_err().to_string(), GONE);
    // As in the original, the record goes only after the zoom is back.
    assert!(pane.world.viewports.get(pane.guest.id).is_some());
    let cleared = || pane.page.sent("Emulation.clearDeviceMetricsOverride").len();
    let before = cleared();
    pane.world.sizes.release(&pane.guest).await;
    assert_eq!(pane.world.viewports.get(pane.guest.id), None);
    assert_eq!(cleared(), before);
}

#[tokio::test(start_paused = true)]
async fn asks_the_browser_when_the_page_does_not_say_its_size() {
    let window = FakeAppWindow::sized(1600.0, 900.0);
    let popped = popped_out(&window, 0.0);
    popped.page.change(|page| page.zoom = 0.5);
    popped.apply(to(1600.0, 900.0)).await;
    assert_eq!(popped.zoom(), 1.0);
    popped.shows(json!({ "exceptionDetails": {} }));
    popped
        .page
        .answer("Page.getLayoutMetrics", Answer::Value(json!({})));
    let outcome = popped.clear().await;
    assert!(note(&outcome).contains("is still at ?x?."));
    assert_eq!(outcome.viewport, size(0.0, 0.0));
    let layout = json!({ "cssLayoutViewport": { "clientWidth": 1585, "clientHeight": 900 } });
    popped
        .page
        .answer("Page.getLayoutMetrics", Answer::Value(layout));
    let outcome = popped.clear().await;
    assert!(note(&outcome).contains("is still at 1585x900."));
}

#[tokio::test(start_paused = true)]
async fn takes_an_ended_sessions_size_off_its_panes() {
    let pushed = Arc::<Mutex<Vec<(u32, bool)>>>::default();
    let pane = docked();
    let hears = Arc::clone(&pushed);
    pane.world.viewports.set_sender(Some(Arc::new(
        move |guest, value: Option<&ViewportOverride>| {
            hears.lock().unwrap().push((guest, value.is_some()));
        },
    )));
    pane.apply(to(1920.0, 1080.0)).await;
    let kept = pane.world.viewports.get(1).unwrap();
    assert!(kept.applied_at.starts_with("2026-01-01T"));
    let other = |session: &str| ViewportOverride {
        session_id: Some(session.to_owned()),
        ..kept.clone()
    };
    pane.world.page("http://localhost/two");
    pane.world.viewports.remember(2, other("agent-2"));
    pane.world.viewports.remember(9, other("agent-1"));
    pane.world.sizes.release_for_session("agent-1").await;
    let has = |guest| pane.world.viewports.get(guest).is_some();
    assert_eq!([has(1), has(2), has(9)], [false, true, false]);
    assert!(pane.guest.driver.device_metrics().is_none());
    // The user's own zoom does not come back here, as in the original.
    assert_eq!(pane.zoom(), 740.0 / 1920.0);
    assert_eq!(*pushed.lock().unwrap(), [(1, true), (1, false)]);
}

#[tokio::test(start_paused = true)]
async fn bounds_a_screenshot_by_the_pane() {
    let mut pane = docked();
    let places = Arc::clone(&pane.world.places);
    let window = places.window.lock().unwrap().clone().unwrap();
    window.change(|window| {
        window.display = Some(kangentic_browser_sessions::host::app_windows::Display {
            scale_factor: 1.5,
            ..SCREEN
        })
    });
    let surface = |pane: &Sized| {
        pane.world
            .sizes
            .guest_capture_surface(&pane.guest, &pane.entry)
    };
    let reported = surface(&pane).unwrap();
    assert_eq!(
        (reported.widget.width, reported.widget.height),
        (740.0, 749.0)
    );
    assert_eq!(reported.widget_source, WidgetSource::Reported);
    assert_eq!((reported.display_scale, reported.current), (1.5, None));
    *places.zoom.lock().unwrap() = 1.25;
    assert_eq!(surface(&pane).unwrap().widget.width, 925.0);
    *places.zoom.lock().unwrap() = 1.0;

    pane.entry.widget_size = None;
    let fallback = surface(&pane).unwrap();
    assert_eq!(
        (fallback.widget.width, fallback.widget.height),
        (2545.0, 1272.0)
    );
    assert_eq!(fallback.widget_source, WidgetSource::Fallback);
    window.change(|window| window.is_minimized = true);
    assert_eq!(surface(&pane).unwrap().widget.width, 2560.0);
    window.change(|window| window.is_destroyed = true);
    assert!(surface(&pane).is_none());
    pane.entry.kind = BrowserSurfaceKind::Lane;
    assert!(surface(&pane).is_none());
}

#[tokio::test(start_paused = true)]
async fn measures_the_pane_as_a_screenshot_is_taken() {
    let pane = docked();
    let places = &pane.world.places;
    let set = |after, size| *places.pane.lock().unwrap() = (after, size);
    let now = || async {
        let surface = pane
            .world
            .sizes
            .capture_surface_at_capture_time(&pane.guest, &pane.entry);
        let current = surface.await.unwrap().current;
        current.map(|size| (size.width, size.height))
    };
    set(0, Some(size(500.0, 600.0)));
    // The page itself knows its pane while no size is set on it.
    assert_eq!(now().await, None);
    assert_eq!(places.measured.load(Ordering::SeqCst), 0);
    pane.apply(to(1920.0, 1080.0)).await;
    *places.zoom.lock().unwrap() = 1.25;
    assert_eq!(now().await, Some((625.0, 750.0)));
    for (after, size) in [
        (0, None),
        (0, Some(size(0.0, 600.0))),
        (0, Some(size(f64::NAN, 600.0))),
        (1_000, Some(size(500.0, 600.0))),
    ] {
        set(after, size);
        let began = Instant::now();
        assert_eq!(now().await, None);
        assert!(began.elapsed() <= CURRENT_PANE_READ_TIMEOUT + Duration::from_millis(1));
    }
    // A page with no window around it has nobody to ask.
    set(0, Some(size(500.0, 600.0)));
    pane.page.change(|page| page.has_host = false);
    assert_eq!(now().await, None);
}

/// A pane nobody can see keeps its old layout until something draws it.
#[tokio::test(start_paused = true)]
async fn draws_a_hidden_pane_while_it_waits() {
    let pane = docked();
    pane.page.answer(
        "Runtime.evaluate",
        Answer::Read(Arc::new(|page| {
            if page.frames_taken > 0 {
                with_ratio(3800.0, 2000.0, 0.25)
            } else {
                with_ratio(2054.0, 1081.0, 0.4625)
            }
        })),
    );
    let outcome = pane.apply(to(3800.0, 2000.0)).await;
    assert_eq!(
        (outcome.viewport, outcome.exact),
        (size(3800.0, 2000.0), true)
    );
    assert_eq!(outcome.device_scale_factor, 0.25);
    // And no longer than that.
    let taken = || pane.page.change(|page| page.frames_taken);
    let after = taken();
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(taken(), after);
}

/// The window cannot get smaller than it is, so asking again would change nothing.
#[tokio::test(start_paused = true)]
async fn stops_resizing_a_window_that_has_reached_its_smallest_size() {
    let window = FakeAppWindow::sized(1280.0, 800.0);
    // The page reads 100 higher than the window's content.
    let popped = popped_out(&window, -100.0);
    let outcome = popped.apply(to(128.0, 128.0)).await;
    assert!(!outcome.exact);
    let sizes: Vec<_> = window.did();
    let sizes = sizes.iter().filter(|did| did.starts_with("size "));
    assert_eq!(sizes.collect::<Vec<_>>(), ["size 128x128"]);
}

#[tokio::test(start_paused = true)]
async fn keeps_the_zoom_an_agent_asks_for_in_a_popped_out_window() {
    let window = FakeAppWindow::sized(1280.0, 800.0);
    let popped = popped_out(&window, 0.0);
    popped.apply(at_zoom(0.5, to(800.0, 600.0))).await;
    assert_eq!(popped.zoom(), 0.5);
}

#[tokio::test(start_paused = true)]
async fn says_so_when_the_popped_out_window_closes_while_it_is_being_sized() {
    let window = FakeAppWindow::sized(1280.0, 800.0);
    let popped = popped_out(&window, 0.0);
    let late = Answer::After(200, Ok(measured(1280.0, 800.0)));
    popped.page.answer("Runtime.evaluate", late);
    let (refused, ()) = tokio::join!(popped.try_apply(to(800.0, 600.0)), async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        window.change(|window| window.is_destroyed = true);
    });
    assert_eq!(
        refused.map(|_| ()).unwrap_err().to_string(),
        "The popped-out Browser window closed while its viewport was being set. Retry, and the docked pane will be \
         used instead."
    );
}

#[tokio::test(start_paused = true)]
async fn names_the_main_display_when_the_page_is_in_no_window() {
    let pane = docked();
    *pane.world.places.window.lock().unwrap() = None;
    let outcome = pane.apply(to(600.0, 700.0)).await;
    assert_eq!(outcome.display, Some(SCREEN.work_area.size()));
}

/// A host or a page that reports no zoom is at its own size.
#[tokio::test(start_paused = true)]
async fn takes_a_zoom_that_is_no_number_for_one() {
    for zoom in [0.0, f64::NAN] {
        let pane = docked();
        *pane.world.places.zoom.lock().unwrap() = zoom;
        let surface = pane
            .world
            .sizes
            .guest_capture_surface(&pane.guest, &pane.entry);
        assert_eq!(surface.unwrap().widget.width, 740.0, "{zoom}");
        pane.page.change(|page| page.zoom = zoom);
        assert_eq!(pane.clear().await.zoom, 1.0, "{zoom}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_hidden_page_whose_window_is_gone_has_no_size_left() {
    let mut pane = docked();
    pane.entry.kind = BrowserSurfaceKind::Lane;
    let outcome = pane.clear().await;
    assert_eq!(outcome.viewport, size(0.0, 0.0));
}

#[tokio::test(start_paused = true)]
async fn letting_go_of_a_page_nobody_sized_tells_the_browser_nothing() {
    let pane = docked();
    let told = Arc::new(Mutex::new(Vec::new()));
    let tells = Arc::clone(&told);
    pane.world
        .viewports
        .set_sender(Some(Arc::new(move |guest, _| {
            tells.lock().unwrap().push(guest);
        })));
    pane.world.sizes.release(&pane.guest).await;
    let cleared = pane.page.sent("Emulation.clearDeviceMetricsOverride");
    assert!(cleared.is_empty());
    assert!(told.lock().unwrap().is_empty());
}
