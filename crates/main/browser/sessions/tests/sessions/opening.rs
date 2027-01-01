//! Opening and closing the caller's page: the cases of `tests/unit/browser-pane-opener.test.ts` and
//! `browser-unregistered-guest.test.ts`.

use std::sync::Arc;

use kangentic_browser_cdp::CommandError;
use kangentic_browser_sessions::drive::targets::TargetSelector;
use kangentic_browser_sessions::lanes::OpenLane;
use kangentic_browser_sessions::pane::pane_opener::{
    BrowserOverrides, ClosePaneInput, CloseScope, DESIGN_BUILD_STARTING_DETAIL,
    DESIGN_PAGE_REOPENED_NOTE, OpenPaneInput, ServedBuild,
};
use kangentic_browser_sessions::pane::pane_reasons::BrowserPaneReason;
use kangentic_browser_sessions::registry::guests::GuestKind;
use kangentic_browser_sessions::registry::{
    BrowserSurfaceKind, PaneUnregisterReason, RegisterSurface,
};
use kangentic_shared_domain::browser::ResolvedBrowserAutomationConfig;
use kangentic_shared_domain::browser::{
    browser_partition_for_owner, command_terminal_browser_owner, design_agent_browser_owner,
};
use kangentic_shared_types::BrowserPaneOpenPurpose;
use serde_json::json;

use crate::app_windows::FakeAppWindow;
use crate::desk::{APP, Desk, PROJECT, SESSION, TASK, asks, config, folder_of, for_own_work};
use crate::fakes::FakePage;

const LANE_URL: &str = "http://localhost:4200/";

fn local_only(input: OpenPaneInput) -> OpenPaneInput {
    let mut input = input;
    input.caller.config.restrict_navigation_to_localhost = true;
    input
}

fn kind_of<Output>(
    outcome: Result<Output, kangentic_browser_sessions::drive::pane_driver::DriveRefusal>,
) -> &'static str {
    outcome.map_or_else(|refusal| refusal.kind, |_| "ok")
}

#[tokio::test(start_paused = true)]
async fn keeps_the_reason_the_agent_gave() {
    let desk = Desk::new();
    let because = |reason: &str, input| OpenPaneInput {
        reason: reason.to_owned(),
        ..input
    };
    let first = because(
        "  measuring\n canvas   heights ",
        for_own_work(asks(TASK, Some(APP))),
    );
    desk.open(first).await.unwrap();
    let kept = desk.reasons.get(TASK).unwrap();
    assert_eq!(kept.reason, "measuring canvas heights");
    assert_eq!(kept.purpose, BrowserPaneOpenPurpose::OwnWork);
    assert_eq!(kept.session_id.as_deref(), Some(SESSION));
    // The pane's mark says it while the agent drives, and keeps its own words as it fades.
    let shown = |guest, is_active| {
        desk.reasons
            .agent_input_reason(&desk.registry, guest, is_active)
    };
    let guest = desk.registry.list()[0].guest;
    assert_eq!(
        shown(guest, true).as_deref(),
        Some("measuring canvas heights")
    );
    assert_eq!((shown(guest, false), shown(99, true)), (None, None));

    // A refused open leaves it.
    let refused = local_only(because("the login", asks(TASK, Some("http://example.com"))));
    assert_eq!(
        kind_of(desk.open(refused.clone()).await),
        "navigation-host-blocked"
    );
    assert_eq!(desk.reasons.get(TASK), Some(kept));
    // An empty one takes it away.
    desk.open(because("   ", asks(TASK, Some(APP))))
        .await
        .unwrap();
    assert_eq!(desk.reasons.get(TASK), None);
    assert_eq!(kind_of(desk.open(refused).await), "navigation-host-blocked");
    assert_eq!(desk.reasons.get(TASK), None);
}

#[tokio::test(start_paused = true)]
async fn refuses_before_a_window_hears_of_it() {
    let desk = Desk::new();
    let check = async |input: OpenPaneInput, kind: &str| {
        let refusal = desk.open(input).await.unwrap_err();
        assert_eq!(refusal.kind, kind);
        assert_eq!(desk.heard(), Vec::<String>::new());
        assert_eq!(desk.saved(TASK), None);
        refusal.detail
    };
    let ask = || asks(TASK, Some(APP));

    let mut nobody = ask();
    nobody.caller.task_id = None;
    let detail = check(nobody, "no-caller-task").await;
    assert!(detail.contains("Do not use another browser"));
    let mut gated = ask();
    gated.caller.config.allow_navigation = false;
    check(gated, "navigation-disabled").await;
    check(
        local_only(asks(TASK, Some("http://example.com"))),
        "navigation-host-blocked",
    )
    .await;
    check(asks(TASK, Some("")), "no-url").await;

    desk.app.change(|app| app.overrides = None);
    let detail = check(asks(TASK, None), "no-url").await;
    assert!(detail.starts_with("No URL to load:"));
    desk.app.change(|app| app.tasks.clear());
    let detail = check(ask(), "task-not-found").await;
    assert_eq!(detail, "Task task-1 is not on this project's board.");
    desk.app.change(|app| {
        app.overrides = Some(BrowserOverrides {
            enabled: Some(false),
            default_url: None,
        });
    });
    check(ask(), "browser-pane-disabled").await;
    desk.opener.set_host(None);
    check(ask(), "app-not-ready").await;
}

