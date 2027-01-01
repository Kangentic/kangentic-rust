//! Whose page a call reaches. The answers come from recordings, and what needs a page that is there from the
//! cases of `tests/unit/browser-pane-registry.test.ts`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_browser_cdp::DeviceMetrics;
use kangentic_browser_sessions::drive::targets::{TargetRefusal, TargetSelector};
use kangentic_browser_sessions::registry::guest_stores::{
    ViewportMechanism, ViewportOverride, ViewportSize,
};
use kangentic_browser_sessions::registry::{
    AwaitedPane, BrowserPaneEntry, BrowserSurfaceKind, PaneRegistry, PaneUnregisterReason,
    RegisterSurface,
};
use kangentic_shared_types::BrowserPaneVisibility;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::cases;
use crate::fakes::{Answer, World};

const DESIGNER: &str = "design-agent::task-1";

fn of<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap()
}

fn target_json(answer: Result<BrowserPaneEntry, TargetRefusal>) -> Value {
    match answer {
        Ok(entry) => json!({ "ok": true, "entry": entry }),
        Err(refusal) => {
            let mut answer = json!({ "ok": false, "kind": refusal.kind, "detail": refusal.detail });
            if !refusal.candidates.is_empty() {
                answer["candidates"] = json!(refusal.candidates);
            }
            answer
        }
    }
}

fn walk(steps: &[Value]) -> Vec<Value> {
    let world = World::new();
    let registry = &world.registry;
    let heard = Arc::new(Mutex::new(Vec::new()));
    let (hears, asked) = (Arc::clone(&heard), Arc::clone(registry));
    registry.set_pane_registered_handler(Some(Arc::new(move |entry| {
        hears
            .lock()
            .unwrap()
            .push(json!(["registered", entry.session_id, asked.len()]));
    })));
    let (hears, asked) = (Arc::clone(&heard), Arc::clone(registry));
    registry.set_pane_closed_handler(Some(Arc::new(move |entry, reason, deliberate| {
        let line = json!(["closed", entry.session_id, reason, deliberate, asked.len()]);
        hears.lock().unwrap().push(line);
    })));
    let (hears, asked) = (Arc::clone(&heard), Arc::clone(registry));
    let _listening = registry.on_membership_change(move || {
        hears.lock().unwrap().push(json!(["changed", asked.len()]));
    });

    let mut answers = Vec::new();
    for step in steps {
        let text = |index: usize| step[index].as_str().unwrap();
        let guest = || of::<u32>(&step[1]);
        let reason = |fallback| match step.get(2) {
            Some(reason) => of(reason),
            None => fallback,
        };
        answers.push(match text(0) {
            "wait" => {
                world.computer.wait(of(&step[1]));
                Value::Null
            }
            "live" => {
                assert_eq!(world.page(text(2)).0.id, guest());
                Value::Null
            }
            "heard" => json!(std::mem::take(&mut *heard.lock().unwrap())),
            "register" => json!(registry.register(of::<RegisterSurface>(&step[1]))),
            "get" => json!(registry.get(text(1))),
            "resolveTarget" => {
                target_json(registry.resolve_target(&of::<TargetSelector>(&step[1])))
            }
            "unregister" => {
                registry.unregister(text(1), reason(PaneUnregisterReason::RendererUnmount));
                Value::Null
            }
            "unregisterByWebContentsId" => {
                registry.unregister_guest(guest(), reason(PaneUnregisterReason::GuestDestroyed));
                Value::Null
            }
            "updateUrlByWebContentsId" => {
                registry.update_url(guest(), text(2));
                Value::Null
            }
            "ownerKeyForWebContents" => json!(registry.owner_key_of(guest())),
            "getByTaskId" => {
                let project = step.get(2).and_then(Value::as_str);
                json!(registry.by_task(text(1), project))
            }
            "taskIds" => {
                let mut owners: Vec<_> = registry.task_ids().into_iter().collect();
                owners.sort();
                json!(owners)
            }
            "markDeliberateClose" => {
                registry.mark_deliberate_close(&of::<Vec<String>>(&step[1]));
                Value::Null
            }
            "forgetIdleClose" => {
                registry.forget_idle_close(text(1));
                Value::Null
            }
            "setVisibility" => json!(registry.set_visibility(guest(), of(&step[2]))),
            "setWidgetSize" => json!(registry.set_widget_size(guest(), of(&step[2]), of(&step[3]))),
            "touch" => {
                registry.touch(text(1));
                Value::Null
            }
            other => panic!("no step {other}"),
        });
    }
    answers
}

