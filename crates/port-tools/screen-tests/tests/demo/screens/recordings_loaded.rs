//! Which recordings a frame loads, and that a still paints the moment at which the live frame opens.
//!
//! A still paints every terminal from what the page brings and has no timer. The live frame loads each recording when a terminal needs it.
use std::time::Duration;

use serde_json::{Value, json};

use super::scene_boots::{board, changes, monitor, task, task_mcp};
use crate::expect::{expect, poll};
use crate::frame::{Demo, assert_hashed, encode_state, expect_no_errors};
use crate::locator::Find;
use crate::runner::File;
use crate::scenes::id;
use crate::server::Reply;
use crate::steps::set_timeout;
use crate::terminals::{TILED_COLUMNS, frame_row_widths, mounted_grid};

pub const FILE: File = File::free(&[
    (
        "still=1 paints every terminal from the seed and fetches no recording",
        still_loads_nothing,
    ),
    (
        "a scene-only row's recorded sessions are loaded once, by a frame that names the row, and never by a board",
        rows_of_a_scene,
    ),
    (
        "a scene-only row whose script does not load refuses the frame by name rather than booting without it",
        missing_row,
    ),
    (
        "a recorded Send's rest frame loads once, on the frame whose scene shows its session finished, and never on a board",
        frame_before_a_send,
    ),
    (
        "a recorded Send whose rest frame does not load refuses the frame by name rather than booting without it",
        missing_frame,
    ),
    (
        "a still terminal narrower than its recording and not held paints the open frame cut to its grid",
        narrow_still,
    ),
    (
        "the conversation scene shows the transcript recorded beside the middleware session",
        conversation,
    ),
    (
        "a still paints a working session at the moment the live frame opens it",
        same_moment,
    ),
    (
        "a live Monitor changes its output peeks as the recordings play, and a still does not",
        peeks,
    ),
    (
        "cards show the agent message trail the recordings carry, and it moves on the session clock",
        message_trail,
    ),
    (
        "the live task scene fetches its session recording from the serving origin",
        own_origin,
    ),
])
.lasting(Duration::from_secs(30));

const RECORDINGS: &str = "/recordings/";

fn still_loads_nothing() {
    let demo = Demo::open();
    let asked = demo.requests();
    demo.goto_ready(&[("view", "task"), ("embed", "1"), ("still", "1")]);
    task(&demo);
    assert_eq!(asked.containing(RECORDINGS), [""; 0]);
}

/// A board loads nothing from this folder. The scene loads one script from it, which is named for this row or session.
#[track_caller]
fn only_for_its_scene(scene: &str, folder: &str, name: &str) -> Demo {
    let demo = Demo::open();
    let asked = demo.requests();
    demo.goto_ready(&[("view", "board"), ("embed", "1"), ("still", "1")]);
    board(&demo);
    assert_eq!(asked.containing(folder), [""; 0], "a board loaded one");
    demo.goto_ready(&[("view", scene), ("embed", "1"), ("still", "1")]);
    let scripts = asked.containing(folder);
    assert_eq!(scripts.len(), 1, "{scripts:?}");
    assert_hashed(&scripts[0], &format!("{folder}{name}-"), ".js");
    demo
}

fn rows_of_a_scene() {
    let demo = only_for_its_scene("task-mcp", "/scene-rows/", id("TASK_VALIDATE"));
    task_mcp(&demo);
    expect_no_errors();
}

fn frame_before_a_send() {
    only_for_its_scene("browser", "/send-frames/", id("SESSION_MIDDLEWARE"));
    expect_no_errors();
}

/// Without this script the frame would show something else than the scene says, so it says why it shows nothing.
#[track_caller]
fn refuses_without(scene: &str, folder: &'static str, words: &str) -> Demo {
    let demo = Demo::open();
    demo.server
        .answer(move |path| path.contains(folder).then(Reply::not_there));
    demo.goto(&[("view", scene), ("embed", "1"), ("still", "1")]);
    expect(&demo.error_card()).to_be_visible();
    expect(&demo.error_card()).to_contain_text(words);
    expect(&demo.root())
        .not()
        .to_have_some_attribute("data-demo-ready");
    demo
}

fn missing_row() {
    let row = id("TASK_VALIDATE");
    let words = format!("The recorded sessions of the scene-only task \"{row}\" did not load.");
    let demo = refuses_without("task-mcp", "/scene-rows/", &words);
    expect(&demo.page.locator("[data-swimlane-name]")).to_have_count(0);
}

