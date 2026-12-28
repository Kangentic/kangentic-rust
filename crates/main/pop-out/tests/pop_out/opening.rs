//! Opening, finding and closing windows, and the messages they get.

use std::cell::RefCell;
use std::rc::Rc;

use base64::Engine as _;
use kangentic_agent_common::Platform;
use kangentic_pop_out::*;
use kangentic_shared_types::{
    PopOutDescriptor, PopOutKind, PopOutProjectParams, PopOutWorkflowsParams, Session, ipc,
};
use serde_json::{Value, json};

use crate::desk::{Bench, Build, FakeWindow, WORK_AREA, rect};
use crate::{browser, file, file_params, of_task};

const PRIMARY: Display = Display {
    bounds: rect(0.0, 0.0, 1920.0, 1080.0),
    work_area: rect(0.0, 0.0, 1920.0, 1040.0),
};
const SECONDARY: Display = Display {
    bounds: rect(1920.0, 0.0, 2560.0, 1440.0),
    work_area: rect(1920.0, 0.0, 2560.0, 1400.0),
};

/// A click in a window on the first display.
fn clicked() -> OpenOptions {
    OpenOptions {
        opener: Some(rect(100.0, 100.0, 1400.0, 900.0)),
        ..OpenOptions::default()
    }
}

fn by_agent() -> OpenOptions {
    OpenOptions {
        focus: false,
        ..OpenOptions::default()
    }
}

fn on_two_displays() -> Bench {
    let bench = Bench::new();
    bench.desk.displays.replace(vec![PRIMARY, SECONDARY]);
    bench
}

fn is_on(display: Display, rect: Rect) -> bool {
    let area = display.work_area;
    rect.x >= area.x
        && rect.y >= area.y
        && rect.x + rect.width <= area.x + area.width
        && rect.y + rect.height <= area.y + area.height
}

fn saved(bounds: Rect, maximized: bool) -> Option<SavedBounds> {
    Some(SavedBounds { bounds, maximized })
}

#[test]
fn builds_a_window_that_knows_what_it_is() {
    let bench = Bench::new();
    bench.desk.error_reporting.set(true);
    let mut params = file_params("src/deep/titled.tsx");
    params.task_title = "Fix the thing".to_owned();
    let descriptor = PopOutDescriptor::ChangesFile(params);
    let window = bench.open(descriptor.clone());
    let built = &window.built;
    assert_eq!(built.title, "titled.tsx - #1 Fix the thing");
    assert_eq!((built.position, built.size), (None, (900.0, 700.0)));
    assert_eq!((built.min_size.width, built.min_size.height), (480, 360));
    assert_eq!(
        (&*built.background_color, &*built.icon, &*built.preload_path),
        ("#18181b", "/app/icon.png", "/app/preload.js")
    );
    assert!(!built.shows_web_pages && built.traffic_light_position.is_none());
    let [who, reporting, locale] = window.arguments() else {
        panic!("{:?}", window.arguments())
    };
    let who = who.strip_prefix("--kangentic-popout=").unwrap();
    let who = base64::engine::general_purpose::STANDARD
        .decode(who)
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<PopOutDescriptor>(&who).unwrap(),
        descriptor
    );
    assert_eq!(
        (&**reporting, &**locale),
        ("--kangentic-error-reporting", "--kangentic-locale=en")
    );
    let page = PopOutPage::File {
        path: "/app/renderer/main_window/index.html".to_owned(),
        hash: "changes-file".to_owned(),
    };
    assert_eq!(*window.page.borrow(), Some(page));
    // Before it is shown, or the taskbar takes the button for another app's.
    assert_eq!(
        *window.log.borrow(),
        [
            "send mirror console []",
            "icon /app/icon.png",
            "send taskbar identity []"
        ]
    );

    window.tell(WindowEvent::ContextMenu(json!({ "x": 1 })));
    assert_eq!(*bench.desk.menus.borrow(), [json!({ "x": 1 })]);

    let bench = Bench::of(Build {
        platform: Platform::MacOs,
        is_dev: true,
        dev_server: Some("http://localhost:5173"),
    });
    let window = bench.open(browser("project-1", "task-1"));
    assert!(window.built.shows_web_pages);
    assert_eq!(window.built.traffic_light_position, Some((12, 12)));
    assert_eq!(window.arguments().len(), 2);
    assert!(window.took().is_empty());
    let page = PopOutPage::Url("http://localhost:5173#browser".to_owned());
    assert_eq!(*window.page.borrow(), Some(page));
}