#[tokio::test(start_paused = true)]
async fn mounts_a_pane_at_the_address() {
    let desk = Desk::new();
    let opened = desk
        .open(asks(TASK, Some("http://localhost:5173")))
        .await
        .unwrap();
    let pane = serde_json::to_value(&opened.pane).unwrap();
    assert_eq!(
        serde_json::to_value(&opened).unwrap(),
        json!({ "opened": true, "navigated": true, "url": APP, "pane": pane })
    );
    // The pane mounted at the saved address, and its page was guarded before it loaded.
    assert_eq!(opened.pane.url.as_deref(), Some(APP));
    assert_eq!(desk.heard(), ["open task-1 for-user guarded"]);
    assert_eq!(desk.saved(TASK).as_deref(), Some(APP));

    // The saved address comes before the project's own, and a hidden page's before both.
    for (saved, hidden, expected) in [
        (None, None, "http://localhost:3000/"),
        (
            Some("http://localhost:9999/"),
            None,
            "http://localhost:9999/",
        ),
        (Some("http://localhost:9999/"), Some(LANE_URL), LANE_URL),
    ] {
        let desk = Desk::new();
        desk.app.change(|app| app.details.push(TASK.to_owned()));
        if let Some(saved) = saved {
            desk.urls.set(&folder_of(PROJECT), TASK, saved);
        }
        if let Some(hidden) = hidden {
            desk.lane(TASK, "http://localhost:1/").await;
            desk.windows
                .at(0)
                .page
                .change(|page| page.url = Ok(hidden.to_owned()));
        }
        let opened = desk.open(for_own_work(asks(TASK, None))).await.unwrap();
        assert_eq!((opened.url.as_str(), opened.offscreen), (expected, false));
        assert_eq!(desk.heard(), ["open task-1 own-work guarded"]);
    }
}

#[tokio::test(start_paused = true)]
async fn says_why_no_pane_came() {
    let desk = Desk::new();
    desk.app.change(|app| app.mounts = false);
    let time_out = async || {
        let refusal = desk.open(asks(TASK, Some(APP))).await.unwrap_err();
        assert_eq!(refusal.kind, "pane-open-timeout");
        refusal.detail
    };
    let add = |kind, owner: &str| {
        let jar = browser_partition_for_owner(Some(PROJECT), Some(owner));
        let page = FakePage::at("");
        (desk.guests.add(kind, &jar, Arc::new(page.clone())), page)
    };
    // Another task's page, a hidden one and one that went are not it.
    add(GuestKind::Pane, "task-2");
    add(GuestKind::HiddenWindow, TASK);
    add(GuestKind::Pane, TASK).1.destroy();
    desk.app.mount(PROJECT, "task-2", APP);
    assert_eq!(
        time_out().await,
        "No loading page was found after 10s, so the Browser pane probably did not mount and the address is probably \
         not the cause. Retry, or call kangentic_browser_list_panes to see what is open."
    );
    assert!(!desk.is_agents(TASK), "the user's next pane is theirs");
    add(GuestKind::Pane, TASK);
    assert_eq!(
        time_out().await,
        "A page was still loading when the 10s wait ran out, so it may be slow or not answering. Retry, or call \
         kangentic_browser_list_panes to see what is open."
    );

    assert!(desk.is_agents(TASK), "that page is the agent's");

    // The Command Terminals of a project share a jar, and a page that registered has loaded.
    let desk = Desk::new();
    desk.app
        .change(|app| (app.mounts, app.terminals) = (false, vec!["slot-1".to_owned()]));
    let terminal = |slot| command_terminal_browser_owner(PROJECT, slot);
    desk.app.mount(PROJECT, &terminal("slot-2"), APP);
    let refusal = desk
        .open(asks(&terminal("slot-1"), Some(APP)))
        .await
        .unwrap_err();
    assert!(refusal.detail.starts_with("No loading page was found"));

    // A pane that cannot be driven yet stays for a retry.
    let desk = Desk::new();
    desk.app.change(|app| app.refuses_attach = true);
    assert_eq!(
        kind_of(desk.open(asks(TASK, Some(APP))).await),
        "cdp-attach-failed"
    );
    assert_eq!(desk.heard(), ["open task-1 for-user guarded"]);
    assert_eq!(desk.registry.len(), 1);

    let desk = Desk::new();
    desk.app.change(|app| app.has_window = false);
    let refusal = desk.open(asks(TASK, Some(APP))).await.unwrap_err();
    assert_eq!(refusal.detail, "The Kangentic window is not available.");
    assert_eq!(desk.saved(TASK).as_deref(), Some(APP));
    assert!(!desk.is_agents(TASK));

    // A hidden page still waits for the pane, and it is the agent's.
    let desk = Desk::new();
    desk.lane(TASK, LANE_URL).await;
    desk.app
        .change(|app| (app.mounts, app.details) = (false, vec![TASK.to_owned()]));
    for has_window in [true, false] {
        desk.app.change(|app| app.has_window = has_window);
        assert!(desk.open(asks(TASK, Some(APP))).await.is_err());
        assert!(desk.is_agents(TASK));
    }
}

