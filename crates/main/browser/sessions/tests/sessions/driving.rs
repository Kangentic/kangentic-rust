//! One call on a page. The answers come from recordings, and the order of things from the cases of
//! `browser-pane-driver`, `agent-input-arm-order`, `browser-navigate-refused` and
//! `error-reporting-mcp-browser-behavior` in `tests/unit/`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_browser_cdp::ambiguous_selector::{
    AmbiguousSelectorError, CandidateBox, SelectorCandidate,
};
use kangentic_browser_cdp::capture_bounds::{Point, Size};
use kangentic_browser_cdp::page_read::PageNotAnsweringError;
use kangentic_browser_cdp::{
    CaptureExceedsSurfaceError, CaptureHoldDiagnostics, ClickButton, CommandError, DialogResponse,
    DriverError, HostGapMark, KeyboardFocusNotInGuestError, Machine, ObserveTierInputError,
    ScreenshotNotCompositedError,
};
use kangentic_browser_sessions::drive::navigation::{
    NAVIGATE_TIMEOUT, NavigationRefusedByPageError, navigate_guest, validate_navigation_url,
};
use kangentic_browser_sessions::drive::pane_driver::{
    BodyError, DriveRefusal, DriveRequest, DriveTier, Driven, USERS_PAGE_NOTE, capability_gate,
};
use kangentic_browser_sessions::drive::targets::TargetSelector;
use kangentic_browser_sessions::drive::viewport::ViewportRequest;
use kangentic_browser_sessions::host::outside::{FailureLevel, HandledFailure, HostGap};
use kangentic_browser_sessions::registry::guests::{Guest, GuestOwner};
use kangentic_browser_sessions::registry::{
    BrowserSurfaceKind, PaneUnregisterReason, RegisterSurface,
};
use kangentic_shared_domain::browser::ResolvedBrowserAutomationConfig;
use kangentic_shared_types::BrowserPaneVisibility;
use serde_json::{Map, Value, json};
use tokio::sync::Notify;
use tokio::time::{sleep, timeout};

use crate::app_windows::FakeAppWindow;
use crate::cases;
use crate::fakes::{Answer, FakePage, World, drive_lines};

const ALL: ResolvedBrowserAutomationConfig = ResolvedBrowserAutomationConfig {
    enabled: true,
    allow_interaction: true,
    allow_navigation: true,
    allow_eval: true,
    restrict_navigation_to_localhost: false,
};
const TAKES_PANE: [DriveTier; 3] = [DriveTier::Interact, DriveTier::Navigate, DriveTier::Eval];

fn refusal_json(refusal: &DriveRefusal) -> Value {
    let mut answer = json!({ "kind": refusal.kind, "detail": refusal.detail });
    if let Some(total) = refusal.total {
        answer["total"] = json!(total.round() as i64);
    }
    if let Some(candidates) = &refusal.candidates {
        answer["candidates"] = json!(candidates);
    }
    answer
}