#[test]
fn opens_as_many_of_a_kind_as_may_be() {
    let bench = Bench::new();
    for index in 0..8 {
        bench.open(file(&format!("src/{index}.tsx")));
    }
    assert_eq!(bench.desk.opens.get(), 8);
    let ninth = bench
        .manager
        .open(file("src/8.tsx"), OpenOptions::default());
    assert!(ninth.unwrap().is_none());
    // One that is open already is only focused, and not counted again.
    bench.open(file("src/3.tsx"));
    assert_eq!((bench.desk.opens.get(), bench.built()), (8, 8));
}

#[test]
fn refuses_what_it_cannot_open() {
    let bench = Bench::new();
    let terminal = |project_id: &str, project_name: &str| {
        PopOutDescriptor::CommandTerminal(PopOutProjectParams {
            project_id: project_id.to_owned(),
            project_name: project_name.to_owned(),
            focus_session_id: None,
        })
    };
    let refused = bench
        .manager
        .open(terminal("", "Kangentic"), OpenOptions::default());
    assert_eq!(
        refused.err().unwrap().to_string(),
        "Pop-out surface \"command-terminal\" requires { projectId, projectName } params and no taskId"
    );
    let window = bench.open(terminal("project-1", "Kangentic"));
    assert_eq!(window.built.title, "Command Terminal - Kangentic");
    assert!(Rc::ptr_eq(
        &window,
        &bench.open(terminal("project-1", "Renamed"))
    ));
    assert_eq!(
        bench.manager.list_open_keys(),
        ["command-terminal:project-1"]
    );

    let bench = Bench::unconfigured(Platform::Linux, false);
    let refused = bench.manager.open(file("a"), OpenOptions::default());
    assert_eq!(
        refused.err().unwrap().to_string(),
        "PopOutWindowManager.open() called before configure()"
    );
}

#[test]
fn shows_a_window_once_its_page_is_there() {
    let bench = Bench::new();
    let window = bench.open(file("user.tsx"));
    window.took();
    window.tell(WindowEvent::ReadyToShow);
    window.tell(WindowEvent::FinishedLoading);
    assert_eq!(window.took(), ["show", "focus"]);

    bench
        .desk
        .saved
        .set(saved(rect(10.0, 10.0, 900.0, 700.0), true));
    let window = bench.open_with(file("agent.tsx"), by_agent());
    assert_eq!(window.took(), ["icon /app/icon.png", "set position"]);
    window.tell(WindowEvent::FinishedLoading);
    assert_eq!(window.took(), ["maximize", "show inactive"]);
    // It is there already.
    window.minimized.set(true);
    bench.open_with(file("agent.tsx"), by_agent());
    assert_eq!(window.took(), ["restore"]);
    bench.open(file("agent.tsx"));
    assert_eq!(window.took(), ["focus"]);
}

#[test]
fn reports_a_page_that_did_not_load_and_shows_its_window() {
    let bench = Bench::new();
    let window = bench.open(file("a.tsx"));
    window.took();
    window.fails_page(-105, false);
    window.fails_page(-3, true);
    assert!(window.took().is_empty() && bench.reports.0.lock().unwrap().is_empty());
    window.fails_page(-6, true);
    assert_eq!(window.took(), ["show", "focus"]);
    let reports = bench.reports.0.lock().unwrap();
    let [(error, tags)] = &reports[..] else {
        panic!("{reports:?}")
    };
    assert_eq!(
        [&tags["kind"], &tags["error_code"], &tags["stage"]],
        ["changes-file", "-6", "open"]
    );
    assert!(!format!("{error:?}{tags}").contains("file:///"));
}

/// The original listens to the first paint only, and a load that ends still counts.
#[test]
fn shows_a_window_at_the_first_paint_only() {
    let bench = Bench::new();
    let window = bench.warm();
    window.tell(WindowEvent::ReadyToShow);
    window.starts_page();
    window.tell(WindowEvent::ReadyToShow);
    bench.open(file("a.tsx"));
    assert!(!window.took().contains(&"show".to_owned()));
    window.tell(WindowEvent::FinishedLoading);
    assert_eq!(window.took(), ["show", "focus"]);
}