#[tokio::test(start_paused = true)]
async fn uses_the_pane_that_is_there() {
    for is_open_project in [true, false] {
        let desk = Desk::new();
        let (pane, page) = desk.app.mount(PROJECT, TASK, APP);
        // It comes before a hidden page.
        desk.lane(TASK, LANE_URL).await;
        if !is_open_project {
            desk.go_to_other_project();
        }
        // The rule for navigation asks nothing of a call that goes nowhere.
        desk.computer.wait(60_000);
        let stays = desk.open(local_only(asks(TASK, None))).await.unwrap();
        let used = desk.registry.get(&pane.session_id).unwrap().last_used_at;
        assert_eq!(used - pane.registered_at, 60_000);
        assert_eq!(
            (stays.opened, stays.navigated, stays.offscreen),
            (false, false, false)
        );
        assert_eq!(
            (stays.url.as_str(), &stays.pane.session_id),
            (APP, &pane.session_id)
        );
        assert_eq!(page.did(), Vec::<String>::new());
        // Its window may hide it, so for the user it is asked for again.
        assert_eq!(desk.heard(), ["open task-1 for-user guarded"]);

        let goes = desk
            .open(asks(TASK, Some("http://localhost:5173/login")))
            .await
            .unwrap();
        assert_eq!((goes.opened, goes.navigated), (false, true));
        assert_eq!(goes.url, "http://localhost:5173/login");
        assert_eq!(page.did(), ["load http://localhost:5173/login"]);
        assert_eq!(desk.heard(), ["open task-1 for-user guarded"]);

        desk.open(for_own_work(asks(TASK, None))).await.unwrap();
        desk.open(for_own_work(asks(TASK, Some(APP))))
            .await
            .unwrap();
        let refused = local_only(asks(TASK, Some("http://example.com")));
        assert_eq!(kind_of(desk.open(refused).await), "navigation-host-blocked");
        page.change(|page| page.load = Some((0, Err(CommandError::new("ERR_FAILED")))));
        assert_eq!(
            kind_of(desk.open(asks(TASK, Some(APP))).await),
            "driver-error"
        );
        assert_eq!(desk.heard(), Vec::<String>::new());
        // Its address is its own to save.
        assert_eq!(desk.saved(TASK), None);

        let mut gated = asks(TASK, None);
        gated.caller.config.allow_navigation = false;
        assert_eq!(kind_of(desk.open(gated).await), "navigation-disabled");
    }
}

#[tokio::test(start_paused = true)]
async fn opens_a_pane_that_is_on_no_page() {
    let desk = Desk::new();
    let (pane, _) = desk.app.mount(PROJECT, TASK, "");
    let opened = desk.open(asks(TASK, None)).await.unwrap();
    assert!(opened.opened && opened.navigated);
    assert_eq!(opened.url, "http://localhost:3000/");
    assert_eq!(opened.pane.session_id, pane.session_id);
    assert_eq!(desk.saved(TASK).as_deref(), Some("http://localhost:3000/"));
}

#[tokio::test(start_paused = true)]
async fn says_when_the_page_closes_on_the_way() {
    let closes = async |desk: &Desk, handle: &str, said: &str| {
        let going = desk.open(asks(TASK, Some(APP)));
        let (refusal, ()) = tokio::join!(going, async {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            desk.registry
                .unregister(handle, PaneUnregisterReason::RendererUnmount);
        });
        let refusal = refusal.unwrap_err();
        assert_eq!(
            (refusal.kind, refusal.detail.as_str()),
            ("pane-destroyed", said)
        );
    };
    let slow = |page: &mut crate::fakes::PageState| page.load = Some((100, Ok(())));
    let desk = Desk::new();
    let (pane, page) = desk.app.mount(PROJECT, TASK, APP);
    page.change(slow);
    let said = "The Browser pane closed while navigating. Retry.";
    closes(&desk, &pane.session_id, said).await;

    let desk = Desk::new();
    desk.go_to_other_project();
    let lane = desk.lane(TASK, APP).await;
    desk.windows.at(0).page.change(slow);
    closes(
        &desk,
        &lane,
        "The browser surface closed while navigating. Retry.",
    )
    .await;

    let desk = Desk::new();
    desk.app.change(|app| app.slow_ms = 50);
    desk.panes_go_at_once();
    let refusal = desk.open(asks(TASK, Some(APP))).await.unwrap_err();
    assert_eq!(
        refusal.detail,
        "The Browser pane closed immediately after opening. Retry."
    );
}