fn report_json(failure: &HandledFailure) -> Value {
    let object = |tags: &[(&'static str, String)]| -> Map<String, Value> {
        tags.iter()
            .map(|(name, value)| ((*name).to_owned(), json!(value)))
            .collect()
    };
    let level = match failure.level {
        FailureLevel::Warning => "warning",
        FailureLevel::Error => "error",
    };
    json!({
        "name": failure.name,
        "tags": object(&failure.tags),
        "detailTags": object(&failure.detail_tags),
        "level": level,
    })
}

fn request(capability: DriveTier) -> DriveRequest {
    DriveRequest {
        selector: TargetSelector {
            project_id: Some("p1".to_owned()),
            caller_session_id: Some("12345678-90ab".to_owned()),
            ..TargetSelector::default()
        },
        capability,
        config: ALL,
        lock_wait: None,
    }
}

fn pane(guest: u32) -> RegisterSurface {
    RegisterSurface {
        owner_session_id: None,
        task_id: "task-a".to_owned(),
        project_id: Some("p1".to_owned()),
        guest,
        url: None,
        handle: Some("pane_a".to_owned()),
        kind: None,
        visibility: None,
    }
}

fn world_with(entry: RegisterSurface) -> (World, Arc<Guest>, FakePage) {
    let world = World::new();
    let (guest, page) = world.page("http://localhost/");
    assert_eq!(guest.id, entry.guest);
    world.registry.register(entry);
    (world, guest, page)
}

fn world_with_pane() -> (World, Arc<Guest>, FakePage) {
    world_with(pane(1))
}

/// The recorded error, by its name in `fixtures/record/driving.ts`.
fn recorded_error(name: &str, fields: &Value) -> BodyError {
    let candidate = SelectorCandidate {
        index: 0.0,
        tag: "button".to_owned(),
        text: "Save".to_owned(),
        id: None,
        role: None,
        aria_label: None,
        name: None,
        in_dialog: false,
        topmost: Some(true),
        bounds: CandidateBox {
            x: 1.0,
            y: 2.0,
            width: 3.0,
            height: 4.0,
        },
        selector: "button".to_owned(),
    };
    let size = |width| Size {
        width,
        height: 100.0,
    };
    BodyError::Driver(match name {
        "plain" => return BodyError::Other("No element matches #gone".to_owned()),
        "refused" => {
            let url = "http://localhost:3000/next".to_owned();
            return NavigationRefusedByPageError { url }.into();
        }
        "focus" => KeyboardFocusNotInGuestError.into(),
        "silent" => PageNotAnsweringError.into(),
        "observe" => ObserveTierInputError {
            primitive: "dispatchClick",
        }
        .into(),
        "ambiguous" => Box::new(AmbiguousSelectorError {
            selector: "button".to_owned(),
            total: 2.0,
            candidates: vec![candidate],
        })
        .into(),
        "timeout" => no_frame(fields),
        "exceeds" => {
            // The original works this one out from the two sizes.
            let mut fields = fields.clone();
            fields["overshoot"] = json!("1.6-3");
            Box::new(CaptureExceedsSurfaceError {
                image: size(200.0),
                bound: size(100.0),
                diagnostics: serde_json::from_value(fields).unwrap(),
            })
            .into()
        }
        other => panic!("no error {other}"),
    })
}

fn no_frame(fields: &Value) -> DriverError {
    let diagnostics: CaptureHoldDiagnostics = serde_json::from_value(fields.clone()).unwrap();
    let host_gap_mark = HostGapMark(Arc::new(()));
    Box::new(ScreenshotNotCompositedError {
        diagnostics,
        host_gap_mark,
    })
    .into()
}

#[tokio::test(start_paused = true)]
async fn answers_logs_and_reports_as_the_original() {
    drive_lines();
    for case in cases("with-guest") {
        let outcome: Value = case.argument(0);
        let is = |field: &str| outcome[field] == json!(true);
        let entry = &outcome["entry"];
        let (world, _, page) = world_with(RegisterSurface {
            visibility: serde_json::from_value(entry["visibility"].clone()).unwrap(),
            kind: serde_json::from_value(entry["kind"].clone()).unwrap(),
            ..pane(1)
        });
        if is("poppedOut") {
            let window = FakeAppWindow::sized(1280.0, 800.0);
            world.pop_outs.add("p1", "task-a", &window);
        }
        page.change(|page| {
            page.is_crashed = is("crashed");
            page.refuses_attach = is("refusesAttach");
            page.refuses_reload = true;
        });
        let capability: Option<DriveTier> =
            serde_json::from_value(outcome["capability"].clone()).unwrap();
        let error = outcome["error"].as_str().map(|name| {
            let fields = outcome.get("fields").cloned().unwrap_or(Value::Null);
            recorded_error(name, &fields)
        });
        let request = request(capability.unwrap_or(DriveTier::Observe));
        let answer = world
            .driver
            .with_guest(request, move |_, entry| async move {
                error.map_or(Ok(entry.session_id), Err)
            })
            .await;
        let result = match &answer {
            Ok(Driven { data, note: None }) => json!({ "ok": true, "data": data }),
            Ok(told) => panic!("nobody took this page back: {told:?}"),
            Err(refusal) => json!({ "ok": false, "error": refusal_json(refusal) }),
        };
        let reports: Vec<_> = world
            .told
            .failures
            .lock()
            .unwrap()
            .iter()
            .map(report_json)
            .collect();
        case.assert_returns(&json!({ "result": result, "reports": reports, "log": drive_lines() }));
    }
}

#[test]
fn asks_the_settings_first() {
    for case in cases("capability-gate") {
        let refusal = capability_gate(case.argument(0), &case.argument(1)).err();
        case.assert_returns(&refusal.as_ref().map(refusal_json));
    }
}

#[test]
fn keeps_agents_on_web_pages() {
    for case in cases("validate-navigation-url") {
        let answer = validate_navigation_url(&case.argument::<String>(0), &case.argument(1));
        case.assert_returns(&match answer {
            Ok(url) => json!({ "ok": true, "url": url }),
            Err(refusal) => json!({ "ok": false, "error": refusal_json(&refusal) }),
        });
    }
}

#[test]
fn reads_an_ipv6_address_by_its_value() {
    let near = ResolvedBrowserAutomationConfig {
        restrict_navigation_to_localhost: true,
        ..ALL
    };
    for (host, is_allowed) in [
        ("[fc00::1]", true),
        ("[fd12::1]", true),
        ("[FDFF:1::]", true),
        ("[::1]", true),
        ("fcgi", true),
        ("fd-box.local", true),
        ("127.0.0.1", true),
        ("10.1.2.3", true),
        ("fcgi.example.com", false),
        ("fd.example.com", false),
        ("fd12.example.com", false),
        ("[fd::1]", false),
        ("[fc::1]", false),
        ("[fe80::1]", false),
        ("[2001:db8::1]", false),
    ] {
        let url = format!("http://{host}:3000/");
        assert_eq!(
            validate_navigation_url(&url, &near).is_ok(),
            is_allowed,
            "{host}"
        );
        assert!(validate_navigation_url(&url, &ALL).is_ok(), "{host}");
    }
}

#[tokio::test(start_paused = true)]
async fn ends_a_navigation_as_the_original() {
    for case in cases("navigate-guest") {
        let (_world, guest, page) = world_with_pane();
        let ends: String = case.argument(1);
        page.change(|page| {
            page.load = match ends.as_str() {
                "never" => None,
                "loaded" => Some((0, Ok(()))),
                error => Some((0, Err(CommandError::new(error)))),
            };
        });
        let answer = navigate_guest(&guest, &case.argument::<String>(0)).await;
        case.assert_result(&answer.map(|()| "loaded"));
    }
}

/// How a navigation ends when the page raises these dialogs, each at its millisecond, and the load fails.
async fn navigate_with_dialogs(dialogs: &[(u64, &str)], accept: bool) -> (String, usize) {
    let (_world, guest, page) = world_with_pane();
    assert!(guest.driver.attach());
    guest.driver.wait_for_dialog_interception().await;
    if accept {
        assert!(guest.driver.set_dialog_response(DialogResponse {
            accept,
            prompt_text: None,
            once: true,
        }));
    }
    let raise = |kind: &str| {
        page.emit(
            "Page.javascriptDialogOpening",
            json!({ "type": kind, "message": "" }),
        )
    };
    for (_, kind) in dialogs.iter().filter(|(at, _)| *at == 0) {
        raise(kind);
    }
    sleep(Duration::from_millis(1000)).await;
    page.change(|page| page.load = Some((100, Err(CommandError::new("ERR_FAILED (-2) loading")))));
    let (answer, allowed) = tokio::join!(navigate_guest(&guest, "http://localhost/next"), async {
        sleep(Duration::from_millis(50)).await;
        let allowed = page.change(|page| page.unload_allowed);
        for (_, kind) in dialogs.iter().filter(|(at, _)| *at > 0) {
            raise(kind);
        }
        allowed
    });
    assert_eq!(page.change(|page| page.unload_allowed), 0);
    (answer.unwrap_err().to_string(), allowed)
}

#[tokio::test(start_paused = true)]
async fn says_when_the_page_would_not_be_left() {
    let (refused, allowed) = navigate_with_dialogs(&[(1, "beforeunload")], false).await;
    assert!(
        refused.contains("beforeunload") && refused.contains("kangentic_browser_handle_dialog")
    );
    assert_eq!(allowed, 0);
    let own_error = "ERR_FAILED (-2) loading";
    for (dialogs, accept) in [
        // Of an earlier attempt, of another kind, and one that was accepted.
        ([(0, "beforeunload")], false),
        ([(1, "confirm")], false),
        ([(1, "beforeunload")], true),
    ] {
        let (error, allowed) = navigate_with_dialogs(&dialogs, accept).await;
        assert_eq!(error, own_error);
        assert_eq!(allowed, usize::from(accept));
    }
}

#[tokio::test(start_paused = true)]
async fn prepares_the_page_before_the_work() {
    for capability in [DriveTier::Observe].into_iter().chain(TAKES_PANE) {
        for is_attached in [false, true] {
            let (world, guest, page) = world_with_pane();
            assert!(!is_attached || guest.driver.attach());
            page.answer("Page.enable", Answer::After(50, Ok(json!({}))));
            page.answer(
                "WebAuthn.addVirtualAuthenticator",
                Answer::After(50, Ok(json!({ "authenticatorId": "1" }))),
            );
            world.computer.wait(60_000);
            let sees = page.clone();
            let began = tokio::time::Instant::now();
            let ready = world
                .driver
                .with_guest(request(capability), move |guest, _| async move {
                    let sent = |method: &str| sees.sent(method).len();
                    Ok((
                        began.elapsed().as_millis(),
                        guest.driver.is_attached(),
                        sent("Emulation.setFocusEmulationEnabled"),
                        sent("WebAuthn.addVirtualAuthenticator"),
                    ))
                })
                .await
                .unwrap()
                .data;
            let takes_pane = capability != DriveTier::Observe;
            let waited = 50 * (u128::from(!is_attached) + u128::from(takes_pane));
            assert_eq!(ready, (waited, true, 1, usize::from(takes_pane)));
            let is_marked = world.passkeys.is_under_agent_control(Some("p1"), "task-a");
            assert_eq!(is_marked, takes_pane);
            let entry = world.registry.get("pane_a").unwrap();
            assert_eq!(entry.last_used_at - entry.registered_at, 60_000);
            assert!(page.did().is_empty());
            let asked = page.change(|page| page.asked_for_keyboard);
            assert_eq!(asked, usize::from(takes_pane));
        }
    }
}

/// A call that only watches moves no focus on a user's page, and on one that an agent has it does.
#[tokio::test(start_paused = true)]
async fn a_look_at_an_agents_page_gives_it_a_focus() {
    let (world, _, page) = world_with_users_pane();
    world
        .passkeys
        .mark_agent_control(Some("p1"), Some("task-a"));
    assert_eq!(note_of(&world, DriveTier::Observe).await, None);
    assert_eq!(page.sent("Emulation.setFocusEmulationEnabled").len(), 1);
    assert!(page.is_connected());
}

#[tokio::test(start_paused = true)]
async fn a_refused_call_touches_nothing() {
    let (world, _, page) = world_with_pane();
    let signalled = signals(&world);
    let refused = |request: DriveRequest| {
        let driver = Arc::clone(&world.driver);
        async move {
            let ran = driver.with_guest(request, |_, _| async { Ok(()) }).await;
            ran.unwrap_err().kind
        }
    };
    let mut gated = request(DriveTier::Interact);
    gated.config.allow_interaction = false;
    assert_eq!(refused(gated).await, "interaction-disabled");
    let mut foreign = request(DriveTier::Interact);
    foreign.selector.project_id = Some("p2".to_owned());
    foreign.selector.session_id = Some("pane_a".to_owned());
    // The page is gone too, and another project's call must not take its entry out.
    page.destroy();
    assert_eq!(refused(foreign).await, "foreign-project");
    assert_eq!(world.registry.len(), 1);
    assert_eq!(
        refused(request(DriveTier::Interact)).await,
        "pane-destroyed"
    );
    assert_eq!(refused(request(DriveTier::Interact)).await, "no-pane-open");

    world.registry.register(pane(7));
    world
        .registry
        .unregister("pane_a", PaneUnregisterReason::RendererUnmount);
    let mut retired = request(DriveTier::Interact);
    retired.selector.session_id = Some("pane_a".to_owned());
    assert_eq!(refused(retired).await, "surface-gone");
    assert!(!page.is_connected());
    assert!(signalled.lock().unwrap().is_empty());
}

type Signals = Arc<Mutex<Vec<(u32, bool)>>>;

/// Collects what the pane hears, and answers at once.
fn signals(world: &World) -> Signals {
    let heard = Signals::default();
    let (hears, input) = (Arc::clone(&heard), Arc::downgrade(&world.input));
    world
        .input
        .set_sender(Some(Arc::new(move |guest, is_active| {
            hears.lock().unwrap().push((guest, is_active));
            if let Some(input) = input.upgrade() {
                input.note_armed(guest);
            }
        })));
    heard
}

const AFTER_BURST: Duration = Duration::from_millis(500);

#[tokio::test(start_paused = true)]
async fn says_when_an_agent_has_the_pane() {
    let (world, guest, _) = world_with_pane();
    let heard = signals(&world);
    let begun = vec![(guest.id, true)];
    let whole = vec![(guest.id, true), (guest.id, false)];
    let take = || std::mem::take(&mut *heard.lock().unwrap());
    for capability in TAKES_PANE {
        // Two calls and a failing one are one burst.
        for fails in [false, false, true] {
            let (input, sees) = (Arc::clone(&world.input), Arc::clone(&heard));
            let begun = begun.clone();
            let work = move |guest: Arc<Guest>, _| async move {
                assert!(input.is_driving(guest.id));
                assert_eq!(*sees.lock().unwrap(), begun);
                if fails {
                    Err(BodyError::Other("no".to_owned()))
                } else {
                    Ok(())
                }
            };
            let answer = world.driver.with_guest(request(capability), work).await;
            assert_eq!(answer.is_err(), fails);
        }
        assert_eq!(*heard.lock().unwrap(), begun);
        sleep(AFTER_BURST).await;
        assert_eq!(take(), whole);
    }

    let input = Arc::clone(&world.input);
    let watched = world
        .driver
        .with_guest(request(DriveTier::Observe), move |guest, _| async move {
            Ok(input.is_driving(guest.id))
        })
        .await;
    assert!(!watched.unwrap().data);
    assert!(take().is_empty());
}

#[tokio::test(start_paused = true)]
async fn ends_the_burst_of_work_that_panics() {
    let (world, guest, _) = world_with_pane();
    let driver = Arc::clone(&world.driver);
    let call = tokio::spawn(async move {
        let work = |_, _| async { panic!("the work failed") };
        driver
            .with_guest::<(), _>(request(DriveTier::Interact), work)
            .await
    });
    assert!(call.await.unwrap_err().is_panic());
    sleep(AFTER_BURST).await;
    assert!(!world.input.is_driving(guest.id));
}

#[tokio::test(start_paused = true)]
async fn waits_until_the_pane_knows() {
    // How long the pane takes to answer, whether it has one, and how long the work waits.
    for (answers_after, has_pane, waits) in
        [(Some(300), true, 300), (None, true, 2000), (None, false, 0)]
    {
        let (world, _, page) = world_with_pane();
        page.change(|page| page.has_host = has_pane);
        let input = Arc::downgrade(&world.input);
        world
            .input
            .set_sender(Some(Arc::new(move |guest, is_active| {
                let input = input.clone();
                if let Some(after) = answers_after.filter(|_| is_active) {
                    tokio::spawn(async move {
                        sleep(Duration::from_millis(after)).await;
                        input.upgrade().unwrap().note_armed(guest);
                    });
                }
            })));
        let began = tokio::time::Instant::now();
        let time = move |_: Arc<Guest>, _| async move { Ok(began.elapsed().as_millis()) };
        let first = world
            .driver
            .with_guest(request(DriveTier::Interact), time)
            .await
            .unwrap()
            .data;
        assert!((waits..waits + 20).contains(&first), "{first} for {waits}");
        // The next call of the burst does not wait again.
        let second = world
            .driver
            .with_guest(request(DriveTier::Interact), time)
            .await
            .unwrap()
            .data;
        assert!(second < waits + 20, "{second} for {waits}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_call_that_watches_cannot_act_on_the_page() {
    let (world, _, page) = world_with_pane();
    page.answer(
        "Runtime.evaluate",
        Answer::Value(json!({ "result": { "value": null } })),
    );
    for (capability, kind) in [
        (DriveTier::Observe, Some("driver-error")),
        (DriveTier::Interact, None),
    ] {
        let answer = world
            .driver
            .with_guest(request(capability), |guest, _| async move {
                let point = Point { x: 1.0, y: 1.0 };
                guest
                    .driver
                    .press_and_release(point, ClickButton::Left)
                    .await?;
                Ok(())
            })
            .await;
        assert_eq!(answer.err().map(|refusal| refusal.kind), kind);
    }
    let failures = world.told.failures.lock().unwrap();
    let names: Vec<_> = failures
        .iter()
        .map(|failure| failure.name.as_str())
        .collect();
    assert_eq!(names, ["ObserveTierInputError"]);
    assert!(!page.sent("Input.dispatchMouseEvent").is_empty());
}

#[tokio::test(start_paused = true)]
async fn takes_one_call_at_a_time() {
    let (world, _, _) = world_with_pane();
    let order = Arc::new(Mutex::new(Vec::new()));
    let run = |name: &'static str, capability, takes| {
        let order = Arc::clone(&order);
        world
            .driver
            .with_guest(request(capability), move |_, _| async move {
                order.lock().unwrap().push(format!("{name} starts"));
                sleep(Duration::from_millis(takes)).await;
                order.lock().unwrap().push(format!("{name} ends"));
                Ok(())
            })
    };
    // The first call on a page also connects to it. After that calls join the queue as they come.
    assert!(run("warm-up", DriveTier::Interact, 0).await.is_ok());
    order.lock().unwrap().clear();
    let (first, second) = tokio::join!(
        run("first", DriveTier::Observe, 200),
        run("second", DriveTier::Interact, 0)
    );
    assert!(first.is_ok() && second.is_ok());
    assert_eq!(
        *order.lock().unwrap(),
        ["first starts", "first ends", "second starts", "second ends"]
    );
}

/// A pane of the task's user, which no agent has yet.
fn world_with_users_pane() -> (World, Arc<Guest>, FakePage) {
    let (world, guest, page) = world_with_pane();
    guest.bind_owner(GuestOwner::new("p1", "task-a"));
    (world, guest, page)
}

/// The note of a call that does nothing on the page.
async fn note_of(world: &World, capability: DriveTier) -> Option<&'static str> {
    let call = world
        .driver
        .with_guest(request(capability), |_, _| async { Ok(()) });
    call.await.unwrap().note
}

#[tokio::test(start_paused = true)]
async fn leaves_a_page_it_only_watched_to_its_user() {
    let (world, guest, page) = world_with_users_pane();
    for _ in 0..3 {
        let sees = page.clone();
        let watches = move |guest: Arc<Guest>, _| async move {
            assert!(guest.driver.is_attached() && sees.is_connected());
            Ok(())
        };
        let call = world
            .driver
            .with_guest(request(DriveTier::Observe), watches);
        assert!(call.await.is_ok());
        assert!(!page.is_connected() && !guest.driver.is_attached());
    }
    // A page that hears of a focus for each look would act on it.
    assert!(
        page.sent("Emulation.setFocusEmulationEnabled").is_empty(),
        "the page heard of a focus nobody made"
    );
    assert!(page.sent("WebAuthn.enable").is_empty());

    // One that waited its turn keeps the driver on for itself.
    let look = || {
        let call = world
            .driver
            .with_guest(request(DriveTier::Observe), |guest, _| async move {
                sleep(Duration::from_millis(50)).await;
                Ok(guest.driver.is_attached())
            });
        async { call.await.unwrap() }
    };
    let (first, second) = tokio::join!(look(), look());
    assert!(first.data && second.data);
    assert_eq!((first.note, second.note), (Some(USERS_PAGE_NOTE), None));
    assert!(!page.is_connected());
}

#[tokio::test(start_paused = true)]
async fn tells_an_agent_once_that_the_page_was_let_go() {
    use DriveTier::{Interact, Observe};
    let (world, guest, page) = world_with_users_pane();
    assert_eq!(note_of(&world, Observe).await, None, "nothing was lost yet");
    for _ in 0..2 {
        assert_eq!(note_of(&world, Observe).await, Some(USERS_PAGE_NOTE));
    }
    // From here the page is the agent's, until its user presses in it.
    assert_eq!(note_of(&world, Interact).await, Some(USERS_PAGE_NOTE));
    for capability in [Interact, Observe, Observe] {
        assert_eq!(note_of(&world, capability).await, None);
        assert!(page.is_connected());
    }
    sleep(AFTER_BURST).await;
    world.passkeys.release_agent_control(&guest);
    assert!(!page.is_connected());

    // A call that fails has no answer to say it in, so the next one says it.
    let fails = |_, _| async { Err::<(), _>(BodyError::Other("no".to_owned())) };
    let failed = world.driver.with_guest(request(Interact), fails).await;
    assert_eq!(failed.unwrap_err().kind, "driver-error");
    assert_eq!(note_of(&world, Interact).await, Some(USERS_PAGE_NOTE));
    sleep(AFTER_BURST).await;
    world.passkeys.release_agent_control(&guest);

    // Nor has one whose caller went away with "pane-busy".
    let slow = DriveRequest {
        lock_wait: Some(Duration::from_secs(1)),
        ..request(Interact)
    };
    let work = |_, _| async {
        sleep(Duration::from_secs(2)).await;
        Ok(())
    };
    let busy = world.driver.with_guest(slow, work).await;
    assert_eq!(busy.unwrap_err().kind, "pane-busy");
    sleep(Duration::from_secs(2)).await;
    assert_eq!(note_of(&world, Interact).await, Some(USERS_PAGE_NOTE));
}

/// The time limit can fire after the work has put the note into its answer, and nobody gets that answer. Two threads
/// and the real clock, because the work is held up between its answer and its end.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_note_in_an_answer_that_came_too_late_stays_for_the_next_call() {
    let (world, _, page) = world_with_users_pane();
    // It lets go of the user's page at its end, so the next answer has the note.
    assert_eq!(note_of(&world, DriveTier::Observe).await, None);
    let (release, held) = std::sync::mpsc::channel::<()>();
    let in_work = page.clone();
    let short = DriveRequest {
        lock_wait: Some(Duration::from_secs(2)),
        ..request(DriveTier::Interact)
    };
    let late = world.driver.with_guest(short, move |_, _| async move {
        // The work is done when the page is next looked at, and its answer is made.
        in_work.change(|page| {
            page.next_look = Some(Box::new(move || {
                let limit = Duration::from_secs(30);
                // The test releases it, or the limit does.
                let _ = tokio::task::block_in_place(|| held.recv_timeout(limit));
            }));
        });
        Ok(())
    });
    assert_eq!(late.await.unwrap_err().kind, "pane-busy");
    release.send(()).unwrap();
    assert_eq!(
        note_of(&world, DriveTier::Interact).await,
        Some(USERS_PAGE_NOTE)
    );
}

