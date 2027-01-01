//! Pages in hidden windows: the cases of `tests/unit/browser-lane-manager.test.ts`.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_browser_cdp::CommandError;
use kangentic_browser_sessions::drive::pane_driver::DriveRefusal;
use kangentic_browser_sessions::lanes::hidden_pages::HiddenPageUse;
use kangentic_browser_sessions::lanes::{
    ArtifactStill, OneShotError, OpenLane, OpenedLane, SnapshotPage, is_lane_id,
};
use kangentic_browser_sessions::registry::guest_stores::ViewportSize;
use kangentic_browser_sessions::registry::{BrowserSurfaceKind, PaneUnregisterReason};
use kangentic_shared_domain::browser::browser_partition_for_owner;
use tokio::time::{Instant, sleep};

use crate::fakes::{Answer, World};

const DESIGNER: &str = "design-agent::task-1";
const URL: &str = "http://localhost:4200";
const DESTROYED: PaneUnregisterReason = PaneUnregisterReason::LaneDestroyed;

fn lane_of(owner: &str, session: &str) -> OpenLane {
    OpenLane {
        task_id: owner.to_owned(),
        project_id: "project-1".to_owned(),
        owner_session_id: Some(session.to_owned()),
        url: URL.to_owned(),
    }
}

fn lane() -> OpenLane {
    lane_of("task-1", "session-1")
}

fn kind(answer: Result<OpenedLane, DriveRefusal>) -> &'static str {
    answer.err().map_or("opened", |refusal| refusal.kind)
}

/// Lets everything that is ready run, and `milliseconds` go by.
async fn pass(milliseconds: u64) {
    sleep(Duration::from_millis(milliseconds)).await;
}

impl World {
    async fn lane(&self, input: OpenLane) -> OpenedLane {
        self.lanes
            .open(input)
            .await
            .unwrap_or_else(|refusal| panic!("{}", refusal.detail))
    }

    /// Each page the registry took out from now on, with the reason.
    /// Whether an agent has the page of `lane()`'s owner.
    fn is_marked(&self) -> bool {
        self.passkeys
            .is_under_agent_control(Some("project-1"), "task-1")
    }

    fn retired(&self) -> Arc<Mutex<Vec<(String, PaneUnregisterReason)>>> {
        let retired = Arc::<Mutex<Vec<_>>>::default();
        let hears = Arc::clone(&retired);
        self.registry
            .set_pane_closed_handler(Some(Arc::new(move |entry, reason, _| {
                hears
                    .lock()
                    .unwrap()
                    .push((entry.session_id.clone(), reason));
            })));
        retired
    }

    /// The offscreen set at each change from now on, a driven page with a star.
    fn announced(&self) -> Arc<Mutex<Vec<Vec<String>>>> {
        let seen = Arc::<Mutex<Vec<_>>>::default();
        let (hears, lanes) = (Arc::clone(&seen), Arc::downgrade(&self.lanes));
        self.lanes.set_change_listener(Some(Arc::new(move || {
            let surfaces = lanes.upgrade().unwrap().offscreen_surfaces();
            let names = surfaces
                .into_iter()
                .map(|surface| surface.task_id + if surface.driving { "*" } else { "" });
            hears.lock().unwrap().push(names.collect());
        })));
        seen
    }

    fn closed_themselves(&self) -> Arc<Mutex<Vec<String>>> {
        let owners = Arc::<Mutex<Vec<_>>>::default();
        let hears = Arc::clone(&owners);
        self.lanes
            .set_closed_itself_listener(Some(Arc::new(move |owner| {
                hears.lock().unwrap().push(owner.to_owned());
            })));
        owners
    }
}