fn missing_frame() {
    let session = id("SESSION_MIDDLEWARE");
    let words = format!(
        "The frame the session \"{session}\" rests on before its recorded Send did not load."
    );
    refuses_without("browser", "/send-frames/", &words);
}

/// The divider leaves the terminal a quarter of the window, which is too narrow for a smaller type to help. Uncut, each row of the
/// recording would wrap in the middle of a word.
fn narrow_still() {
    let demo = Demo::open();
    let asked = demo.requests();
    let view = json!({
        "changesOpen": true,
        "changesViewMode": "split",
        "changesSelectedFile": "server/routes.ts",
        "changesScope": "branch",
        "dividerRatio": 0.25,
    });
    let row = json!({ "id": id("TASK_MIDDLEWARE"), "detail_view_state": view.to_string() });
    let state = encode_state(&json!({ "tasks": [row] }));
    demo.goto_ready(&[
        ("view", "changes"),
        ("embed", "1"),
        ("still", "1"),
        ("state", &state),
    ]);
    changes(&demo);
    let session = id("SESSION_MIDDLEWARE");
    let grid = mounted_grid(&demo, session).expect("the terminal is there");
    // Else it would have a smaller type, and all the rows.
    assert!(
        f64::from(grid.cols) < f64::from(TILED_COLUMNS) * 0.6,
        "{grid:?} is not narrow"
    );
    let frame: String = demo.page.read(
        "(session) => window.electronAPI.sessions.getScrollback(session)",
        session,
    );
    let widths = frame_row_widths(&frame).expect("a frame between its two marks");
    assert_eq!(widths.into_iter().max(), Some(grid.cols));
    assert_eq!(asked.containing(RECORDINGS), [""; 0]);
}

/// The viewer follows a running session to its newest turn, so the last message of the agent is what stands there.
fn conversation() {
    let demo = Demo::open();
    let asked = demo.requests();
    demo.goto_ready(&[("view", "conversation"), ("embed", "1"), ("still", "1")]);
    let part = |id: &str| demo.page.get_by_test_id(id);
    expect(&part("conversation-window")).to_be_visible();
    expect(&part("conversation-title")).to_contain_text("Extract auth middleware");
    expect(&part("conversation-row-assistant").first()).to_be_visible();
    expect(&part("conversation-view")).to_contain_text("Typecheck is clean and the suite passes");
    expect(&part("conversation-empty")).to_have_count(0);
    // It is a file of its own, loaded once and only for the viewer.
    let transcripts = asked.containing("/transcripts/");
    assert_eq!(transcripts.len(), 1, "{transcripts:?}");
    let entries: usize = demo.page.read(
        "(address) => fetch(address).then((answer) => answer.json()).then((file) => file.entries.length)",
        &transcripts[0],
    );
    assert!(entries > 10, "it has {entries} entries");
    assert_eq!(asked.containing(RECORDINGS), [""; 0]);
    expect_no_errors();
}

/// One recording goes on to the end of its turn, and the frame opens 90 seconds before that. The other was cut while its agent worked and
/// is shorter than that, so its first moment is its last one. Both read as working.
fn same_moment() {
    let demo = Demo::open();
    let sessions = [id("SESSION_MIDDLEWARE"), id("SESSION_PETCLINIC_FLAKY")];
    let read_activity = || {
        demo.page.evaluate_with(
            "(sessions) => window.electronAPI.sessions.getActivity().then((all) => sessions.map((session) => all[session]))",
            sessions,
        )
    };
    demo.goto_ready(&[("view", "board"), ("still", "1")]);
    board(&demo);
    assert_eq!(read_activity(), json!(["thinking", "thinking"]));
    let is_the_end: Value = demo.page.evaluate_with(
        "(sessions) => Promise.all(sessions.map(async (session) => {
          const { base, sessions: files } = window.__demoRecordings;
          const recording = await (await fetch(base + files[session].file)).json();
          const painted = window.__demoScrollback[session];
          return painted.length > 0 && painted === recording.serialized;
        }))",
        sessions,
    );
    assert_eq!(is_the_end, json!([false, true]));
    let is_painted: bool = demo.page.read(
        "(session) => window.__demoScrollback[session].length > 0",
        sessions[0],
    );
    assert!(is_painted, "the still of the first one is empty");
    demo.goto_ready(&[("view", "board")]);
    board(&demo);
    assert_eq!(read_activity(), json!(["thinking", "thinking"]));
}