#[tokio::test(start_paused = true)]
async fn finds_the_page_a_call_means() {
    for case in cases("resolve-target") {
        case.assert_returns(&walk(&case.argument::<Vec<Value>>(1)));
    }
    for case in cases("retired-surfaces") {
        case.assert_returns(&walk(&case.argument::<Vec<Value>>(0)));
    }
}

#[tokio::test(start_paused = true)]
async fn keeps_one_handle_for_one_page() {
    for case in cases("registry-steps") {
        case.assert_returns(&walk(&case.argument::<Vec<Value>>(0)));
    }
}

fn surface(handle: &str, task: &str, guest: u32) -> RegisterSurface {
    RegisterSurface {
        owner_session_id: Some(format!("sess-{task}")),
        task_id: task.to_owned(),
        project_id: Some("proj-1".to_owned()),
        guest,
        url: Some("http://localhost/old".to_owned()),
        handle: Some(handle.to_owned()),
        kind: None,
        visibility: None,
    }
}

fn hidden(handle: &str, task: &str, guest: u32) -> RegisterSurface {
    RegisterSurface {
        kind: Some(BrowserSurfaceKind::Lane),
        ..surface(handle, task, guest)
    }
}

/// Without these pages as they are now.
fn awaited(registry: &PaneRegistry, exclude: &[u32]) -> AwaitedPane {
    let as_it_is = |guest: &u32| {
        let entry = registry.by_guest(*guest);
        (*guest, entry.map_or(0, |entry| entry.moves))
    };
    AwaitedPane {
        task_id: "task-1".to_owned(),
        project_id: "proj-1".to_owned(),
        exclude: exclude.iter().map(as_it_is).collect(),
    }
}

const SOON: Duration = Duration::from_millis(20);
const LONG: Duration = Duration::from_secs(1);

#[tokio::test(start_paused = true)]
async fn counts_a_new_pane_once_and_a_hidden_page_never() {
    let world = World::new();
    world.registry.register(hidden("lane_1", "task-1", 9));
    assert_eq!(world.told.take(), Vec::<String>::new());
    let first = world.registry.register(RegisterSurface {
        handle: None,
        ..surface("", "task-1", 1)
    });
    world.registry.register(surface("ignored", "task-1", 1));
    assert_eq!(world.told.take(), ["feature browser_pane"]);
    let digits = first.session_id.strip_prefix("pane_").unwrap();
    assert!(digits.len() == 8 && digits.chars().all(|digit| digit.is_ascii_hexdigit()));
    assert_eq!(
        world.registry.by_guest(1).unwrap().session_id,
        first.session_id
    );
}

#[tokio::test(start_paused = true)]
async fn forgets_what_was_set_on_a_page_that_goes() {
    let world = World::new();
    let size = ViewportSize {
        width: 390.0,
        height: 844.0,
    };
    for guest in [1, 2] {
        world
            .registry
            .register(surface(&format!("pane_{guest}"), "task-1", guest));
        world.throttles.remember(guest, Some("sess-task-1"));
        world.viewports.remember(
            guest,
            ViewportOverride {
                session_id: None,
                mechanism: ViewportMechanism::DeviceEmulation,
                requested: size,
                measured: size,
                device_scale_factor: 1.0,
                zoom_before: 1.0,
                applied_at: String::new(),
            },
        );
    }
    world
        .registry
        .unregister_guest(1, PaneUnregisterReason::UserClosed);
    assert!(world.viewports.get(1).is_none() && world.viewports.get(2).is_some());
    assert_eq!(world.throttles.guests_of_session("sess-task-1"), [2]);
}

