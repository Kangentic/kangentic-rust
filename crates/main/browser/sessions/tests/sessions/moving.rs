//! A pane that moves into a window of its own, and back: the cases of `tests/unit/browser-pane-detach.test.ts`.

use std::sync::{Arc, Mutex};

use kangentic_browser_sessions::drive::pane_driver::DriveRefusal;
use kangentic_browser_sessions::drive::viewport::WindowAnchor;
use kangentic_browser_sessions::host::app_windows::AppWindow;
use kangentic_browser_sessions::pane::pane_detach::{DetachPaneData, DetachPaneInput};
use kangentic_browser_sessions::pane::pane_reasons::BrowserPaneReason;
use kangentic_browser_sessions::registry::{
    BrowserPaneEntry, BrowserSurfaceKind, PaneUnregisterReason, RegisterSurface,
};
use kangentic_shared_domain::browser::{
    command_terminal_browser_owner, design_agent_browser_owner,
};
use kangentic_shared_types::{BrowserPaneOpenPurpose, BrowserPaneVisibility};
use serde_json::json;

use crate::app_windows::{FakeAppWindow, size};
use crate::desk::{APP, Desk, PROJECT, TASK, caller, folder_of};
use crate::fakes::{Answer, FakePage};

fn plain(owner: &str) -> DetachPaneInput {
    DetachPaneInput {
        caller: caller(owner),
        width: None,
        height: None,
        maximized: false,
        position: None,
    }
}

fn sized(owner: &str) -> DetachPaneInput {
    DetachPaneInput {
        width: Some(1440.0),
        height: Some(900.0),
        ..plain(owner)
    }
}

/// What the windows do with the task's pane.
#[derive(Clone, Default)]
struct Moves(Arc<Mutex<Vec<(BrowserPaneEntry, FakePage)>>>);

impl Moves {
    /// The pane that mounted last.
    fn last(&self) -> (BrowserPaneEntry, FakePage) {
        self.0.lock().unwrap().last().cloned().unwrap()
    }

    fn mount(&self, desk: &Desk) -> BrowserPaneEntry {
        let mounted = desk.app.mount(PROJECT, TASK, APP);
        self.0.lock().unwrap().push(mounted.clone());
        mounted.0
    }
}

/// A docked pane. A window that opens or closes takes the pane of the other place down, and mounts its own
/// when `opens` or `docks` says so.
fn moving(opens: bool, docks: bool) -> (Arc<Desk>, Moves) {
    let (desk, moves) = (Arc::new(Desk::new()), Moves::default());
    moves.mount(&desk);
    let hook = |mounts: bool| {
        let (desk, moves) = (Arc::downgrade(&desk), moves.clone());
        move || {
            let Some(desk) = desk.upgrade() else {
                return;
            };
            let (before, page) = moves.last();
            if mounts {
                moves.mount(&desk);
            }
            page.destroy();
            desk.registry
                .unregister_guest(before.guest, PaneUnregisterReason::GuestDestroyed);
        }
    };
    desk.pop_outs.when_opened(hook(opens));
    desk.pop_outs.when_closed(hook(docks));
    (desk, moves)
}

/// The same page goes to the other window, whose own page registers it there.
fn moving_whole() -> (Arc<Desk>, BrowserPaneEntry, FakePage) {
    moving_page(false)
}

/// When it `is_kept`, an agent has it alone in between, and it comes with a new handle.
fn moving_page(is_kept: bool) -> (Arc<Desk>, BrowserPaneEntry, FakePage) {
    let desk = Arc::new(Desk::new());
    let (entry, page) = desk.app.mount(PROJECT, TASK, APP);
    let hook = || {
        let (desk, entry) = (Arc::downgrade(&desk), entry.clone());
        move || {
            let Some(desk) = desk.upgrade() else {
                return;
            };
            let entry = entry.clone();
            tokio::spawn(async move {
                let guest = desk.guests.live(entry.guest).unwrap();
                let pane = |kind| RegisterSurface {
                    owner_session_id: entry.owner_session_id.clone(),
                    task_id: entry.task_id.clone(),
                    project_id: entry.project_id.clone(),
                    guest: entry.guest,
                    url: None,
                    handle: None,
                    kind,
                    visibility: Some(BrowserPaneVisibility::Showing),
                };
                if is_kept {
                    desk.registry
                        .unregister_guest(entry.guest, PaneUnregisterReason::RendererUnmount);
                    desk.registry.register(pane(Some(BrowserSurfaceKind::Lane)));
                }
                desk.registry.move_page(&guest).await;
                desk.registry.register(pane(None));
            });
        }
    };
    desk.pop_outs.when_opened(hook());
    desk.pop_outs.when_closed(hook());
    (desk, entry, page)
}

