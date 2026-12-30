//! What a page asks of the program. What is expected is what `index.ts` and `updater.ts` do in a test, where a restart is
//! skipped and nothing looks for news.

use kangentic_artifact_viewer::bridge::messages::own::CrashReport;
use kangentic_artifact_viewer::bridge::messages::{
    announcements, crash_notice, gpu_health, language, updater,
};
use kangentic_shared_types::{CrashNoticeKind, CrashRecordKind, UpdatePhase, ipc};

use super::*;
use crate::messages::PageFailed;
use crate::page_logged::{
    PageLogged, give_seen_by_core, give_window_kind, take_seen_by_core, take_window_kind,
};
use crate::window_messages::{
    BrowserProcess, ProcessGone, SecondStart, Standing, SystemEvent, SystemTold, WindowAct,
    WindowAnswer, WindowAsks, WindowCall, WindowStands,
};

fn saved(desktop: &Desktop, name: &str) -> Value {
    let text = std::fs::read(desktop.guard.data_dir().join(name)).unwrap();
    serde_json::from_slice(&text).unwrap()
}

#[tokio::test]
async fn the_program_saves_what_needs_a_restart_and_writes_down_its_run() {
    let desktop = start();
    let status = desktop.send::<updater::GetStatus>(json!({})).await.unwrap();
    assert_eq!((status.phase, status.supported), (UpdatePhase::Idle, false));
    // Without an update there is nothing to do, and no page hears an error.
    for reason in ["manual", "network"] {
        let asked = json!({ "reason": reason });
        desktop
            .send::<updater::CheckForUpdate>(asked)
            .await
            .unwrap();
    }
    desktop
        .send::<updater::InstallUpdate>(json!({}))
        .await
        .unwrap();
    desktop
        .send::<updater::CancelInstall>(json!({}))
        .await
        .unwrap();
    let news = desktop
        .send::<announcements::GetHistory>(json!({}))
        .await
        .unwrap();
    assert!(news.is_empty());

    let notice = desktop.send::<crash_notice::Take>(json!({})).await.unwrap();
    assert!(notice.is_none());
    let off = json!({ "enabled": false });
    desktop
        .send::<gpu_health::SetAccelerationAndRestart>(off)
        .await
        .unwrap();
    desktop
        .send::<language::SetLanguageAndRestart>(json!({ "locale": "de" }))
        .await
        .unwrap();
    let info = desktop.send::<language::GetInfo>(json!({})).await.unwrap();
    // The language of this run stays.
    assert_eq!(json!(info)["locale"], "en");

    let settings = saved(&desktop, "config.json");
    assert_eq!(settings["graphicsAccelerationEnabled"], false);
    assert_eq!(settings["graphicsAccelerationOffBy"], "user");
    assert_eq!(settings["displayLanguage"], "de");
    // A first start has no news of its own version.
    assert_eq!(
        settings["lastWhatsNewShownVersion"],
        env!("CARGO_PKG_VERSION")
    );

    assert_eq!(saved(&desktop, "analytics-run.json")["exit"], Value::Null);
    desktop.desk.finish().await;
    assert_eq!(saved(&desktop, "analytics-run.json")["exit"], "clean");
}

