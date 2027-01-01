//! Who answers a passkey request: the cases of `tests/unit/browser-passkey-guard.test.ts` about the guard.

use std::sync::Arc;
use std::time::Duration;

use kangentic_browser_sessions::drive::passkeys::PasskeyGuardSurface;
use kangentic_browser_sessions::host::outside::{FailureLevel, FailureSource, HandledFailure};
use kangentic_browser_sessions::registry::guest_stores::{
    ViewportMechanism, ViewportOverride, ViewportSize,
};
use kangentic_browser_sessions::registry::guests::{Guest, GuestOwner};
use kangentic_shared_domain::browser::browser_partition_for_owner;

use crate::fakes::{Answer, FakePage, World};

const PROJECT: Option<&str> = Some("project-1");
const TASK: Option<&str> = Some("task-1");
const ADD: &str = "WebAuthn.addVirtualAuthenticator";

fn jar(project: &str, owner: &str) -> String {
    browser_partition_for_owner(Some(project), Some(owner))
}

fn page_of_task(world: &World) -> (Arc<Guest>, FakePage) {
    world.page_in(&jar("project-1", "task-1"), "http://localhost/")
}

#[tokio::test(start_paused = true)]
async fn marks_an_owner_and_nobody_who_shares_its_jar() {
    let world = World::new();
    let guard = &world.passkeys;
    let is_marked = |owner| guard.is_under_agent_control(PROJECT, owner);
    guard.mark_agent_control(None, TASK);
    guard.mark_agent_control(PROJECT, None);
    guard.mark_agent_control(Some(""), TASK);
    // It uses the task's jar, and the pane the user signs in with is the task's.
    guard.mark_agent_control(PROJECT, Some("design-agent::task-1"));
    assert!(!is_marked("task-1") && !is_marked("design-agent::task-1"));

    let (one, another) = (
        "command-terminal::project-1::slot-1",
        "command-terminal::project-1::slot-9",
    );
    assert_eq!(jar("project-1", one), jar("project-1", another));
    for owner in ["task-1", "task-2", one] {
        guard.mark_agent_control(PROJECT, Some(owner));
        assert!(is_marked(owner));
    }
    assert!(!is_marked(another));
    assert!(!guard.is_under_agent_control(Some("project-2"), "task-1"));
    assert!(!guard.is_under_agent_control(None, "task-1"));

    guard.forget_agent_control(None, "task-1");
    guard.forget_agent_control(Some("project-2"), "task-1");
    assert!(is_marked("task-1"));
    guard.forget_agent_control(PROJECT, "task-1");
    assert!(!is_marked("task-1") && is_marked("task-2") && is_marked(one));
}

/// A pane is a page of the owner it was opened for, and of the one that it registers with after that.
#[tokio::test(start_paused = true)]
async fn knows_whose_page_a_pane_shows() {
    let world = World::new();
    let guard = &world.passkeys;
    let (guest, _page) = page_of_task(&world);
    guard.mark_agent_control(PROJECT, TASK);
    assert!(!guard.is_page_under_agent_control(&guest), "no pane");
    guest.bind_owner(GuestOwner::new("project-2", "task-1"));
    assert!(!guard.is_page_under_agent_control(&guest));
    guest.bind_owner(GuestOwner::new("project-1", "task-1"));
    assert!(guard.is_page_under_agent_control(&guest));
}

#[tokio::test(start_paused = true)]
async fn puts_an_authenticator_in_the_page() {
    let world = World::new();
    let (guest, page) = page_of_task(&world);
    assert!(world.passkeys.arm(&guest, PasskeyGuardSurface::Lane).await);
    assert_eq!(
        (page.sent("WebAuthn.enable").len(), page.sent(ADD).len()),
        (1, 1)
    );

    let (guest, page) = page_of_task(&world);
    page.change(|page| page.refuses_attach = true);
    assert!(!world.passkeys.arm(&guest, PasskeyGuardSurface::Lane).await);
    let (guest, page) = page_of_task(&world);
    page.destroy();
    assert!(
        !world
            .passkeys
            .arm(&guest, PasskeyGuardSurface::Created)
            .await
    );
    assert!(!page.is_connected());
    assert!(world.told.failures.lock().unwrap().is_empty());

    let (guest, page) = page_of_task(&world);
    page.answer(ADD, Answer::Refuse("no"));
    assert!(
        !world
            .passkeys
            .arm(&guest, PasskeyGuardSurface::Created)
            .await
    );
    let reported = HandledFailure {
        source: FailureSource::PasskeyGuard,
        name: "VirtualAuthenticatorInstallFailed".to_owned(),
        tags: vec![("surface", "created".to_owned())],
        detail_tags: Vec::new(),
        level: FailureLevel::Error,
    };
    assert_eq!(*world.told.failures.lock().unwrap(), [reported]);
}

