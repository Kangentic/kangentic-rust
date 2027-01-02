//! A browser pane as a page. What it has to do comes from Electron: `loadURL`, the events of `webContents` and
//! its debugger, as the original uses them. How a load ends was read off Electron 45.8.2 itself.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_browser_cdp::{
    CommandError, DevTools, DialogResponse, FrameOptions, Page, PageEvent, Subscription, Surface,
    WindowState,
};
use kangentic_browser_pane::{
    DialogAnswer, DialogKind, DialogRequest, DownloadRequest, KeyPress, NavigationError, PaneError,
    PaneEvent, PaneSetup, PaneSystem, PermissionKind, PermissionRequest, Place,
    ProcessFailureReason, ProcessKind, ProfileName, Rect, WindowHandle,
};
use kangentic_browser_sessions::guest_page_script::guest_page_script;
use kangentic_browser_sessions::lanes::hidden_pages::{
    HiddenPage, HiddenPageRequest, HiddenPageUse, HiddenPages,
};
use kangentic_browser_sessions::pane::downloads::DownloadWindow;
use kangentic_browser_sessions::pane::pane_page::{COMMAND_LIMIT, PaneApp, PanePage, own_page};
use kangentic_browser_sessions::pane::pane_pages::{HiddenPageHost, PageRequest, PaneHiddenPages};
use kangentic_browser_sessions::pane::side_buttons::{PageInput, Side, SidePress, hear_page_input};
use kangentic_browser_sessions::registry::guest_stores::ViewportSize;
use kangentic_browser_sessions::registry::guests::{Guest, GuestKind, GuestPage};
use kangentic_shared_types::BrowserDownloadDoneState;
use serde_json::{Value, json};
use tokio::time::{Instant, sleep};

use crate::fake_panes::{FakePane, PaneWorld, popup, settle};
use crate::fakes::World;

const SHOP: &str = "http://localhost:3000/";

async fn open(world: &PaneWorld) -> (Arc<PanePage>, Arc<FakePane>) {
    let request = PageRequest {
        jar: "persist:kng-p1-terminals".to_owned(),
        place: Place {
            window: WindowHandle(1),
            bounds: Rect::new(0, 0, 800, 600),
            is_shown: true,
        },
        app: Arc::clone(&world.app) as Arc<dyn PaneApp>,
    };
    let page = world.pages.open(request).await.unwrap();
    (page, world.panes.at(world.panes.count() - 1))
}

fn loading() -> Result<Value, PaneError> {
    Ok(json!({ "frameId": "main", "loaderId": "loader" }))
}

fn refused(error: &str) -> Result<Value, PaneError> {
    Ok(json!({ "frameId": "main", "loaderId": "loader", "errorText": error }))
}

/// Loads the shop while the browser does what `browser` says, and gives back how the load ended.
async fn load(
    answer: Result<Value, PaneError>,
    browser: impl FnOnce(&FakePane),
) -> Result<(), CommandError> {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    pane.answer("Page.navigate", answer);
    let loaded = page.load(SHOP);
    assert_eq!(pane.sent("Page.navigate"), [json!({ "url": SHOP })]);
    browser(&pane);
    loaded.await
}

fn error(message: &str) -> Result<(), CommandError> {
    Err(CommandError::new(message))
}

