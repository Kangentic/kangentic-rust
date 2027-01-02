//! When a hidden page opens and closes by itself: the cases of `tests/unit/browser-lane-handoff.test.ts`,
//! `design-browser.test.ts` and `idle-browser-sweep.test.ts`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_browser_sessions::drive::targets::TargetSelector;
use kangentic_browser_sessions::host::outside::{
    FailureLevel, FailureSource, HandledFailure, Reports,
};
use kangentic_browser_sessions::lanes::design_browser::{DesignBrowser, is_on_server, is_web_url};
use kangentic_browser_sessions::lanes::idle_sweep::{
    IDLE_BROWSER_LIMIT, IdleBrowserSweep, IdleSweepParts,
};
use kangentic_browser_sessions::lanes::lane_handoff::{
    HandoffHost, install_lane_handoff, uninstall_lane_handoff,
};
use kangentic_browser_sessions::lanes::{KeptPage, OpenLane};
use kangentic_browser_sessions::pane::pane_reasons::{BrowserPaneReason, PaneReasons};
use kangentic_browser_sessions::registry::guest_stores::ViewportSize;
use kangentic_browser_sessions::registry::{
    AwaitedPane, BrowserSurfaceKind, PaneUnregisterReason, RegisterSurface,
};
use kangentic_shared_domain::browser::browser_partition_for_owner;
use kangentic_shared_types::{BrowserPaneOpenPurpose, BrowserPaneVisibility};
use tokio::runtime::Handle;
use tokio::time::sleep;

use crate::cases;
use crate::desk::{Desk, PROJECT, SESSION, TASK, asks};
use crate::fakes::{FakePage, FakeWindow, World};

const URL: &str = "http://localhost:4200";

#[derive(Default)]
struct FakeApp {
    live: Mutex<Vec<&'static str>>,
    /// The agent ends right after it was asked for.
    ends_once_asked: AtomicBool,
    is_closing: AtomicBool,
}

impl HandoffHost for FakeApp {
    fn has_live_session(&self, owner: &str) -> bool {
        let mut live = self.live.lock().unwrap();
        let is_live = live.contains(&owner);
        if self.ends_once_asked.load(Ordering::Relaxed) {
            live.clear();
        }
        is_live
    }
    fn is_shutting_down(&self) -> bool {
        self.is_closing.load(Ordering::Relaxed)
    }
}

fn handed_off() -> (World, Arc<FakeApp>) {
    let world = World::new();
    let app = hands_off(&world);
    marks(&world, "project-2");
    (world, app)
}

/// An agent has the page of the project's `task-1`.
fn marks(world: &World, project: &str) {
    world
        .passkeys
        .mark_agent_control(Some(project), Some("task-1"));
}

fn is_marked(world: &World) -> bool {
    world
        .passkeys
        .is_under_agent_control(Some("project-2"), "task-1")
}

fn hands_off(world: &World) -> Arc<FakeApp> {
    let app = Arc::new(FakeApp::default());
    app.live.lock().unwrap().push("task-1");
    install_lane_handoff(
        &world.registry,
        &world.lanes,
        &world.guests,
        Arc::clone(&app) as Arc<dyn HandoffHost>,
    );
    app
}

fn pane(guest: u32) -> RegisterSurface {
    RegisterSurface {
        owner_session_id: Some("session-1".to_owned()),
        task_id: "task-1".to_owned(),
        project_id: Some("project-2".to_owned()),
        guest,
        url: Some(URL.to_owned()),
        handle: Some("pane_00000001".to_owned()),
        kind: None,
        visibility: None,
    }
}

async fn settle() {
    sleep(Duration::from_millis(1)).await;
}