/// How often something in the page changes in this time. With a count it stops there.
pub(super) fn changes_of(
    demo: &Demo,
    read: &str,
    session: &str,
    time: u64,
    enough: Option<u32>,
) -> u32 {
    demo.page.read(
        &format!(
            "({{ session, time, enough }}) => new Promise((resolve) => {{
              const read = {read};
              let before = read(session);
              let changes = 0;
              const end = () => {{ clearInterval(timer); clearTimeout(ceiling); resolve(changes); }};
              const timer = setInterval(() => {{
                const now = read(session);
                if (now !== before) changes += 1;
                before = now;
                if (enough !== null && changes >= enough) end();
              }}, 100);
              const ceiling = setTimeout(end, time);
            }})"
        ),
        json!({ "session": session, "time": time, "enough": enough }),
    )
}

/// What the Monitor knows, whether or not its card shows it.
pub(super) const PEEK: &str = "(session) => ((window.__mockMonitorRows ?? []).find((row) => row.sessionId === session)?.outputPeek ?? []).join(' | ')";
/// What a visitor reads on the card. A tab of a terminal has the same session, so the card is named too.
const TRAIL: &str = "(session) => document.querySelector(`[data-testid=\"monitor-card\"][data-session-id=\"${session}\"] [data-testid=\"monitor-card-trail\"]`)?.textContent ?? ''";

/// A capture of a still that moved would be another picture each time.
fn peeks() {
    set_timeout(60_000);
    let demo = Demo::open();
    let session = id("SESSION_API_CLIENT");
    demo.goto_ready(&[("view", "monitor"), ("embed", "1")]);
    monitor(&demo);
    assert_eq!(changes_of(&demo, PEEK, session, 12_000, Some(2)), 2);

    demo.goto_ready(&[("view", "monitor"), ("embed", "1"), ("still", "1")]);
    monitor(&demo);
    // Both in one time, so that a change of either ends it.
    let both = format!("(session) => [{PEEK}, {TRAIL}].map((read) => read(session)).join(' || ')");
    let count = changes_of(&demo, &both, session, 6_000, None);
    assert_eq!(count, 0, "something in the still moved");
    expect_no_errors();
}

/// A card shows the newest message of its agent in place of the description. An agent without a transcript has no messages, and its card
/// shows the last lines of its terminal.
fn message_trail() {
    set_timeout(120_000);
    let demo = Demo::open();
    demo.goto_ready(&[("view", "board")]);
    board(&demo);
    let session = id("SESSION_MIDDLEWARE");
    let card = format!("[data-task-id=\"{}\"]", id("TASK_MIDDLEWARE"));
    let card = demo.page.locator(&card).first();
    let trail = card.get_by_test_id("task-card-trail");
    expect(&trail).to_be_visible();
    expect(&card.get_by_test_id("task-card-description")).to_have_count(0);
    assert!(!trail.inner_text().trim().is_empty());
    // The app asks for all of them again now and then, and drops what is not in the answer.
    let count: usize = demo.page.read(
        "(session) => window.electronAPI.sessions.getMessageTrails().then((all) => all[session]?.length ?? 0)",
        session,
    );
    assert!(count > 0, "the core knows no message of it");

    demo.goto_ready(&[("view", "monitor"), ("embed", "1")]);
    monitor(&demo);
    let card = |session: &str| {
        demo.page.locator(&format!(
            "[data-testid=\"monitor-card\"][data-session-id=\"{session}\"]"
        ))
    };
    let session = id("SESSION_API_CLIENT");
    for (session, has, has_not) in [
        (session, "monitor-card-trail", "monitor-card-peek"),
        (
            id("SESSION_BOUTIQUE_A11Y"),
            "monitor-card-peek",
            "monitor-card-trail",
        ),
    ] {
        expect(&card(session).get_by_test_id(has)).to_be_visible();
        expect(&card(session).get_by_test_id(has_not)).to_have_count(0);
    }
    // One more message comes some 24 seconds after the frame opens.
    let read = || -> String { demo.page.read(TRAIL, session) };
    let opening = read();
    assert!(!opening.is_empty());
    poll(read).timeout(60_000).until(|trail| *trail != opening);
    expect_no_errors();
}

fn own_origin() {
    let demo = Demo::open();
    let asked = demo.requests();
    demo.goto_ready(&[("view", "task"), ("embed", "1")]);
    task(&demo);
    let recordings = poll(|| asked.containing(RECORDINGS))
        .timeout(10_000)
        .until(|all| !all.is_empty());
    let own = demo.server.address();
    for address in recordings {
        assert!(address.starts_with(&own), "{address}");
    }
    expect_no_errors();
}