/// Nobody waits for the call any more, so only its work can find that the page does not answer.
#[tokio::test(start_paused = true)]
async fn a_call_whose_caller_left_gives_up_on_a_page_that_does_not_answer() {
    let (world, _, page) = world_with_pane();
    page.answer("Page.enable", Answer::After(8000, Ok(json!({}))));
    let short = DriveRequest {
        lock_wait: Some(Duration::from_secs(1)),
        ..request(DriveTier::Observe)
    };
    drive_lines();
    let was_run = Arc::new(AtomicBool::new(false));
    let runs = Arc::clone(&was_run);
    let call = world.driver.with_guest(short, move |_, _| async move {
        runs.store(true, Ordering::SeqCst);
        Ok(())
    });
    assert!(timeout(Duration::from_millis(100), call).await.is_err());
    sleep(Duration::from_secs(20)).await;
    assert!(!was_run.load(Ordering::SeqCst));
    let lines = drive_lines();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].ends_with("dur=1000ms outcome=page-not-answering"),
        "{lines:?}"
    );
}

/// A page whose own code runs on answers nothing, so the driver does not get ready.
#[tokio::test(start_paused = true)]
async fn does_nothing_on_a_page_that_does_not_answer() {
    for (capability, silent) in [
        (DriveTier::Observe, "Page.enable"),
        (DriveTier::Interact, "Page.enable"),
        (DriveTier::Interact, "WebAuthn.addVirtualAuthenticator"),
    ] {
        drive_lines();
        let (world, _, page) = world_with_pane();
        let late = json!({ "authenticatorId": "1" });
        page.answer(silent, Answer::After(8000, Ok(late)));
        let was_run = Arc::new(AtomicBool::new(false));
        let short = |milliseconds| {
            let request = DriveRequest {
                lock_wait: Some(Duration::from_millis(milliseconds)),
                ..request(capability)
            };
            let runs = Arc::clone(&was_run);
            world.driver.with_guest(request, move |_, _| async move {
                runs.store(true, Ordering::SeqCst);
                Ok(())
            })
        };
        let refusal = short(1600).await.unwrap_err();
        assert_eq!(
            (refusal.kind, refusal.detail.as_str()),
            (
                "page-not-answering",
                "The page did not answer within 2s, so its own code is probably still running. Nothing was sent to it. \
                 Use kangentic_browser_wait for an element the finished page shows, then make this call again."
            )
        );
        let lines = drive_lines();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].ends_with("dur=1600ms outcome=page-not-answering"),
            "{lines:?}"
        );
        // Its caller heard that nothing was sent, so nothing is, also once the page answers.
        sleep(Duration::from_secs(8)).await;
        assert!(!was_run.load(Ordering::SeqCst));
        assert!(drive_lines().is_empty());
        assert!(short(100).await.is_ok());
        assert!(was_run.load(Ordering::SeqCst));
    }
    // A short wait is never told as none.
    let (world, _, page) = world_with_pane();
    page.answer("Page.enable", Answer::After(8000, Ok(json!({}))));
    let shortest = DriveRequest {
        lock_wait: Some(Duration::from_millis(100)),
        ..request(DriveTier::Observe)
    };
    let refused = world.driver.with_guest(shortest, |_, _| async { Ok(()) });
    assert!(refused.await.unwrap_err().detail.contains("within 1s"));
}