#[tokio::test(start_paused = true)]
async fn keeps_an_agents_page_when_its_pane_goes() {
    for reason in [
        PaneUnregisterReason::GuestDestroyed,
        PaneUnregisterReason::RendererUnmount,
    ] {
        let (world, _app) = handed_off();
        world.registry.register(pane(7));
        world.registry.unregister_guest(7, reason);
        settle().await;
        let lane = world.lanes.lane_id_for("task-1").unwrap();
        let entry = world.registry.get(&lane).unwrap();
        assert_eq!(entry.owner_session_id.as_deref(), Some("session-1"));
        assert_eq!(entry.url.as_deref(), Some(URL));
        // The closing pane's own project, whichever is open.
        let window = world.windows.at(0);
        assert_eq!(
            window.request.jar,
            browser_partition_for_owner(Some("project-2"), Some("task-1"))
        );
    }
}

#[tokio::test(start_paused = true)]
async fn replaces_no_page_somebody_meant_to_close() {
    use PaneUnregisterReason::{
        GuestDestroyed, IdleClosed, LaneDestroyed, PageClosed, SelfHealDeadGuest, UserClosed,
    };
    let nothing_opens =
        async |entry: RegisterSurface, reason, change: &dyn Fn(&World, &FakeApp)| {
            let (world, app) = handed_off();
            world.registry.register(entry);
            change(&world, &app);
            world.registry.unregister_guest(7, reason);
            // The page's own end follows and finds nothing.
            world.registry.unregister_guest(7, GuestDestroyed);
            settle().await;
            assert_eq!(world.windows.count(), 0, "{reason:?}");
        };
    for reason in [
        UserClosed,
        PageClosed,
        IdleClosed,
        SelfHealDeadGuest,
        LaneDestroyed,
    ] {
        nothing_opens(pane(7), reason, &|_, _| {}).await;
    }
    nothing_opens(pane(7), GuestDestroyed, &|world, _| {
        world.registry.mark_deliberate_close(&["pane_00000001"]);
    })
    .await;
    nothing_opens(pane(7), GuestDestroyed, &|_, app| {
        app.live.lock().unwrap().clear()
    })
    .await;
    // Only the user has used it, or they took it back with a press.
    nothing_opens(pane(7), GuestDestroyed, &|world, _| {
        world
            .passkeys
            .forget_agent_control(Some("project-2"), "task-1");
    })
    .await;
    nothing_opens(pane(7), GuestDestroyed, &|_, app| {
        app.is_closing.store(true, Ordering::Relaxed);
    })
    .await;
    nothing_opens(pane(7), GuestDestroyed, &|world, _| {
        uninstall_lane_handoff(&world.registry);
    })
    .await;
    let without_url = RegisterSurface {
        url: None,
        ..pane(7)
    };
    nothing_opens(without_url, GuestDestroyed, &|_, _| {}).await;
    let without_project = RegisterSurface {
        project_id: None,
        ..pane(7)
    };
    nothing_opens(without_project, GuestDestroyed, &|_, _| {}).await;
    let a_lane = RegisterSurface {
        kind: Some(BrowserSurfaceKind::Lane),
        ..pane(7)
    };
    nothing_opens(a_lane, GuestDestroyed, &|_, _| {}).await;
}

#[tokio::test(start_paused = true)]
async fn closes_the_lane_of_an_agent_that_ended_meanwhile() {
    let (world, app) = handed_off();
    world.windows.loads(1_000, Ok(()));
    world.registry.register(pane(7));
    world
        .registry
        .unregister_guest(7, PaneUnregisterReason::GuestDestroyed);
    sleep(Duration::from_millis(500)).await;
    assert!(world.lanes.has_lane_for("task-1"));
    app.live.lock().unwrap().clear();
    sleep(Duration::from_secs(1)).await;
    assert!(!world.lanes.has_lane_for("task-1") && !is_marked(&world));
    assert!(world.windows.at(0).is_closed());
}