#[tokio::test(start_paused = true)]
async fn lists_what_each_page_says_now() {
    let world = World::new();
    let (first, page) = world.page("http://localhost/now");
    let (second, gone) = world.page("http://localhost/gone");
    world
        .registry
        .register(surface("pane_1", "task-1", first.id));
    world.registry.register(surface(
        "pane_2",
        "command-terminal::proj-1::slot-1",
        second.id,
    ));
    gone.destroy();
    assert!(first.driver.attach());

    let list = world.registry.list();
    assert_eq!(list[0].url.as_deref(), Some("http://localhost/now"));
    assert!(list[0].alive && list[0].debugger_attached);
    assert_eq!(list[1].url.as_deref(), Some("http://localhost/old"));
    assert!(!list[1].alive && !list[1].debugger_attached);
    assert_eq!(list[1].command_terminal_slot.as_deref(), Some("slot-1"));

    // An address that is empty, or cannot be read, leaves the last one.
    for url in [
        Ok(String::new()),
        Err(kangentic_browser_cdp::CommandError::new("gone")),
    ] {
        page.change(|page| page.url = url);
        let status = world.registry.status("pane_1").unwrap();
        assert_eq!(status.url.as_deref(), Some("http://localhost/old"));
        assert!(status.alive);
    }
}

#[tokio::test(start_paused = true)]
async fn shows_a_project_its_own_pages() {
    let world = World::new();
    let elsewhere = |entry: RegisterSurface, project: Option<&str>| RegisterSurface {
        project_id: project.map(str::to_owned),
        ..entry
    };
    world.registry.register(surface("pane_1", "task-1", 1));
    world
        .registry
        .register(elsewhere(surface("pane_2", "task-2", 2), Some("proj-2")));
    world
        .registry
        .register(elsewhere(surface("pane_3", "task-3", 3), None));
    world.registry.register(hidden("lane_4", DESIGNER, 4));
    world.registry.register(elsewhere(
        hidden("lane_5", "design-agent::task-9", 5),
        Some("proj-2"),
    ));

    let seen_by = |caller| {
        let found = world.registry.list_for_project("proj-1", caller);
        let handles: Vec<_> = found
            .panes
            .iter()
            .map(|pane| pane.session_id.clone())
            .collect();
        (
            handles,
            found.other_project_pane_count,
            found.unknown_project_pane_count,
        )
    };
    assert_eq!(seen_by(Some("task-1")), (vec!["pane_1".to_owned()], 1, 1));
    assert_eq!(
        seen_by(Some(DESIGNER)),
        (vec!["pane_1".to_owned(), "lane_4".to_owned()], 1, 1)
    );
}

#[tokio::test(start_paused = true)]
async fn waits_for_a_pane_that_is_there() {
    let world = World::new();
    let (first, page) = world.page("http://localhost/");
    let registry = &world.registry;
    let found = |entry: Option<BrowserPaneEntry>| entry.map(|entry| entry.session_id);
    assert_eq!(
        registry
            .wait_for_live_pane(&awaited(registry, &[]), SOON)
            .await,
        None
    );

    // A hidden page, another project's pane and a pane whose page is gone are not it.
    registry.register(hidden("lane_1", "task-1", first.id));
    assert_eq!(
        registry
            .wait_for_live_pane(&awaited(registry, &[]), SOON)
            .await,
        None
    );
    registry.unregister("lane_1", PaneUnregisterReason::LaneDestroyed);
    registry.register(RegisterSurface {
        project_id: Some("proj-2".to_owned()),
        ..surface("pane_1", "task-1", first.id)
    });
    assert_eq!(
        registry
            .wait_for_live_pane(&awaited(registry, &[]), SOON)
            .await,
        None
    );
    registry.register(surface("pane_1", "task-1", first.id));
    page.destroy();
    assert_eq!(
        registry
            .wait_for_live_pane(&awaited(registry, &[]), SOON)
            .await,
        None
    );

    let (second, _) = world.page("http://localhost/");
    let target = awaited(registry, &[]);
    let (waited, ()) = tokio::join!(registry.wait_for_live_pane(&target, LONG), async {
        registry.register(surface("pane_2", "task-1", second.id));
    });
    assert_eq!(found(waited).as_deref(), Some("pane_2"));

    let (third, _) = world.page("http://localhost/");
    let target = awaited(registry, &[first.id, second.id]);
    let (waited, ()) = tokio::join!(registry.wait_for_live_pane(&target, LONG), async {
        registry.register(surface("pane_3", "task-1", third.id));
    });
    assert_eq!(found(waited).as_deref(), Some("pane_3"));
    let named = awaited(registry, &[second.id, third.id]);
    assert_eq!(registry.wait_for_live_pane(&named, SOON).await, None);
}

