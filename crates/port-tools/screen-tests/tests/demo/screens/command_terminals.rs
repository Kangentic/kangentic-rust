//! A Command Terminal beside another one shows its narrower recording, and one that is stopped is gone with all it had.
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::frame::{Demo, encode_state, expect_no_errors};
use crate::locator::Find;
use crate::runner::File;
use crate::scenes::{id, list};
use crate::steps::pause;
use crate::terminals::mounted_grid;

pub const FILE: File = File::free(&[
    (
        "a still of the tiled Command Terminals paints the first window from its tiled recording",
        tiled_still,
    ),
    (
        "a finished Command Terminal that tiles beside a new one rests on its tiled run's end and plays none of it on",
        tiled_and_finished,
    ),
    (
        "Stop on the tiled scene's second Command Terminal takes its Monitor row and its replay with it",
        stopped_in_the_scene,
    ),
    (
        "Stop on a Command Terminal ends its recorded boot: no chunk reaches it once Stop returns",
        stopped_while_it_starts,
    ),
    (
        "a Command Terminal that tiles beside a new one repaints from the boot recorded at the tiled width",
        tiled_later,
    ),
])
.lasting(Duration::from_secs(60));

/// The two recordings of the first terminal are two runs. The one for two windows ends on this word, and the other on the next. A picture
/// moves the cursor over a space, so these are single words.
const TILED_END: &str = "Cogitated";
const SINGLE_END: &str = "Churned";

fn tiled_still() {
    let demo = Demo::open();
    demo.goto_ready(&[
        ("view", "command-terminal-tiled"),
        ("embed", "1"),
        ("still", "1"),
    ]);
    let painted = || -> String {
        demo.page.read(
            "(session) => window.__demoPainted?.[session]?.frame ?? ''",
            id("SESSION_CONTOSO_TERMINAL"),
        )
    };
    poll(painted)
        .timeout(10_000)
        .until(|frame| frame.contains(TILED_END));
    assert!(!painted().contains(SINGLE_END));
}

/// The run for two windows is the longer one. The session has ended all the same, so it gets the last picture of it and then nothing.
fn tiled_and_finished() {
    let demo = Demo::open();
    let session = json!(id("SESSION_CONTOSO_TERMINAL"));
    demo.page.add_init_script(&format!(
        "window.__received = [];
         window.__mockDataListeners = [(id, data) => {{ if (id === {session}) window.__received.push(data); }}];"
    ));
    demo.goto_ready(&[("view", "command-terminal-tiled"), ("embed", "1")]);
    let received = || -> Vec<String> { demo.page.read("() => window.__received", Value::Null) };
    poll(received)
        .timeout(10_000)
        .until(|all| all.iter().any(|data| data.contains(TILED_END)));
    let settled = received().len();
    // A run that goes on paints every 110 ms.
    pause(2_000);
    assert_eq!(received().len(), settled, "it plays on");
    expect_no_errors();
}

fn stopped_in_the_scene() {
    let demo = Demo::open();
    demo.goto_ready(&[("view", "command-terminal-tiled"), ("embed", "1")]);
    let window = demo.page.locator("[data-command-slot=\"slot-2\"]");
    let session = window
        .get_by_test_id("command-bar-terminal-pane")
        .get_attribute("data-session-id")
        .expect("a second terminal");
    let is_in_monitor = || -> bool {
        demo.page.read(
            "(id) => (window.__mockMonitorRows ?? []).some((row) => row.sessionId === id)",
            &session,
        )
    };
    let read = || -> (bool, String) {
        demo.page.read(
            "async (id) => {
              const { sessions } = window.electronAPI;
              return [(await sessions.list()).some((row) => row.id === id), await sessions.getScrollback(id)];
            }",
            &session,
        )
    };
    poll(is_in_monitor).to_be(true);
    let (is_live, text) = read();
    assert!(is_live, "the core does not know it");
    assert!(!text.is_empty(), "it has shown nothing");

    window
        .get_by_test_id("command-bar-terminate-button")
        .click();
    expect(&window).to_have_count(0);
    poll(is_in_monitor).to_be(false);
    assert_eq!(read(), (false, String::new()));
    expect_no_errors();
}

/// Stops the terminal in the page, at the first text that comes for it. A click from out here would come after the second one, and then
/// there would be little left to hold back.
const STOPS_AT_ONCE: &str = r#"
const pane = '[data-testid="command-terminal-window"]';
const tap = { chunks: {}, stopped: null, killedAt: {}, isArmed: false };
window.__stopTap = tap;
window.__mockDataListeners = [(id) => {
  tap.chunks[id] = (tap.chunks[id] ?? 0) + 1;
  if (!tap.isArmed) return;
  if (document.querySelector(`${pane} [data-testid="command-bar-terminal-pane"]`)?.getAttribute('data-session-id') !== id) return;
  tap.isArmed = false;
  tap.stopped = { id, hadRow: (window.__mockMonitorRows ?? []).some((row) => row.sessionId === id) };
  setTimeout(() => document.querySelector(`${pane} [data-testid="command-bar-terminate-button"]`)?.click(), 0);
}];
"#;