#[tokio::test(start_paused = true)]
async fn gives_the_page_back_to_a_pane_that_returns() {
    let (world, _app) = handed_off();
    let lane = OpenLane {
        task_id: "task-1".to_owned(),
        project_id: "project-2".to_owned(),
        owner_session_id: None,
        url: URL.to_owned(),
    };
    assert!(world.lanes.open(lane).await.is_ok());
    // A window can still send the number of a page that closed itself.
    world.registry.register(pane(999));
    assert!(world.lanes.has_lane_for("task-1"));
    let (guest, _page) = world.page(URL);
    world.registry.register(RegisterSurface {
        handle: None,
        ..pane(guest.id)
    });
    assert!(!world.lanes.has_lane_for("task-1"));
    assert!(is_marked(&world), "the same agent goes on in the pane");
    settle().await;
    assert_eq!(world.windows.count(), 1);
}

/// A pane of an agent whose page the app can keep, with the window it is kept in.
fn kept() -> (World, u32, FakePage, Arc<FakeWindow>) {
    let (world, _app) = handed_off();
    let (guest, page, window) = keeps(&world, pane(0));
    (world, guest, page, window)
}

/// The pane of a new page registers like this and goes.
fn keeps(world: &World, pane: RegisterSurface) -> (u32, FakePage, Arc<FakeWindow>) {
    let (guest, page) = world.page(URL);
    let size = ViewportSize {
        width: 1280.0,
        height: 800.0,
    };
    let window = FakeWindow::around(&page, size);
    let (keeps, held) = (Arc::clone(&guest), Arc::clone(&window));
    world.lanes.set_keeper(Some(Arc::new(move |asked| {
        (asked == keeps.id).then(|| KeptPage {
            guest: Arc::clone(&keeps),
            window: held.hold(),
        })
    })));
    world.registry.register(RegisterSurface {
        guest: guest.id,
        ..pane
    });
    world
        .registry
        .unregister_guest(guest.id, PaneUnregisterReason::RendererUnmount);
    (guest.id, page, window)
}

/// The original has no such answer, because its page always loads again.
fn says_that_it_goes_on(world: &World, old: &str, now: &str) {
    let asked = TargetSelector {
        session_id: Some(old.to_owned()),
        ..TargetSelector::default()
    };
    let refusal = world.registry.resolve_target(&asked).unwrap_err();
    assert_eq!(refusal.kind, "surface-gone");
    let said = format!(
        "did not reload, so its document, sessionStorage and in-memory state are still there. It is {now} "
    );
    assert!(refusal.detail.contains(&said), "{}", refusal.detail);
}

/// An agent opens an address while it has the page of the pane that went. The pane takes that page as it is.
#[tokio::test(start_paused = true)]
async fn a_kept_page_loads_the_address_an_agent_opens_a_pane_with() {
    for url in [None, Some("http://localhost:4200/next")] {
        let desk = Desk::new();
        let _app = hands_off(&desk);
        marks(&desk, PROJECT);
        let of_task = RegisterSurface {
            owner_session_id: Some(SESSION.to_owned()),
            task_id: TASK.to_owned(),
            project_id: Some(PROJECT.to_owned()),
            ..pane(0)
        };
        let (_guest, page, _window) = keeps(&desk, of_task);
        assert!(desk.lanes.kept_page_of(TASK).is_some());
        desk.app.change(|app| app.details.push(TASK.to_owned()));
        desk.open(asks(TASK, url)).await.unwrap();
        let loads: Vec<_> = page
            .did()
            .into_iter()
            .filter(|did| did.starts_with("load"))
            .collect();
        let expected: Vec<_> = url.map(|url| format!("load {url}")).into_iter().collect();
        assert_eq!(loads, expected);
    }
}