#[tokio::test(start_paused = true)]
async fn opens_a_hidden_page_in_a_project_that_is_not_open() {
    let desk = Desk::new();
    desk.go_to_other_project();
    let detail = desk.open(asks(TASK, None)).await.unwrap_err().detail;
    assert!(detail.starts_with("Pass an explicit `url`. You have no saved Browser URL"));
    desk.urls
        .set(&folder_of(PROJECT), TASK, "http://example.com/");
    let blocked = local_only(asks(TASK, None));
    assert_eq!(kind_of(desk.open(blocked).await), "navigation-host-blocked");
    assert_eq!(desk.windows.count(), 0);

    let opened = desk.open(asks(TASK, None)).await.unwrap();
    assert_eq!(
        (opened.opened, opened.navigated, opened.offscreen),
        (true, true, true)
    );
    assert_eq!(opened.url, "http://example.com/");
    let handle = opened.lane_id.clone().unwrap();
    assert_eq!(opened.pane.session_id, handle);
    assert_eq!(opened.pane.owner_session_id.as_deref(), Some(SESSION));

    // The next one uses it.
    desk.windows
        .at(0)
        .page
        .change(|page| page.url = Ok(LANE_URL.to_owned()));
    desk.computer.wait(60_000);
    let again = desk.open(asks(TASK, None)).await.unwrap();
    let used = desk.registry.get(&handle).unwrap();
    assert!(used.last_used_at - used.registered_at >= 60_000);
    assert_eq!(
        (again.opened, again.navigated, again.url.as_str()),
        (false, false, LANE_URL)
    );
    let goes = desk.open(asks(TASK, Some(APP))).await.unwrap();
    assert_eq!(
        (goes.opened, goes.navigated, goes.url.as_str()),
        (false, true, APP)
    );
    assert_eq!(goes.lane_id, Some(handle));
    assert_eq!(desk.windows.count(), 1);
    assert_eq!(desk.heard(), Vec::<String>::new());
    assert_eq!(desk.saved(TASK).as_deref(), Some("http://example.com/"));

    // One that never had an address needs one.
    let desk = Desk::new();
    desk.go_to_other_project();
    let jar = browser_partition_for_owner(Some(PROJECT), Some(TASK));
    let page = Arc::new(FakePage::at(""));
    let guest = desk.guests.add(GuestKind::HiddenWindow, &jar, page);
    desk.registry.register(RegisterSurface {
        owner_session_id: None,
        task_id: TASK.to_owned(),
        project_id: Some(PROJECT.to_owned()),
        guest: guest.id,
        url: None,
        handle: None,
        kind: Some(BrowserSurfaceKind::Lane),
        visibility: None,
    });
    let refusal = desk.open(asks(TASK, None)).await.unwrap_err();
    assert_eq!(refusal.kind, "no-url");
    assert!(
        refusal
            .detail
            .starts_with("Your browser surface is on no page.")
    );

    // One that is still loading is not opened twice.
    let desk = Desk::new();
    desk.go_to_other_project();
    drop(desk.lanes.open(OpenLane {
        task_id: TASK.to_owned(),
        project_id: PROJECT.to_owned(),
        owner_session_id: None,
        url: APP.to_owned(),
    }));
    assert_eq!(
        kind_of(desk.open(asks(TASK, Some(APP))).await),
        "surface-opening"
    );
}

#[tokio::test(start_paused = true)]
async fn brings_a_hidden_page_back_only_where_somebody_sees_it() {
    let desk = Desk::new();
    let lane = desk.lane(TASK, LANE_URL).await;
    let stays = desk.open(asks(TASK, None)).await.unwrap();
    assert_eq!(stays.lane_id, Some(lane));
    assert_eq!(desk.heard(), Vec::<String>::new());
    assert_eq!(desk.saved(TASK), None);

    desk.app.change(|app| app.details.push(TASK.to_owned()));
    let opened = desk.open(asks(TASK, None)).await.unwrap();
    assert!(opened.opened && !opened.offscreen);
    assert_eq!(desk.heard(), ["open task-1 for-user guarded"]);
}

#[tokio::test(start_paused = true)]
async fn opens_a_command_terminals_pane_in_its_panel() {
    let desk = Desk::new();
    let owner = command_terminal_browser_owner(PROJECT, "slot-1");
    assert_eq!(
        kind_of(desk.open(asks(&owner, Some(APP))).await),
        "command-terminal-not-running"
    );
    assert_eq!(desk.heard(), Vec::<String>::new());
    assert_eq!(desk.saved(&owner), None);

    // The app cannot tell whether the panel is open, so a hidden page always comes back.
    desk.app
        .change(|app| app.terminals.push("slot-1".to_owned()));
    desk.lane(&owner, LANE_URL).await;
    let opened = desk.open(asks(&owner, Some(APP))).await.unwrap();
    assert!(opened.opened && !opened.offscreen);
    assert_eq!(desk.heard(), [format!("open {owner} for-user guarded")]);
    assert_eq!(desk.saved(&owner).as_deref(), Some(APP));
}

fn designer() -> String {
    design_agent_browser_owner(TASK)
}

fn capture() -> OpenPaneInput {
    OpenPaneInput {
        for_capture: true,
        ..asks(&designer(), None)
    }
}

/// The task has its own pane and saved address, and the Design agent's last turn ended at `last`.
async fn with_designer(last: Option<&str>, build: Option<ServedBuild>) -> Desk {
    let desk = Desk::new();
    desk.app.mount(PROJECT, TASK, APP);
    desk.urls
        .set(&folder_of(PROJECT), TASK, "http://localhost:4321/orders");
    desk.app.change(|app| app.build = build);
    if let Some(last) = last {
        desk.lane(&designer(), last).await;
        assert_eq!(
            desk.designs
                .close(TASK, PaneUnregisterReason::LaneDestroyed),
            1
        );
    }
    desk
}

fn ready(url: &str) -> Option<ServedBuild> {
    Some(ServedBuild::Ready {
        url: url.to_owned(),
    })
}