/// A preview whose main window the user brought back opens windows as the app does.
#[test]
fn shows_a_window_in_a_preview_the_user_brought_back() {
    let bench = Bench::of(Build {
        platform: Platform::Windows,
        is_dev: true,
        dev_server: None,
    });
    let window = bench.open(file("a.tsx"));
    window.took();
    window.tell(WindowEvent::ReadyToShow);
    assert_eq!(window.took(), ["show", "focus"]);
    window.minimized.set(true);
    assert!(bench.manager.focus(&file("a.tsx"), None));
    assert_eq!(window.took(), ["restore", "focus"]);
}

#[test]
fn stays_in_the_background_of_a_preview() {
    let of = |is_dev| {
        let bench = Bench::of(Build {
            platform: Platform::Windows,
            is_dev,
            dev_server: None,
        });
        bench.desk.in_background.set(true);
        let window = bench.open_with(file("a.tsx"), clicked());
        let shown = window.took().split_off(1);
        window.minimized.set(true);
        bench.open(file("a.tsx"));
        assert!(bench.manager.focus(&file("a.tsx"), None));
        (shown, window.took())
    };
    assert_eq!(of(true), (vec!["show minimized".to_owned()], vec![]));
    let texts = |lines: &[&str]| {
        lines
            .iter()
            .map(|line| (*line).to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        of(false),
        (
            texts(&["maximize", "show", "focus"]),
            texts(&["restore", "focus", "focus"])
        )
    );
}

/// Shown minimized, it was still put on its display by the open, so that is not saved.
#[test]
fn saves_no_place_an_open_chose_in_a_preview() {
    let bench = Bench::of(Build {
        platform: Platform::Windows,
        is_dev: true,
        dev_server: None,
    });
    bench.desk.in_background.set(true);
    let window = bench.open_with(file("a.tsx"), clicked());
    window.tell(WindowEvent::Resized);
    bench.passes_ms(1600);
    assert_eq!(bench.saves(), 0);
    window.tell(WindowEvent::Resized);
    bench.passes_ms(600);
    assert_eq!(bench.saves(), 1);
}

fn terminal_window(bench: &Bench) -> (PopOutDescriptor, Session, Rc<FakeWindow>) {
    let descriptor: Value = json!({ "kind": "command-terminal", "params": { "projectId": "project-1", "projectName": "Kangentic" } });
    let descriptor: PopOutDescriptor = serde_json::from_value(descriptor).unwrap();
    let samples = kangentic_port_fixtures::load(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../shared/types"),
        "samples-sessions",
    );
    let sample = samples
        .iter()
        .find(|case| case.argument::<String>(0) == "Session");
    let sample = sample.unwrap().argument::<Vec<String>>(1);
    let session = serde_json::from_str(&sample[0]).unwrap();
    let window = bench.open(descriptor.clone());
    (descriptor, session, window)
}

#[test]
fn shows_a_terminal_in_a_window_that_is_open() {
    let bench = Bench::new();
    let (descriptor, session, window) = terminal_window(&bench);
    let revealed = || window.heard(ipc::POPOUT_COMMAND_TERMINAL_REVEAL);
    assert!(bench.manager.focus(&descriptor, None));
    assert!(revealed().is_empty());
    assert!(bench.manager.focus(&descriptor, Some(&session)));
    assert_eq!(revealed(), [json!([session]).to_string()]);

    // A page that still loads hears it once it is there, once.
    window.took();
    window.loading.set(true);
    bench.manager.focus(&descriptor, Some(&session));
    assert!(revealed().is_empty());
    window.tell(WindowEvent::FinishedLoading);
    window.tell(WindowEvent::FinishedLoading);
    assert_eq!(revealed().len(), 1);

    // Any failed load drops it, that of a frame in the page included.
    window.took();
    bench.manager.focus(&descriptor, Some(&session));
    window.fails_page(-3, false);
    window.tell(WindowEvent::FinishedLoading);
    assert!(revealed().is_empty());

    window.close();
    assert!(!bench.manager.focus(&descriptor, Some(&session)));
}

#[test]
fn ends_a_push_to_talk_in_the_window_that_lost_the_keyboard() {
    let bench = Bench::new();
    let window = bench.open(browser("project-1", "task-1"));
    let other = bench.open(browser("project-1", "task-2"));
    window.tell(WindowEvent::Blurred);
    assert_eq!(window.heard(ipc::TRANSCRIBE_WINDOW_BLUR), ["[]"]);
    assert!(other.heard(ipc::TRANSCRIBE_WINDOW_BLUR).is_empty());
}

#[test]
fn finds_a_window_until_it_closes() {
    let bench = Bench::new();
    assert!(bench.manager.window_for(&file("a.tsx")).is_none());
    let window = bench.open(file("a.tsx"));
    let found = bench.manager.window_for(&file("a.tsx")).unwrap();
    assert_eq!(found.web_contents_id(), 1);
    window.tell(WindowEvent::Closed);
    assert!(!bench.manager.has(&file("a.tsx")));
    let sets = [
        vec!["changes-file:project-1:task-1:a.tsx".to_owned()],
        vec![],
    ];
    assert_eq!(*bench.desk.open_sets.borrow(), sets);
}

/// Electron tells of an end inside the call. Another library may tell later, when the key is another window's.
#[test]
fn keeps_a_window_when_the_one_before_it_ends_late() {
    let bench = Bench::new();
    let first = bench.open(file("a.tsx"));
    first.closes_late.set(true);
    first.tell(WindowEvent::Resized);
    bench.manager.close(&file("a.tsx"));
    let second = bench.open(file("a.tsx"));
    assert!(!Rc::ptr_eq(&first, &second));
    first.tell(WindowEvent::Closed);
    assert!(bench.manager.has(&file("a.tsx")));
    bench.manager.destroy_all();
    assert!(second.destroyed.get());
}

/// A window that is gone, and whose end nobody told yet, is as good as closed.
#[test]
fn counts_no_window_that_is_gone() {
    let bench = Bench::new();
    let gone = bench.open(file("a.tsx"));
    gone.closes_late.set(true);
    gone.destroy();
    let manager = &bench.manager;
    assert!(!manager.has(&file("a.tsx")) && !manager.focus(&file("a.tsx"), None));
    assert!(manager.window_for(&file("a.tsx")).is_none() && manager.list_open_keys().is_empty());
    assert!(
        manager
            .windows_for_channel(ipc::GIT_DIFF_CHANGED)
            .is_empty()
    );
    // Eight others still fit.
    for index in 0..8 {
        bench.open(file(&format!("{index}.tsx")));
    }
    let ninth = manager.open(file("a.tsx"), OpenOptions::default());
    assert!(ninth.unwrap().is_none());
}

fn task_window(project_id: &str, task_id: &str) -> PopOutDescriptor {
    let params = json!({ "projectId": project_id, "taskId": task_id, "taskDisplayId": 1, "taskTitle": "Sample task" });
    serde_json::from_value(json!({ "kind": "task-detail", "params": params })).unwrap()
}

fn windows_of_two_tasks(bench: &Bench) -> (Vec<Rc<FakeWindow>>, Vec<Rc<FakeWindow>>) {
    let of_task_1 = [
        browser("project-1", "task-1"),
        PopOutDescriptor::Changes(of_task("project-1", "task-1")),
        file("first.tsx"),
        file("second.tsx"),
        PopOutDescriptor::Shell(of_task("project-1", "task-1")),
        task_window("project-1", "task-1"),
    ];
    let others = [
        browser("project-1", "task-2"),
        PopOutDescriptor::Stats {},
        browser("project-2", "task-1"),
        PopOutDescriptor::Workflows(PopOutWorkflowsParams::default()),
        task_window("project-1", "task-2"),
        PopOutDescriptor::CommandTerminal(PopOutProjectParams {
            project_id: "project-1".to_owned(),
            project_name: "Kangentic".to_owned(),
            focus_session_id: None,
        }),
    ];
    let open = |descriptor| {
        let window = bench.open(descriptor);
        window.took();
        window
    };
    (of_task_1.map(open).into(), others.map(open).into())
}

#[test]
fn closes_the_windows_of_a_task() {
    let bench = Bench::new();
    let (of_task_1, others) = windows_of_two_tasks(&bench);
    assert_eq!(bench.manager.close_for_task("project-1", "task-9"), 0);
    // One is gone already, and one has a size to save.
    of_task_1[1].destroyed.set(true);
    of_task_1[0].tell(WindowEvent::Resized);
    assert_eq!(bench.manager.close_for_task("project-1", "task-1"), 5);
    for (index, window) in of_task_1.iter().enumerate() {
        let expected: &[&str] = if index == 1 { &[] } else { &["close"] };
        assert_eq!(window.took(), expected);
    }
    assert!(others.iter().all(|window| window.took().is_empty()));
    let left = [
        "browser:project-1:task-2",
        "stats",
        "browser:project-2:task-1",
        "workflows",
        "task-detail:project-1:task-2",
        "command-terminal:project-1",
    ];
    assert_eq!(bench.manager.list_open_keys(), left);
    assert_eq!(*bench.desk.open_sets.borrow().last().unwrap(), left);
    bench.passes_ms(600);
    assert_eq!(bench.saves(), 0);
}

#[test]
fn closes_a_window_of_a_task_whose_page_still_loads() {
    let bench = Bench::new();
    let descriptor = browser("project-1", "task-1");
    let window = bench.open(descriptor.clone());
    window.took();
    // It is told about its end after the page has come.
    window.closes_late.set(true);
    assert_eq!(bench.manager.close_for_task("project-1", "task-1"), 1);
    window.tell(WindowEvent::FinishedLoading);
    window.tell(WindowEvent::ReadyToShow);
    assert_eq!(window.took(), ["close"]);
    window.tell(WindowEvent::Closed);
    assert!(!bench.manager.has(&descriptor));
    assert!(bench.manager.list_open_keys().is_empty());
}

#[test]
fn saves_the_size_a_user_chose_and_not_an_agents() {
    let bench = Bench::new();
    let window = bench.open(file("a.tsx"));
    let resized = || window.tell(WindowEvent::Resized);
    resized();
    bench.passes_ms(400);
    window.tell(WindowEvent::Moved);
    bench.passes_ms(499);
    assert_eq!(bench.saves(), 0);
    bench.passes_ms(1);
    assert_eq!(*bench.desk.saves.borrow(), [PopOutKind::ChangesFile]);

    let hold = || bench.manager.suppress_bounds_save(&file("a.tsx"));
    let (first, second) = (hold(), hold());
    drop(first);
    bench.passes_ms(800);
    resized();
    bench.passes_ms(600);
    // Set while the agent still resized, due once it no longer does.
    resized();
    drop(second);
    bench.passes_ms(600);
    assert_eq!(bench.saves(), 1);
    bench.passes_ms(200);
    resized();
    bench.passes_ms(600);
    assert_eq!(bench.saves(), 2);
    drop(bench.manager.suppress_bounds_save(&file("not open")));
}

#[test]
fn puts_a_clicked_window_on_the_other_display() {
    let bench = on_two_displays();
    let window = bench.open_with(PopOutDescriptor::Stats {}, clicked());
    assert!(is_on(SECONDARY, window.built_at()));
    // At once, before its page is there.
    assert_eq!(
        window.took(),
        ["icon /app/icon.png", "maximize", "show", "focus"]
    );
    window.tell(WindowEvent::ReadyToShow);
    assert!(window.took().is_empty());

    // A second click only focuses it.
    let from_there = OpenOptions {
        opener: Some(rect(2200.0, 200.0, 1100.0, 800.0)),
        ..OpenOptions::default()
    };
    bench.open_with(PopOutDescriptor::Stats {}, from_there.clone());
    assert_eq!(window.took(), ["focus"]);
    let window = bench.open_with(PopOutDescriptor::Monitor {}, from_there);
    assert!(is_on(PRIMARY, window.built_at()));

    // The next of a kind is built where it stays.
    let first = bench.open_with(file("a.tsx"), clicked()).built_at();
    let second = bench.open_with(file("b.tsx"), clicked());
    let (x, y) = cascade_pop_out_position(first, 1, SECONDARY.work_area);
    assert_eq!(second.built_at(), Rect { x, y, ..first });
    assert!(!second.took().contains(&"set position".to_owned()));
}

#[test]
fn goes_back_to_where_the_kind_was_left() {
    let bench = on_two_displays();
    let there = rect(2000.0, 100.0, 1000.0, 700.0);
    bench.desk.saved.set(saved(there, false));
    assert_eq!(
        bench
            .open_with(PopOutDescriptor::Stats {}, clicked())
            .built_at(),
        there
    );
    // No display can be read.
    bench.desk.displays.replace(vec![]);
    let window = bench.open_with(PopOutDescriptor::Monitor {}, clicked());
    assert_eq!(window.built_at(), there);
    assert_eq!(
        window.took(),
        ["icon /app/icon.png", "maximize", "show", "focus"]
    );
    // An agent's open stays hidden until its page is there.
    let window = bench.open_with(browser("project-1", "task-1"), by_agent());
    assert_eq!(window.built_at(), there);
    assert_eq!(window.took(), ["icon /app/icon.png"]);
}

#[test]
fn never_saves_where_an_open_put_its_window() {
    let bench = on_two_displays();
    let window = bench.open_with(PopOutDescriptor::Stats {}, clicked());
    for wait in [300, 600, 700] {
        window.tell(WindowEvent::Resized);
        bench.passes_ms(wait);
    }
    assert_eq!(bench.saves(), 0);
    window.tell(WindowEvent::Resized);
    bench.passes_ms(600);
    assert_eq!(bench.saves(), 1);
}

#[test]
fn does_not_cover_the_window_before_it() {
    let bench = Bench::new();
    let first = bench.open(file("a.tsx"));
    assert_eq!(first.took(), ["icon /app/icon.png"]);
    let second = bench.open(file("b.tsx"));
    let (x, y) = cascade_pop_out_position(first.bounds.get(), 1, WORK_AREA);
    assert_eq!(
        second.bounds.get(),
        Rect {
            x,
            y,
            ..first.bounds.get()
        }
    );
    bench.passes_ms(600);
    assert_eq!(bench.saves(), 0);

    // A window that cannot be placed is not left behind, hidden.
    bench.desk.displays_fail.set(true);
    let refused = bench.manager.open(file("c.tsx"), OpenOptions::default());
    assert_eq!(refused.err().unwrap().to_string(), "display lookup failed");
    assert!(bench.last().destroyed.get() && !first.destroyed.get());
    assert_eq!(bench.manager.list_open_keys().len(), 2);
    assert_eq!(bench.desk.opens.get(), 2);
    // And a click builds none at all.
    assert!(bench.manager.open(file("d.tsx"), clicked()).is_err());
    assert_eq!(bench.built(), 3);
}

#[test]
fn sends_a_message_to_the_windows_that_listen() {
    let bench = Bench::new();
    let main_window = bench.open(PopOutDescriptor::KnowledgeGraph {});
    main_window.tell(WindowEvent::Closed);
    let pushed: Rc<RefCell<Vec<(String, bool)>>> = Rc::default();
    let record = pushed.clone();
    let broadcast = WindowBroadcast::new(
        bench.manager.clone(),
        Box::new(move |channel, args, dropped| {
            record
                .borrow_mut()
                .push((format!("{channel} {}", json!(args)), dropped));
        }),
    );
    let args = [json!("C:/work"), Value::Null];
    let line = format!("{} [\"C:/work\",null]", ipc::GIT_DIFF_CHANGED);
    let send = || broadcast.send(&*main_window, ipc::GIT_DIFF_CHANGED, &args);
    let listener = bench.open(file("a.tsx"));
    let other = bench.open(PopOutDescriptor::Stats {});
    send();
    for window in [&main_window, &listener] {
        assert_eq!(window.heard(ipc::GIT_DIFF_CHANGED), ["[\"C:/work\",null]"]);
    }
    assert!(other.heard(ipc::GIT_DIFF_CHANGED).is_empty());
    main_window.destroyed.set(true);
    send();
    assert_eq!(listener.heard(ipc::GIT_DIFF_CHANGED).len(), 2);
    listener.close();
    send();
    assert_eq!(main_window.heard(ipc::GIT_DIFF_CHANGED).len(), 1);
    assert_eq!(
        *pushed.borrow(),
        [(line.clone(), false), (line.clone(), false), (line, true)]
    );
}
