//! What `demo/boot.js` promises to whoever opens or embeds a frame: how long it waits for the program, which `state=` it refuses and in
//! which words, where the focus of a scene is, and what a host is told.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::frame::{Demo, READY, Wishes, encode_state, expect_no_errors};
use crate::locator::{Find, Role};
use crate::runner::{File, MadeCase};
use crate::scenes::{id, list, scene, scenes, text};
use crate::server::{Gate, Reply};
use crate::steps::set_timeout;

pub const FILE: File = File::made(cases).lasting(Duration::from_secs(30));

/// What a host answers in place of a file of the program.
type Answer = fn() -> Reply;

/// Each way in which a host can serve the page without its program.
const MISSING_PROGRAMS: [(&str, &str, Answer); 3] = [
    ("that is not there", ".wasm", Reply::not_there),
    ("whose script is not there", ".js", Reply::not_there),
    ("whose script throws", ".js", || {
        Reply::script("throw new Error(\"broken\");")
    }),
];

/// Combos in the spelling of the shortcuts, which the table of buttons in `boot.js` does not have. It sends one `pointerdown`, so it
/// cannot press two buttons at once.
const UNPRESSABLE: [(&str, &str); 2] = [
    ("a button the table does not list", "Mouse:Left"),
    ("a chord of two listed buttons", "Mouse:Back+Mouse:Forward"),
];

fn cases() -> Vec<MadeCase> {
    let mut cases = vec![
        MadeCase::new(
            "a program that arrives after the time for a scene's steps still reports ready, not the error card",
            late_program,
        ),
        MadeCase::new(
            "a scene that restores a window takes no click while its steps still run",
            no_click_while_it_starts,
        ),
    ];
    for (title, ending, answer) in MISSING_PROGRAMS {
        cases.push(MadeCase::new(
            format!("a program {title} shows the error card at once"),
            move || missing_program(ending, answer),
        ));
    }
    cases.push(MadeCase::new(
        "a frame that starts in another language is ready in it",
        another_language,
    ));
    for (title, patch, words) in refused_patches() {
        cases.push(MadeCase::new(
            format!("a state= blob whose session patch carries {title} is refused"),
            move || {
                let state = json!({ "sessions": { id("SESSION_WEBSOCKET"): patch } });
                is_refused(&state, &[words.to_owned()]);
            },
        ));
    }
    cases.push(MadeCase::new(
        "rectOf unions every element a focus selector list matches, not just the first",
        focus_of_two,
    ));
    cases.push(MadeCase::new(
        "resuming a task whose agent is still running returns that same session, not a fresh one",
        resume_running,
    ));
    for (title, combo) in UNPRESSABLE {
        cases.push(MadeCase::new(
            format!("pressCombo refuses {title} ({combo}) by name and dispatches nothing"),
            move || unpressable(combo),
        ));
    }
    cases.push(MadeCase::new(
        "pressCombo still presses a listed mouse button (Mouse:Back) as one pointerdown, without throwing",
        pressable,
    ));
    for (title, rows, words) in refused_rows() {
        cases.push(MadeCase::new(
            format!("a state= blob whose rows {title} is refused"),
            move || is_refused(&json!({ "rows": rows }), &words),
        ));
    }
    cases.push(MadeCase::new(
        "a scene and a state= blob that both name the same scene-only row carry its card, session, and Monitor row once",
        row_named_twice,
    ));
    for private in private_reasons() {
        cases.push(MadeCase::new(
            format!(
                "{} names its session on the card but not in the message posted to the host",
                private.title
            ),
            move || keeps_the_session_private(&private),
        ));
    }
    cases.push(MadeCase::new(
        "a refusal that names no session posts the card's own text to the host",
        tells_the_host_why,
    ));
    cases
}

/// The app's program, or the script that loads it.
fn is_program(path: &str, ending: &str) -> bool {
    path.contains("/assets/app-") && path.ends_with(ending)
}

/// The program is some megabytes, so on a slow line it comes long after the page. The 20 seconds that a scene has for its steps begin
/// when it runs. Counted from the page, a frame that still loads would be the error card for good.
fn late_program() {
    set_timeout(90_000);
    let demo = Demo::open();
    let was_held = Arc::new(AtomicBool::new(false));
    let holds = Arc::clone(&was_held);
    demo.server.answer(move |path| {
        if is_program(path, ".wasm") {
            holds.store(true, Ordering::Relaxed);
            std::thread::sleep(Duration::from_secs(22));
        }
        None
    });
    demo.goto(&[("view", "changes-checks"), ("embed", "1"), ("still", "1")]);
    expect(&demo.root())
        .timeout(60_000)
        .to_have_attribute("data-demo-ready", "1");
    assert!(
        was_held.load(Ordering::Relaxed),
        "nobody asked for the program, so nothing was held"
    );
    expect(&demo.error_card()).to_have_count(0);
}