async fn pop_out(desk: &Desk, input: DetachPaneInput) -> Result<DetachPaneData, DriveRefusal> {
    desk.detacher.pop_out(input).await
}

#[tokio::test(start_paused = true)]
async fn moves_a_pane_into_its_own_window() {
    let (desk, moves) = moving(true, true);
    let docked = moves.last().0;
    let moved = pop_out(&desk, plain(TASK)).await.unwrap();
    let (now, _) = moves.last();
    assert_ne!(now.session_id, docked.session_id);
    assert_eq!(
        serde_json::to_value(&moved).unwrap(),
        json!({
            "moved": true, "pane": moved.pane, "sessionId": now.session_id,
            "display": { "width": 2560.0, "height": 1392.0 }, "note": moved.note,
        })
    );
    assert!(
        moved
            .note
            .starts_with("The page RELOADED into a new window")
    );
    // It asks only for an open, which takes no focus.
    assert_eq!(desk.pop_outs.did(), ["open task-1"]);
    let jar =
        kangentic_shared_domain::browser::browser_partition_for_owner(Some(PROJECT), Some(TASK));
    assert!(desk.passkeys.is_under_agent_control(&jar));

    // One that is there is only sized.
    let again = pop_out(&desk, plain(TASK)).await.unwrap();
    assert!(!again.moved);
    assert_eq!(again.session_id, now.session_id);
    assert_eq!(
        again.note,
        "A detached Browser window was already open for this task."
    );
    assert_eq!(
        (again.viewport, again.display),
        (None, Some(size(2560.0, 1392.0)))
    );
    assert_eq!(desk.pop_outs.did(), ["open task-1"]);

    let docks = desk.detacher.dock(&caller(TASK)).await.unwrap();
    assert!(docks.moved && docks.display.is_none());
    assert_eq!(docks.session_id, moves.last().0.session_id);
    assert_ne!(docks.session_id, now.session_id);
    assert!(
        docks
            .note
            .starts_with("The page RELOADED back into the task window")
    );
    assert_eq!(desk.pop_outs.did(), ["open task-1", "close task-1"]);
}

/// No case of the original, whose page always loads again.
#[tokio::test(start_paused = true)]
async fn a_page_that_moves_as_it_is_keeps_its_handle() {
    let (desk, entry, _page) = moving_whole();
    let moved = pop_out(&desk, plain(TASK)).await.unwrap();
    assert!(
        moved.moved && moved.note.contains("did NOT reload"),
        "{}",
        moved.note
    );
    assert_eq!(moved.session_id, entry.session_id);
    let docked = desk.detacher.dock(&caller(TASK)).await.unwrap();
    assert!(docked.moved && docked.note.contains("back into the task window as it was"));
    assert_eq!(docked.session_id, entry.session_id);
}

/// Nor one of the original. Its handle is another each time, and so says each answer.
#[tokio::test(start_paused = true)]
async fn a_page_that_an_agent_had_alone_in_between_comes_with_a_new_handle() {
    let (desk, entry, page) = moving_page(true);
    let moved = pop_out(&desk, plain(TASK)).await.unwrap();
    let docked = desk.detacher.dock(&caller(TASK)).await.unwrap();
    assert_ne!(moved.session_id, entry.session_id);
    assert_ne!(docked.session_id, moved.session_id);
    for data in [moved, docked] {
        let note = data.note;
        assert!(
            note.contains("did NOT reload") && note.contains("handle is dead"),
            "{note}"
        );
    }

    page.answer("Emulation.setDeviceMetricsOverride", Answer::Refuse("no"));
    let pop_outs = Arc::clone(&desk.pop_outs);
    desk.registry
        .set_pane_registered_handler(Some(Arc::new(move |_| {
            if let Some(window) = pop_outs.window(PROJECT, TASK) {
                window.change(|window| window.is_destroyed = true);
            }
        })));
    let refusal = pop_out(&desk, sized(TASK)).await.unwrap_err();
    let now = desk.registry.by_guest(entry.guest).unwrap().session_id;
    let said = format!(
        "The page did not reload, but any earlier surface handle is dead: use {now} from now on."
    );
    assert!(refusal.detail.ends_with(&said), "{}", refusal.detail);
}