#[tokio::test(start_paused = true)]
async fn waits_for_a_page_that_moves_until_its_new_window_has_it() {
    let world = World::new();
    let (guest, _) = world.page("http://localhost/");
    let registry = &world.registry;
    registry.register(surface("pane_1", "task-1", guest.id));
    let before = awaited(registry, &[guest.id]);
    // The page in the old window registers it once more, and that is no move.
    registry.register(surface("pane_1", "task-1", guest.id));
    assert_eq!(registry.wait_for_live_pane(&before, SOON).await, None);
    registry.move_page(&guest).await;
    assert_eq!(registry.wait_for_live_pane(&before, SOON).await, None);
    let (waited, ()) = tokio::join!(registry.wait_for_live_pane(&before, LONG), async {
        registry.register(surface("pane_1", "task-1", guest.id));
    });
    let moved = waited.unwrap();
    assert_eq!((moved.session_id.as_str(), moved.moves), ("pane_1", 1));
    // One move counts once.
    assert_eq!(
        registry
            .register(surface("pane_1", "task-1", guest.id))
            .moves,
        1
    );
    let there = AwaitedPane {
        exclude: vec![(guest.id, moved.moves)],
        ..before
    };
    assert_eq!(registry.wait_for_live_pane(&there, SOON).await, None);
}

#[tokio::test(start_paused = true)]
async fn waits_for_pages_to_go() {
    let world = World::new();
    let registry = &world.registry;
    let names = ["pane_1".to_owned(), "pane_2".to_owned()];
    registry.register(surface("pane_1", "task-1", 1));
    registry.register(surface("pane_2", "task-2", 2));
    let (left, ()) = tokio::join!(registry.wait_for_panes_gone(&names, SOON), async {
        registry.unregister("pane_1", PaneUnregisterReason::RendererUnmount);
    });
    assert_eq!(left, ["pane_2"]);

    let began = tokio::time::Instant::now();
    let (left, ()) = tokio::join!(registry.wait_for_panes_gone(&names, LONG), async {
        registry.detach_all();
    });
    assert_eq!(left, Vec::<String>::new());
    assert!(began.elapsed() < LONG);
}