#[tokio::test(start_paused = true)]
async fn opens_a_page_agents_can_drive() {
    let world = World::new();
    let opened = world.lane(lane()).await;
    assert!(is_lane_id(&opened.lane_id) && !is_lane_id("pane_00000001"));
    let window = world.windows.at(0);
    let jar = browser_partition_for_owner(Some("project-1"), Some("task-1"));
    assert_eq!(window.request.jar, jar);
    let size = window.request.size;
    assert_eq!((size.width, size.height), (1280.0, 800.0));
    let purpose = window.request.purpose;
    assert!(purpose.is_at_display_scale() && !purpose.is_picture_only());

    let entry = world.registry.get(&opened.lane_id).unwrap();
    assert_eq!(
        (entry.kind, entry.guest),
        (BrowserSurfaceKind::Lane, opened.guest.id)
    );
    assert_eq!(entry.owner_session_id.as_deref(), Some("session-1"));
    assert_eq!(
        (entry.task_id.as_str(), entry.url.as_deref()),
        ("task-1", Some(URL))
    );
    assert!(world.is_marked());
    // A lane is no use of the Browser pane, and its crash is not the app's own.
    assert_eq!(
        world.told.take(),
        [format!("browser guest {}", opened.guest.id)]
    );
    assert!(world.lanes.window(&opened.lane_id).is_some());
    assert_eq!(world.lanes.lane_id_for("task-1"), Some(opened.lane_id));
}

/// A request the page made as it loaded has gone to the system, and no later authenticator answers it.
#[tokio::test(start_paused = true)]
async fn has_an_authenticator_before_the_first_load() {
    let world = World::new();
    world.windows.prepare(|page| {
        page.answer(
            "WebAuthn.addVirtualAuthenticator",
            Answer::After(500, Ok(serde_json::json!({ "authenticatorId": "1" }))),
        );
    });
    let opening = world.lanes.open(lane());
    pass(400).await;
    let page = world.windows.at(0).page.clone();
    assert_eq!(page.did(), Vec::<String>::new());
    assert_eq!(kind(opening.await), "opened");
    assert_eq!(page.did(), [format!("load {URL}")]);

    // Without one the page opens all the same.
    let world = World::new();
    world
        .windows
        .prepare(|page| page.change(|page| page.refuses_attach = true));
    world.lane(lane()).await;
}

#[tokio::test(start_paused = true)]
async fn opens_one_page_an_owner() {
    let world = World::new();
    let first = world.lanes.open(lane());
    let second = world.lanes.open(lane()).await.err().unwrap();
    assert_eq!(second.kind, "surface-opening");
    assert!(world.lanes.has_lane_for("task-1"));
    assert_eq!(world.lanes.lane_id_for("task-1"), None);
    let first = first.await.ok().unwrap();
    let second = world.lanes.open(lane()).await.err().unwrap();
    assert_eq!(second.kind, "surface-exists");
    assert!(second.detail.contains(&first.lane_id));

    // The task and its Design agent are two owners.
    world.lane(lane_of(DESIGNER, "session-design")).await;
    assert_eq!(
        kind(world.lanes.open(lane_of(DESIGNER, "s")).await),
        "surface-exists"
    );
    assert_eq!(world.lanes.destroy_for_owner("task-1", DESTROYED), 1);
    assert!(world.lanes.has_lane_for(DESIGNER));
    world.lane(lane()).await;
    assert_eq!(world.lanes.destroy_for_owner(DESIGNER, DESTROYED), 1);
    assert!(world.lanes.has_lane_for("task-1"));
}