/// What came is counted when the stop is done, and that too in the page.
const COUNTS_AT_THE_STOP: &str = "() => {
  const { sessions } = window.electronAPI;
  const tap = window.__stopTap;
  const stop = sessions.killTransient;
  sessions.killTransient = (id) => stop.call(sessions, id).then((result) => {
    tap.killedAt[id] = tap.chunks[id] ?? 0;
    return result;
  });
  tap.isArmed = true;
}";

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stopped {
    id: String,
    had_row: bool,
}

/// Opens the panel on a project that has no terminal yet, and starts the first one there.
#[track_caller]
fn start_first(demo: &Demo) {
    demo.page.get_by_test_id("board-command-terminal").click();
    demo.page
        .get_by_test_id("command-terminal-start-new")
        .click();
}

#[track_caller]
fn open_petclinic(demo: &Demo) {
    let projects = demo.page.get_by_test_id("sidebar-project-list");
    projects.get_by_text("spring-pet").first().click();
}

/// A first terminal has the grid of its recording, so it gets the bytes. In any other the pictures stop with the window anyway, and this
/// would show nothing.
fn stopped_while_it_starts() {
    let demo = Demo::open();
    demo.page.add_init_script(STOPS_AT_ONCE);
    demo.goto_ready(&[("view", "board")]);
    open_petclinic(&demo);
    demo.page.evaluate(COUNTS_AT_THE_STOP);
    start_first(&demo);
    let stopped = poll(|| -> Option<Stopped> {
        demo.page
            .read("() => window.__stopTap.stopped", Value::Null)
    })
    .timeout(15_000)
    .until(Option::is_some)
    .expect("it was stopped");
    assert!(stopped.had_row, "the Monitor did not know it");
    let is_old = list("sessions").iter().any(|one| one["id"] == stopped.id);
    assert!(!is_old, "{} was there before", stopped.id);
    let at_the_stop = poll(|| -> Option<u32> {
        demo.page
            .read("(id) => window.__stopTap.killedAt[id] ?? null", &stopped.id)
    })
    .until(|count| count.is_some_and(|count| count > 0));
    // The whole start takes about a second.
    pause(2_000);
    let now: Option<u32> = demo
        .page
        .read("(id) => window.__stopTap.chunks[id] ?? null", &stopped.id);
    assert_eq!(now, at_the_stop, "text came after the stop");
    expect_no_errors();
}

/// When a second one opens beside it, the first gets narrower. Its agent then paints all once more, from an empty screen.
fn tiled_later() {
    let demo = Demo::open();
    // At its usual place the panel has no room for two. It has a place for one terminal and another for two.
    let place = json!({ "x": 0.18, "y": 0.15, "w": 0.64, "h": 0.7, "maximized": true });
    let config = json!({ "commandTerminalPanelByShape": { "one": place, "two": place } });
    let state = encode_state(&json!({ "config": config }));
    demo.goto_ready(&[("view", "board"), ("state", &state)]);
    open_petclinic(&demo);
    start_first(&demo);
    let new = demo.page.get_by_test_id("command-terminal-new");
    expect(&new).to_be_visible();
    let running = |count: usize| {
        let read = || -> Vec<String> {
            demo.page.read(
                "(project) => window.electronAPI.sessions.list().then((all) => all
                  .filter((row) => row.transient && row.status === 'running' && row.projectId === project).map((row) => row.id))",
                id("PROJECT_PETCLINIC"),
            )
        };
        poll(read).timeout(10_000).until(|all| all.len() == count)
    };
    let first = running(1).remove(0);
    // It has its start before the other one comes. Else that would be the first picture and no second one.
    poll(|| mounted_grid(&demo, &first))
        .timeout(10_000)
        .until(Option::is_some);
    poll(|| -> bool {
        demo.page.read(
            "(id) => {
              const mode = window.__demoReplayMode?.[id];
              return mode === 'bytes' || (mode === 'frames' && !!window.__demoPainted?.[id]);
            }",
            &first,
        )
    })
    .timeout(10_000)
    .to_be(true);
    demo.page.evaluate_with(
        r"(first) => {
          window.__isRepainted = false;
          window.electronAPI.sessions.onData((id, data) => {
            if (id === first && data.replace(/^\x1b\[\?1049l/, '').startsWith('\x1b[2J\x1b[3J')) window.__isRepainted = true;
          });
        }",
        &first,
    );
    new.click();
    running(2);
    poll(|| -> bool { demo.page.read("() => window.__isRepainted", Value::Null) })
        .timeout(15_000)
        .to_be(true);
    expect_no_errors();
}