/// `second-instance` in `index.ts` shows the window and gives it the keyboard.
// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test]
async fn a_second_start_shows_the_window_that_is_open() {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let claim = claim(&guard, Role::Core).unwrap();
    let desk = DeskThread::start(&guard, Handle::current()).unwrap();
    let core = tokio::spawn(async move { serve(claim, &desk, String::new()).await });
    let window = Window::connect(&guard, Role::Core).await.unwrap();
    let mut asks = window.follow::<WindowAsks>().await.unwrap();
    assert!(matches!(asks.next().await.unwrap(), Update::Whole { .. }));
    let other = Window::connect(&guard, Role::Core).await.unwrap();
    // The window has not said yet that it is there.
    assert!(!other.request(&SecondStart {}).await.unwrap());

    let now = Standing {
        minimized: true,
        ..Standing::default()
    };
    window
        .request(&WindowStands { page: None, now })
        .await
        .unwrap();
    window.request(&BoardCanBeUsed {}).await.unwrap();
    // It is answered once the start is over.
    assert!(
        window
            .request(&crash_notice::Take {})
            .await
            .unwrap()
            .is_none()
    );
    let is_shown = async {
        // The desk hears of the window a moment after its program said so.
        while !other.request(&SecondStart {}).await.unwrap() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(30), is_shown)
        .await
        .unwrap();
    let mut acts = Vec::new();
    let comes_forward = async {
        while !(acts.contains(&WindowAct::Restore) && acts.ends_with(&[WindowAct::Focus])) {
            let Update::Change { change, .. } = asks.next().await.unwrap() else {
                panic!("the line starts over");
            };
            if let WindowCall::OnWindow { page: None, act } = change.call {
                acts.push(act);
            }
            let (id, answer) = (change.id, Ok(Value::Null));
            window.request(&WindowAnswer { id, answer }).await.unwrap();
        }
    };
    let waited = tokio::time::timeout(Duration::from_secs(30), comes_forward).await;
    assert!(waited.is_ok(), "{acts:?}");
    let _ = window.request(&StopCore {}).await;
    core.await.unwrap().unwrap();
}