#[tokio::test(start_paused = true)]
async fn takes_out_an_entry_whose_page_is_gone() {
    let owners = [
        (DESIGNER, "(a Design agent's hidden page)"),
        ("command-terminal::proj-1::slot-1", "(a Command Terminal's)"),
        ("task-1", "(task task-1)"),
    ];
    for (owner, words) in owners {
        let world = World::new();
        let (guest, page) = world.page("http://localhost/");
        let entry = world.registry.register(surface("pane_1", owner, guest.id));
        assert!(world.registry.resolve_live_guest(&entry).is_ok());
        page.destroy();
        let refusal = world.registry.resolve_live_guest(&entry).err().unwrap();
        assert_eq!(refusal.kind, "pane-destroyed");
        assert!(refusal.detail.contains(words), "{}", refusal.detail);
        assert!(world.registry.is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn lets_go_of_every_page_when_the_app_closes() {
    let world = World::new();
    let (first, page) = world.page("http://localhost/");
    first.driver.attach();
    world
        .registry
        .register(surface("pane_1", "task-1", first.id));
    world.registry.register(surface("pane_2", "task-2", 22));
    assert!(page.is_connected());
    world.registry.detach_all();
    assert!(!page.is_connected());
    assert!(world.registry.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_listener_may_call_back_panic_and_leave() {
    let world = World::new();
    let registry = &world.registry;
    let heard = Arc::new(Mutex::new(0));
    let failing = registry.on_membership_change(|| panic!("a listener failed"));
    let counted = Arc::clone(&heard);
    let listening = registry.on_membership_change(move || *counted.lock().unwrap() += 1);
    // A pane that arrives closes the hidden page it replaces, from inside the call that registers it.
    let inner = Arc::clone(registry);
    registry.set_pane_registered_handler(Some(Arc::new(move |entry| {
        if entry.visibility == BrowserPaneVisibility::Showing {
            inner.unregister("lane_1", PaneUnregisterReason::LaneDestroyed);
        }
    })));
    registry.register(hidden("lane_1", "task-1", 1));
    registry.register(surface("pane_1", "task-1", 2));
    assert_eq!(registry.len(), 1);
    assert_eq!(*heard.lock().unwrap(), 3);
    drop((listening, failing));
    registry.detach_all();
    assert_eq!(*heard.lock().unwrap(), 3);
}

/// A pane that pops out registers its new page first, and the old pane unmounts after it.
#[tokio::test(start_paused = true)]
async fn an_older_pane_that_goes_late_leaves_the_newer_page() {
    let world = World::new();
    let registry = &world.registry;
    let unmounts = || registry.unregister_guest(1, PaneUnregisterReason::RendererUnmount);
    let pages = || {
        let entries = registry.by_task("task-1", Some("proj-1"));
        let pages: Vec<_> = entries
            .into_iter()
            .map(|entry| (entry.session_id, entry.guest))
            .collect();
        pages
    };
    registry.register(surface("pane_old", "task-1", 1));
    registry.register(surface("pane_new", "task-1", 2));
    unmounts();
    assert_eq!(pages(), [("pane_new".to_owned(), 2)]);
    // Nor does it take anything when it says so once more.
    unmounts();
    assert_eq!(pages(), [("pane_new".to_owned(), 2)]);
}

/// A page that is being torn down does not say its address.
#[tokio::test]
async fn keeps_the_last_address_of_a_page_that_does_not_say_it() {
    let world = World::new();
    let (guest, page) = world.page("http://localhost/now");
    let entry = world.registry.register(RegisterSurface {
        owner_session_id: None,
        task_id: "task-1".to_owned(),
        project_id: None,
        guest: guest.id,
        url: Some("http://localhost/then".to_owned()),
        handle: None,
        kind: None,
        visibility: None,
    });
    let url = || {
        world
            .registry
            .status(&entry.session_id)
            .unwrap()
            .url
            .clone()
    };
    assert_eq!(url().as_deref(), Some("http://localhost/now"));
    page.change(|page| page.url = Err(kangentic_browser_cdp::CommandError::new("gone")));
    assert_eq!(url().as_deref(), Some("http://localhost/then"));
}

/// As the original's map: the handle names what was brought last.
#[tokio::test(start_paused = true)]
async fn a_handle_brought_with_another_page_names_that_page() {
    let world = World::new();
    let registry = &world.registry;
    registry.register(surface("pane_1", "task-1", 1));
    registry.register(surface("pane_1", "task-1", 2));
    assert_eq!(registry.len(), 1);
    assert_eq!(registry.get("pane_1").unwrap().guest, 2);
}

/// A page that does not answer still goes to its new window, at the zoom it had before an agent sized it.
#[tokio::test(start_paused = true)]
async fn a_page_that_does_not_answer_moves_all_the_same() {
    let world = World::new();
    let (guest, page) = world.page("http://localhost/");
    assert!(guest.driver.attach());
    let size = ViewportSize {
        width: 1000.0,
        height: 700.0,
    };
    let metrics = DeviceMetrics {
        width: 1000.0,
        height: 700.0,
        device_scale_factor: 0.0,
    };
    assert!(guest.driver.set_device_metrics(metrics).await);
    let sized = ViewportOverride {
        session_id: None,
        mechanism: ViewportMechanism::DeviceEmulation,
        requested: size,
        measured: size,
        device_scale_factor: 1.0,
        zoom_before: 0.8,
        applied_at: String::new(),
    };
    world.viewports.remember(guest.id, sized);
    world
        .registry
        .register(surface("pane_1", "task-1", guest.id));
    let never = Answer::After(600_000, Ok(json!({})));
    page.answer("Emulation.clearDeviceMetricsOverride", never);
    let began = tokio::time::Instant::now();
    world.registry.move_page(&guest).await;
    assert_eq!(began.elapsed(), Duration::from_secs(1));
    assert_eq!(page.change(|page| page.zoom), 0.8);
}