#[tokio::test(start_paused = true)]
async fn closes_a_page_that_does_not_load() {
    let world = World::new();
    world.windows.loads(0, Err("ERR_CONNECTION_REFUSED"));
    let refusal = world.lanes.open(lane()).await.err().unwrap();
    assert_eq!(refusal.kind, "lane-load-failed");
    assert_eq!(
        refusal.detail,
        format!("The lane could not load {URL}: ERR_CONNECTION_REFUSED")
    );
    assert!(world.windows.at(0).is_closed() && world.registry.is_empty());
    assert!(!world.lanes.has_lane_for("task-1"));
    assert!(!world.is_marked(), "the user's next page is theirs");

    world
        .windows
        .prepare(|page| page.change(|page| page.load = None));
    let began = Instant::now();
    let refusal = world.lanes.open(lane()).await.err().unwrap();
    assert_eq!(began.elapsed(), Duration::from_secs(20));
    assert_eq!(
        refusal.detail,
        format!(
            "The lane could not load {URL}: it did not load within 20s. The dev server may be starting, \
             unreachable, or hung."
        )
    );

    // No window at all reads the same.
    *world.windows.refuses.lock().unwrap() = Some("no window");
    world
        .passkeys
        .mark_agent_control(Some("project-1"), Some("task-1"));
    assert_eq!(kind(world.lanes.open(lane()).await), "lane-load-failed");
    assert!(!world.is_marked());
    *world.windows.refuses.lock().unwrap() = None;
    world.windows.loads(0, Ok(()));
    world.lane(lane()).await;
}

/// The browser does not tell when a page signs in.
#[tokio::test(start_paused = true)]
async fn looks_for_a_sign_in_after_each_document() {
    let world = World::new();
    let opened = world.lane(lane()).await;
    let asked = || std::mem::take(&mut *world.seeds.asked.lock().unwrap());
    asked();
    for _ in 0..2 {
        world.windows.at(0).page.dom_ready();
        pass(1).await;
        assert!(asked().contains(&opened.guest.jar));
    }
}

/// Any window that is left keeps the app running with nothing on the screen.
#[tokio::test(start_paused = true)]
async fn leaves_no_window_of_an_opening_that_was_stopped() {
    // While the sign-ins are copied, while the window is made, and while the page loads.
    for (stopped_at, windows) in [(500, 0), (4_500, 1), (7_500, 1)] {
        for stop in ["all", "owner", "session"] {
            let world = World::new();
            world.seeds.takes_ms.store(60_000, Ordering::Relaxed);
            world.windows.takes_ms.store(3_000, Ordering::Relaxed);
            world.windows.loads(5_000, Ok(()));
            let opening = world.lanes.open(lane());
            pass(stopped_at).await;
            world
                .passkeys
                .mark_agent_control(Some("project-1"), Some("task-1"));
            match stop {
                "all" => world.lanes.destroy_all(),
                "owner" => _ = world.lanes.destroy_for_owner("task-1", DESTROYED),
                _ => _ = world.lanes.destroy_for_session("session-1"),
            }
            assert!(!world.lanes.has_lane_for("task-1"));
            let refusal = opening.await.err().unwrap();
            assert_eq!(refusal.kind, "lane-swept", "{stop} at {stopped_at}");
            // Else a pane can take the page's place, for the same agent.
            assert_eq!(world.is_marked(), stop != "session");
            assert!(
                refusal
                    .detail
                    .starts_with("The browser surface was closed while it was opening:")
            );
            assert_eq!(world.windows.count(), windows);
            assert!((0..windows).all(|place| world.windows.at(place).is_closed()));
            assert!(world.registry.is_empty());
            // It stops only what was on its way.
            world.lane(lane()).await;
        }
    }
}

#[tokio::test(start_paused = true)]
async fn keeps_the_page_of_an_owner_who_asked_again() {
    let world = World::new();
    world.seeds.takes_ms.store(100, Ordering::Relaxed);
    let first = world.lanes.open(lane());
    world.lanes.destroy_for_owner("task-1", DESTROYED);
    let second = world.lanes.open(lane());
    let other = world.lanes.open(lane_of("task-2", "session-2"));
    assert_eq!(world.lanes.destroy_for_session("session-9"), 0);
    assert_eq!(kind(first.await), "lane-swept");
    assert_eq!(kind(second.await), "opened");
    assert_eq!(kind(other.await), "opened");
    assert_eq!(world.windows.count(), 2);
    assert_eq!(world.lanes.destroy_for_session("session-1"), 1);
    assert!(world.lanes.has_lane_for("task-2") && !world.lanes.has_lane_for("task-1"));
}