#[tokio::test(start_paused = true)]
async fn a_load_ends_when_its_page_has_loaded() {
    let loaded = load(loading(), |pane| {
        pane.starts(SHOP, false);
        // The server sends the browser on.
        pane.starts("http://localhost:3000/home", true);
        pane.commits("http://localhost:3000/home", false);
        pane.finishes(None);
    });
    assert_eq!(loaded.await, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn what_the_page_was_loading_before_does_not_end_a_load() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    pane.starts("http://localhost:3000/slow", false);
    settle().await;
    pane.answer("Page.navigate", loading());
    let loaded = page.load(SHOP);
    pane.finishes(Some(NavigationError::Canceled));
    pane.starts(SHOP, false);
    pane.finishes_as(Some(NavigationError::Canceled), true);
    pane.finishes(None);
    assert_eq!(loaded.await, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn a_page_behind_a_password_loads_as_the_servers_refusal() {
    let loaded = load(refused("net::ERR_INVALID_AUTH_CREDENTIALS"), |pane| {
        pane.starts(SHOP, false);
        pane.finishes(Some(NavigationError::SignInRequired));
        pane.starts(SHOP, false);
        pane.finishes(None);
    });
    assert_eq!(loaded.await, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn an_address_on_the_same_page_loads_nothing() {
    let loaded = load(Ok(json!({ "frameId": "main" })), |pane| {
        pane.say(PaneEvent::AddressChanged {
            url: format!("{SHOP}#cart"),
        });
    });
    assert_eq!(loaded.await, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn a_load_fails_with_electrons_words() {
    let not_reached = |pane: &FakePane| {
        pane.starts(SHOP, false);
        pane.finishes(Some(NavigationError::Other));
    };
    assert_eq!(
        load(refused("net::ERR_CONNECTION_REFUSED"), not_reached).await,
        error("ERR_CONNECTION_REFUSED (-102) loading 'http://localhost:3000/'")
    );
    // The browser can answer the command as if all was well, and say so only in the event.
    let not_found = load(loading(), |pane| {
        pane.starts(SHOP, false);
        pane.finishes(Some(NavigationError::HostNotFound));
    });
    assert_eq!(
        not_found.await,
        error("ERR_NAME_NOT_RESOLVED (-105) loading 'http://localhost:3000/'")
    );
    // An address the browser does not even start on has no event.
    let began = Instant::now();
    assert_eq!(
        load(refused("net::ERR_UNSAFE_PORT"), |_| {}).await,
        error("ERR_UNSAFE_PORT (-312) loading 'http://localhost:3000/'")
    );
    assert_eq!(began.elapsed(), Duration::from_secs(1));
    let command = PaneError::Command {
        code: Some(-32000),
        message: "Cannot navigate to invalid URL".to_owned(),
    };
    assert_eq!(
        load(Err(command), |_| {}).await,
        error("ERR_INVALID_URL (-300) loading 'http://localhost:3000/'")
    );
}

#[tokio::test(start_paused = true)]
async fn a_page_that_goes_elsewhere_ends_the_load() {
    let loaded = load(loading(), |pane| {
        pane.starts(SHOP, false);
        pane.starts("http://localhost:3000/login", false);
    });
    assert_eq!(
        loaded.await,
        error("ERR_ABORTED (-3) loading 'http://localhost:3000/login'")
    );
}

#[tokio::test(start_paused = true)]
async fn a_load_that_is_given_up_names_the_one_that_took_its_place() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    // The browser gives the first one up before it says that the second began.
    pane.answer("Page.navigate", refused("net::ERR_ABORTED"));
    let loaded = tokio::spawn(page.load(SHOP));
    pane.starts(SHOP, false);
    pane.finishes(Some(NavigationError::Canceled));
    sleep(Duration::from_millis(100)).await;
    pane.starts("http://localhost:3000/login", false);
    assert_eq!(
        loaded.await.unwrap(),
        error("ERR_ABORTED (-3) loading 'http://localhost:3000/login'")
    );
    // A download or an empty answer gives way to no other page.
    let nothing_came = load(refused("net::ERR_ABORTED"), |pane| {
        pane.starts(SHOP, false);
        pane.finishes(Some(NavigationError::Canceled));
    });
    let failed = error("ERR_FAILED (-2) loading 'http://localhost:3000/'");
    assert_eq!(nothing_came.await, failed);
    assert_eq!(load(refused("net::ERR_ABORTED"), |_| {}).await, failed);
}

#[tokio::test(start_paused = true)]
async fn a_page_closed_while_it_loads_fails_and_so_does_a_closed_one() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    pane.hold("Page.navigate");
    let loaded = page.load(SHOP);
    pane.starts(SHOP, false);
    page.close();
    let gone = error("ERR_FAILED (-2) loading 'http://localhost:3000/'");
    assert_eq!(loaded.await, gone);
    assert_eq!(page.load(SHOP).await, gone);
    assert_eq!(
        page.url(),
        Err(CommandError::new("Object has been destroyed"))
    );
}

#[tokio::test(start_paused = true)]
async fn a_crashed_page_loads_without_the_protocol() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    pane.fails(ProcessKind::Page, ProcessFailureReason::Crashed);
    assert!(page.is_crashed());
    let loaded = page.load(SHOP);
    pane.starts(SHOP, false);
    pane.commits(SHOP, false);
    pane.finishes(None);
    assert_eq!(loaded.await, Ok(()));
    assert!(pane.sent("Page.navigate").is_empty());
    assert_eq!(pane.did(), [format!("navigate {SHOP}")]);
    assert_eq!(
        (page.is_crashed(), page.url()),
        (false, Ok(SHOP.to_owned()))
    );
}

type Heard = Arc<Mutex<Vec<String>>>;

fn note(heard: &Heard) -> impl Fn(&str) + Send + Sync + use<> {
    let heard = Arc::clone(heard);
    move |word| heard.lock().unwrap().push(word.to_owned())
}

fn take(heard: &Heard) -> Vec<String> {
    std::mem::take(&mut heard.lock().unwrap())
}

/// Connects a driver that writes down what it hears.
fn connect(page: &PanePage, heard: &Heard) -> Subscription {
    let note = note(heard);
    let listener = move |event| match event {
        PageEvent::Message { method, params, .. } => note(&format!("{method} {params}")),
        PageEvent::Detached => note("detached"),
    };
    page.listen(Box::new(listener)).unwrap()
}

#[tokio::test(start_paused = true)]
async fn an_answer_comes_after_every_event_before_it() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    let heard = Heard::default();
    let _connected = connect(&page, &heard);
    settle().await;
    pane.hold("Runtime.evaluate");
    let answer =
        tokio::spawn(page.send("", "Runtime.evaluate", Some(json!({ "expression": "1" }))));
    settle().await;
    // More than tokio hands to one task at a time.
    for number in 0..500 {
        pane.emit("Console.messageAdded", &json!(number));
    }
    pane.answer_held(&json!({ "result": 1 }));
    let noted = Arc::clone(&heard);
    let heard_first = tokio::spawn(async move {
        let answer = answer.await.unwrap();
        (answer, noted.lock().unwrap().len())
    });
    assert_eq!(
        heard_first.await.unwrap(),
        (Ok(json!({ "result": 1 })), 500)
    );
    assert_eq!(take(&heard)[499], "Console.messageAdded 499");
}

#[tokio::test(start_paused = true)]
async fn commands_end_with_their_connection() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    let not_connected = Err(CommandError::new("No target available"));
    assert_eq!(page.send("", "DOM.enable", None).await, not_connected);
    let heard = Heard::default();
    let connected = connect(&page, &heard);
    pane.hold("Runtime.evaluate");
    let waiting = page.send("", "Runtime.evaluate", None);
    drop(connected);
    let closed = Err(CommandError::new("target closed while handling command"));
    assert_eq!(waiting.await, closed);
    // Whoever hangs up is not told so.
    settle().await;
    pane.emit("Console.messageAdded", &json!({}));
    settle().await;
    assert_eq!(take(&heard), Vec::<String>::new());

    let _connected = connect(&page, &heard);
    let waiting = page.send("", "Runtime.evaluate", None);
    page.close();
    assert_eq!(waiting.await, closed);
    settle().await;
    assert_eq!(take(&heard), ["detached"]);
    assert_eq!(page.send("", "DOM.enable", None).await, not_connected);
}

#[tokio::test(start_paused = true)]
async fn a_command_that_never_answers_ends_after_a_while() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    let _connected = connect(&page, &Heard::default());
    pane.hold("Runtime.evaluate");
    let began = Instant::now();
    let answer = page.send("", "Runtime.evaluate", None).await;
    assert_eq!(answer, Err(CommandError::new("no answer in 120000 ms")));
    assert_eq!(began.elapsed(), COMMAND_LIMIT);
}

#[tokio::test(start_paused = true)]
async fn a_page_tells_its_end_once_and_never_inside_the_call() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    let heard = Heard::default();
    let tell = note(&heard);
    let _first = page.on_gone(Box::new(move || tell("gone")));
    let tell = note(&heard);
    drop(page.on_gone(Box::new(move || tell("dropped"))));
    page.close();
    page.close();
    assert!(page.is_destroyed() && take(&heard).is_empty());
    settle().await;
    assert_eq!(
        (take(&heard), pane.did()),
        (vec!["gone".to_owned()], vec!["close".to_owned()])
    );

    let tell = note(&heard);
    let _late = page.on_gone(Box::new(move || tell("late")));
    assert!(take(&heard).is_empty());
    settle().await;
    assert_eq!(take(&heard), ["late"]);
}