/// Its caller went away while the pane got ready for an agent, and the page does not answer after that either.
#[tokio::test(start_paused = true)]
async fn a_call_has_one_line_in_the_log_however_long_its_work_goes_on() {
    let (world, _, page) = world_with_pane();
    page.change(|page| page.has_host = true);
    world.input.set_sender(Some(Arc::new(|_, _| {})));
    page.answer("Page.enable", Answer::After(8000, Ok(json!({}))));
    let short = DriveRequest {
        lock_wait: Some(Duration::from_secs(1)),
        ..request(DriveTier::Interact)
    };
    drive_lines();
    let was_run = Arc::new(AtomicBool::new(false));
    let runs = Arc::clone(&was_run);
    let refused = world.driver.with_guest(short, move |_, _| async move {
        runs.store(true, Ordering::SeqCst);
        Ok(())
    });
    assert_eq!(refused.await.unwrap_err().kind, "pane-busy");
    sleep(Duration::from_secs(20)).await;
    let lines = drive_lines();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].ends_with("outcome=pane-busy"), "{lines:?}");
    assert!(!was_run.load(Ordering::SeqCst));
}

/// Each place a call waits at is one where its page can close. The answer then names what became of it.
#[tokio::test(start_paused = true)]
async fn says_that_the_page_closed_while_the_call_waited() {
    let close = |world: &World, page: &FakePage| {
        page.go();
        world
            .registry
            .unregister("pane_a", PaneUnregisterReason::RendererUnmount);
    };
    let soon = Duration::from_millis(50);

    // In the queue, and in the work of the call before it.
    let (world, _, page) = world_with_pane();
    let was_run = Arc::new(AtomicBool::new(false));
    let runs = Arc::clone(&was_run);
    drive_lines();
    let first = world
        .driver
        .with_guest(request(DriveTier::Observe), |_, _| async {
            sleep(Duration::from_millis(200)).await;
            Err::<(), _>(BodyError::Other("No target available".to_owned()))
        });
    let second = world
        .driver
        .with_guest(request(DriveTier::Observe), move |_, _| async move {
            runs.store(true, Ordering::SeqCst);
            Ok(())
        });
    let (first, second, ()) = tokio::join!(first, second, async {
        sleep(soon).await;
        close(&world, &page);
    });
    for refusal in [first.unwrap_err(), second.unwrap_err()] {
        assert_eq!(refusal.kind, "surface-gone");
        assert!(
            refusal.detail.starts_with("Browser surface pane_a (a pane"),
            "{}",
            refusal.detail
        );
    }
    assert!(!was_run.load(Ordering::SeqCst));
    let lines = drive_lines();
    assert_eq!(lines.len(), 2);
    assert!(
        lines
            .iter()
            .all(|line| line.contains("outcome=surface-gone"))
    );
    assert!(world.told.failures.lock().unwrap().is_empty());

    // While its pane gets ready for an agent, and while the page does.
    for silent in [
        None,
        Some("Page.enable"),
        Some("WebAuthn.addVirtualAuthenticator"),
    ] {
        let (world, _, page) = world_with_pane();
        match silent {
            Some(method) => page.answer(method, Answer::After(100, Ok(json!({})))),
            None => world.input.set_sender(Some(Arc::new(|_, _| {}))),
        }
        let call = world
            .driver
            .with_guest(request(DriveTier::Interact), |_, _| async { Ok(()) });
        let (refused, ()) = tokio::join!(call, async {
            sleep(soon).await;
            close(&world, &page);
        });
        assert_eq!(refused.unwrap_err().kind, "surface-gone", "{silent:?}");
    }

    // When its time is over, and while a stopped page starts again.
    let (world, guest, page) = world_with_pane();
    let short = DriveRequest {
        lock_wait: Some(soon * 2),
        ..request(DriveTier::Observe)
    };
    let call = world.driver.with_guest(short, |_, _| async {
        sleep(Duration::from_secs(1)).await;
        Ok(())
    });
    let (refused, ()) = tokio::join!(call, async {
        sleep(soon).await;
        close(&world, &page);
    });
    assert_eq!(refused.unwrap_err().kind, "surface-gone");
    drop(guest);
    let (world, _, page) = world_with_pane();
    page.change(|page| page.is_crashed = true);
    let call = world
        .driver
        .with_guest(request(DriveTier::Navigate), |_, _| async { Ok(()) });
    let (refused, ()) = tokio::join!(call, async {
        sleep(soon).await;
        close(&world, &page);
    });
    assert_eq!(refused.unwrap_err().kind, "surface-gone");
}