#[tokio::test(start_paused = true)]
async fn opens_a_designers_page_away_from_the_tasks() {
    let desk = with_designer(None, None).await;
    desk.app.change(|app| app.details.push(TASK.to_owned()));
    let opened = desk.open(asks(&designer(), Some(APP))).await.unwrap();
    assert!(opened.opened && opened.offscreen);
    assert_eq!(opened.note, None);
    assert_eq!(opened.pane.task_id, designer());
    let again = desk.open(asks(&designer(), None)).await.unwrap();
    assert_eq!((again.opened, &again.lane_id), (false, &opened.lane_id));
    // The task's own agent still has the task's pane.
    let own = desk.open(for_own_work(asks(TASK, None))).await.unwrap();
    assert_eq!(
        (own.opened, own.offscreen, own.pane.task_id.as_str()),
        (false, false, TASK)
    );

    assert_eq!(desk.heard(), Vec::<String>::new());
    assert_eq!(desk.saved(&designer()), None);
    assert_eq!(
        desk.saved(TASK).as_deref(),
        Some("http://localhost:4321/orders")
    );
    assert!(!desk.is_agents(TASK));

    desk.app.change(|app| {
        app.overrides = Some(BrowserOverrides {
            enabled: Some(false),
            default_url: None,
        });
    });
    let refusal = desk.open(asks(&designer(), None)).await.unwrap_err();
    assert_eq!(refusal.kind, "browser-pane-disabled");
    assert!(
        refusal
            .detail
            .starts_with("The Browser is turned off for this project.")
    );
}

#[tokio::test(start_paused = true)]
async fn finds_a_designer_a_page_to_draw_from() {
    const BUILD: &str = "http://127.0.0.1:7123/demo/";
    const SCREEN: &str = "http://localhost:7123/settings";
    const ELSEWHERE: &str = "https://example.com/pricing";
    const DEFAULT: &str = "http://localhost:3000/";
    for (last, build, for_capture, expected, is_noted) in [
        (Some(SCREEN), ready(BUILD), false, SCREEN, true),
        (Some(ELSEWHERE), ready(BUILD), false, ELSEWHERE, true),
        (
            Some(ELSEWHERE),
            Some(ServedBuild::Starting),
            false,
            ELSEWHERE,
            true,
        ),
        (None, ready(BUILD), false, BUILD, false),
        (None, None, false, DEFAULT, false),
        // A capture draws from the build, or from where it was in it.
        (Some(SCREEN), ready(BUILD), true, SCREEN, true),
        (Some(ELSEWHERE), ready(BUILD), true, BUILD, false),
        (Some(ELSEWHERE), None, true, ELSEWHERE, true),
        (None, ready(BUILD), true, BUILD, false),
    ] {
        let desk = with_designer(last, build).await;
        let input = OpenPaneInput {
            for_capture,
            ..capture()
        };
        let opened = desk.open(input).await.unwrap();
        assert_eq!((opened.url.as_str(), opened.opened), (expected, true));
        assert_eq!(opened.note, is_noted.then_some(DESIGN_PAGE_REOPENED_NOTE));
    }

    let desk = with_designer(Some(ELSEWHERE), Some(ServedBuild::Starting)).await;
    let before = desk.windows.count();
    let refusal = desk.open(capture()).await.unwrap_err();
    assert_eq!(refusal.kind, "served-build-starting");
    assert_eq!(refusal.detail, DESIGN_BUILD_STARTING_DETAIL);
    assert_eq!(desk.windows.count(), before);

    // Neither the task's saved address nor another open project's settings are the Design agent's.
    let desk = with_designer(None, None).await;
    desk.app
        .change(|app| app.overrides = Some(BrowserOverrides::default()));
    let refusal = desk.open(asks(&designer(), None)).await.unwrap_err();
    assert_eq!(refusal.kind, "no-url");
    assert!(
        refusal
            .detail
            .starts_with("Call kangentic_browser_open_pane with the `url`")
    );
    let desk = with_designer(None, ready(BUILD)).await;
    desk.app.change(|app| {
        app.current.id = Some("other-project".to_owned());
        app.overrides = Some(BrowserOverrides {
            enabled: Some(false),
            default_url: None,
        });
    });
    assert_eq!(desk.open(asks(&designer(), None)).await.unwrap().url, BUILD);
    assert_eq!(
        desk.app.change(|app| app.heard.clone()),
        Vec::<String>::new()
    );
}

#[tokio::test(start_paused = true)]
async fn forgets_a_designers_address_that_does_not_load() {
    const LAST: &str = "http://127.0.0.1:7123/gone";
    let desk = with_designer(Some(LAST), None).await;
    // An opening somebody stopped says nothing about the address.
    let (opened, ()) = tokio::join!(desk.open(asks(&designer(), None)), async {
        tokio::task::yield_now().await;
        desk.lanes.destroy_all();
    });
    assert_eq!(kind_of(opened), "pane-destroyed");
    assert_eq!(desk.designs.remembered_url(TASK).as_deref(), Some(LAST));
    // One that is still loading says to wait, also to a capture that would wait for the build.
    desk.app
        .change(|app| app.build = Some(ServedBuild::Starting));
    drop(desk.lanes.open(OpenLane {
        task_id: designer(),
        project_id: PROJECT.to_owned(),
        owner_session_id: None,
        url: LAST.to_owned(),
    }));
    assert_eq!(kind_of(desk.open(capture()).await), "surface-opening");
    assert_eq!(desk.designs.remembered_url(TASK).as_deref(), Some(LAST));

    let desk = with_designer(Some(LAST), None).await;
    desk.windows.loads(0, Err("ERR_CONNECTION_REFUSED"));
    assert_eq!(
        kind_of(desk.open(asks(&designer(), None)).await),
        "lane-load-failed"
    );
    assert_eq!(desk.designs.remembered_url(TASK), None);

    let desk = with_designer(Some("http://example.com/"), None).await;
    let refused = local_only(asks(&designer(), None));
    assert_eq!(kind_of(desk.open(refused).await), "navigation-host-blocked");
    assert_eq!(desk.designs.remembered_url(TASK), None);
}