#[tokio::test(start_paused = true)]
async fn a_pane_that_closes_by_itself_ends_its_page() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    let heard = Heard::default();
    let tell = note(&heard);
    let _gone = page.on_gone(Box::new(move || tell("gone")));
    pane.goes();
    assert!(page.is_destroyed());
    settle().await;
    assert_eq!(take(&heard), ["gone"]);
    assert_eq!(*world.app.heard.lock().unwrap(), [PaneEvent::Closed]);
}

#[tokio::test(start_paused = true)]
async fn a_dropped_page_closes_its_pane() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    drop(page);
    assert_eq!(pane.did(), ["close"]);
}

#[tokio::test(start_paused = true)]
async fn a_page_tells_of_documents_and_crashes_as_electron_does() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    let heard = Heard::default();
    let tell = note(&heard);
    let _commits = page.on_document_commit(Box::new(move || tell("commit")));
    let tell = note(&heard);
    let _ready = page.on_dom_ready(Box::new(move || tell("ready")));
    let _crashes = page.on_crash(Box::new(note(&heard)));

    pane.commits(SHOP, false);
    pane.say(PaneEvent::DomReady);
    // The browser's own page about an error is no commit, and it has a document all the same.
    pane.commits(SHOP, true);
    pane.say(PaneEvent::DomReady);
    settle().await;
    assert_eq!(take(&heard), ["commit", "ready", "ready"]);

    for reason in [
        ProcessFailureReason::Unresponsive,
        ProcessFailureReason::Crashed,
        ProcessFailureReason::OutOfMemory,
        ProcessFailureReason::LaunchFailed,
        ProcessFailureReason::Terminated,
        ProcessFailureReason::Unexpected,
    ] {
        pane.fails(ProcessKind::Page, reason);
    }
    pane.fails(ProcessKind::Gpu, ProcessFailureReason::Crashed);
    // The page the browser draws after a crash does not bring the old one back.
    pane.commits("chrome-error://chromewebdata/", true);
    pane.say(PaneEvent::DomReady);
    settle().await;
    assert_eq!(
        take(&heard),
        ["crashed", "oom", "launch-failed", "killed", "abnormal-exit"]
    );
}

/// Electron tells of a crash of the page's own process only (`render-process-gone`), so the page stays in view.
#[tokio::test(start_paused = true)]
async fn another_process_that_crashes_leaves_the_page_as_it_is() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    let heard = Heard::default();
    let _crashes = page.on_crash(Box::new(note(&heard)));
    pane.commits(SHOP, false);

    pane.fails(ProcessKind::Gpu, ProcessFailureReason::Crashed);
    settle().await;
    assert_eq!(take(&heard), Vec::<String>::new());
    assert_eq!(
        (page.is_crashed(), page.url()),
        (false, Ok(SHOP.to_owned()))
    );

    // The page's own crash is still told after it.
    pane.fails(ProcessKind::Page, ProcessFailureReason::Crashed);
    settle().await;
    assert_eq!(take(&heard), ["crashed"]);
}

#[tokio::test(start_paused = true)]
async fn a_page_says_its_zoom_its_window_and_who_holds_it() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    page.set_zoom_factor(0.5);
    assert_eq!(
        (page.zoom_factor(), pane.did()),
        (0.5, vec!["zoom 0.5".to_owned()])
    );
    pane.say(PaneEvent::ZoomChanged { factor: 1.25 });
    assert!((page.zoom_factor() - 1.25).abs() < f64::EPSILON);
    assert_eq!(page.is_loading_main_frame(), Ok(false));
    pane.starts(SHOP, false);
    assert_eq!(page.is_loading_main_frame(), Ok(true));

    let host = page.host().unwrap();
    let minimized = WindowState {
        minimized: true,
        visible: true,
    };
    assert_eq!(
        (host.window(), page.window()),
        (Some(minimized), Some(minimized))
    );
    // An agent's key reaches this page whoever has the keyboard, so no key is held back.
    assert!(host.focused_frame().unwrap().is_none());
}

#[tokio::test(start_paused = true)]
async fn a_page_runs_the_shim_and_asks_the_policy() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    assert_eq!(
        (pane.start_scripts.clone(), pane.profile.jar()),
        (vec![guest_page_script()], "kng-p1-terminals")
    );
    assert!(pane.starts(SHOP, false) && !pane.starts("file:///C:/secret.txt", false));
    let may = |kind| {
        pane.client.permission(&PermissionRequest {
            url: SHOP.to_owned(),
            kind,
        })
    };
    assert!(may(PermissionKind::Autoplay) && !may(PermissionKind::Camera));
    page.close();
    assert!(!may(PermissionKind::Autoplay) && !pane.starts(SHOP, false));
}

#[tokio::test(start_paused = true)]
async fn the_box_for_a_certificate_shows_where_a_person_is_there() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    let request = PermissionRequest::certificate_box("shop.example", 443);
    assert!(!pane.client.permission(&request));
    *world.app.person_is_there.lock().unwrap() = true;
    assert!(pane.client.permission(&request));
    page.close();
    assert!(!pane.client.permission(&request));
}

/// A guest over a pane, with an agent connected.
async fn driven(world: &PaneWorld) -> (World, Arc<Guest>, Arc<PanePage>, Arc<FakePane>) {
    let (page, pane) = open(world).await;
    let sessions = World::new();
    let guest = sessions.guests.add(
        GuestKind::Pane,
        "jar",
        Arc::clone(&page) as Arc<dyn GuestPage>,
    );
    (sessions, guest, page, pane)
}

fn ask(pane: &FakePane, kind: DialogKind) -> DialogAnswer {
    pane.client.dialog(&DialogRequest {
        url: SHOP.to_owned(),
        kind,
        message: "Really?".to_owned(),
        default_text: String::new(),
    })
}

fn accept(once: bool) -> DialogResponse {
    DialogResponse {
        accept: true,
        prompt_text: Some("yes".to_owned()),
        once,
    }
}