/// The close of a page reaches the registry later than the page, and an old one is no longer remembered.
#[tokio::test(start_paused = true)]
async fn names_a_closed_page_that_the_registry_does_not_know() {
    for is_forgotten in [false, true] {
        let (world, _, page) = world_with_pane();
        let call = world
            .driver
            .with_guest(request(DriveTier::Observe), |_, _| async {
                sleep(Duration::from_millis(100)).await;
                Err::<(), _>(BodyError::Other("No target available".to_owned()))
            });
        let (refused, ()) = tokio::join!(call, async {
            sleep(Duration::from_millis(50)).await;
            page.destroy();
            if is_forgotten {
                let registry = &world.registry;
                registry.unregister("pane_a", PaneUnregisterReason::RendererUnmount);
                for guest in 10..80 {
                    let handle = format!("pane_{guest}");
                    registry.register(RegisterSurface {
                        handle: Some(handle.clone()),
                        ..pane(guest)
                    });
                    registry.unregister(&handle, PaneUnregisterReason::RendererUnmount);
                }
            }
        });
        let refusal = refused.unwrap_err();
        assert_eq!(refusal.kind, "surface-gone");
        let plain = "Browser surface pane_a closed while this call waited. Call kangentic_browser_open_pane to open \
                     your own browser again.";
        assert_eq!(refusal.detail == plain, is_forgotten, "{}", refusal.detail);
        assert!(world.registry.get("pane_a").is_none());
    }
}