#[tokio::test(start_paused = true)]
async fn waits_three_seconds_for_the_sign_ins() {
    let world = World::new();
    world.seeds.takes_ms.store(600_000, Ordering::Relaxed);
    let opening = world.lanes.open(lane());
    pass(2_999).await;
    assert_eq!(world.windows.count(), 0);
    let jar = browser_partition_for_owner(Some("project-1"), Some("task-1"));
    assert!(world.seeds.asked.lock().unwrap().contains(&jar));
    assert_eq!(kind(opening.await), "opened");

    // It goes on when nobody waits for it.
    drop(world.lanes.open(lane_of("task-2", "session-2")));
    pass(3_100).await;
    assert!(world.lanes.lane_id_for("task-2").is_some());
}

#[tokio::test(start_paused = true)]
async fn retires_a_page_with_its_closers_reason() {
    let world = World::new();
    let retired = world.retired();
    let first = world.lane(lane()).await;
    let second = world.lane(lane_of("task-2", "session-2")).await;
    assert_eq!(
        world
            .lanes
            .destroy_for_owner("task-1", PaneUnregisterReason::IdleClosed),
        1
    );
    assert!(world.lanes.destroy(&second.lane_id, DESTROYED));
    assert!(!world.lanes.destroy(&second.lane_id, DESTROYED));
    pass(1).await;
    assert_eq!(
        *retired.lock().unwrap(),
        [
            (first.lane_id, PaneUnregisterReason::IdleClosed),
            (second.lane_id, DESTROYED)
        ]
    );
    assert!(world.windows.at(0).is_closed() && world.windows.at(1).is_closed());
    assert!(world.guests.all_live().is_empty());
}

#[tokio::test(start_paused = true)]
async fn closes_the_others_when_one_does_not_close() {
    let world = World::new();
    world.lane(lane()).await;
    world.lane(lane_of("task-2", "session-2")).await;
    world.seeds.takes_ms.store(100, Ordering::Relaxed);
    let opening = world.lanes.open(lane_of("task-3", "session-3"));
    world
        .windows
        .at(0)
        .fails_to_close
        .store(true, Ordering::Relaxed);
    world.lanes.destroy_all();
    assert!(!world.windows.at(0).is_closed() && world.windows.at(1).is_closed());
    assert!(!world.lanes.has_lane_for("task-1"));
    assert_eq!(kind(opening.await), "lane-swept");
    assert_eq!(world.windows.count(), 2);
}