#[tokio::test(start_paused = true)]
async fn a_dialog_gets_the_answer_the_agent_armed() {
    let world = PaneWorld::new();
    let (_sessions, guest, _page, pane) = driven(&world).await;
    let yes = DialogAnswer::Accept {
        text: "yes".to_owned(),
    };
    assert_eq!(ask(&pane, DialogKind::Confirm), DialogAnswer::Dismiss);
    // With nobody connected there is nothing to arm.
    assert!(!guest.set_dialog_response(accept(false)));
    assert_eq!(ask(&pane, DialogKind::Confirm), DialogAnswer::Dismiss);

    assert!(guest.driver.attach());
    assert!(guest.set_dialog_response(accept(true)));
    // The second opens before the driver hears of the first.
    assert_eq!(ask(&pane, DialogKind::Prompt), yes);
    assert_eq!(ask(&pane, DialogKind::Confirm), DialogAnswer::Dismiss);
    let opening =
        json!({ "type": "prompt", "message": "Really?", "defaultPrompt": "", "url": SHOP });
    pane.emit("Page.javascriptDialogOpening", &opening);
    settle().await;
    let entries = guest.driver.dialog_entries();
    assert_eq!(entries.len(), 1);
    // The page has its answer, and a second one would be refused.
    assert!(pane.sent("Page.handleJavaScriptDialog").is_empty());

    assert!(guest.set_dialog_response(accept(false)));
    assert_eq!(
        [ask(&pane, DialogKind::Alert), ask(&pane, DialogKind::Alert)],
        [yes.clone(), yes]
    );
    guest.driver.detach();
    assert_eq!(ask(&pane, DialogKind::Alert), DialogAnswer::Dismiss);
}

#[tokio::test(start_paused = true)]
async fn a_page_that_asks_to_stay_is_left_when_the_load_may() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    assert_eq!(ask(&pane, DialogKind::BeforeUnload), DialogAnswer::Dismiss);
    let allowed = page.allow_unload();
    assert_eq!(
        ask(&pane, DialogKind::BeforeUnload),
        DialogAnswer::Accept {
            text: String::new()
        }
    );
    assert_eq!(ask(&pane, DialogKind::Confirm), DialogAnswer::Dismiss);
    drop(allowed);
    assert_eq!(ask(&pane, DialogKind::BeforeUnload), DialogAnswer::Dismiss);
}

#[tokio::test(start_paused = true)]
async fn an_agents_middle_click_opens_no_window() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    let _connected = connect(&page, &Heard::default());
    let click = |button: &str| {
        let params = json!({ "type": "mousePressed", "button": button });
        drop(page.send("", "Input.dispatchMouseEvent", Some(params)));
    };
    let popups = || std::mem::take(&mut *world.app.popups.lock().unwrap());
    click("left");
    pane.client.popup(popup(SHOP));
    assert_eq!(popups(), [SHOP]);
    click("middle");
    pane.client.popup(popup(SHOP));
    assert!(popups().is_empty());
    // The user's own, later.
    sleep(Duration::from_secs(1)).await;
    pane.client.popup(popup(SHOP));
    assert_eq!(popups(), [SHOP]);
    page.close();
    pane.client.popup(popup(SHOP));
    assert!(popups().is_empty());
}

#[tokio::test(start_paused = true)]
async fn the_keyboard_goes_back_only_when_the_page_has_it() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    let taken = || std::mem::take(&mut *world.app.keyboard_taken.lock().unwrap());
    page.give_keyboard_back();
    assert_eq!(taken(), 0);
    pane.say(PaneEvent::Focused);
    page.give_keyboard_back();
    assert_eq!(taken(), 1);
    pane.say(PaneEvent::Blurred);
    page.give_keyboard_back();
    assert_eq!(taken(), 0);
}

fn download(pane: &FakePane, file_name: &str) -> Option<PathBuf> {
    pane.client.download(&DownloadRequest {
        url: format!("{SHOP}{file_name}"),
        file_name: file_name.to_owned(),
        mime_type: "application/pdf".to_owned(),
        total: Some(100),
    })
}