/// The first call connects to the page, and the others wait for that as well.
#[tokio::test(start_paused = true)]
async fn keeps_the_order_of_calls_on_a_new_page() {
    for capability in [DriveTier::Observe, DriveTier::Interact] {
        for _ in 0..20 {
            let (world, _, page) = world_with_pane();
            page.answer("Page.enable", Answer::After(50, Ok(json!({}))));
            page.answer(
                "WebAuthn.addVirtualAuthenticator",
                Answer::After(50, Ok(json!({ "authenticatorId": "1" }))),
            );
            let order = Arc::new(Mutex::new(Vec::new()));
            let world = Arc::new(world);
            let mut calls = Vec::new();
            for call in 0..8 {
                let (world, order) = (Arc::clone(&world), Arc::clone(&order));
                calls.push(tokio::spawn(async move {
                    let body = move |_, _| async move {
                        order.lock().unwrap().push(call);
                        Ok(())
                    };
                    world.driver.with_guest(request(capability), body).await
                }));
                tokio::task::yield_now().await;
            }
            for call in calls {
                assert!(call.await.unwrap().is_ok());
            }
            assert_eq!(
                *order.lock().unwrap(),
                [0, 1, 2, 3, 4, 5, 6, 7],
                "{capability:?}"
            );
        }
    }
}

/// A pane can report another size while the call waits, and a picture is fitted to it.
#[tokio::test(start_paused = true)]
async fn hands_the_work_the_pane_as_it_is_when_its_turn_comes() {
    let (world, guest, _) = world_with_pane();
    let first = world
        .driver
        .with_guest(request(DriveTier::Observe), |_, _| async {
            sleep(Duration::from_millis(100)).await;
            Ok(())
        });
    let second = world
        .driver
        .with_guest(request(DriveTier::Observe), |_, entry| async move {
            Ok(entry.widget_size.map(|size| (size.width, size.height)))
        });
    let (_, seen, ()) = tokio::join!(first, second, async {
        sleep(Duration::from_millis(50)).await;
        assert!(world.registry.set_widget_size(guest.id, 740.0, 749.0));
    });
    assert_eq!(seen.unwrap().data, Some((740.0, 749.0)));
}

/// The user's button gives a page its own size back, whatever the agent does there at that time.
#[tokio::test(start_paused = true)]
async fn the_users_reset_of_a_size_does_not_wait_for_the_agents_action() {
    let (world, guest, page) = world_with_pane();
    let measured = json!({ "result": { "value": { "width": 600.0, "height": 400.0 } } });
    page.answer("Runtime.evaluate", Answer::Value(measured));
    assert!(guest.driver.attach());
    let entry = world.registry.get("pane_a").unwrap();
    let sized = ViewportRequest {
        width: Some(600.0),
        height: Some(400.0),
        ..ViewportRequest::default()
    };
    let applied = world.sizes.apply(&guest, &entry, sized, Some("agent-1"));
    assert!(applied.await.is_ok());
    assert!(guest.driver.device_metrics().is_some());

    let is_done = Arc::new(AtomicBool::new(false));
    let done = Arc::clone(&is_done);
    let action = world
        .driver
        .with_guest(request(DriveTier::Observe), move |_, _| async move {
            sleep(Duration::from_secs(1)).await;
            done.store(true, Ordering::SeqCst);
            Ok(())
        });
    let reset = async {
        sleep(Duration::from_millis(50)).await;
        world.sizes.release(&guest).await;
        assert!(!is_done.load(Ordering::SeqCst));
        assert!(guest.driver.device_metrics().is_none());
        assert_eq!(world.viewports.get(guest.id), None);
    };
    let (acted, ()) = tokio::join!(action, reset);
    assert!(acted.is_ok());
}