#[tokio::test(start_paused = true)]
async fn lets_a_page_that_closed_itself_stay_closed() {
    let desk = Desk::new();
    let opened = desk.open(asks(TASK, Some(APP))).await.unwrap();
    desk.pop_outs
        .add(PROJECT, TASK, &FakeAppWindow::sized(800.0, 600.0));
    desk.heard();
    let app = Arc::clone(&desk.app);
    desk.pop_outs.when_closed(move || {
        app.change(|app| app.heard.push("window closed".to_owned()));
    });
    desk.opener.retire_page_that_closed_itself(99);
    assert_eq!(desk.registry.len(), 1);
    desk.opener
        .retire_page_that_closed_itself(opened.pane.guest);
    assert!(desk.registry.is_empty() && !desk.is_agents(TASK));
    assert_eq!(desk.reasons.get(TASK), None);
    assert_eq!(desk.saved(TASK), None);
    assert_eq!(desk.heard(), ["close proj-1 task-1", "window closed"]);
    assert_eq!(desk.pop_outs.did(), ["close task-1"]);
    let gone = desk.open(asks(TASK, None)).await.unwrap();
    assert_eq!(gone.url, "http://localhost:3000/");

    desk.opener.set_host(None);
    desk.opener.close_after_page_closed(PROJECT, TASK);
    assert!(desk.saved(TASK).is_some());

    // One of no project is only taken off the list.
    let desk = Desk::new();
    let (guest, _) = desk.page(APP);
    desk.registry.register(RegisterSurface {
        owner_session_id: None,
        task_id: TASK.to_owned(),
        project_id: None,
        guest: guest.id,
        url: None,
        handle: None,
        kind: None,
        visibility: None,
    });
    desk.opener.retire_page_that_closed_itself(guest.id);
    assert!(desk.registry.is_empty() && desk.heard().is_empty());
}

#[tokio::test(start_paused = true)]
async fn closes_an_idle_page_and_keeps_its_address() {
    let desk = Desk::new();
    let opened = desk.open(asks(TASK, Some(APP))).await.unwrap();
    desk.heard();
    desk.app.change(|app| app.has_window = false);
    assert!(!desk.opener.close_idle(&opened.pane.entry));
    assert!(desk.registry.len() == 1 && desk.is_agents(TASK));
    desk.app
        .change(|app| (app.has_window, app.closes) = (true, false));
    assert!(desk.opener.close_idle(&opened.pane.entry));
    assert!(desk.registry.is_empty() && !desk.is_agents(TASK));
    assert_eq!(desk.heard().last().unwrap(), "close proj-1 task-1");
    assert_eq!(desk.saved(TASK).as_deref(), Some(APP));
    assert_eq!(desk.reasons.get(TASK), None);

    for (url, folder_exists, saved) in [
        (
            "http://localhost:4200/orders",
            true,
            Some("http://localhost:4200/orders"),
        ),
        ("about:blank", true, None),
        // A project folder that is gone is not made again.
        ("http://localhost:4200/orders", false, None),
    ] {
        let desk = Desk::new();
        desk.app.change(|app| app.folder_exists = folder_exists);
        let lane = desk.lane(TASK, url).await;
        let entry = desk.registry.get(&lane).unwrap();
        assert!(desk.opener.close_idle(&entry));
        assert!(desk.windows.at(0).is_closed() && !desk.is_agents(TASK));
        assert_eq!(desk.saved(TASK).as_deref(), saved);
        assert!(!desk.opener.close_idle(&entry));
        assert_eq!(desk.heard(), Vec::<String>::new());
    }

    let desk = Desk::new();
    let (foreign, _) = desk.app.mount("proj-2", "task-3", APP);
    assert!(desk.opener.close_idle(&foreign));
    assert_eq!(desk.heard(), ["close proj-2 task-3"]);

    let desk = Desk::new();
    let lane = desk.lane(&designer(), APP).await;
    let entry = desk.registry.get(&lane).unwrap();
    assert!(desk.opener.close_idle(&entry));
    assert_eq!(desk.saved(&designer()), None);
    assert_eq!(desk.designs.remembered_url(TASK).as_deref(), Some(APP));
    let refusal = desk
        .registry
        .resolve_target(&TargetSelector {
            project_id: Some(PROJECT.to_owned()),
            caller_task_id: Some(designer()),
            ..TargetSelector::default()
        })
        .unwrap_err();
    assert!(refusal.detail.contains("closed after 30 minutes unused"));
}

fn close(owner: &str) -> ClosePaneInput {
    ClosePaneInput {
        project_id: PROJECT.to_owned(),
        caller_session_id: Some(SESSION.to_owned()),
        caller_task_id: Some(owner.to_owned()),
        session_id: None,
        task_id: None,
        all: false,
        include_other_projects: false,
        config: config(),
    }
}