/// The kinds of the crash files, and what each says.
fn crashes(logs: &Path) -> Vec<(String, String)> {
    let files = std::fs::read_dir(logs.join("crashes")).unwrap();
    let mut crashes: Vec<_> = files
        .map(|file| {
            let text = std::fs::read(file.unwrap().path()).unwrap();
            let crash: Value = serde_json::from_slice(&text).unwrap();
            assert!(crash["context"]["windowKind"].is_null(), "{crash}");
            let read = |name: &str| crash[name].as_str().unwrap().to_owned();
            (read("kind"), read("message"))
        })
        .collect();
    crashes.sort();
    crashes
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test]
async fn a_page_that_crashed_is_written_down_and_loads_again() {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let claim = claim(&guard, Role::Core).unwrap();
    let records = Records::new(&guard, Handle::current());
    let desk = DeskThread::start_with(&guard, Handle::current(), &records).unwrap();
    let core = tokio::spawn(async move { serve(claim, &desk, String::new()).await });
    let window = Window::connect(&guard, Role::Core).await.unwrap();
    let mut asks = window.follow::<WindowAsks>().await.unwrap();
    assert!(matches!(asks.next().await.unwrap(), Update::Whole { .. }));
    let (page, now) = (None, Standing::default());
    window.request(&WindowStands { page, now }).await.unwrap();
    window.request(&BoardCanBeUsed {}).await.unwrap();
    // It is answered once the start is over.
    assert!(
        window
            .request(&crash_notice::Take {})
            .await
            .unwrap()
            .is_none()
    );

    let gone = |what, reason: &str| ProcessGone {
        page: None,
        what,
        reason: reason.to_owned(),
        exit_code: Some(-1),
        url: "http://tauri.localhost/".to_owned(),
    };
    window
        .request(&gone(BrowserProcess::Graphics, "crashed"))
        .await
        .unwrap();
    // The files are named by the millisecond.
    tokio::time::sleep(Duration::from_millis(5)).await;
    window
        .request(&gone(BrowserProcess::Page, "oom"))
        .await
        .unwrap();
    let reloads = async {
        loop {
            let Update::Change { change, .. } = asks.next().await.unwrap() else {
                panic!("the line starts over");
            };
            let is_reload = change.call
                == WindowCall::OnWindow {
                    page: None,
                    act: WindowAct::Reload,
                };
            let (id, answer) = (change.id, Ok(Value::Null));
            window.request(&WindowAnswer { id, answer }).await.unwrap();
            if is_reload {
                break;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(5), reloads)
        .await
        .unwrap();
    // The original tells the person that a report was sent, and the port sends none.
    assert!(
        window
            .request(&crash_notice::Take {})
            .await
            .unwrap()
            .is_none()
    );

    let record = json!({
        "ts": "2026-01-02T03:04:05.678Z", "kind": CrashRecordKind::RendererWindowError, "source": "renderer",
        "message": "it broke", "stack": null, "origin": null, "context": null,
        "versions": { "kangentic": "unknown", "electron": "unknown", "node": "unknown", "chrome": "unknown" },
    });
    let mut report: CrashReport = message(json!({ "record": record }));
    give_window_kind(&mut report.record, "stats");
    let mut own = report.record.clone();
    assert!(!take_seen_by_core(&mut own));
    give_seen_by_core(&mut own);
    assert!(take_seen_by_core(&mut own));
    assert_eq!(take_window_kind(&mut own).as_deref(), Some("stats"));
    assert_eq!((json!(own), take_window_kind(&mut own)), (record, None));
    window.request(&report).await.unwrap();
    // One that the page got over leaves no line, and gets its answer.
    let failed = json!({ "error": { "message": "it broke" }, "tags": {}, "contexts": {}, "fingerprint": null });
    let failed: PageFailed = message(failed);
    window.request(&failed).await.unwrap();
    for level in ["error", "info"] {
        let (level, text) = (level.to_owned(), format!("an {level} of the page"));
        window.request(&PageLogged { level, text }).await.unwrap();
    }
    let current = window
        .request(&project_messages::GetCurrent {})
        .await
        .unwrap();
    let logs = Path::new(&current.unwrap().path)
        .join(".kangentic")
        .join("logs");
    let expected = [
        ("gpu-process-gone", "GPU process gone: crashed"),
        ("render-process-gone", "Render process gone: oom"),
        ("renderer-window-error", "it broke"),
    ];
    let expected = expected.map(|(kind, message)| (kind.to_owned(), message.to_owned()));
    assert_eq!(crashes(&logs), expected);
    records.end();
    let lines: String = std::fs::read_dir(&logs)
        .unwrap()
        .map(|file| file.unwrap().path())
        .filter(|file| file.extension().is_some_and(|ending| ending == "log"))
        .map(|file| std::fs::read_to_string(file).unwrap())
        .collect();
    // A build for developers keeps both. Any other keeps an info only with the setting for it.
    assert!(lines.contains("an error of the page"), "{lines}");
    assert_eq!(lines.contains("an info of the page"), IS_DEV, "{lines}");
    let _ = window.request(&StopCore {}).await;
    core.await.unwrap().unwrap();
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test]
async fn a_browser_that_ended_with_its_graphics_turns_them_off_for_the_next_window() {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let claim = claim(&guard, Role::Core).unwrap();
    let records = Records::new(&guard, Handle::current());
    let desk = DeskThread::start_with(&guard, Handle::current(), &records).unwrap();
    let core = tokio::spawn(async move { serve(claim, &desk, String::new()).await });
    let window = Window::connect(&guard, Role::Core).await.unwrap();
    let (page, now) = (None, Standing::default());
    window.request(&WindowStands { page, now }).await.unwrap();
    window.request(&BoardCanBeUsed {}).await.unwrap();
    window.request(&crash_notice::Take {}).await.unwrap();
    let graphics = BrowserProcess::Graphics;
    for what in [graphics, graphics, graphics, BrowserProcess::Browser] {
        let gone = ProcessGone {
            page,
            what,
            reason: "crashed".to_owned(),
            exit_code: Some(-1),
            url: String::new(),
        };
        window.request(&gone).await.unwrap();
    }
    // The answer comes when the news is on its way to the desk.
    let settings = guard.data_dir().join("config.json");
    let off_by = || {
        let saved: Option<Value> = serde_json::from_slice(&std::fs::read(&settings).ok()?).ok();
        Some(saved?["graphicsAccelerationOffBy"].as_str()?.to_owned())
    };
    let told = async {
        while off_by().is_none() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), told)
        .await
        .unwrap();
    assert_eq!(off_by().unwrap(), "app");
    let _ = window.request(&StopCore {}).await;
    core.await.unwrap().unwrap();
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test]
async fn an_open_window_hears_that_a_crash_was_reported_and_gets_the_notice_once() {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let claim = claim(&guard, Role::Core).unwrap();
    let records = Records::new(&guard, Handle::current());
    let desk = DeskThread::start_with(&guard, Handle::current(), &records).unwrap();
    let core = tokio::spawn(async move { serve(claim, &desk, String::new()).await });
    let window = Window::connect(&guard, Role::Core).await.unwrap();
    let (page, now) = (None, Standing::default());
    window.request(&WindowStands { page, now }).await.unwrap();
    window.request(&BoardCanBeUsed {}).await.unwrap();
    let take = async || window.request(&crash_notice::Take {}).await.unwrap();
    assert!(take().await.is_none());
    let mut pushes = window.follow::<AppPushes>().await.unwrap();
    assert!(matches!(pushes.next().await.unwrap(), Update::Whole { .. }));

    let crash = json!({ "found_at_startup": true, "previous_run_exit": "abrupt" });
    let report = json!({ "level": "fatal", "contexts": { "native_crash": crash } });
    let notices = &records.reports.crash_notices;
    // One that the server refused is no news.
    notices.on_sent_event(report.as_object().unwrap(), Some(503));
    assert!(take().await.is_none());
    notices.on_sent_event(report.as_object().unwrap(), Some(200));
    let is_told = async {
        loop {
            if let Update::Change { change, .. } = pushes.next().await.unwrap()
                && change.channel == ipc::CRASH_NOTICE_READY
            {
                break;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(30), is_told)
        .await
        .unwrap();
    assert_eq!(take().await.unwrap().kind, CrashNoticeKind::App);
    assert!(take().await.is_none());
    let _ = window.request(&StopCore {}).await;
    core.await.unwrap().unwrap();
}

// runs-here: the core is a task of this test, and nothing sleeps or shuts down
#[tokio::test]
async fn a_window_passes_on_what_the_system_tells() {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let claim = claim(&guard, Role::Core).unwrap();
    let records = Records::new(&guard, Handle::current());
    let desk = DeskThread::start_with(&guard, Handle::current(), &records).unwrap();
    let core = tokio::spawn(async move { serve(claim, &desk, String::new()).await });
    let window = Window::connect(&guard, Role::Core).await.unwrap();
    let (page, now) = (None, Standing::default());
    window.request(&WindowStands { page, now }).await.unwrap();
    window.request(&BoardCanBeUsed {}).await.unwrap();
    // It is answered once the start is over.
    assert!(
        window
            .request(&crash_notice::Take {})
            .await
            .unwrap()
            .is_none()
    );

    let run = || -> Value {
        let text = std::fs::read(guard.data_dir().join("analytics-run.json")).unwrap();
        serde_json::from_slice(&text).unwrap()
    };
    let started = run();
    assert_eq!(started["exit"], Value::Null);
    // The time in it has milliseconds.
    tokio::time::sleep(Duration::from_millis(5)).await;
    let event = SystemEvent::Sleeps;
    window.request(&SystemTold { event }).await.unwrap();
    let is_written = async {
        while run()["at"] == started["at"] {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), is_written)
        .await
        .unwrap();

    let event = SystemEvent::ShutsDown;
    let _ = window.request(&SystemTold { event }).await;
    if cfg!(windows) {
        // There the original does not listen to it.
        assert_eq!(run()["exit"], Value::Null);
        let _ = window.request(&StopCore {}).await;
    }
    // By itself. A core that begins to end and then waits for ever is ended by the failsafe after 6 s, and this program with
    // it. So the limit here is for one that does not begin. Beside many tests the first look of the search index is still at
    // the disk, and `WorkerHere` waits up to 3 s for it. The app does not.
    let ended = tokio::time::timeout(Duration::from_secs(10), core).await;
    ended.expect("the core ends by itself").unwrap().unwrap();
    let ended = run();
    let by = if cfg!(windows) { "user" } else { "os" };
    assert_eq!(
        (&ended["exit"], &ended["quitBy"]),
        (&json!("clean"), &json!(by))
    );
}

/// A core whose `index.db` holds no database, and the window that hears it. The good one, with this change, is given back.
async fn core_with_a_broken_database(
    guard: &RunGuard,
    change: &'static str,
) -> (
    tokio::task::JoinHandle<std::result::Result<(), kangentic_core_link::LinkError>>,
    Window,
    Vec<u8>,
) {
    let before = DeskThread::start(guard, Handle::current()).unwrap();
    let changed = |desk: &Desk| {
        desk.databases.global()?.execute_batch(change).unwrap();
        Ok(())
    };
    before.ask(changed).await.unwrap();
    before.finish().await;
    let file = guard.data_dir().join("index.db");
    let good = std::fs::read(&file).unwrap();
    std::fs::write(&file, NO_DATABASE).unwrap();
    let claim = claim(guard, Role::Core).unwrap();
    let desk = DeskThread::start(guard, Handle::current()).unwrap();
    let core = tokio::spawn(async move { serve(claim, &desk, String::new()).await });
    let window = Window::connect(guard, Role::Core).await.unwrap();
    (core, window, good)
}

const NO_DATABASE: &str = "not a database, only a line of text that is long enough for one page. It is \
    longer than the head of a file of SQLite, which has one hundred bytes.";

/// Answers each question of the core until it asks for this act of the main window. Gives back the messages.
async fn answered_until(
    window: &Window,
    button: usize,
    is_last: WindowAct,
    before_the_answer: impl Fn(),
) -> Vec<String> {
    let mut asks = window.follow::<WindowAsks>().await.unwrap();
    assert!(matches!(asks.next().await.unwrap(), Update::Whole { .. }));
    let (page, now) = (None, Standing::default());
    window.request(&WindowStands { page, now }).await.unwrap();
    window.request(&BoardCanBeUsed {}).await.unwrap();
    let mut shown = Vec::new();
    let answers = async {
        loop {
            let Update::Change { change, .. } = asks.next().await.unwrap() else {
                panic!("the line starts over");
            };
            let mut answer = Value::Null;
            let mut ends = false;
            match change.call {
                WindowCall::ShowMessage(message) => {
                    shown.push(message.message);
                    before_the_answer();
                    answer = json!(button);
                }
                WindowCall::OnWindow { page: None, act } => ends = act == is_last,
                _ => {}
            }
            let (id, answer) = (change.id, Ok(answer));
            window.request(&WindowAnswer { id, answer }).await.unwrap();
            if ends {
                return;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(30), answers)
        .await
        .unwrap();
    shown
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test]
async fn a_start_without_its_database_goes_on_once_a_retry_opens_it() {
    let (_folder, guard) = data_of_a_test();
    let (core, window, good) = core_with_a_broken_database(&guard, "").await;
    let file = guard.data_dir().join("index.db");
    let mend = || std::fs::write(&file, &good).unwrap();
    let shown = answered_until(&window, 0, WindowAct::Reload, mend).await;
    assert_eq!(shown, ["Kangentic can't read its database"]);
    // It is answered once the start is over, and a start that gave up answers it too.
    window.request(&crash_notice::Take {}).await.unwrap();
    assert!(guard.data_dir().join("analytics-run.json").exists());
    let current = window
        .request(&project_messages::GetCurrent {})
        .await
        .unwrap();
    assert!(current.is_some(), "the last project is open");
    let mut pushes = window.follow::<AppPushes>().await.unwrap();
    let Update::Whole { state, .. } = pushes.next().await.unwrap() else {
        panic!("a line begins with its state");
    };
    assert_eq!(state.trouble, None);
    let _ = window.request(&StopCore {}).await;
    core.await.unwrap().unwrap();
}

// runs-here: the core is a task of this test, and no project opens, so nothing starts
#[tokio::test]
async fn a_retry_that_finds_no_project_to_open_still_goes_on() {
    // One outside the folder for tests, which the port refuses, one whose row cannot be read, and none at all.
    for (change, says_why) in [
        ("UPDATE projects SET path = '/elsewhere'", true),
        ("UPDATE projects SET name = x'00'", true),
        ("DELETE FROM projects", false),
    ] {
        let (_folder, guard) = data_of_a_test();
        let (core, window, good) = core_with_a_broken_database(&guard, change).await;
        let file = guard.data_dir().join("index.db");
        let mend = || std::fs::write(&file, &good).unwrap();
        answered_until(&window, 0, WindowAct::Reload, mend).await;
        window.request(&crash_notice::Take {}).await.unwrap();
        let current = window.request(&project_messages::GetCurrent {}).await;
        assert_eq!(current.unwrap(), None);
        let mut pushes = window.follow::<AppPushes>().await.unwrap();
        let Update::Whole { state, .. } = pushes.next().await.unwrap() else {
            panic!("a line begins with its state");
        };
        assert_eq!(state.trouble.is_some(), says_why, "{:?}", state.trouble);
        let _ = window.request(&StopCore {}).await;
        core.await.unwrap().unwrap();
    }
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test]
async fn a_folder_that_the_start_names_opens_once_a_retry_opens_the_database() {
    let (_folder, guard) = data_of_a_test();
    let (core, window, good) = core_with_a_broken_database(&guard, "").await;
    let folder = guard.test_projects_dir().join("named by the start");
    std::fs::create_dir(&folder).unwrap();
    let path = folder.display().to_string();
    crate::window::open_project(&window, path.clone()).await;
    let file = guard.data_dir().join("index.db");
    let mend = || std::fs::write(&file, &good).unwrap();
    answered_until(&window, 0, WindowAct::Reload, mend).await;
    let current = window.request(&project_messages::GetCurrent {}).await;
    assert_eq!(current.unwrap().unwrap().path, path);
    let _ = window.request(&StopCore {}).await;
    core.await.unwrap().unwrap();
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test]
async fn a_named_folder_that_does_not_open_after_a_retry_leaves_the_last_project() {
    let (_folder, guard) = data_of_a_test();
    let (core, window, good) = core_with_a_broken_database(&guard, "").await;
    let gone = guard.test_projects_dir().join("not there");
    crate::window::open_project(&window, gone.display().to_string()).await;
    let file = guard.data_dir().join("index.db");
    let mend = || std::fs::write(&file, &good).unwrap();
    answered_until(&window, 0, WindowAct::Reload, mend).await;
    let current = window.request(&project_messages::GetCurrent {}).await;
    let current = current.unwrap().expect("the last project is open");
    assert_ne!(std::path::PathBuf::from(current.path), gone);
    let _ = window.request(&StopCore {}).await;
    core.await.unwrap().unwrap();
}

// runs-here: the core is a task of this test, and no project opens, so nothing starts
#[tokio::test]
async fn a_retry_says_which_folder_is_gone_to_the_page_that_loads_again() {
    let (_folder, guard) = data_of_a_test();
    let lose = "UPDATE projects SET path = path || '-gone'";
    let (core, window, good) = core_with_a_broken_database(&guard, lose).await;
    let file = guard.data_dir().join("index.db");
    let mend = || std::fs::write(&file, &good).unwrap();
    answered_until(&window, 0, WindowAct::Reload, mend).await;
    let mut pushes = window.follow::<AppPushes>().await.unwrap();
    let Update::Whole { state, .. } = pushes.next().await.unwrap() else {
        panic!("a line begins with its state");
    };
    assert_eq!(state.trouble, None);
    window.request(&BoardCanBeUsed {}).await.unwrap();
    let missing = async {
        loop {
            if let Update::Change { change, .. } = pushes.next().await.unwrap()
                && let Some(missing) = change.read::<project_messages::OnPathMissing>()
            {
                return missing.project.path;
            }
        }
    };
    let missing = tokio::time::timeout(Duration::from_secs(10), missing);
    assert!(missing.await.unwrap().ends_with("-gone"));
    let _ = window.request(&StopCore {}).await;
    core.await.unwrap().unwrap();
}

/// The core can be there before its window, and the dialog waits for it.
// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test]
async fn a_start_without_its_database_waits_for_a_window_that_can_say_so() {
    let (_folder, guard) = data_of_a_test();
    let (core, window, good) = core_with_a_broken_database(&guard, "").await;
    // The program starts with it, and nobody hears the questions of the core yet.
    window.request(&BoardCanBeUsed {}).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let file = guard.data_dir().join("index.db");
    let mend = || std::fs::write(&file, &good).unwrap();
    let shown = answered_until(&window, 0, WindowAct::Reload, mend).await;
    assert_eq!(shown.len(), 1);
    let _ = window.request(&StopCore {}).await;
    core.await.unwrap().unwrap();
}

// runs-here: the core is a task of this test, and nothing starts
#[tokio::test]
async fn a_start_without_its_database_ends_the_app_and_leaves_the_file() {
    let (_folder, guard) = data_of_a_test();
    let (core, window, _good) = core_with_a_broken_database(&guard, "").await;
    let shown = answered_until(&window, 1, WindowAct::Destroy, || {}).await;
    assert_eq!(shown.len(), 1);
    tokio::time::timeout(Duration::from_secs(10), core)
        .await
        .expect("the core ends by itself")
        .unwrap()
        .unwrap();
    let left = std::fs::read(guard.data_dir().join("index.db")).unwrap();
    assert_eq!(left, NO_DATABASE.as_bytes());
}

/// The window asks it before its page asks for the first board, so no service has started yet.
// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test]
async fn a_start_that_names_a_folder_shows_its_project_first() {
    let (_folder, guard) = data_of_a_test();
    let claim = claim(&guard, Role::Core).unwrap();
    let desk = DeskThread::start(&guard, Handle::current()).unwrap();
    let core = tokio::spawn(async move { serve(claim, &desk, String::new()).await });
    let window = Window::connect(&guard, Role::Core).await.unwrap();
    let current = async || {
        let asked = window.request(&project_messages::GetCurrent {}).await;
        asked.unwrap().unwrap()
    };
    let last = current().await;
    let folder = Path::new(&last.path).with_file_name("named by the start");
    std::fs::create_dir(&folder).unwrap();
    let path = folder.display().to_string();
    crate::window::open_project(&window, path.clone()).await;
    // Without a word of the window the services start after 5 s, and the folder must not wait for them. The program writes
    // this file when it starts.
    assert!(!guard.data_dir().join("analytics-run.json").exists());
    let named = current().await;
    assert_eq!(named.path, path);

    // The start of the core leaves it open, and a folder that is gone changes nothing.
    window.request(&BoardCanBeUsed {}).await.unwrap();
    window.request(&crash_notice::Take {}).await.unwrap();
    let gone = folder.with_file_name("gone").display().to_string();
    crate::window::open_project(&window, gone).await;
    assert_eq!(current().await.id, named.id);
    let _ = window.request(&StopCore {}).await;
    core.await.unwrap().unwrap();
}