/// The window lies under an opacity of 0, where the browser would still give a visitor's click to what they do not see.
fn no_click_while_it_starts() {
    let restores = |scene: &&Value| {
        let has_steps = scene["steps"].as_array().is_some_and(|all| !all.is_empty());
        has_steps && scene["config"]["workspaceByProject"].is_object()
    };
    let scene = scenes()
        .find(restores)
        .expect("a scene that restores a window and has steps");
    let demo = Demo::open();
    let gate = Gate::default();
    let program = gate.clone();
    demo.server.answer(move |path| {
        if is_program(path, ".wasm") {
            program.wait();
        }
        None
    });
    demo.start_goto(&[
        ("view", text(&scene["name"])),
        ("embed", "1"),
        ("still", "1"),
    ]);
    let body = demo.page.locator("body");
    expect(&body).to_have_css("opacity", "0");
    expect(&body).to_have_css("pointer-events", "none");
    gate.open();
    demo.wait_ready();
    expect(&body).to_have_css("opacity", "1");
    expect(&body).to_have_css("pointer-events", "auto");
}

fn missing_program(ending: &'static str, answer: fn() -> Reply) {
    let demo = Demo::open();
    demo.server
        .answer(move |path| is_program(path, ending).then(answer));
    demo.goto(&[("view", "board"), ("embed", "1"), ("still", "1")]);
    let card = demo.error_card();
    expect(&card).to_be_visible();
    expect(&card).to_contain_text("The app did not load");
    expect(&demo.root())
        .not()
        .to_have_some_attribute("data-demo-ready");
}

fn another_language() {
    let demo = Demo::open();
    let german = encode_state(&json!({ "config": { "displayLanguage": "de" } }));
    demo.goto_ready(&[("state", &german), ("embed", "1"), ("still", "1")]);
    expect(&demo.root()).to_have_attribute("lang", "de");
    let settings = demo
        .page
        .get_by_role(&Role::named("button", "Einstellungen"));
    expect(&settings.first()).to_be_visible();
}

/// The words are those of one reason alone, so that a refusal for another one fails. A status stands where an activity belongs and the
/// other way round, because only that shows when the two lists are mixed up.
fn refused_patches() -> [(&'static str, Value, &'static str); 4] {
    [
        (
            "an unknown key",
            json!({ "foo": 1 }),
            "has an unknown key \"foo\"",
        ),
        (
            "an activity outside the allowed set",
            json!({ "activity": "running" }),
            ".activity must be one of thinking, idle, permission",
        ),
        (
            "a status outside the allowed set",
            json!({ "status": "idle" }),
            ".status must be one of running, suspended, queued",
        ),
        (
            "resuming set to false",
            json!({ "resuming": false }),
            ".resuming can only be true",
        ),
    ]
}