/// Whoever ends it means the page, so no new one opens in its place.
#[tokio::test(start_paused = true)]
async fn a_lane_that_is_closed_while_its_page_is_kept_gets_no_successor() {
    let (world, _app) = handed_off();
    let lanes = Arc::downgrade(&world.lanes);
    let _listens = world.registry.on_membership_change(move || {
        if let Some(lanes) = lanes.upgrade() {
            lanes.destroy_for_owner("task-1", PaneUnregisterReason::LaneDestroyed);
        }
    });
    let (_guest, _page, window) = keeps(&world, pane(0));
    settle().await;
    assert!(window.is_closed());
    assert_eq!((world.registry.len(), world.windows.count()), (0, 0));
}

/// Nothing else would close it, and the owner's next page is the user's.
#[tokio::test(start_paused = true)]
async fn a_kept_page_ends_when_its_agent_ended_just_before() {
    let (world, app) = handed_off();
    app.ends_once_asked.store(true, Ordering::Relaxed);
    let (_guest, _page, window) = keeps(&world, pane(0));
    settle().await;
    assert!(window.is_closed());
    assert!(!world.lanes.has_lane_for("task-1") && !is_marked(&world));
    assert_eq!(world.windows.count(), 0);
}

/// Somebody else had closed the page by then, and may have opened the agent its next one.
#[tokio::test(start_paused = true)]
async fn the_mark_stays_when_the_kept_page_was_gone_already() {
    let (world, app) = handed_off();
    app.ends_once_asked.store(true, Ordering::Relaxed);
    let lanes = Arc::downgrade(&world.lanes);
    let _listens = world.registry.on_membership_change(move || {
        if let Some(lanes) = lanes.upgrade() {
            lanes.destroy_for_owner("task-1", PaneUnregisterReason::LaneDestroyed);
        }
    });
    let (_guest, _page, window) = keeps(&world, pane(0));
    settle().await;
    assert!(window.is_closed() && is_marked(&world));
}

// Not in the original, which loads the address again in a hidden window.
#[tokio::test(start_paused = true)]
async fn keeps_the_page_itself_and_gives_it_back() {
    let (world, guest, page, window) = kept();
    // Inside the call, so that no call of the agent finds nothing.
    let lane = world.lanes.lane_id_for("task-1").unwrap();
    let entry = world.registry.get(&lane).unwrap();
    assert_eq!((entry.guest, entry.kind), (guest, BrowserSurfaceKind::Lane));
    assert_eq!(entry.visibility, BrowserPaneVisibility::Offscreen);
    assert_eq!(entry.owner_session_id.as_deref(), Some("session-1"));
    assert_eq!(world.lanes.kept_page_of("task-1").unwrap().id, guest);
    settle().await;
    assert_eq!(world.windows.count(), 0, "no page loads");

    // From the moment a pane takes it, and not only once that pane says so.
    let live = world.guests.live(guest).unwrap();
    world.registry.move_page(&live).await;
    let awaited = AwaitedPane {
        task_id: entry.task_id.clone(),
        project_id: entry.project_id.clone().unwrap(),
        exclude: Vec::new(),
    };
    let soon = Duration::from_millis(20);
    let there = world.registry.wait_for_live_pane(&awaited, soon).await;
    assert_eq!(there, None, "it is on its way to the window");
    let taken = world.registry.by_guest(guest).unwrap();
    says_that_it_goes_on(&world, &lane, &taken.session_id);
    assert!(taken.session_id.starts_with("pane_"));
    assert_eq!(taken.kind, BrowserSurfaceKind::Pane);
    assert_eq!(taken.visibility, BrowserPaneVisibility::Hidden);
    assert_eq!(taken.owner_session_id.as_deref(), Some("session-1"));
    assert!(taken.moves > entry.moves);
    assert!(world.registry.get(&lane).is_none());
    assert!(!world.lanes.has_lane_for("task-1"));
    let back = world.registry.register(RegisterSurface {
        handle: None,
        ..pane(guest)
    });
    assert_eq!(back.session_id, taken.session_id);
    let there = world.registry.wait_for_live_pane(&awaited, soon).await;
    assert_eq!(there.unwrap().session_id, taken.session_id);
    assert!(back.moves > taken.moves);
    settle().await;
    assert!(!window.is_closed(), "the page goes on");

    // The end of a pane is no longer the lane's.
    world
        .registry
        .unregister_guest(guest, PaneUnregisterReason::UserClosed);
    page.destroy();
    page.go();
    settle().await;
    assert_eq!((world.registry.len(), world.windows.count()), (0, 0));
}