/// The window could not be sized, so the page goes back. Its next loss is not one that somebody asked for.
#[tokio::test(start_paused = true)]
async fn a_page_that_moved_moves_back_from_a_window_that_cannot_be_sized() {
    let (desk, entry, page) = moving_whole();
    page.answer("Emulation.setDeviceMetricsOverride", Answer::Refuse("no"));
    let pop_outs = Arc::clone(&desk.pop_outs);
    desk.registry
        .set_pane_registered_handler(Some(Arc::new(move |_| {
            if let Some(window) = pop_outs.window(PROJECT, TASK) {
                window.change(|window| window.is_destroyed = true);
            }
        })));
    let refusal = pop_out(&desk, sized(TASK)).await.unwrap_err();
    assert_eq!(refusal.kind, "driver-error");
    assert!(
        refusal.detail.ends_with(&format!(
            "The detached window was closed, so the pane is back in the task window as {}. The page did not reload, \
             and its surface handle stays the same.",
            entry.session_id
        )),
        "{}",
        refusal.detail
    );
    let meant = Arc::new(Mutex::new(Vec::new()));
    let hears = Arc::clone(&meant);
    desk.registry
        .set_pane_closed_handler(Some(Arc::new(move |_, _, is_deliberate| {
            hears.lock().unwrap().push(is_deliberate);
        })));
    desk.registry
        .unregister_guest(entry.guest, PaneUnregisterReason::GuestDestroyed);
    assert_eq!(*meant.lock().unwrap(), [false]);
}

#[tokio::test(start_paused = true)]
async fn sizes_the_window_it_opened() {
    let (desk, moves) = moving(true, true);
    // The page in the window is as large as the window's content.
    let (pop_outs, moved) = (Arc::clone(&desk.pop_outs), moves.clone());
    let show_size = move || {
        let window = pop_outs.window(PROJECT, TASK).unwrap();
        moved.last().1.answer(
            "Runtime.evaluate",
            Answer::Read(Arc::new(move |_| {
                let size = window.content_size();
                json!({ "result": { "value": { "width": size.width, "height": size.height } } })
            })),
        );
    };
    let data = pop_out(
        &desk,
        DetachPaneInput {
            maximized: true,
            ..plain(TASK)
        },
    )
    .await
    .unwrap();
    assert_eq!(data.viewport, None);
    let window = desk.pop_outs.window(PROJECT, TASK).unwrap();
    assert_eq!(window.did(), ["maximize"]);

    show_size();
    let input = DetachPaneInput {
        position: Some(WindowAnchor::TopRight),
        ..sized(TASK)
    };
    let data = pop_out(&desk, input).await.unwrap();
    assert_eq!(data.viewport, Some(size(1440.0, 900.0)));
    assert_eq!(
        window.did(),
        ["maximize", "unmaximize", "size 1440x900", "move 1120,0"]
    );
    let kept = desk.viewports.get(moves.last().0.guest).unwrap();
    assert_eq!(kept.session_id.as_deref(), Some("sess-a"));
}

#[tokio::test(start_paused = true)]
async fn says_when_the_moved_pane_goes_at_once() {
    let (desk, _) = moving(true, true);
    desk.app.change(|app| app.slow_ms = 50);
    desk.panes_go_at_once();
    let refusal = pop_out(&desk, plain(TASK)).await.unwrap_err();
    assert_eq!(refusal.kind, "pane-destroyed");
    let said = "The Browser pane closed immediately after moving. Retry.";
    assert!(refusal.detail.starts_with(said), "{}", refusal.detail);
}