fn refused_rows() -> [(&'static str, Value, Vec<String>); 3] {
    let carried: Vec<&str> = list("sceneTasks")
        .iter()
        .map(|task| text(&task["id"]))
        .collect();
    let carried = format!("({})", carried.join(", "));
    [
        // A text and no list of one: without the check it would be read letter by letter.
        (
            "is not an array",
            json!(id("TASK_VALIDATE")),
            vec![".rows must be an array of task ids".to_owned()],
        ),
        (
            "names a task the build does not carry",
            json!(["task-nope"]),
            vec![".rows names \"task-nope\"".to_owned(), carried.clone()],
        ),
        (
            "names a non-string id",
            json!([42]),
            vec![".rows names \"42\"".to_owned(), carried],
        ),
    ]
}

#[track_caller]
fn is_refused(state: &Value, words: &[String]) {
    let demo = Demo::open();
    let state = encode_state(state);
    demo.goto(&[("state", &state), ("embed", "1"), ("still", "1")]);
    let card = demo.error_card();
    expect(&card).to_be_visible();
    for words in words {
        expect(&card).to_contain_text(words.as_str());
    }
    expect(&demo.page.locator("[data-swimlane-name]")).to_have_count(0);
    expect(&demo.root())
        .not()
        .to_have_some_attribute("data-demo-ready");
}

/// A part of the frame, from 0 to 1.
#[derive(Clone, Copy, Debug, Deserialize)]
struct Part {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Part {
    #[track_caller]
    fn is_nearly(self, other: Self) {
        let pairs = [
            (self.x, other.x),
            (self.y, other.y),
            (self.w, other.w),
            (self.h, other.h),
        ];
        let is_near = pairs.iter().all(|(one, two)| (one - two).abs() < 0.0005);
        assert!(is_near, "{self:?} is not {other:?}");
    }
}

/// What `boot.js` itself says.
#[track_caller]
fn focus_of(demo: &Demo, selector: &str) -> Part {
    let part: Option<Part> = demo.page.read(
        "(selector) => window.__demoBoot?.focusRectOf(selector) ?? null",
        selector,
    );
    part.unwrap_or_else(|| panic!("there is no focus for {selector}"))
}

fn focus_of_two() {
    let both = text(&scene("session-resume")["focus"]);
    let single: Vec<&str> = both.split(',').map(str::trim).collect();
    assert_eq!(single.len(), 2, "the scene names {both}");
    let demo = Demo::open();
    demo.goto_ready(&[("view", "session-resume"), ("embed", "1"), ("still", "1")]);
    let focus = focus_of(&demo, both);

    // Measured here once more, because the same code would agree with itself.
    let measured: Part = demo.page.read(
        "(selectors) => {
          const all = selectors.map((selector) => document.querySelector(selector)?.getBoundingClientRect())
            .filter((one) => one && one.width && one.height);
          const left = Math.min(...all.map((one) => one.left));
          const top = Math.min(...all.map((one) => one.top));
          const right = Math.max(...all.map((one) => one.right));
          const bottom = Math.max(...all.map((one) => one.bottom));
          return { x: left / innerWidth, y: top / innerHeight, w: (right - left) / innerWidth, h: (bottom - top) / innerHeight };
        }",
        &single,
    );
    focus.is_nearly(measured);
    // The first one alone would be no higher than itself.
    for selector in single {
        let one = focus_of(&demo, selector);
        assert!(focus.h > one.h, "both are no higher than {selector}");
    }

    // A host is told the same. That frame is another one, so it is measured a second time.
    let told = demo.ready_message("session-resume");
    let told: Part = serde_json::from_value(told["focus"].clone()).expect("the host gets a focus");
    told.is_nearly(focus);
}

fn resume_running() {
    let demo = Demo::open();
    demo.goto_ready(&[("view", "board"), ("embed", "1")]);
    let task = id("TASK_MIDDLEWARE");
    let session = id("SESSION_MIDDLEWARE");
    let of_task = || {
        demo.page.evaluate_with(
            "(task) => window.electronAPI.sessions.list()
              .then((rows) => rows.filter((row) => row.taskId === task).map((row) => ({ id: row.id, status: row.status })))",
            task,
        )
    };
    let only_one = json!([{ "id": session, "status": "running" }]);
    assert_eq!(of_task(), only_one);
    let resumed = demo
        .page
        .evaluate_with("(task) => window.electronAPI.sessions.resume(task)", task);
    assert_eq!(resumed["id"], session);
    assert_eq!(of_task(), only_one, "it got a second session");
    expect_no_errors();
}

fn unpressable(combo: &str) {
    let demo = Demo::open();
    demo.goto_ready(&[("view", "board"), ("embed", "1"), ("still", "1")]);
    demo.page.evaluate(
        "() => {
          window.__pressed = [];
          for (const kind of ['keydown', 'pointerdown']) window.addEventListener(kind, () => { window.__pressed.push(kind); }, true);
        }",
    );
    // The whole sentence, because a missing `pressCombo` throws too.
    let press = "(combo) => window.__demoBoot.pressCombo(combo)";
    let refusal = demo.refusal(press, &json!(combo));
    let words = format!(
        "Cannot press \"{combo}\": a mouse hotkey here is one of Mouse:Middle, Mouse:Back, Mouse:Forward"
    );
    assert!(refusal.contains(&words), "{refusal}");
    assert_eq!(demo.page.evaluate("() => window.__pressed"), json!([]));
    expect_no_errors();
}

fn pressable() {
    let demo = Demo::open();
    demo.goto_ready(&[("view", "board"), ("embed", "1"), ("still", "1")]);
    // Caught at the window, where the app cannot stop it before.
    let pressed = demo.page.evaluate(
        "() => {
          const pressed = [];
          window.addEventListener('pointerdown', (event) => { pressed.push({ button: event.button, pointerType: event.pointerType }); }, true);
          window.__demoBoot.pressCombo('Mouse:Back');
          return pressed;
        }",
    );
    assert_eq!(pressed, json!([{ "button": 3, "pointerType": "mouse" }]));
}

