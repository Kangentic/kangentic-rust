//! Who answers a passkey request: the cases of `tests/unit/browser-passkey-guard.test.ts` about the guard.

use std::sync::Arc;
use std::time::Duration;

use kangentic_browser_sessions::drive::passkeys::PasskeyGuardSurface;
use kangentic_browser_sessions::host::outside::{FailureLevel, FailureSource, HandledFailure};
use kangentic_browser_sessions::registry::guests::Guest;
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
async fn marks_an_owner_by_its_cookie_jar() {
    let world = World::new();
    let guard = &world.passkeys;
    let task = jar("project-1", "task-1");
    guard.mark_agent_control(None, TASK);
    guard.mark_agent_control(PROJECT, None);
    guard.mark_agent_control(Some(""), TASK);
    // It uses the task's jar, and the pane the user signs in with is the task's.
    assert_eq!(jar("project-1", "design-agent::task-1"), task);
    guard.mark_agent_control(PROJECT, Some("design-agent::task-1"));
    assert!(!guard.is_under_agent_control(&task));

    guard.mark_agent_control(PROJECT, TASK);
    guard.mark_agent_control(PROJECT, Some("task-2"));
    guard.mark_agent_control(PROJECT, Some("command-terminal::project-1::slot-1"));
    let terminals = jar("project-1", "command-terminal::project-1::slot-9");
    assert!(guard.is_under_agent_control(&task));
    assert!(guard.is_under_agent_control(&terminals));
    assert!(!guard.is_under_agent_control(&jar("project-2", "task-1")));

    guard.forget_agent_control(None, "task-1");
    guard.forget_agent_control(Some("project-2"), "task-1");
    assert!(guard.is_under_agent_control(&task));
    guard.forget_agent_control(PROJECT, "task-1");
    assert!(!guard.is_under_agent_control(&task));
    assert!(guard.is_under_agent_control(&terminals));
    assert!(guard.is_under_agent_control(&jar("project-1", "task-2")));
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

#[tokio::test(start_paused = true)]
async fn gives_the_page_back_when_the_user_presses_in_it() {
    let world = World::new();
    let guard = &world.passkeys;
    let (guest, page) = page_of_task(&world);
    guard.mark_agent_control(PROJECT, TASK);
    assert!(guard.arm(&guest, PasskeyGuardSurface::Drive).await);

    // During a call the key is the agent's, or one that goes to the terminal.
    let _ = world.input.begin(guest.id, true);
    guard.release_agent_control(&guest);
    assert!(page.sent("WebAuthn.disable").is_empty());
    assert!(guard.is_under_agent_control(&guest.jar));
    world.input.end(guest.id);
    tokio::time::sleep(Duration::from_secs(1)).await;

    guard.release_agent_control(&guest);
    // Sent already, ahead of the click.
    assert_eq!(page.sent("WebAuthn.disable").len(), 1);
    assert!(!guard.is_under_agent_control(&guest.jar));

    guard.mark_agent_control(PROJECT, TASK);
    page.destroy();
    guard.release_agent_control(&guest);
    assert!(guard.is_under_agent_control(&guest.jar));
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