#[tokio::test(start_paused = true)]
async fn refuses_what_cannot_move() {
    let desk = Desk::new();
    let check = async |input: DetachPaneInput, kind: &str, docks: &str| {
        let refusal = pop_out(&desk, input.clone()).await.unwrap_err();
        assert_eq!(refusal.kind, kind);
        let docked = desk.detacher.dock(&input.caller).await.unwrap_err();
        assert_eq!(docked.kind, docks);
        assert_eq!(desk.pop_outs.did(), Vec::<String>::new());
    };
    let mut nobody = plain(TASK);
    nobody.caller.task_id = None;
    check(nobody, "no-caller-task", "no-caller-task").await;
    let mut gated = plain(TASK);
    gated.caller.config.allow_navigation = false;
    check(gated, "navigation-disabled", "navigation-disabled").await;
    let designer = design_agent_browser_owner(TASK);
    check(plain(&designer), "pop-out-unavailable", "not-detached").await;
    check(plain(TASK), "no-pane-open", "not-detached").await;
    let terminal = command_terminal_browser_owner(PROJECT, "slot-1");
    check(plain(&terminal), "no-pane-open", "not-detached").await;
    desk.pop_outs
        .command_terminals
        .lock()
        .unwrap()
        .push(PROJECT.to_owned());
    check(plain(&terminal), "pop-out-unavailable", "not-detached").await;

    desk.app.mount(PROJECT, TASK, APP);
    for (refuses, detail) in [
        (Ok(()), "The detached Browser window could not be opened."),
        (
            Err("no display"),
            "Could not open the detached Browser window: no display",
        ),
    ] {
        *desk.pop_outs.refuses.lock().unwrap() = Some(refuses);
        let refusal = pop_out(&desk, plain(TASK)).await.unwrap_err();
        assert_eq!(
            (refusal.kind, refusal.detail.as_str()),
            ("detach-failed", detail)
        );
    }
}

#[tokio::test(start_paused = true)]
async fn docks_a_window_that_holds_no_page() {
    let desk = Arc::new(Desk::new());
    desk.pop_outs
        .add(PROJECT, TASK, &FakeAppWindow::sized(800.0, 600.0));
    let refusal = pop_out(&desk, plain(TASK)).await.unwrap_err();
    assert_eq!(refusal.kind, "pane-destroyed");
    assert!(refusal.detail.contains("Call kangentic_browser_dock"));
    assert_eq!(desk.pop_outs.did(), Vec::<String>::new());

    let app = Arc::clone(&desk.app);
    desk.pop_outs.when_closed(move || {
        app.mount(PROJECT, TASK, APP);
    });
    assert!(desk.detacher.dock(&caller(TASK)).await.unwrap().moved);

    // The task's window can be closed, and then no pane comes.
    let (desk, _) = moving(true, false);
    pop_out(&desk, plain(TASK)).await.unwrap();
    let refusal = desk.detacher.dock(&caller(TASK)).await.unwrap_err();
    assert_eq!(refusal.kind, "detach-timeout");
    assert_eq!(
        refusal.detail,
        "The Browser pane did not come back into the task window within 20s. It may be that the task's detail window \
         is closed; call kangentic_browser_open_pane to bring it back."
    );
}

#[tokio::test(start_paused = true)]
async fn closes_a_window_whose_pane_never_came() {
    use BrowserPaneVisibility::{Hidden, Offscreen, Parked, Showing};
    for (visibility, place) in [
        (Showing, "back in the task window as HANDLE"),
        (
            Hidden,
            "back in the task window as HANDLE, hidden behind the terminal",
        ),
        (Parked, "back in the task window as HANDLE, which is closed"),
        (Offscreen, "offscreen as HANDLE, which the user cannot see"),
    ] {
        let (desk, moves) = moving(false, true);
        desk.app.change(|app| app.visibility = visibility);
        let refusal = pop_out(&desk, sized(TASK)).await.unwrap_err();
        let handle = moves.last().0.session_id;
        assert_eq!(desk.pop_outs.did(), ["open task-1", "close task-1"]);
        assert_eq!(refusal.kind, "detach-timeout");
        let place = place.replace("HANDLE", &handle);
        assert_eq!(
            refusal.detail,
            format!(
                "The detached Browser window's pane did not come up within 20s. The detached window was closed, so \
                 the pane is {place}. The page reloaded, and any earlier surface handle is dead: use {handle} from \
                 now on."
            )
        );
    }
}

#[tokio::test(start_paused = true)]
async fn closes_a_window_that_cannot_be_sized() {
    let (desk, moves) = moving(true, true);
    let meant = Arc::new(Mutex::new(Vec::new()));
    let hears = Arc::clone(&meant);
    desk.registry
        .set_pane_closed_handler(Some(Arc::new(move |entry, _, is_deliberate| {
            hears
                .lock()
                .unwrap()
                .push((entry.session_id.clone(), is_deliberate));
        })));
    let docked = moves.last().0;
    // The browser refuses the size, and the window is gone for the size alone.
    let pop_outs = Arc::clone(&desk.pop_outs);
    desk.registry
        .set_pane_registered_handler(Some(Arc::new(move |_| {
            if let Some(window) = pop_outs.window(PROJECT, TASK) {
                window.change(|window| window.is_destroyed = true);
            }
        })));
    desk.app.change(|app| app.refuses_size = true);
    let refusal = pop_out(&desk, sized(TASK)).await.unwrap_err();
    assert_eq!(refusal.kind, "driver-error");
    assert!(
        refusal
            .detail
            .contains("Chromium refused the viewport override")
    );
    let [_, detached, back] =
        [0, 1, 2].map(|index| moves.0.lock().unwrap()[index].0.session_id.clone());
    assert!(
        refusal
            .detail
            .ends_with(&format!("use {back} from now on."))
    );
    // The hand-off to a hidden page has to leave the window's pane alone.
    assert_eq!(
        *meant.lock().unwrap(),
        [(docked.session_id, false), (detached, true)]
    );
}