fn row_named_twice() {
    let task = id("TASK_VALIDATE");
    // Else only the blob would name it, and there would be nothing to put together.
    assert_eq!(scene("task-mcp")["rows"], json!([task]));
    let demo = Demo::open();
    let asked = demo.requests();
    let state = encode_state(&json!({ "rows": [task] }));
    demo.goto_ready(&[
        ("view", "task-mcp"),
        ("embed", "1"),
        ("still", "1"),
        ("state", &state),
    ]);
    expect(&demo.page.get_by_test_id("task-title-text")).to_have_text("Validate request bodies");
    let scripts = asked.containing("/scene-rows/");
    assert_eq!(scripts.len(), 1, "{scripts:?}");

    // The card is looked for in the lanes, because the open window of the task has the same id on other elements.
    let counts = demo.page.evaluate_with(
        "async ({ task, session }) => {
          const tasks = await window.electronAPI.tasks.list();
          const sessions = await window.electronAPI.sessions.list();
          return {
            tasks: tasks.filter((row) => row.id === task).length,
            sessions: sessions.filter((row) => row.id === session).length,
            monitorRows: (window.__mockMonitorRows ?? []).filter((row) => row.sessionId === session).length,
            boardCards: document.querySelectorAll(`[data-board-lanes] [data-task-id=\"${task}\"]`).length,
          };
        }",
        json!({ "task": task, "session": id("SESSION_VALIDATE") }),
    );
    let once = json!({ "tasks": 1, "sessions": 1, "monitorRows": 1, "boardCards": 1 });
    assert_eq!(counts, once);
    expect_no_errors();
}

/// A refusal that names a session: on the card, and never to the host.
struct Private {
    title: &'static str,
    wish: (&'static str, String),
    session: &'static str,
    /// A part of the address of the files that are not there.
    missing: Option<&'static str>,
}

fn private_reasons() -> [Private; 3] {
    let session = id("SESSION_WEBSOCKET");
    let patch = json!({ "sessions": { session: { "foo": 1 } } });
    // It never comes, so the step waits its whole time, and the message then names the selector.
    let step = json!({ "steps": [{ "click": format!("[data-demo-absent=\"{session}\"]") }] });
    [
        Private {
            title: "a state= session patch refusal",
            wish: ("state", encode_state(&patch)),
            session,
            missing: None,
        },
        Private {
            title: "a recorded Send whose rest frame did not load",
            wish: ("view", "browser".to_owned()),
            session: id("SESSION_MIDDLEWARE"),
            missing: Some("/send-frames/"),
        },
        Private {
            title: "a failed boot step",
            wish: ("state", encode_state(&step)),
            session,
            missing: None,
        },
    ]
}

/// Hosts a frame that refuses, and gives back the text it posts. The card says these words.
#[track_caller]
fn refusal_to_the_host(demo: &Demo, wishes: Wishes, on_the_card: &str) -> String {
    demo.host(wishes);
    let card = demo.hosted().get_by_test_id("demo-error");
    expect(&card).timeout(READY).to_be_visible();
    expect(&card).to_contain_text(on_the_card);
    poll(|| demo.host_messages("kangentic-demo-error").len()).to_be(1);
    let messages = demo.host_messages("kangentic-demo-error");
    let reason = messages[0]["reason"].as_str();
    reason.expect("the host gets a text").to_owned()
}

/// The frame posts to every page that embeds it, whoever that is. The card is its own.
fn keeps_the_session_private(private: &Private) {
    // The failed step takes the whole 20 seconds of the boot.
    set_timeout(45_000);
    let demo = Demo::open();
    if let Some(missing) = private.missing {
        demo.server
            .answer(move |path| path.contains(missing).then(Reply::not_there));
    }
    let (name, value) = &private.wish;
    let reason = refusal_to_the_host(&demo, &[(*name, value.as_str())], private.session);
    assert!(!reason.is_empty());
    assert!(!reason.contains(private.session), "{reason}");
}

fn tells_the_host_why() {
    let demo = Demo::open();
    let words = "Unknown scene \"no-such-scene\"";
    let reason = refusal_to_the_host(&demo, &[("view", "no-such-scene")], words);
    assert!(reason.contains(words), "{reason}");
}