#[tokio::test(start_paused = true)]
async fn says_whose_page_closed_itself() {
    let world = World::new();
    let (retired, owners) = (world.retired(), world.closed_themselves());
    let opened = world.lane(lane_of(DESIGNER, "session-design")).await;
    world.windows.at(0).page.go();
    assert_eq!(*owners.lock().unwrap(), [DESIGNER]);
    assert_eq!(
        *retired.lock().unwrap(),
        [(opened.lane_id, PaneUnregisterReason::PageClosed)]
    );
    assert!(!world.lanes.has_lane_for(DESIGNER));

    // A page can close while it loads for the first time.
    world.windows.loads(1_000, Ok(()));
    let opening = world.lanes.open(lane_of(DESIGNER, "session-design"));
    pass(500).await;
    world.windows.at(1).page.go();
    assert_eq!(kind(opening.await), "lane-swept");
    assert_eq!(owners.lock().unwrap().len(), 2);

    // Its load can end before anybody is told that the page did.
    let opening = world.lanes.open(lane_of(DESIGNER, "session-design"));
    pass(500).await;
    let page = world.windows.at(2).page.clone();
    page.destroy();
    assert_eq!(kind(opening.await), "lane-swept");
    page.go();
    assert_eq!(owners.lock().unwrap().len(), 3);

    let owners_before = owners.lock().unwrap().len();
    world.lane(lane()).await;
    assert!(world.is_marked());
    world.windows.at(3).page.go();
    assert!(!world.is_marked());
    assert_eq!(owners.lock().unwrap().len(), owners_before + 1);
    owners.lock().unwrap().pop();

    // One that somebody closed did not close itself.
    let opened = world.lane(lane_of(DESIGNER, "session-design")).await;
    world.lanes.destroy(&opened.lane_id, DESTROYED);
    pass(1).await;
    assert_eq!(owners.lock().unwrap().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn announces_each_change_of_the_hidden_pages() {
    let world = World::new();
    let seen = world.announced();
    let designer = world.lane(lane_of(DESIGNER, "session-design")).await;
    assert_eq!(seen.lock().unwrap().last().unwrap(), &Vec::<String>::new());
    let task = world.lane(lane()).await;
    assert_eq!(seen.lock().unwrap().last().unwrap(), &["task-1"]);
    world.lanes.destroy(&designer.lane_id, DESTROYED);
    assert_eq!(seen.lock().unwrap().last().unwrap(), &["task-1"]);
    world.lanes.destroy(&task.lane_id, DESTROYED);
    assert_eq!(seen.lock().unwrap().last().unwrap(), &Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn announces_an_agent_at_work_in_a_hidden_page() {
    let world = World::new();
    let lanes = Arc::downgrade(&world.lanes);
    world.input.set_sender(Some(Arc::new(move |guest, _| {
        lanes.upgrade().unwrap().announce_drive(guest);
    })));
    let first = world.lane(lane()).await;
    world.lane(lane_of("task-2", "session-2")).await;
    let designer = world.lane(lane_of(DESIGNER, "session-design")).await;
    pass(1).await;
    let seen = world.announced();
    let _ = world.input.begin(first.guest.id, false);
    assert_eq!(*seen.lock().unwrap(), [["task-1*", "task-2"]]);
    world.input.end(first.guest.id);
    assert_eq!(seen.lock().unwrap().len(), 1);
    pass(401).await;
    assert_eq!(
        *seen.lock().unwrap(),
        [["task-1*", "task-2"], ["task-1", "task-2"]]
    );

    // Not for a Design agent, nor for a pane.
    let _ = world.input.begin(designer.guest.id, false);
    world.lanes.announce_drive(9_999);
    assert_eq!(seen.lock().unwrap().len(), 2);

    // A page that is gone and not yet heard of counts as gone.
    world.windows.at(0).page.destroy();
    world.lanes.announce_drive(first.guest.id);
    assert_eq!(seen.lock().unwrap().len(), 2);
    assert_eq!(world.lanes.offscreen_surfaces()[0].task_id, "task-2");
    assert!(world.lanes.window(&first.lane_id).is_none());
}

#[tokio::test(start_paused = true)]
async fn knows_why_a_hidden_page_stopped() {
    let world = World::new();
    let opened = world.lane(lane()).await;
    let page = world.windows.at(0).page.clone();
    page.crash("oom");
    assert_eq!(
        world.crashes.reason(opened.guest.id).as_deref(),
        Some("oom")
    );
    page.dom_ready();
    assert_eq!(world.crashes.reason(opened.guest.id), None);
    page.crash("crashed");
    page.go();
    assert_eq!(world.crashes.reason(opened.guest.id), None);
}

fn snapshot() -> SnapshotPage {
    SnapshotPage {
        project_id: "project-1".to_owned(),
        owner_key: "task-1".to_owned(),
        url: URL.to_owned(),
    }
}

const STILL_SIZE: ViewportSize = ViewportSize {
    width: 800.0,
    height: 600.0,
};

fn still() -> ArtifactStill {
    ArtifactStill {
        url: "http://127.0.0.1:5000/viewer".to_owned(),
        size: STILL_SIZE,
    }
}

const CLOSING: &str = "Kangentic is closing its windows. Try again.";

fn failed_work<Output>() -> Result<Output, OneShotError> {
    Err(CommandError::new("the work failed").into())
}

#[tokio::test(start_paused = true)]
async fn looks_at_a_page_once() {
    let world = World::new();
    let read = world
        .lanes
        .with_snapshot_page(snapshot(), async |guest| {
            assert!(guest.driver.is_attached());
            world.seeds.asked.lock().unwrap().clear();
            world.windows.at(0).page.dom_ready();
            pass(1).await;
            assert!(world.seeds.asked.lock().unwrap().contains(&guest.jar));
            Ok::<_, OneShotError>(guest.jar.clone())
        })
        .await;
    let jar = browser_partition_for_owner(Some("project-1"), Some("task-1"));
    assert_eq!(read.unwrap(), jar);
    let window = world.windows.at(0);
    assert!(window.is_closed());
    assert_eq!(window.request.purpose, HiddenPageUse::Snapshot);
    assert_eq!(window.page.did(), [format!("load {URL}")]);
    // Nobody can drive it, and the owner's pane is not marked.
    assert_eq!(world.told.take(), ["browser guest 1"]);
    assert!(world.registry.is_empty() && !world.is_marked());
    assert!(world.guests.all_live().is_empty());

    let failed = world
        .lanes
        .with_snapshot_page(snapshot(), async |_| failed_work::<()>())
        .await;
    assert_eq!(failed.unwrap_err().to_string(), "the work failed");
    assert!(world.windows.at(1).is_closed());

    world.windows.loads(0, Err("ERR_FAILED"));
    let refused = world
        .lanes
        .with_snapshot_page(snapshot(), async |_| -> Result<(), OneShotError> {
            panic!("no work on a page that did not load")
        })
        .await;
    let refused = refused.unwrap_err();
    assert!(matches!(refused, OneShotError::Refused(_)));
    assert_eq!(
        refused.to_string(),
        "The page did not load. Check the address, or open it in the task's browser first."
    );
    assert!(world.windows.at(2).is_closed());
}

#[tokio::test(start_paused = true)]
async fn draws_an_artifact_in_a_window_of_its_own() {
    let world = World::new();
    let larger = ViewportSize {
        width: 900.0,
        height: 1200.0,
    };
    let kept = world
        .lanes
        .with_artifact_still_page(still(), async |page| {
            let window = world.windows.at(0);
            page.resize(larger);
            let frame = "http://127.0.0.1/frames/x.html";
            window.fail_frame(frame, "net::ERR_BLOCKED_BY_RESPONSE");
            window.fail_frame(frame, "net::ERR_BLOCKED_BY_RESPONSE");
            window.fail_frame("http://127.0.0.1/frames/moved.html", "net::ERR_ABORTED");
            assert_eq!(page.failed_frames(), [frame]);
            Ok::<_, OneShotError>(page)
        })
        .await
        .unwrap();
    let window = world.windows.at(0);
    assert!(window.is_closed());
    window.fail_frame("http://127.0.0.1/frames/late.html", "net::ERR_FAILED");
    assert_eq!(kept.failed_frames().len(), 1);
    kept.resize(STILL_SIZE);
    assert_eq!(*window.sizes.lock().unwrap(), [larger]);
    assert_eq!(
        (window.request.jar.as_str(), window.request.size),
        ("kng-artifacts", STILL_SIZE)
    );
    let purpose = window.request.purpose;
    assert!(purpose.is_picture_only() && !purpose.is_at_display_scale());
    assert_eq!(world.told.take(), ["artifact viewer 1"]);

    let failed = world
        .lanes
        .with_artifact_still_page(still(), async |_| failed_work::<()>())
        .await;
    assert_eq!(failed.unwrap_err().to_string(), "the work failed");
    assert!(world.windows.at(1).is_closed());

    // The browser's own words, unlike for a page of the task's.
    world.windows.loads(0, Err("ERR_FAILED"));
    let failed = world
        .lanes
        .with_artifact_still_page(still(), async |_| Ok::<_, OneShotError>(()))
        .await;
    assert_eq!(failed.unwrap_err().to_string(), "ERR_FAILED");
    assert!(world.windows.at(2).is_closed());
}

#[tokio::test(start_paused = true)]
async fn closes_a_page_for_one_look_with_all_the_others() {
    // While its sign-ins are copied, while its window is made, and while it loads.
    for (closed_at, windows) in [(500, 0), (4_500, 1), (7_500, 1)] {
        let world = World::new();
        world.seeds.takes_ms.store(60_000, Ordering::Relaxed);
        world.windows.takes_ms.store(3_000, Ordering::Relaxed);
        world.windows.loads(5_000, Ok(()));
        let look = world
            .lanes
            .with_snapshot_page(snapshot(), async |_| Ok::<_, OneShotError>(()));
        let (looked, ()) = tokio::join!(look, async {
            pass(closed_at).await;
            world.lanes.destroy_all();
        });
        let said = looked.unwrap_err().to_string();
        if closed_at == 7_500 {
            // The page's load ends with the page.
            assert!(said.starts_with("The page did not load."), "{said}");
        } else {
            assert_eq!(said, CLOSING);
        }
        assert_eq!(world.windows.count(), windows);
        assert!((0..windows).all(|place| world.windows.at(place).is_closed()));
    }

    let world = World::new();
    world.windows.takes_ms.store(1_000, Ordering::Relaxed);
    let look = world
        .lanes
        .with_artifact_still_page(still(), async |_| Ok::<_, OneShotError>(()));
    let (looked, ()) = tokio::join!(look, async {
        pass(500).await;
        world.lanes.destroy_all();
    });
    assert_eq!(looked.unwrap_err().to_string(), CLOSING);
    assert!(world.windows.at(0).is_closed());

    // Nor does one stay when its caller goes away.
    world.windows.takes_ms.store(0, Ordering::Relaxed);
    let look = world.lanes.with_artifact_still_page(still(), async |_| {
        pass(60_000).await;
        Ok::<_, OneShotError>(())
    });
    assert!(
        tokio::time::timeout(Duration::from_secs(1), look)
            .await
            .is_err()
    );
    assert!(world.windows.at(1).is_closed());
}

#[tokio::test(start_paused = true)]
async fn closes_the_page_of_a_look_nobody_waits_for_any_more() {
    // Its caller goes away after a second: while the page loads, and while it is read.
    for loads_ms in [5_000, 0] {
        let world = World::new();
        world.windows.loads(loads_ms, Ok(()));
        let look = world.lanes.with_snapshot_page(snapshot(), async |_| {
            pass(60_000).await;
            Ok::<_, OneShotError>(())
        });
        assert!(
            tokio::time::timeout(Duration::from_secs(1), look)
                .await
                .is_err()
        );
        assert_eq!(world.windows.count(), 1);
        assert!(world.windows.at(0).is_closed(), "loads in {loads_ms} ms");
        assert!(world.guests.all_live().is_empty());
    }
}

/// Somebody takes the lane away at the moment it is entered into the list of pages.
#[tokio::test(start_paused = true)]
async fn a_lane_taken_away_as_it_is_entered_leaves_no_page_behind() {
    let world = World::new();
    let lanes = Arc::downgrade(&world.lanes);
    world
        .registry
        .set_pane_registered_handler(Some(Arc::new(move |entry| {
            if let Some(lanes) = lanes.upgrade() {
                lanes.destroy(&entry.session_id, DESTROYED);
            }
        })));
    assert_eq!(kind(world.lanes.open(lane()).await), "lane-swept");
    assert!(world.registry.is_empty());
}