#[tokio::test(start_paused = true)]
async fn a_closed_page_stays_hidden_until_its_downloads_are_done() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    let (first, second) = (
        download(&pane, "a.pdf").unwrap(),
        download(&pane, "b.pdf").unwrap(),
    );
    pane.say(PaneEvent::DownloadProgress {
        path: first.clone(),
        received: 25,
        total: Some(100),
    });
    page.close();
    settle().await;
    assert!(page.is_destroyed());
    assert_eq!(pane.did(), ["hide", "muted true"]);
    assert_eq!(download(&pane, "c.pdf"), None);
    for (path, completed) in [(first, true), (second, false)] {
        assert_eq!(pane.did().len(), 2);
        pane.say(PaneEvent::DownloadFinished { path, completed });
        settle().await;
    }
    assert_eq!(pane.did(), ["hide", "muted true", "close"]);
    let window = &world.app.downloads;
    assert_eq!(*window.bars.lock().unwrap(), [0.25, -1.0, -1.0]);
    let done = window.done.lock().unwrap();
    let ends: Vec<_> = done
        .iter()
        .map(|done| (done.file_name.as_str(), done.state))
        .collect();
    assert_eq!(
        ends,
        [
            ("a.pdf", BrowserDownloadDoneState::Completed),
            ("b.pdf", BrowserDownloadDoneState::Interrupted)
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_file_that_begins_as_its_page_closes_still_reaches_the_app() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    // The browser calls it a lost connection first, and asks where the file goes a moment later.
    pane.starts(SHOP, false);
    pane.finishes(Some(NavigationError::ConnectionLost));
    page.close();
    assert!(page.is_destroyed());
    sleep(Duration::from_millis(100)).await;
    let path = download(&pane, "a.pdf").unwrap();
    sleep(Duration::from_secs(5)).await;
    assert_eq!(pane.did(), ["hide", "muted true"]);
    assert_eq!(download(&pane, "b.pdf"), None);
    pane.say(PaneEvent::DownloadFinished {
        path,
        completed: true,
    });
    settle().await;
    assert_eq!(pane.did(), ["hide", "muted true", "close"]);
    assert_eq!(world.app.downloads.done.lock().unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_page_closed_while_it_loads_stops_and_goes_soon() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    pane.starts(SHOP, false);
    page.close();
    sleep(Duration::from_secs(3)).await;
    assert_eq!(pane.did(), ["hide", "muted true", "stop", "close"]);
    // Long after a load failed, nothing is left to wait for.
    let (page, pane) = open(&world).await;
    pane.starts(SHOP, false);
    pane.finishes(Some(NavigationError::ConnectionLost));
    sleep(Duration::from_secs(3)).await;
    page.close();
    assert_eq!(pane.did(), ["close"]);
}

fn hidden(world: &PaneWorld) -> PaneHiddenPages {
    let host = Arc::clone(&world.app) as Arc<dyn HiddenPageHost>;
    PaneHiddenPages::new(Arc::clone(&world.pages), host)
}

async fn open_hidden(
    world: &PaneWorld,
    purpose: HiddenPageUse,
) -> (Arc<dyn HiddenPage>, Arc<FakePane>) {
    let request = HiddenPageRequest {
        purpose,
        jar: "kng-artifacts".to_owned(),
        size: ViewportSize {
            width: 1280.0,
            height: 800.0,
        },
    };
    let page = hidden(world).open(request).await.unwrap();
    (page, world.panes.at(world.panes.count() - 1))
}

const NARROW: ViewportSize = ViewportSize {
    width: 390.0,
    height: 844.0,
};

#[tokio::test(start_paused = true)]
async fn a_lane_is_a_hidden_pane_at_the_displays_scale() {
    let world = PaneWorld::new();
    let (lane, pane) = open_hidden(&world, HiddenPageUse::Lane).await;
    let place = Place {
        window: WindowHandle(7),
        bounds: Rect::new(0, 0, 1920, 1200),
        is_shown: false,
    };
    assert_eq!(pane.place, place);
    lane.resize(NARROW);
    assert_eq!(lane.size(), NARROW);
    assert_eq!(pane.did(), ["place 585x1266"]);
    assert!(pane.sent("Emulation.setDeviceMetricsOverride").is_empty());
    // It has no window of the app around it, and its page opens addresses as the app's windows do.
    assert!(lane.page().host().is_none());
    pane.client.popup(popup(SHOP));
    assert_eq!(*world.app.popups.lock().unwrap(), [SHOP]);
    lane.close();
    assert!(lane.page().is_destroyed());
}

#[tokio::test(start_paused = true)]
async fn a_hidden_page_shows_no_box_for_a_certificate() {
    let world = PaneWorld::new();
    let (_lane, pane) = open_hidden(&world, HiddenPageUse::Lane).await;
    let request = PermissionRequest::certificate_box("shop.example", 443);
    assert!(!pane.client.permission(&request));
}

/// No pane has used the jar yet, so nothing but the page itself can set what it may do.
#[tokio::test(start_paused = true)]
async fn a_hidden_page_that_opens_before_any_pane_asks_the_policy() {
    for purpose in [
        HiddenPageUse::Lane,
        HiddenPageUse::Snapshot,
        HiddenPageUse::Still,
    ] {
        let world = PaneWorld::new();
        let (_page, pane) = open_hidden(&world, purpose).await;
        let may = |kind| {
            let url = SHOP.to_owned();
            pane.client.permission(&PermissionRequest { url, kind })
        };
        assert!(may(PermissionKind::Autoplay));
        assert!(!may(PermissionKind::Camera) && !may(PermissionKind::ClipboardRead));
    }
}

#[tokio::test(start_paused = true)]
async fn a_still_is_silent_drawn_at_one_and_opens_nothing() {
    let world = PaneWorld::new();
    let (still, pane) = open_hidden(&world, HiddenPageUse::Still).await;
    assert_eq!(pane.place.bounds, Rect::new(0, 0, 1280, 800));
    still.resize(NARROW);
    assert_eq!(pane.did(), ["muted true", "place 390x844"]);
    let metrics = |width, height| json!({ "width": width, "height": height, "deviceScaleFactor": 1, "mobile": false });
    assert_eq!(
        pane.sent("Emulation.setDeviceMetricsOverride"),
        [metrics(1280, 800), metrics(390, 844)]
    );
    pane.client.popup(popup(SHOP));
    assert!(world.app.popups.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_frame_that_does_not_load_is_told_and_the_page_itself_is_not() {
    let world = PaneWorld::new();
    let tree = json!({ "frameTree": { "frame": { "id": "main" } } });
    world
        .panes
        .answers
        .lock()
        .unwrap()
        .insert("Page.getFrameTree", Ok(tree));
    let (still, pane) = open_hidden(&world, HiddenPageUse::Still).await;
    let heard = Heard::default();
    let tell = note(&heard);
    let listening = still.on_frame_failed(Box::new(move |frame| {
        tell(&format!("{} {}", frame.url, frame.error));
    }));
    // The driver lets go of a frame that it did not ask for, so it must not hear of one.
    let guest = World::new()
        .guests
        .add(GuestKind::HiddenWindow, "jar", still.page());
    assert!(guest.driver.attach());
    let fail = |request: &str, frame: &str, kind: &str| {
        let url = format!("{SHOP}{request}");
        let asked = json!({ "requestId": request, "frameId": frame, "type": kind, "request": { "url": url } });
        pane.emit("Network.requestWillBeSent", &asked);
        let failed = json!({ "requestId": request, "type": kind, "errorText": "net::ERR_BLOCKED_BY_RESPONSE" });
        pane.emit("Network.loadingFailed", &failed);
    };
    fail("page", "main", "Document");
    fail("picture", "child", "Image");
    fail("frame", "child", "Document");
    settle().await;
    assert_eq!(
        take(&heard),
        ["http://localhost:3000/frame net::ERR_BLOCKED_BY_RESPONSE"]
    );
    // A frame of its own process waits until it is listened to.
    let frame = json!({ "sessionId": "frame-1", "targetInfo": { "type": "iframe" }, "waitingForDebugger": true });
    // This one shows the browser's error page, for the rules of the page around it forbid its address.
    let missed = json!({ "frame": { "url": "chrome-error://chromewebdata/", "unreachableUrl": format!("{SHOP}forbidden") } });
    pane.answer("Page.getFrameTree", Ok(json!({ "frameTree": missed })));
    pane.emit("Target.attachedToTarget", &frame);
    settle().await;
    let to_frame = [
        "Network.enable",
        "Target.setAutoAttach",
        "Runtime.runIfWaitingForDebugger",
        "Page.getFrameTree",
    ];
    assert_eq!(pane.sent_to("frame-1"), to_frame);
    assert_eq!(
        take(&heard),
        ["http://localhost:3000/forbidden net::ERR_FAILED"]
    );
    // It would after a moment.
    settle().await;
    assert!(pane.sent("Target.detachFromTarget").is_empty());
    // An error page that stays in the target of the frame around it asks for its pictures, each time as one page.
    let asked = |loader: &str| json!({ "requestId": "icon", "loaderId": loader, "documentURL": "chrome-error://chromewebdata/", "type": "Image" });
    let inside = json!({ "frame": { "url": SHOP }, "childFrames": [{ "frame": { "unreachableUrl": format!("{SHOP}inside") } }] });
    pane.answer("Page.getFrameTree", Ok(json!({ "frameTree": inside })));
    pane.emit("Network.requestWillBeSent", &asked("error-1"));
    pane.emit("Network.requestWillBeSent", &asked("error-1"));
    settle().await;
    assert_eq!(
        take(&heard),
        ["http://localhost:3000/inside net::ERR_FAILED"]
    );
    drop(listening);
    settle().await;
    fail("later", "child", "Document");
    settle().await;
    assert!(take(&heard).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_page_that_cannot_open_says_why() {
    let world = PaneWorld::new();
    let request = || HiddenPageRequest {
        purpose: HiddenPageUse::Lane,
        jar: "../elsewhere".to_owned(),
        size: NARROW,
    };
    assert!(hidden(&world).open(request()).await.is_err());
    *world.app.has_no_window.lock().unwrap() = true;
    let refusal = hidden(&world).open(request()).await.err();
    assert_eq!(
        refusal,
        Some(CommandError::new("the app has no window for the page"))
    );
    *world.app.has_no_window.lock().unwrap() = false;
    *world.panes.refuses.lock().unwrap() = Some(PaneError::BadWindow);
    let request = HiddenPageRequest {
        jar: "kng-artifacts".to_owned(),
        ..request()
    };
    let refusal = hidden(&world).open(request).await.err();
    assert_eq!(
        refusal,
        Some(CommandError::new(PaneError::BadWindow.to_string()))
    );
}

#[tokio::test(start_paused = true)]
async fn a_hidden_page_that_closes_its_window_ends() {
    let world = PaneWorld::new();
    let (lane, pane) = open_hidden(&world, HiddenPageUse::Lane).await;
    let heard = Heard::default();
    let tell = note(&heard);
    let _gone = lane.page().on_gone(Box::new(move || tell("gone")));
    pane.say(PaneEvent::CloseRequested);
    // The browser waits for the event to return.
    assert!(!lane.page().is_destroyed());
    settle().await;
    settle().await;
    assert!(lane.page().is_destroyed());
    assert_eq!(
        (take(&heard), pane.did()),
        (vec!["gone".to_owned()], vec!["close".to_owned()])
    );
}

#[tokio::test(start_paused = true)]
async fn a_lane_takes_the_scale_of_the_display_the_app_is_on_now() {
    let world = PaneWorld::new();
    let (lane, pane) = open_hidden(&world, HiddenPageUse::Lane).await;
    *world.app.scale.lock().unwrap() = Some(2.0);
    lane.resize(NARROW);
    // With no window the last one counts.
    *world.app.has_no_window.lock().unwrap() = true;
    lane.resize(NARROW);
    assert_eq!(pane.did(), ["place 780x1688", "place 780x1688"]);
}

#[tokio::test(start_paused = true)]
async fn the_apps_own_page_answers_its_dialogs_and_has_no_pane_around_it() {
    let world = PaneWorld::new();
    let take = || {
        let panes = Arc::clone(&world.panes);
        move |client| {
            let place = Place {
                window: WindowHandle(0),
                bounds: Rect::new(0, 0, 0, 0),
                is_shown: true,
            };
            let setup = PaneSetup {
                place,
                client,
                user_agent: None,
                start_scripts: Vec::new(),
                shows_dialogs: false,
            };
            panes.create(&ProfileName::from_jar("kangentic-browser").unwrap(), setup)
        }
    };
    let runtime = tokio::runtime::Handle::current;
    let window = WindowState {
        minimized: true,
        visible: false,
    };
    let page = own_page(take(), Box::new(move || Some(window)), runtime());
    let page = page.await.unwrap();
    assert!(page.host().is_none());
    assert_eq!(page.window(), Some(window));
    let _listening = page.listen(Box::new(|_| {})).unwrap();
    let answer = json!({ "accept": false });
    let answered = page.send("", "Page.handleJavaScriptDialog", Some(answer.clone()));
    answered.await.unwrap();
    assert_eq!(
        world.panes.at(0).sent("Page.handleJavaScriptDialog"),
        [answer]
    );

    // Nor does it take a shortcut, open a window or save a file for anybody.
    let pane = world.panes.at(0);
    assert!(!pane.client.key(&shortcut()));
    pane.client.popup(popup(SHOP));
    assert_eq!(download(&pane, "a.pdf"), None);
    pane.say(PaneEvent::Focused);
    page.give_keyboard_back();
    assert_eq!(world.panes.count(), 1);
    assert!(pane.did().is_empty());

    *world.panes.refuses.lock().unwrap() = Some(PaneError::Unavailable);
    let refused = own_page(take(), Box::new(|| None), runtime());
    assert_eq!(refused.await.err(), Some(PaneError::Unavailable));
}

#[tokio::test(start_paused = true)]
async fn back_forward_and_reload_go_to_the_pane() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    assert!(!page.can_go(true) && !page.can_go(false));
    pane.say(PaneEvent::HistoryChanged {
        can_go_back: true,
        can_go_forward: false,
    });
    assert_eq!((page.can_go(true), page.can_go(false)), (true, false));
    pane.say(PaneEvent::HistoryChanged {
        can_go_back: false,
        can_go_forward: true,
    });
    assert_eq!((page.can_go(true), page.can_go(false)), (false, true));
    page.go(true);
    page.go(false);
    page.reload().unwrap();
    assert_eq!(pane.did(), ["back", "forward", "reload"]);
    page.close();
    assert_eq!(
        page.reload(),
        Err(CommandError::new("Object has been destroyed"))
    );
}

/// The agent reads these words to tell a page that is gone from a command that the browser refused.
#[tokio::test(start_paused = true)]
async fn a_command_on_a_page_that_is_gone_says_that_its_target_closed() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    let _connected = connect(&page, &Heard::default());
    settle().await;
    let gone = CommandError::new("target closed while handling command");
    let own_words = CommandError::new(PaneError::Unavailable.to_string());
    for (failure, said) in [
        (PaneError::Closed, gone.clone()),
        (PaneError::PageCrashed, gone.clone()),
        (PaneError::BrowserCrashed, gone),
        (PaneError::Unavailable, own_words),
    ] {
        pane.answer("Runtime.evaluate", Err(failure));
        assert_eq!(page.send("", "Runtime.evaluate", None).await, Err(said));
    }
}

/// A hidden pane draws by itself, so the pictures the driver takes to wake a page are not taken.
#[tokio::test(start_paused = true)]
async fn a_picture_to_wake_a_pane_ends_at_once_and_asks_nothing() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    let options = FrameOptions {
        stay_hidden: true,
        stay_awake: false,
    };
    let began = Instant::now();
    page.take_frame(options).await;
    page.host().unwrap().take_frame(options).await;
    assert_eq!(began.elapsed(), Duration::ZERO);
    assert!(pane.did().is_empty());
    assert!(pane.sent("Page.captureScreenshot").is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_download_nobody_knows_of_ends_none_of_the_others() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    let path = download(&pane, "a.pdf").unwrap();
    page.close();
    pane.say(PaneEvent::DownloadFinished {
        path: PathBuf::from("never-asked-for.pdf"),
        completed: true,
    });
    settle().await;
    assert_eq!(pane.did(), ["hide", "muted true"]);
    pane.say(PaneEvent::DownloadFinished {
        path,
        completed: true,
    });
    settle().await;
    assert_eq!(pane.did(), ["hide", "muted true", "close"]);
}

/// Somebody else closes the page between the two looks of `close`. It is closed once.
#[tokio::test(start_paused = true)]
async fn a_page_that_closes_while_it_is_being_closed_is_left_alone() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    pane.starts(SHOP, false);
    pane.closes_at_the_next_look();
    page.close();
    settle().await;
    assert!(page.is_destroyed());
    assert!(pane.did().is_empty(), "{:?}", pane.did());
}

struct TakesKeys;

impl PaneApp for TakesKeys {
    fn key(&self, _key: &KeyPress) -> bool {
        true
    }
    fn window(&self) -> Option<WindowState> {
        None
    }
    fn download_window(&self) -> Option<Arc<dyn DownloadWindow>> {
        None
    }
}

fn shortcut() -> KeyPress {
    KeyPress {
        virtual_key: 0x54,
        control: true,
        shift: false,
        alt: false,
        meta: false,
        is_repeat: false,
    }
}

#[tokio::test(start_paused = true)]
async fn a_shortcut_of_the_app_is_taken_from_a_page_until_it_closes() {
    let world = PaneWorld::new();
    let request = PageRequest {
        jar: "persist:kng-p1-terminals".to_owned(),
        place: Place {
            window: WindowHandle(1),
            bounds: Rect::new(0, 0, 800, 600),
            is_shown: true,
        },
        app: Arc::new(TakesKeys),
    };
    let page = world.pages.open(request).await.unwrap();
    let pane = world.panes.at(0);
    assert!(pane.client.key(&shortcut()));
    page.close();
    assert!(!pane.client.key(&shortcut()));
}

#[tokio::test(start_paused = true)]
async fn a_load_that_ends_without_the_browsers_name_gets_the_nearest_one() {
    for (failed, name) in [
        (
            NavigationError::HostNotFound,
            "ERR_NAME_NOT_RESOLVED (-105)",
        ),
        (
            NavigationError::CannotConnect,
            "ERR_CONNECTION_REFUSED (-102)",
        ),
        (
            NavigationError::ConnectionLost,
            "ERR_CONNECTION_RESET (-101)",
        ),
        (NavigationError::TimedOut, "ERR_TIMED_OUT (-7)"),
        (NavigationError::BadCertificate, "ERR_CERT_INVALID (-207)"),
        (NavigationError::Other, "ERR_FAILED (-2)"),
        // Given up with no other load behind it.
        (NavigationError::Canceled, "ERR_FAILED (-2)"),
    ] {
        let loaded = load(loading(), |pane| {
            pane.starts(SHOP, false);
            pane.finishes(Some(failed));
        });
        let said = error(&format!("{name} loading '{SHOP}'"));
        assert_eq!(loaded.await, said, "{failed:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_load_the_pane_could_not_ask_for_says_why() {
    let gone = error("ERR_FAILED (-2) loading 'http://localhost:3000/'");
    assert_eq!(load(Err(PaneError::Closed), |_| {}).await, gone);
    assert_eq!(load(Err(PaneError::BrowserCrashed), |_| {}).await, gone);
    assert_eq!(
        load(Err(PaneError::Unavailable), |_| {}).await,
        error(&PaneError::Unavailable.to_string())
    );
}

#[tokio::test(start_paused = true)]
async fn a_hidden_page_that_fails_is_told_with_its_address() {
    let world = PaneWorld::new();
    let (page, pane) = open_hidden(&world, HiddenPageUse::Lane).await;
    pane.say(PaneEvent::AddressChanged {
        url: SHOP.to_owned(),
    });
    pane.fails(ProcessKind::Page, ProcessFailureReason::Crashed);
    settle().await;
    let failed = world.app.failed.lock().unwrap().clone();
    assert_eq!(failed, [(ProcessKind::Page, SHOP.to_owned())]);
    // Neither that nor anything else but the page's own wish closes it.
    pane.say(PaneEvent::Focused);
    settle().await;
    assert!(!page.page().is_destroyed());
    // Nobody sees it, and the report about a screenshot says so.
    let window = page.page().window();
    assert_eq!(
        window,
        Some(WindowState {
            minimized: false,
            visible: false
        })
    );
    assert!(!pane.client.key(&shortcut()), "it takes no shortcut");
    assert!(download(&pane, "a.pdf").is_some(), "it saves its file");
    assert!(world.app.downloads.done.lock().unwrap().is_empty());
}

/// The viewer draws without its list of failed frames when the browser cannot say what frames it has.
#[tokio::test(start_paused = true)]
async fn no_frame_is_told_when_the_page_cannot_list_them_or_is_gone() {
    for cannot_list in [true, false] {
        let world = PaneWorld::new();
        if cannot_list {
            let answers = &world.panes.answers;
            let failure = Err(PaneError::PageCrashed);
            answers.lock().unwrap().insert("Page.getFrameTree", failure);
        }
        let (page, pane) = open_hidden(&world, HiddenPageUse::Still).await;
        let kept = Arc::new(());
        let held = Arc::clone(&kept);
        let _listening = page.on_frame_failed(Box::new(move |_| {
            let _held = &held;
        }));
        settle().await;
        if !cannot_list {
            pane.goes();
            settle().await;
        }
        assert_eq!(Arc::strong_count(&kept), 1, "{cannot_list}");
    }
}

/// The page closes between the driver's call and the moment it is taken up.
#[tokio::test(start_paused = true)]
async fn a_driver_that_connects_to_a_page_that_just_closed_hears_that_it_is_gone() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    pane.closes_as_it_is_listened_to();
    let heard = Heard::default();
    let _connected = connect(&page, &heard);
    settle().await;
    assert_eq!(take(&heard), ["detached"]);
}

/// The driver lets go while events are still on their way to it.
#[tokio::test(start_paused = true)]
async fn a_driver_that_let_go_hears_nothing_more() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    let heard = Heard::default();
    let subscription: Arc<Mutex<Option<Subscription>>> = Arc::default();
    let (notes, held) = (note(&heard), Arc::clone(&subscription));
    let listening = page.listen(Box::new(move |event| {
        if let PageEvent::Message { params, .. } = event {
            notes(&params.to_string());
            drop(held.lock().unwrap().take());
        }
    }));
    *subscription.lock().unwrap() = Some(listening.unwrap());
    settle().await;
    pane.emit("Console.messageAdded", &json!(1));
    pane.emit("Console.messageAdded", &json!(2));
    // The command takes both events up before its answer. The listener lets go at the first.
    drop(page.send("", "Runtime.evaluate", None).await);
    settle().await;
    assert_eq!(take(&heard), ["1"]);
}

/// A listener that ends another one while the page tells them.
#[tokio::test(start_paused = true)]
async fn a_listener_that_was_ended_hears_nothing_although_the_telling_has_begun() {
    for is_gone in [false, true] {
        let world = PaneWorld::new();
        let (page, pane) = open(&world).await;
        let heard = Heard::default();
        let second: Arc<Mutex<Option<Subscription>>> = Arc::default();
        let (first_notes, ends) = (note(&heard), Arc::clone(&second));
        let first = move || {
            first_notes("first");
            drop(ends.lock().unwrap().take());
        };
        let second_notes = note(&heard);
        let listen = |listener: Box<dyn Fn() + Send + Sync>| {
            if is_gone {
                page.on_gone(listener)
            } else {
                page.on_dom_ready(listener)
            }
        };
        let _first = listen(Box::new(first));
        *second.lock().unwrap() = Some(listen(Box::new(move || second_notes("second"))));
        if is_gone {
            page.close();
        } else {
            pane.say(PaneEvent::DomReady);
        }
        settle().await;
        assert_eq!(take(&heard), ["first"], "{is_gone}");
    }
}

/// The page's buttons stop being told once nobody wants them.
#[tokio::test(start_paused = true)]
async fn side_buttons_are_told_until_the_listener_has_enough() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    let heard = Arc::new(Mutex::new(Vec::new()));
    let hears = Arc::clone(&heard);
    let told = hear_page_input(page.pane(), move |input| {
        hears.lock().unwrap().push(input);
        false
    });
    let told = tokio::spawn(told);
    settle().await;
    let name = pane.sent("Runtime.addBinding")[0]["name"].clone();
    for payload in ["down back", "down forward"] {
        let params = json!({ "name": name, "payload": payload });
        pane.emit("Runtime.bindingCalled", &params);
    }
    settle().await;
    assert!(told.is_finished());
    let pressed = PageInput::Side(SidePress {
        side: Side::Back,
        is_down: true,
    });
    assert_eq!(*heard.lock().unwrap(), [pressed]);
}

/// The browser gives the function of the script to no new document by itself.
#[tokio::test(start_paused = true)]
async fn every_new_document_can_tell_that_somebody_pressed_in_it() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    let telling = tokio::spawn(hear_page_input(page.pane(), |_| true));
    settle().await;
    let first = pane.sent("Runtime.addBinding");
    assert_eq!(first.len(), 1);
    for frame in [json!({ "id": "1" }), json!({ "id": "2", "parentId": "1" })] {
        pane.emit("Page.frameNavigated", &json!({ "frame": frame }));
    }
    // One without an address, which a page writes itself.
    let attached = json!({ "frameId": "3", "parentFrameId": "1" });
    pane.emit("Page.frameAttached", &attached);
    settle().await;
    let given = pane.sent("Runtime.addBinding");
    assert_eq!(given, vec![first[0].clone(); 4]);
    assert!(!telling.is_finished());
}

/// `document.open()` takes the listeners of the script with it.
#[tokio::test(start_paused = true)]
async fn a_document_that_is_written_anew_can_tell_it_too() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    let telling = tokio::spawn(hear_page_input(page.pane(), |_| true));
    settle().await;
    let script = pane.sent("Page.addScriptToEvaluateOnNewDocument").remove(0);
    let opened = json!({ "frame": { "id": "2", "parentId": "1" } });
    pane.answer(
        "Page.createIsolatedWorld",
        Ok(json!({ "executionContextId": 7 })),
    );
    pane.emit("Page.documentOpened", &opened);
    settle().await;
    let world_of_script = json!({ "frameId": "2", "worldName": script["worldName"] });
    assert_eq!(pane.sent("Page.createIsolatedWorld"), [world_of_script]);
    let again = json!({ "expression": script["source"], "contextId": 7 });
    assert_eq!(pane.sent("Runtime.evaluate"), std::slice::from_ref(&again));

    // The frame has gone meanwhile.
    let gone = PaneError::Command {
        code: None,
        message: "No frame for given id found".into(),
    };
    pane.answer("Page.createIsolatedWorld", Err(gone));
    pane.emit("Page.documentOpened", &opened);
    settle().await;
    assert_eq!(pane.sent("Runtime.evaluate"), [again]);
    assert!(!telling.is_finished());
}

#[tokio::test(start_paused = true)]
async fn a_press_is_heard_while_the_page_does_not_answer() {
    let world = PaneWorld::new();
    let (page, pane) = open(&world).await;
    let heard = Arc::new(Mutex::new(Vec::new()));
    let hears = Arc::clone(&heard);
    tokio::spawn(hear_page_input(page.pane(), move |input| {
        hears.lock().unwrap().push(input);
        true
    }));
    settle().await;
    pane.hold("Page.createIsolatedWorld");
    let opened = json!({ "frame": { "id": "2", "parentId": "1" } });
    pane.emit("Page.documentOpened", &opened);
    let pressed = json!({ "name": "tellSideButton", "payload": "input" });
    pane.emit("Runtime.bindingCalled", &pressed);
    settle().await;
    assert_eq!(pane.sent("Page.createIsolatedWorld").len(), 1);
    assert_eq!(*heard.lock().unwrap(), [PageInput::Any]);
}