#[tokio::test(start_paused = true)]
async fn says_whether_a_call_waited_or_ran_too_long() {
    drive_lines();
    let (world, _, _) = world_with_pane();
    let wait = Duration::from_secs(5);
    let short = || DriveRequest {
        lock_wait: Some(wait),
        ..request(DriveTier::Observe)
    };
    let release = Arc::new(Notify::new());
    let held = Arc::clone(&release);
    let hold = move |_, _| async move {
        held.notified().await;
        Ok(())
    };
    let ran = world
        .driver
        .with_guest(short(), hold.clone())
        .await
        .unwrap_err();
    assert_eq!(ran.kind, "pane-busy");
    let line = drive_lines().remove(0);
    assert!(
        line.contains("waited=0ms dur=5000ms outcome=pane-busy"),
        "{line}"
    );

    // The work goes on, so the next call waits behind it.
    let was_run = Arc::new(AtomicBool::new(false));
    let runs = Arc::clone(&was_run);
    let waited = world
        .driver
        .with_guest(short(), move |_, _| async move {
            runs.store(true, Ordering::SeqCst);
            Ok(())
        })
        .await;
    assert_eq!(waited.unwrap_err().kind, "pane-busy");
    let line = drive_lines().remove(0);
    assert!(
        line.contains("waited=5000ms dur=0ms outcome=pane-busy"),
        "{line}"
    );
    release.notify_one();
    sleep(Duration::from_millis(1)).await;
    assert!(!was_run.load(Ordering::SeqCst));
    assert!(
        world
            .driver
            .with_guest(short(), |_, _| async { Ok(()) })
            .await
            .is_ok()
    );
}

#[tokio::test(start_paused = true)]
async fn starts_a_crashed_page_again_for_a_navigation_only() {
    let (world, guest, page) = world_with_pane();
    let drive = |capability| {
        world
            .driver
            .with_guest(request(capability), |_, _| async { Ok(()) })
    };
    world.crashes.note_stopped(guest.id, "oom");
    page.change(|page| page.is_crashed = true);
    let refusal = drive(DriveTier::Interact).await.unwrap_err();
    assert_eq!(refusal.kind, "page-crashed");
    assert!(refusal.detail.contains("pane_a") && refusal.detail.contains("it ran out of memory"));
    world.crashes.note_stopped(guest.id, "killed");
    assert!(
        drive(DriveTier::Observe)
            .await
            .unwrap_err()
            .detail
            .contains("it crashed")
    );
    assert!(!page.is_connected() && page.did().is_empty());

    // It never comes back. The page counts as used from the start, or it could be closed as idle.
    let began = tokio::time::Instant::now();
    world.computer.wait(60_000);
    drive_lines();
    let (answer, last_used) = tokio::join!(drive(DriveTier::Navigate), async {
        sleep(Duration::from_millis(1)).await;
        world.registry.get("pane_a").unwrap().last_used_at
    });
    assert_eq!(answer.unwrap_err().kind, "page-crashed");
    assert_eq!(began.elapsed(), NAVIGATE_TIMEOUT);
    // The log has the time that was spent on it.
    let line = drive_lines().remove(0);
    let spent = format!(
        "dur={}ms outcome=page-crashed",
        NAVIGATE_TIMEOUT.as_millis()
    );
    assert!(line.ends_with(&spent), "{line}");
    assert!(last_used - world.registry.get("pane_a").unwrap().registered_at >= 60_000);

    let (answer, ()) = tokio::join!(drive(DriveTier::Navigate), async {
        sleep(Duration::from_millis(1)).await;
        world.crashes.note_cleared(guest.id);
        page.change(|page| page.is_crashed = false);
        page.dom_ready();
    });
    assert!(answer.is_ok());
    assert_eq!(page.did(), ["reload", "reload"]);
    assert!(drive(DriveTier::Observe).await.is_ok());
}

#[tokio::test(start_paused = true)]
async fn shares_one_reload_of_a_crashed_page() {
    let (world, guest, page) = world_with_pane();
    let first = world.driver.revive_crashed_guest(&guest);
    let second = world.driver.revive_crashed_guest(&guest);
    page.dom_ready();
    assert_eq!(tokio::join!(first, second), (true, true));
    let third = world.driver.revive_crashed_guest(&guest);
    assert_eq!(page.did(), ["reload", "reload"]);
    page.dom_ready();
    assert!(third.await);

    page.change(|page| page.refuses_reload = true);
    let began = tokio::time::Instant::now();
    assert!(!world.driver.revive_crashed_guest(&guest).await);
    assert!(began.elapsed().is_zero());
    assert_eq!(page.change(|page| page.dom_ready_listeners()), 0);
}

const PAST_ANY_WAIT: Duration = Duration::from_secs(20);

/// What was counted and what was reported for a lost screenshot, right after it and past any wait.
struct Lost {
    world: World,
}

impl Lost {
    fn new(kind: Option<BrowserSurfaceKind>) -> Self {
        let (world, ..) = world_with(RegisterSurface {
            kind,
            visibility: Some(BrowserPaneVisibility::Parked),
            ..pane(1)
        });
        Self { world }
    }

    async fn lose(&self, fields: Value) {
        let work = move |_, _| async move { Err::<(), _>(no_frame(&fields).into()) };
        let answer = self
            .world
            .driver
            .with_guest(request(DriveTier::Observe), work)
            .await;
        assert_eq!(answer.unwrap_err().kind, "driver-error");
    }

    fn counted(&self) -> Vec<String> {
        let lines = self.world.told.take();
        lines
            .into_iter()
            .filter(|line| line.starts_with("event"))
            .collect()
    }

    fn reported_gaps(&self) -> Vec<String> {
        let failures = std::mem::take(&mut *self.world.told.failures.lock().unwrap());
        failures
            .into_iter()
            .map(|failure| failure.detail_tags[0].1.clone())
            .collect()
    }
}

fn found(hold: &str, host_state: &str, cpu: &str) -> Value {
    json!({
        "hold": hold, "hostState": host_state, "hostHold": "none", "guestHold": "none", "cpuSpeedLimit": cpu,
        "documentCommits": "none", "pageLoading": "no", "pageAnswered": "yes",
    })
}