#[tokio::test(start_paused = true)]
async fn reports_nothing_for_a_page_that_closes_meanwhile() {
    let world = World::new();
    let (guest, page) = page_of_task(&world);
    page.answer(ADD, Answer::After(50, Err("Target closed")));
    let (is_armed, ()) = tokio::join!(
        world.passkeys.arm(&guest, PasskeyGuardSurface::Drive),
        async {
            tokio::time::sleep(Duration::from_millis(10)).await;
            page.destroy();
        }
    );
    assert!(!is_armed);
    assert!(world.told.failures.lock().unwrap().is_empty());
}

/// A press that ends the agent's hold while the authenticator is on its way is no failure.
#[tokio::test(start_paused = true)]
async fn reports_nothing_for_a_page_the_user_took_back_meanwhile() {
    let world = World::new();
    let (guest, page) = watched_page(&world);
    page.answer(ADD, Answer::After(50, Err("Target closed")));
    let arming = world.passkeys.arm(&guest, PasskeyGuardSurface::Created);
    let (is_armed, ()) = tokio::join!(arming, async {
        tokio::time::sleep(Duration::from_millis(10)).await;
        world.passkeys.release_agent_control(&guest);
    });
    assert!(!is_armed && !page.is_connected());
    assert!(world.told.failures.lock().unwrap().is_empty());
}

/// The driver stays for a call that only watches. The authenticator goes, because the next click is the user's.
#[tokio::test(start_paused = true)]
async fn takes_the_authenticator_off_while_a_call_still_watches() {
    let world = World::new();
    let (guest, page) = watched_page(&world);
    world.passkeys.mark_agent_control(PROJECT, TASK);
    assert!(
        world
            .passkeys
            .arm(&guest, PasskeyGuardSurface::Created)
            .await
    );
    let second = Duration::from_secs(1);
    let watching = world
        .queues
        .run(guest.id, second, tokio::time::sleep(second / 2), || {});
    let (_, ()) = tokio::join!(watching, async {
        tokio::time::sleep(second / 4).await;
        world.passkeys.release_agent_control(&guest);
        assert_eq!(page.sent("WebAuthn.disable").len(), 1);
        assert!(world.passkeys.is_users_page(&guest));
    });
    assert!(page.is_connected());
}

#[tokio::test(start_paused = true)]
async fn gives_the_page_back_when_the_user_presses_in_it() {
    let world = World::new();
    let guard = &world.passkeys;
    let (guest, page) = page_of_task(&world);
    guest.bind_owner(GuestOwner::new("project-1", "task-1"));
    guard.mark_agent_control(PROJECT, TASK);
    guard.mark_agent_control(PROJECT, Some("task-2"));
    assert!(guard.arm(&guest, PasskeyGuardSurface::Drive).await);

    // During a call the key is the agent's, or one that goes to the terminal.
    let _ = world.input.begin(guest.id, true);
    guard.release_agent_control(&guest);
    assert!(page.sent("WebAuthn.disable").is_empty());
    assert!(guard.is_page_under_agent_control(&guest));
    world.input.end(guest.id);
    tokio::time::sleep(Duration::from_secs(1)).await;

    guard.release_agent_control(&guest);
    // Sent already, ahead of the click.
    assert_eq!(page.sent("WebAuthn.disable").len(), 1);
    assert!(!page.is_connected());
    assert!(!guard.is_page_under_agent_control(&guest));
    assert!(guard.is_under_agent_control(PROJECT, "task-2"));

    guard.mark_agent_control(PROJECT, TASK);
    page.destroy();
    guard.release_agent_control(&guest);
    assert!(guard.is_page_under_agent_control(&guest));
}