fn close_all(owner: &str) -> ClosePaneInput {
    ClosePaneInput {
        all: true,
        ..close(owner)
    }
}

fn everywhere(input: ClosePaneInput) -> ClosePaneInput {
    ClosePaneInput {
        include_other_projects: true,
        ..input
    }
}

/// The caller's pane, another task's, one of another project and a Design agent's page.
async fn crowd() -> (Desk, [String; 4]) {
    let desk = Desk::new();
    let mount = |project, owner| desk.app.mount(project, owner, APP).0.session_id;
    let panes = [
        mount(PROJECT, TASK),
        mount(PROJECT, "task-2"),
        mount("proj-2", "task-3"),
    ];
    let lane = desk.lane(&designer(), LANE_URL).await;
    let [own, second, foreign] = panes;
    (desk, [own, second, foreign, lane])
}

#[tokio::test(start_paused = true)]
async fn closes_the_callers_own_page() {
    let (desk, [own, second, foreign, _]) = crowd().await;
    desk.open(asks(TASK, None)).await.unwrap();
    desk.heard();
    for (project, owner) in [(PROJECT, TASK), (PROJECT, "task-2"), ("proj-2", "task-3")] {
        desk.passkeys.mark_agent_control(Some(project), Some(owner));
    }
    let closed = desk.opener.close(close(TASK)).await.unwrap();
    assert!(!desk.is_agents(TASK) && desk.is_agents("task-2"));
    assert_eq!(
        serde_json::to_value(&closed).unwrap(),
        json!({
            "closed": [{ "sessionId": own, "kind": "pane", "taskId": TASK, "projectId": PROJECT, "url": APP }],
            "closedWindows": [], "skipped": [], "scope": "this-project", "otherProjectPaneCount": 1,
        })
    );
    assert_eq!(desk.heard(), ["close proj-1 task-1"]);
    assert_eq!(desk.reasons.get(TASK), None);

    // A bare call never reaches another project, and a named one only when it says so.
    assert_eq!(
        kind_of(desk.opener.close(everywhere(close(TASK))).await),
        "no-pane-open"
    );
    let named = ClosePaneInput {
        session_id: Some(foreign.clone()),
        ..close(TASK)
    };
    assert_eq!(
        kind_of(desk.opener.close(named.clone()).await),
        "foreign-project"
    );
    assert_eq!(desk.heard(), Vec::<String>::new());
    let closed = desk.opener.close(everywhere(named)).await.unwrap();
    assert_eq!(closed.closed[0].session_id, foreign);
    assert!(
        !desk
            .passkeys
            .is_under_agent_control(Some("proj-2"), "task-3")
    );
    assert_eq!(
        (closed.scope, closed.other_project_pane_count),
        (CloseScope::AllProjects, 1)
    );
    // As in the original, with the caller's project.
    assert_eq!(desk.heard(), ["close proj-1 task-3"]);
    assert!(desk.registry.get(&second).is_some());

    let off = ClosePaneInput {
        config: ResolvedBrowserAutomationConfig {
            enabled: false,
            ..config()
        },
        ..close_all(TASK)
    };
    assert_eq!(kind_of(desk.opener.close(off).await), "automation-disabled");
}