// The window that took the page goes before its page has said so.
#[tokio::test(start_paused = true)]
async fn a_page_on_its_way_to_a_pane_is_kept_again() {
    let (world, guest, _page, window) = kept();
    let first = world.registry.by_guest(guest).unwrap();
    let live = world.guests.live(guest).unwrap();
    world.registry.move_page(&live).await;
    world
        .registry
        .unregister_guest(guest, PaneUnregisterReason::GuestDestroyed);
    let again = world.registry.by_guest(guest).unwrap();
    assert_eq!(again.kind, BrowserSurfaceKind::Lane);
    assert!(again.moves > first.moves);
    assert_eq!(world.lanes.kept_page_of("task-1").unwrap().id, guest);
    settle().await;
    assert!(!window.is_closed());
    assert_eq!(world.windows.count(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_page_is_not_kept_for_an_agent_that_ends_in_the_same_moment() {
    let (world, app) = handed_off();
    let (guest, page) = world.page(URL);
    let size = ViewportSize {
        width: 1280.0,
        height: 800.0,
    };
    let window = FakeWindow::around(&page, size);
    let (keeps, held) = (Arc::clone(&guest), Arc::clone(&window));
    world.lanes.set_keeper(Some(Arc::new(move |_| {
        app.live.lock().unwrap().clear();
        Some(KeptPage {
            guest: Arc::clone(&keeps),
            window: held.hold(),
        })
    })));
    world.registry.register(pane(guest.id));
    world
        .registry
        .unregister_guest(guest.id, PaneUnregisterReason::RendererUnmount);
    assert!(window.is_closed() && !is_marked(&world));
    assert!(!world.lanes.has_lane_for("task-1") && world.registry.is_empty());
}

// Not in the original either.
#[tokio::test(start_paused = true)]
async fn a_kept_page_ends_with_its_agent_or_by_itself() {
    let (world, _guest, _page, window) = kept();
    assert_eq!(world.lanes.destroy_for_session("session-1"), 1);
    assert!(window.is_closed() && world.registry.is_empty() && !is_marked(&world));

    let (world, _guest, page, _window) = kept();
    page.destroy();
    page.go();
    settle().await;
    assert!(!world.lanes.has_lane_for("task-1"));
    assert!(world.registry.is_empty());
    assert_eq!(world.windows.count(), 0);
}

const DESIGNER: &str = "design-agent::task-1";

#[test]
fn knows_the_pages_of_a_server() {
    for case in cases("is-web-url") {
        case.assert_returns(&is_web_url(case.argument::<Option<String>>(0).as_deref()));
    }
    for case in cases("is-on-server") {
        let page = case.argument::<Option<String>>(0);
        case.assert_returns(&is_on_server(page.as_deref(), &case.argument::<String>(1)));
    }
}

struct Designing {
    world: World,
    reasons: Arc<PaneReasons>,
    browser: DesignBrowser,
}

fn designing() -> Designing {
    let world = World::new();
    let reasons = Arc::new(PaneReasons::default());
    let browser = DesignBrowser::new(
        Arc::clone(&world.registry),
        Arc::clone(&world.lanes),
        Arc::clone(&reasons),
        Arc::clone(&world.told) as Arc<dyn Reports>,
    );
    Designing {
        world,
        reasons,
        browser,
    }
}

impl Designing {
    /// Opens the Designer's page, which then goes to `url` by itself.
    async fn page_at(&self, task: &str, url: &str) {
        let opened = self.world.lanes.open(OpenLane {
            task_id: format!("design-agent::{task}"),
            project_id: "project-1".to_owned(),
            owner_session_id: Some("sess-design".to_owned()),
            url: URL.to_owned(),
        });
        assert!(opened.await.is_ok());
        let last = self.world.windows.count() - 1;
        let url = url.to_owned();
        self.world
            .windows
            .at(last)
            .page
            .change(|page| page.url = Ok(url));
    }

    fn close(&self, task: &str) -> usize {
        self.browser
            .close(task, PaneUnregisterReason::LaneDestroyed)
    }
}

#[tokio::test(start_paused = true)]
async fn remembers_where_a_design_agent_was() {
    const PAGE: &str = "http://127.0.0.1:7123/settings?tab=browser";
    let to = designing();
    to.world.registry.register(pane(7));
    let because = |owner: &str| {
        let reason = BrowserPaneReason {
            purpose: BrowserPaneOpenPurpose::OwnWork,
            reason: "reading the page".to_owned(),
            session_id: None,
        };
        to.reasons.set(owner, reason);
    };
    because(DESIGNER);
    because("task-1");
    to.page_at("task-1", PAGE).await;
    assert_eq!(to.close("task-1"), 1);
    assert_eq!(to.browser.remembered_url("task-1").as_deref(), Some(PAGE));
    assert!(to.reasons.get(DESIGNER).is_none() && to.reasons.get("task-1").is_some());
    assert!(to.world.registry.get("pane_00000001").is_some());
    // Two ends of one turn both close it.
    assert_eq!(to.close("task-1"), 0);
    assert_eq!(to.browser.remembered_url("task-1").as_deref(), Some(PAGE));

    to.page_at("task-2", "http://127.0.0.1:7124/two").await;
    to.close("task-2");
    to.page_at("task-1", "http://127.0.0.1:7123/three").await;
    assert_eq!(to.browser.forget("task-1"), 1);
    assert_eq!(to.browser.remembered_url("task-1"), None);
    assert_eq!(
        to.browser.remembered_url("task-2").as_deref(),
        Some("http://127.0.0.1:7124/two")
    );

    to.page_at("task-3", "about:blank").await;
    to.close("task-3");
    assert_eq!(to.browser.remembered_url("task-3"), None);
    // The registry's last word about a page that is gone is no address of a page.
    to.page_at("task-4", PAGE).await;
    to.world.windows.at(4).page.destroy();
    to.close("task-4");
    assert_eq!(to.browser.remembered_url("task-4"), None);
}

#[tokio::test(start_paused = true)]
async fn closes_only_the_pages_of_a_stopped_server() {
    const SERVED: &str = "http://127.0.0.1:7123/demo/?view=board";
    let to = designing();
    to.page_at("task-1", "http://localhost:7123/settings").await;
    assert_eq!(to.browser.close_on_server("task-1", SERVED), 1);
    assert_eq!(to.browser.remembered_url("task-1"), None);

    to.page_at("task-1", "https://example.com/pricing").await;
    assert_eq!(to.browser.close_on_server("task-1", SERVED), 0);
    assert!(to.world.lanes.has_lane_for(DESIGNER));
    // With no page open its address counts.
    to.close("task-1");
    to.browser.close_on_server("task-1", SERVED);
    assert!(to.browser.remembered_url("task-1").is_some());
    to.page_at("task-1", "http://127.0.0.1:7123/board").await;
    to.close("task-1");
    assert_eq!(to.browser.close_on_server("task-1", SERVED), 0);
    assert_eq!(to.browser.remembered_url("task-1"), None);
}

fn warning(source: FailureSource, tags: &[(&'static str, &str)]) -> HandledFailure {
    HandledFailure {
        source,
        name: "Panic".to_owned(),
        tags: tags
            .iter()
            .map(|(tag, value)| (*tag, (*value).to_owned()))
            .collect(),
        detail_tags: Vec::new(),
        level: FailureLevel::Warning,
    }
}

#[tokio::test(start_paused = true)]
async fn reports_a_design_page_that_does_not_close() {
    let to = designing();
    to.page_at("task-1", "http://127.0.0.1:7123/board").await;
    to.world
        .windows
        .at(0)
        .fails_to_close
        .store(true, Ordering::Relaxed);
    assert_eq!(to.browser.forget("task-1"), 0);
    assert_eq!(
        *to.world.told.failures.lock().unwrap(),
        [warning(FailureSource::DesignBrowser, &[("stage", "close")])]
    );
}

const MINUTE: Duration = Duration::from_secs(60);

/// A sweep that writes down what it closes.
fn sweeping(world: &World) -> (Arc<IdleBrowserSweep>, Arc<Mutex<Vec<String>>>) {
    let closed = Arc::<Mutex<Vec<_>>>::default();
    let closes = Arc::clone(&closed);
    let sweep = IdleBrowserSweep::new(IdleSweepParts {
        guests: Arc::clone(&world.guests),
        registry: Arc::clone(&world.registry),
        queues: Arc::clone(&world.queues),
        input: Arc::clone(&world.input),
        reports: Arc::clone(&world.told) as Arc<dyn Reports>,
        close: Arc::new(move |entry| {
            assert_ne!(entry.task_id, "task-stuck", "it does not close");
            let project = entry.project_id.as_deref().unwrap();
            closes
                .lock()
                .unwrap()
                .push(format!("{project} {}", entry.task_id));
            true
        }),
        runtime: Handle::current(),
    });
    (Arc::new(sweep), closed)
}

fn opened(world: &World, guest: u32, task: &str, visibility: BrowserPaneVisibility) -> String {
    let entry = world.registry.register(RegisterSurface {
        task_id: task.to_owned(),
        handle: None,
        visibility: Some(visibility),
        ..pane(guest)
    });
    entry.session_id
}

#[tokio::test(start_paused = true)]
async fn closes_what_nobody_sees_after_half_an_hour() {
    use BrowserPaneVisibility::{Hidden, Offscreen, Parked, Showing};
    let world = World::new();
    let (sweep, closed) = sweeping(&world);
    opened(&world, 1, "hidden", Hidden);
    opened(&world, 2, "parked", Parked);
    opened(&world, 3, "offscreen", Offscreen);
    opened(&world, 4, "showing", Showing);
    sleep(
        IDLE_BROWSER_LIMIT
            .checked_sub(Duration::from_millis(1))
            .unwrap(),
    )
    .await;
    assert_eq!(sweep.sweep(), 0);
    settle().await;
    assert_eq!(sweep.sweep(), 3);
    assert_eq!(
        *closed.lock().unwrap(),
        [
            "project-2 hidden",
            "project-2 parked",
            "project-2 offscreen"
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn counts_from_the_last_use_of_a_page() {
    use BrowserPaneVisibility::{Hidden, Parked, Showing};
    let world = World::new();
    let (sweep, closed) = sweeping(&world);
    opened(&world, 1, "seen", Showing);
    let handle = opened(&world, 2, "used", Hidden);
    opened(&world, 3, "moved", Hidden);
    sleep(IDLE_BROWSER_LIMIT.checked_sub(MINUTE).unwrap()).await;
    world.registry.set_visibility(1, Hidden);
    world.registry.touch(&handle);
    world.registry.set_visibility(3, Parked);
    sleep(MINUTE).await;
    assert_eq!(sweep.sweep(), 1);
    assert_eq!(*closed.lock().unwrap(), ["project-2 moved"]);
    sleep(IDLE_BROWSER_LIMIT.checked_sub(MINUTE).unwrap()).await;
    assert_eq!(sweep.sweep(), 3);
}

#[tokio::test(start_paused = true)]
async fn leaves_a_page_with_work_on_it() {
    let world = World::new();
    let (sweep, _closed) = sweeping(&world);
    opened(&world, 1, "queued", BrowserPaneVisibility::Hidden);
    opened(&world, 2, "driven", BrowserPaneVisibility::Offscreen);
    sleep(IDLE_BROWSER_LIMIT).await;
    let _ = world.input.begin(2, false);
    let work = sleep(Duration::from_millis(500));
    let working = world.queues.run(1, Duration::from_secs(1), work, || {});
    let (_, swept) = tokio::join!(working, async {
        settle().await;
        sweep.sweep()
    });
    assert_eq!(swept, 0);
    world.input.end(2);
    sleep(Duration::from_secs(1)).await;
    assert_eq!(sweep.sweep(), 2);
}

#[tokio::test(start_paused = true)]
async fn goes_on_after_a_page_that_does_not_close() {
    let world = World::new();
    let (sweep, _closed) = sweeping(&world);
    opened(&world, 1, "task-stuck", BrowserPaneVisibility::Hidden);
    opened(&world, 2, "next", BrowserPaneVisibility::Hidden);
    sleep(IDLE_BROWSER_LIMIT).await;
    assert_eq!(sweep.sweep(), 1);
    assert_eq!(
        *world.told.failures.lock().unwrap(),
        [warning(
            FailureSource::IdleSweep,
            &[("stage", "close"), ("surface", "pane")]
        )]
    );
}

#[tokio::test(start_paused = true)]
async fn sweeps_once_a_minute_while_it_is_on() {
    let world = World::new();
    let (sweep, closed) = sweeping(&world);
    opened(&world, 1, "hidden", BrowserPaneVisibility::Hidden);
    let (is_on, asked) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicUsize::new(0)),
    );
    for _ in 0..2 {
        let (is_on, asked) = (Arc::clone(&is_on), Arc::clone(&asked));
        sweep.start_once(move || {
            let times = asked.fetch_add(1, Ordering::Relaxed);
            assert_ne!(times, 30, "the settings cannot be read");
            is_on.load(Ordering::Relaxed)
        });
    }
    settle().await;
    sleep(IDLE_BROWSER_LIMIT).await;
    assert_eq!(asked.load(Ordering::Relaxed), 30);
    assert!(closed.lock().unwrap().is_empty());

    // The pass that fails closes nothing, and the next one runs.
    is_on.store(true, Ordering::Relaxed);
    sleep(MINUTE).await;
    assert!(closed.lock().unwrap().is_empty());
    assert_eq!(
        *world.told.failures.lock().unwrap(),
        [warning(FailureSource::IdleSweep, &[("stage", "pass")])]
    );
    sleep(MINUTE).await;
    assert_eq!(closed.lock().unwrap().len(), 1);

    sweep.stop();
    sleep(IDLE_BROWSER_LIMIT).await;
    assert_eq!(asked.load(Ordering::Relaxed), 32);
}

#[tokio::test(start_paused = true)]
async fn a_page_that_stays_is_not_counted_as_closed_and_a_dropped_sweep_ends() {
    let world = World::new();
    let sweep = Arc::new(IdleBrowserSweep::new(IdleSweepParts {
        guests: Arc::clone(&world.guests),
        registry: Arc::clone(&world.registry),
        queues: Arc::clone(&world.queues),
        input: Arc::clone(&world.input),
        reports: Arc::clone(&world.told) as Arc<dyn Reports>,
        close: Arc::new(|_| false),
        runtime: Handle::current(),
    }));
    opened(&world, 1, "stays", BrowserPaneVisibility::Hidden);
    sleep(IDLE_BROWSER_LIMIT).await;
    assert_eq!(sweep.sweep(), 0);

    let kept = Arc::new(());
    let held = Arc::clone(&kept);
    sweep.start_once(move || {
        let _held = &held;
        false
    });
    drop(sweep);
    sleep(Duration::from_secs(120)).await;
    assert_eq!(Arc::strong_count(&kept), 1);
}