#[tokio::test(start_paused = true)]
async fn finds_the_task_another_page_when_its_pane_does_not_return() {
    let reason = |purpose| BrowserPaneReason {
        purpose,
        reason: "measuring canvas heights".to_owned(),
        session_id: None,
    };
    // The opener brings one, with what the agent said last time.
    let (desk, _) = moving(false, false);
    desk.reasons
        .set(TASK, reason(BrowserPaneOpenPurpose::OwnWork));
    let refusal = pop_out(&desk, plain(TASK)).await.unwrap_err();
    assert_eq!(desk.heard(), ["open task-1 own-work guarded"]);
    assert_eq!(
        desk.reasons.get(TASK),
        Some(BrowserPaneReason {
            session_id: Some("sess-a".to_owned()),
            ..reason(BrowserPaneOpenPurpose::OwnWork)
        })
    );
    let handle = desk.registry.list()[0].session_id.clone();
    assert!(refusal.detail.ends_with(&format!(
        "The detached window was closed, and your task's Browser surface is back in the task window as {handle}. Any \
         earlier surface handle is dead: use {handle} from now on."
    )));

    let (desk, _) = moving(false, false);
    desk.go_to_other_project();
    desk.urls.set(&folder_of(PROJECT), TASK, APP);
    let refusal = pop_out(&desk, plain(TASK)).await.unwrap_err();
    let pane = &desk.registry.list()[0];
    assert_eq!(pane.kind, BrowserSurfaceKind::Lane);
    assert!(refusal.detail.contains(&format!(
        "is offscreen as {}, which the user cannot see.",
        pane.session_id
    )));

    // Nothing comes, and then a page that is there anyway.
    let (desk, _) = moving(false, false);
    desk.app.change(|app| app.mounts = false);
    let refusal = pop_out(&desk, plain(TASK)).await.unwrap_err();
    assert_eq!(desk.heard(), ["open task-1 for-user guarded"]);
    assert_eq!(refusal.kind, "detach-timeout");
    assert!(refusal.detail.contains(
        "The detached window was closed, but no Browser surface came back for this task (pane-open-timeout: No \
         loading page was found after 10s"
    ));
    assert!(
        refusal
            .detail
            .ends_with("Call kangentic_browser_open_pane to open one.")
    );

    let (desk, _) = moving(false, false);
    desk.app.change(|app| {
        app.mounts = false;
        app.details.push(TASK.to_owned());
    });
    let lane = desk.lane(TASK, APP).await;
    let refusal = pop_out(&desk, plain(TASK)).await.unwrap_err();
    assert!(refusal.detail.ends_with(&format!(
        "and your task's Browser surface is offscreen as {lane}, which the user cannot see. Use {lane} from now on."
    )));
}

#[tokio::test(start_paused = true)]
async fn leaves_the_pane_alone_when_the_user_closed_the_window() {
    let (desk, moves) = moving(false, true);
    let user = {
        let desk = Arc::clone(&desk);
        async move {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            // The close is the dock, but the pane comes back only after the wait for the window's gave up.
            desk.pop_outs.forget(PROJECT, TASK);
            tokio::time::sleep(std::time::Duration::from_secs(16)).await;
            moves.mount(&desk).session_id
        }
    };
    let (refusal, handle) = tokio::join!(pop_out(&desk, plain(TASK)), user);
    let refusal = refusal.unwrap_err();
    assert_eq!(desk.pop_outs.did(), ["open task-1"]);
    assert_eq!(refusal.kind, "detach-timeout");
    assert!(
        refusal
            .detail
            .contains(&format!("back in the task window as {handle}."))
    );
    let entry = desk.registry.get(&handle).unwrap();
    assert_eq!(desk.guest_of(&handle).page.url().unwrap(), APP);
    assert_eq!(entry.kind, BrowserSurfaceKind::Pane);
}