/// A pane's page of task-1, with the driver on it.
fn watched_page(world: &World) -> (Arc<Guest>, FakePage) {
    let (guest, page) = page_of_task(world);
    guest.bind_owner(GuestOwner::new("project-1", "task-1"));
    assert!(guest.driver.attach());
    (guest, page)
}

#[tokio::test(start_paused = true)]
async fn lets_go_of_a_page_that_only_its_user_has() {
    let world = World::new();
    let guard = &world.passkeys;
    let (guest, page) = watched_page(&world);
    world.throttles.remember(guest.id, Some("agent-1"));
    assert!(guard.is_users_page(&guest));
    assert!(guard.let_go_of_users_page(&guest));
    assert!(!page.is_connected() && !guest.driver.is_attached());
    assert_eq!(page.sent("Runtime.disable").len(), 1);
    assert!(world.throttles.guests_of_session("agent-1").is_empty());
    assert!(!guard.let_go_of_users_page(&guest), "nothing is on it");

    // Whoever else has the page keeps the driver.
    guard.mark_agent_control(PROJECT, TASK);
    let (agents, _) = watched_page(&world);
    let (nobodys, _) = page_of_task(&world);
    let (designers, _) = page_of_task(&world);
    designers.bind_owner(GuestOwner::new("project-1", "design-agent::task-1"));
    for guest in [agents, nobodys, designers] {
        assert!(guest.driver.attach());
        assert!(!guard.is_users_page(&guest));
        assert!(!guard.let_go_of_users_page(&guest));
        assert!(guest.driver.is_attached());
    }
    guard.forget_agent_control(PROJECT, "task-1");
    let (closed, page) = watched_page(&world);
    page.destroy();
    assert!(!guard.let_go_of_users_page(&closed));
}

#[tokio::test(start_paused = true)]
async fn keeps_the_driver_while_a_call_needs_it() {
    let world = World::new();
    let guard = &world.passkeys;
    let (guest, page) = watched_page(&world);
    let second = Duration::from_secs(1);
    let running = world
        .queues
        .run(guest.id, second, tokio::time::sleep(second / 2), || {});
    let (_, let_go) = tokio::join!(running, async {
        tokio::time::sleep(second / 4).await;
        guard.let_go_of_users_page(&guest)
    });
    assert!(!let_go && page.is_connected());

    // In the quiet end of a burst it waits for that end, and goes by itself then.
    drop(world.input.begin(guest.id, true));
    world.input.end(guest.id);
    assert!(!guard.let_go_of_users_page(&guest));
    assert!(page.is_connected());
    tokio::time::sleep(second).await;
    assert!(!page.is_connected());
}

/// Taking the size off under the user's press would move the page before they let go of the button.
#[tokio::test(start_paused = true)]
async fn keeps_the_driver_while_a_size_is_on_the_page() {
    let world = World::new();
    let guard = &world.passkeys;
    for (mechanism, goes_at_once) in [
        (ViewportMechanism::DeviceEmulation, false),
        (ViewportMechanism::WindowResize, true),
    ] {
        let (guest, page) = watched_page(&world);
        let size = ViewportSize {
            width: 390.0,
            height: 844.0,
        };
        let sized = ViewportOverride {
            session_id: None,
            mechanism,
            requested: size,
            measured: size,
            device_scale_factor: 1.0,
            zoom_before: 1.0,
            applied_at: String::new(),
        };
        world.viewports.remember(guest.id, sized);
        guard.release_agent_control(&guest);
        assert_eq!(!page.is_connected(), goes_at_once, "{mechanism:?}");
        world.sizes.release(&guest).await;
        assert!(!page.is_connected());
    }
}

/// The report is the one way to see which kind of page was left without the guard.
#[tokio::test(start_paused = true)]
async fn says_on_which_kind_of_page_the_authenticator_failed() {
    for (surface, tag) in [
        (PasskeyGuardSurface::Lane, "lane"),
        (PasskeyGuardSurface::Drive, "drive"),
        (PasskeyGuardSurface::Created, "created"),
    ] {
        let world = World::new();
        let (guest, page) = page_of_task(&world);
        page.answer(ADD, Answer::Refuse("no"));
        assert!(!world.passkeys.arm(&guest, surface).await);
        let reported = world.told.failures.lock().unwrap();
        assert_eq!(reported[0].tags, [("surface", tag.to_owned())]);
    }
}