fn event(shape: &str, surface: &str) -> String {
    format!(
        "event browser_capture_unavailable [(\"shape\", \"{shape}\"), (\"surface\", \"{surface}\")]"
    )
}

const LANE: Option<BrowserSurfaceKind> = Some(BrowserSurfaceKind::Lane);

#[tokio::test(start_paused = true)]
async fn counts_a_capture_the_computer_held_up_once() {
    // A slow processor comes first, also while the app may not be running.
    for may_be_descheduled in [false, true] {
        for (kind, hold, host, surface) in [
            (None, "armed", "visible", "parked"),
            (LANE, "no_host", "none", "lane"),
        ] {
            let lost = Lost::new(kind);
            lost.world
                .schedule
                .change(|says| says.may_be_descheduled = may_be_descheduled);
            lost.lose(found(hold, host, "<50")).await;
            lost.lose(found(hold, host, "<50")).await;
            assert_eq!(lost.counted(), [event("cpu_limited", surface)]);
            assert!(lost.reported_gaps().is_empty());
        }
    }
    // A window that is minimized, or cannot be read, explains more than the processor does.
    for host in ["minimized", "none"] {
        let lost = Lost::new(None);
        lost.lose(found("armed", host, "<50")).await;
        assert!(lost.counted().is_empty());
        assert_eq!(lost.reported_gaps(), ["unknown"]);
    }
}

#[tokio::test(start_paused = true)]
async fn counts_a_capture_the_system_did_not_run() {
    for (kind, hold, host, surface) in [
        (None, "armed", "visible", "parked"),
        (LANE, "no_host", "none", "lane"),
    ] {
        let lost = Lost::new(kind);
        lost.world
            .schedule
            .change(|says| says.may_be_descheduled = true);
        lost.lose(found(hold, host, "100")).await;
        assert_eq!(lost.counted(), [event("not_scheduled", surface)]);

        // In front, the host's own word counts it, and without that word it is reported at once.
        let lost = Lost::new(kind);
        lost.world
            .schedule
            .change(|says| (says.can_change, says.gap) = (true, HostGap::Yes));
        lost.lose(found(hold, host, "100")).await;
        assert_eq!(lost.counted(), [event("not_scheduled", surface)]);
        lost.world.schedule.change(|says| says.gap = HostGap::No);
        lost.lose(found(hold, host, "100")).await;
        assert_eq!(lost.reported_gaps(), ["no"]);
        sleep(PAST_ANY_WAIT).await;
        assert!(lost.counted().is_empty() && lost.reported_gaps().is_empty());
    }
}

/// A page with a stylesheet still on its way draws nothing, and its agent was told to wait for it.
#[tokio::test(start_paused = true)]
async fn counts_a_capture_of_a_page_that_was_still_loading() {
    let loading = |hold: &str, host: &str, change: Value| {
        let mut fields = found(hold, host, "100");
        fields["pageLoading"] = json!("yes");
        for (name, value) in change.as_object().unwrap() {
            fields[name] = value.clone();
        }
        fields
    };
    let counted = [
        loading("armed", "visible", json!({ "hostHold": "settled" })),
        loading("armed", "minimized", json!({ "hostHold": "settled" })),
        loading(
            "armed",
            "visible",
            json!({ "hostHold": "settled", "pageAnswered": "unknown" }),
        ),
    ];
    for fields in counted {
        let lost = Lost::new(None);
        for _ in 0..2 {
            lost.lose(fields.clone()).await;
        }
        assert_eq!(lost.counted(), [event("page_loading", "parked")]);
        assert!(lost.reported_gaps().is_empty());
    }
    let lane = Lost::new(LANE);
    lane.lose(loading("no_host", "none", json!({}))).await;
    assert_eq!(lane.counted(), [event("page_loading", "lane")]);

    // Our own window did not draw, no page could, or its own code held it up.
    for fields in [
        loading("armed", "visible", json!({})),
        loading("skipped_hidden", "hidden", json!({})),
        loading(
            "armed",
            "visible",
            json!({ "hostHold": "settled", "pageAnswered": "no" }),
        ),
    ] {
        let lost = Lost::new(None);
        lost.lose(fields).await;
        assert!(lost.counted().is_empty());
        assert_eq!(lost.reported_gaps(), ["unknown"]);
    }

    // What the computer did comes first, because a retry would meet that again.
    let fields = loading("armed", "visible", json!({ "hostHold": "settled" }));
    let lost = Lost::new(None);
    let schedule = &lost.world.schedule;
    schedule.change(|says| (says.can_change, says.gap) = (true, HostGap::Yes));
    lost.lose(fields.clone()).await;
    assert_eq!(lost.counted(), [event("not_scheduled", "parked")]);
    let mut slow = fields;
    slow["cpuSpeedLimit"] = json!("<50");
    lost.lose(slow).await;
    assert_eq!(lost.counted(), [event("cpu_limited", "parked")]);
}

#[tokio::test(start_paused = true)]
async fn waits_for_the_hosts_word_about_a_hidden_window() {
    let hidden = || found("skipped_hidden", "hidden", "100");
    for says_so in [false, true] {
        let lost = Lost::new(None);
        lost.world.schedule.change(|says| {
            (says.can_change, says.gap, says.may_be_descheduled) = (true, HostGap::No, true);
        });
        lost.lose(hidden()).await;
        sleep(Duration::from_millis(14_500)).await;
        assert!(lost.counted().is_empty() && lost.reported_gaps().is_empty());
        if says_so {
            lost.world.schedule.change(|says| says.gap = HostGap::Yes);
        }
        sleep(Duration::from_secs(1)).await;
        let (counted, reported) = (lost.counted(), lost.reported_gaps());
        if says_so {
            assert_eq!(
                (counted, reported),
                (vec![event("not_scheduled", "parked")], vec![])
            );
        } else {
            assert_eq!((counted, reported), (vec![], vec!["no".to_owned()]));
        }
    }
    // With no host to ask, nothing is waited for.
    let lost = Lost::new(None);
    lost.world
        .schedule
        .change(|says| says.may_be_descheduled = true);
    lost.lose(hidden()).await;
    assert_eq!(lost.reported_gaps(), ["unknown"]);
}

#[tokio::test(start_paused = true)]
async fn says_how_long_ago_the_computer_woke() {
    let lost = Lost::new(None);
    lost.world
        .wake
        .note_wake(lost.world.computer.now().as_millisecond());
    lost.world.computer.wait(12_000);
    lost.lose(found("armed", "visible", "100")).await;
    let failures = lost.world.told.failures.lock().unwrap();
    let tag = failures[0]
        .tags
        .iter()
        .find(|(name, _)| *name == "since_wake")
        .unwrap();
    assert_eq!(tag.1, "under_30s");
}