#[tokio::test(start_paused = true)]
async fn closes_every_page_it_may_reach() {
    let handles =
        |closed: &kangentic_browser_sessions::pane::pane_opener::ClosePaneData| -> Vec<String> {
            closed
                .closed
                .iter()
                .map(|pane| pane.session_id.clone())
                .collect()
        };
    let (desk, [own, second, foreign, lane]) = crowd().await;
    let designer_closes = desk
        .opener
        .close(everywhere(close_all(&designer())))
        .await
        .unwrap();
    assert_eq!(handles(&designer_closes), [lane]);
    assert_eq!(designer_closes.scope, CloseScope::OwnSurface);
    assert_eq!(designer_closes.other_project_pane_count, 1);
    assert_eq!(desk.designs.remembered_url(TASK).as_deref(), Some(LANE_URL));
    assert_eq!(desk.heard(), Vec::<String>::new());

    let lane = desk.lane(&designer(), LANE_URL).await;
    let closed = desk.opener.close(close_all(TASK)).await.unwrap();
    assert_eq!(handles(&closed), [own, second]);
    assert_eq!(
        (closed.scope, closed.other_project_pane_count),
        (CloseScope::ThisProject, 1)
    );
    let closed = desk
        .opener
        .close(everywhere(close_all(TASK)))
        .await
        .unwrap();
    assert_eq!(handles(&closed), [foreign]);
    assert_eq!(
        (closed.scope, closed.other_project_pane_count),
        (CloseScope::AllProjects, 0)
    );
    assert_eq!(
        desk.heard(),
        ["close proj-1 task-1,task-2", "close proj-1 task-3"]
    );
    assert!(desk.registry.get(&lane).is_some());

    let nothing = desk.opener.close(close_all(TASK)).await.unwrap();
    assert!(nothing.closed.is_empty() && nothing.skipped.is_empty());
    assert_eq!(desk.heard(), Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn says_which_pages_did_not_close() {
    let (desk, [own, second, ..]) = crowd().await;
    let lane = desk.lane("task-4", LANE_URL).await;
    desk.app.change(|app| app.closes = false);
    let closed = desk.opener.close(close_all(TASK)).await.unwrap();
    assert_eq!(closed.closed.len(), 1);
    assert_eq!(closed.closed[0].session_id, lane);
    let skipped: Vec<_> = closed
        .skipped
        .iter()
        .map(|skipped| &skipped.pane.session_id)
        .collect();
    assert_eq!(skipped, [&own, &second]);
    assert_eq!(
        serde_json::to_value(&closed.skipped[0]).unwrap()["reason"],
        "Still registered after the close request, so it was not closed."
    );

    // A hidden page needs no window to close.
    let desk = Desk::new();
    desk.lane(TASK, LANE_URL).await;
    desk.opener.set_host(None);
    assert_eq!(
        desk.opener.close(close(TASK)).await.unwrap().closed.len(),
        1
    );

    let (desk, _) = crowd().await;
    desk.app.change(|app| app.has_window = false);
    assert_eq!(
        kind_of(desk.opener.close(close_all(TASK)).await),
        "app-not-ready"
    );
    desk.opener.set_host(None);
    assert_eq!(
        kind_of(desk.opener.close(close_all(TASK)).await),
        "app-not-ready"
    );
}

#[tokio::test(start_paused = true)]
async fn asks_for_the_close_before_the_pane_can_go() {
    let (desk, [own, ..]) = crowd().await;
    let was_meant = Arc::new(std::sync::Mutex::new(Vec::new()));
    let hears = Arc::clone(&was_meant);
    desk.registry
        .set_pane_closed_handler(Some(Arc::new(move |entry, _, is_deliberate| {
            hears
                .lock()
                .unwrap()
                .push((entry.session_id.clone(), is_deliberate));
        })));
    desk.opener.close(close(TASK)).await.unwrap();
    assert_eq!(*was_meant.lock().unwrap(), [(own, true)]);
}

#[tokio::test(start_paused = true)]
async fn closes_the_window_a_pane_is_in() {
    let window = || FakeAppWindow::sized(800.0, 600.0);
    // One that holds no page is still the caller's to close.
    let desk = Desk::new();
    desk.pop_outs.add(PROJECT, TASK, &window());
    let named = ClosePaneInput {
        session_id: Some("pane_sibling".to_owned()),
        ..close(TASK)
    };
    assert_eq!(kind_of(desk.opener.close(named).await), "no-pane-open");
    assert_eq!(desk.pop_outs.did(), Vec::<String>::new());
    let app = Arc::clone(&desk.app);
    // The window closes after the request, or its pane would go back into the task's.
    desk.pop_outs.when_closed(move || {
        app.change(|app| app.heard.push("window closed".to_owned()));
    });
    let reason = BrowserPaneReason {
        purpose: BrowserPaneOpenPurpose::OwnWork,
        reason: "checking".to_owned(),
        session_id: None,
    };
    desk.reasons.set(TASK, reason);
    desk.passkeys.mark_agent_control(Some(PROJECT), Some(TASK));
    let closed = desk.opener.close(close(TASK)).await.unwrap();
    assert!(!desk.is_agents(TASK));
    assert_eq!(desk.reasons.get(TASK), None);
    assert!(closed.closed.is_empty());
    assert_eq!(
        serde_json::to_value(&closed.closed_windows).unwrap(),
        json!([{ "taskId": TASK, "projectId": PROJECT }])
    );
    assert_eq!(desk.heard(), ["close proj-1 task-1", "window closed"]);
    assert_eq!(
        kind_of(desk.opener.close(close(TASK)).await),
        "no-pane-open"
    );

    // With a hidden page, both go.
    desk.pop_outs.add(PROJECT, TASK, &window());
    let lane = desk.lane(TASK, LANE_URL).await;
    let closed = desk.opener.close(close(TASK)).await.unwrap();
    assert_eq!(closed.closed[0].session_id, lane);
    assert_eq!(closed.closed_windows.len(), 1);

    // One the user closed first is not claimed.
    let (desk, _) = crowd().await;
    desk.pop_outs.add(PROJECT, TASK, &window());
    desk.pop_outs.add(PROJECT, "task-2", &window());
    let pop_outs = Arc::clone(&desk.pop_outs);
    desk.pop_outs
        .when_closed(move || pop_outs.forget(PROJECT, "task-2"));
    let closed = desk.opener.close(close_all(TASK)).await.unwrap();
    assert_eq!(closed.closed.len(), 2);
    assert_eq!(closed.closed_windows.len(), 1);
    assert_eq!(closed.closed_windows[0].task_id, TASK);
}

/// No window can be asked to close a page of no project, so it stays.
#[tokio::test(start_paused = true)]
async fn an_idle_page_of_no_project_stays() {
    let desk = Desk::new();
    let (guest, _) = desk.page(APP);
    let entry = desk.registry.register(RegisterSurface {
        owner_session_id: None,
        task_id: TASK.to_owned(),
        project_id: None,
        guest: guest.id,
        url: None,
        handle: None,
        kind: None,
        visibility: None,
    });
    assert!(!desk.opener.close_idle(&entry));
    assert_eq!(desk.registry.len(), 1);
    assert!(desk.heard().is_empty());
}
