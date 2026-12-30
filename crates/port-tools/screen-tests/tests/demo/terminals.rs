//! The terminals of a frame: how many columns each has, what is played into it, and how it fills its place.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::expect::poll;
use crate::frame::{Demo, encode_state};
use crate::scenes::id;

/// The columns of the recordings that were made for two windows side by side.
pub const TILED_COLUMNS: u32 = 115;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
pub struct Grid {
    pub cols: u32,
    pub rows: u32,
}

/// Every grid that the app told the core for this session. A terminal that is held at a grid goes on asking for its own, so the last one
/// is not the one it shows.
#[track_caller]
pub fn sent_grids(demo: &Demo, session: &str) -> Vec<Grid> {
    demo.page.read(
        "(session) => (window.electronAPI.sessions.__resizeCalls ?? [])
          .filter((call) => call.sessionId === session).map(({ cols, rows }) => ({ cols, rows }))",
        session,
    )
}

/// The last one of them.
#[track_caller]
pub fn mounted_grid(demo: &Demo, session: &str) -> Option<Grid> {
    sent_grids(demo, session).pop()
}

/// What fits into the place of the terminal at the usual type.
#[track_caller]
pub fn natural_grid(demo: &Demo, session: &str) -> Option<Grid> {
    demo.page.read(
        "(session) => window.__demoNaturalGeometry?.[session] ?? null",
        session,
    )
}

/// How a session gets into its terminal.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Replay {
    /// `bytes` is the recording as it is. `frames` are pictures of it, made for another grid.
    pub mode: Option<String>,
    /// The grid at which it is held with a smaller type.
    pub held: Option<Grid>,
}

#[track_caller]
pub fn replay(demo: &Demo, session: &str) -> Replay {
    demo.page.read(
        "(session) => ({
          mode: window.__demoReplayMode?.[session] ?? null,
          held: window.__demoHeldGrid?.[session] ?? null,
        })",
        session,
    )
}

/// The bytes of a recording name rows of its own grid, so on another one they would draw nonsense. Which way a terminal goes depends on
/// the fonts of the computer. So this looks at the one it took: a held terminal really has that grid, and bytes go only to a grid that
/// was recorded.
#[track_caller]
pub fn is_faithful(demo: &Demo, session: &str) -> Replay {
    let replay = poll(|| replay(demo, session))
        .timeout(15_000)
        .until(|replay| replay.mode.is_some());
    if let Some(held) = replay.held {
        poll(|| sent_grids(demo, session))
            .timeout(10_000)
            .until(|sent| sent.contains(&held));
    }
    if replay.mode.as_deref() == Some("bytes") {
        let recorded: Vec<Grid> = demo.page.read(
            "(session) => {
              const own = window.__demoRecordings?.sessions[session];
              return [own, own?.tiled].filter(Boolean).map(({ cols, rows }) => ({ cols, rows }));
            }",
            session,
        );
        let shown = replay.held.or_else(|| natural_grid(demo, session));
        let shown = shown.expect("the terminal has a grid");
        assert!(
            recorded.is_empty() || recorded.contains(&shown),
            "{session} got its bytes on {shown:?}, and was recorded on {recorded:?}"
        );
    }
    replay
}

/// The most that may stay empty beside and below the rows, in pixels. Whole cells always leave a little, and a held terminal twice. A
/// larger type has larger cells, so two of them are allowed too.
const MOST_BESIDE: u32 = 16;
const MOST_BELOW: u32 = 30;

/// The inset that the app draws around a terminal is wanted, so it does not count.
const EMPTY: &str = "([beside, below]) => {
  const all = [...document.querySelectorAll('.xterm')].flatMap((xterm) => {
    const viewport = xterm.querySelector('.xterm-viewport');
    const screen = xterm.querySelector('.xterm-screen');
    if (!xterm.parentElement || !viewport || !screen) return [];
    const place = xterm.parentElement.getBoundingClientRect();
    if (place.width === 0 || place.height === 0) return [];
    const style = getComputedStyle(xterm);
    const rows = screen.getBoundingClientRect();
    const pixels = (text) => parseFloat(text ?? '') || 0;
    const cell = xterm.querySelector('.xterm-helper-textarea')?.style;
    return [{
      right: Math.round(place.width - pixels(style.paddingLeft) - pixels(style.paddingRight) - (viewport.offsetWidth - viewport.clientWidth) - rows.width),
      below: Math.round(place.height - pixels(style.paddingTop) - pixels(style.paddingBottom) - rows.height),
      cellWidth: pixels(cell?.width),
      cellHeight: pixels(cell?.height),
    }];
  });
  if (all.length === 0) return ['there is no terminal'];
  return all.filter((one) => one.right > Math.max(beside, 2 * one.cellWidth) || one.below > Math.max(below, 2 * one.cellHeight));
}";

/// Every terminal of the page fills its place. A held one takes its type a moment after it is there.
#[track_caller]
pub fn fill_their_places(demo: &Demo) {
    poll(|| demo.page.evaluate_with(EMPTY, [MOST_BESIDE, MOST_BELOW]))
        .timeout(15_000)
        .to_be(json!([]));
}

/// How many letters come for a session in this time. With a count it stops as soon as there are so many.
#[track_caller]
pub fn streamed_bytes(demo: &Demo, session: &str, time: u64, enough: Option<u64>) -> u64 {
    demo.page.read(
        "({ session, time, enough }) => new Promise((resolve) => {
          let count = 0;
          const end = () => { stop(); clearTimeout(ceiling); resolve(count); };
          const stop = window.electronAPI.sessions.onData((id, data) => {
            if (id === session) count += data.length;
            if (enough !== null && count >= enough) end();
          });
          const ceiling = setTimeout(end, time);
        })",
        json!({ "session": session, "time": time, "enough": enough }),
    )
}

/// Keeps from now on which sessions get text. Those that run already are left out, because they paint whenever they like.
#[track_caller]
pub fn note_new_streams(demo: &Demo) {
    demo.page.evaluate(
        "() => {
          const old = new Set((window.__mockMonitorRows ?? []).map((row) => row.sessionId));
          const start = performance.now();
          window.__newStream = null;
          window.electronAPI.sessions.onData((id, data) => {
            if (data && !old.has(id)) window.__newStream ??= [id, performance.now() - start];
          });
        }",
    );
}

/// The first of them. The limit counts from `note_new_streams`, whatever the case did since.
#[track_caller]
pub fn first_new_stream(demo: &Demo, limit: u32) -> String {
    let first = poll(|| -> Option<(String, f64)> {
        demo.page.read("() => window.__newStream", Value::Null)
    })
    .timeout(limit.into())
    .until(Option::is_some);
    let (session, time) = first.expect("a session that got text");
    assert!(
        time <= f64::from(limit),
        "{session} got its text only after {time} ms"
    );
    session
}

/// The cells of each row of a painted frame. A frame stands between two marks that switch the wrapping of rows off and on. A new row
/// begins with a line break, or with a jump to the first column of a row.
pub fn frame_row_widths(frame: &str) -> Option<Vec<u32>> {
    let start = frame.find("\u{1b}[?7l")? + 5;
    let end = frame.rfind("\u{1b}[?7h")?;
    let mut rows: Vec<&str> = Vec::new();
    for line in frame.get(start..end)?.split("\r\n") {
        let mut from = 0;
        for (at, _) in line.match_indices("\u{1b}[") {
            if at < from {
                continue;
            }
            let rest = &line[at + 2..];
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            if digits > 0 && rest[digits..].starts_with(";1H") {
                rows.push(&line[from..at]);
                from = at + 2 + digits + 3;
            }
        }
        rows.push(&line[from..]);
    }
    // Nothing stands before the jump with which a picture begins, or in one without rows.
    let first = usize::from(rows[0].is_empty());
    Some(rows[first..].iter().map(|row| cells(row)).collect())
}

/// A window's place, as parts of the frame.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct Place {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Where a window opens when nobody has moved it.
pub const USUAL_PLACE: Place = Place {
    x: 0.21,
    y: 0.15,
    w: 0.58,
    h: 0.7,
};

/// One window of a task at this place.
pub fn task_window(task: &str, title: &str, place: Place) -> Value {
    json!({
        "taskId": task,
        "kind": "task-detail",
        "title": title,
        "geometry": place,
        "restoreGeometry": null,
        "state": "floating",
    })
}

/// The first project with this window alone, as `state=` takes it.
pub fn with_window(window: &Value) -> String {
    let workspace = json!({
        "version": 1,
        "windows": [window],
        "tileTree": null,
        "tileTreeRect": { "x": 0, "y": 0, "w": 1, "h": 1 },
        "focusedTaskId": window["taskId"],
    });
    let by_project = json!({ id("PROJECT_CONTOSO"): workspace });
    encode_state(&json!({ "config": { "workspaceByProject": by_project } }))
}

pub fn window_at(task: &str, title: &str, place: Place) -> String {
    with_window(&task_window(task, title, place))
}

/// The letters alone. A picture moves its cursor over a space, so two words are one here.
pub fn plain(text: &str) -> String {
    let mut parts = text.split('\u{1b}');
    let mut plain = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let rest = if let Some(command) = part.strip_prefix('[') {
            // Its numbers end at the letter that says what it does.
            command.split_once(|letter: char| letter.is_ascii_alphabetic() || letter == '~')
        } else if let Some(title) = part.strip_prefix(']') {
            // It ends at a bell, or at the next mark, whose sign is taken off below.
            title.split_once('\u{7}')
        } else {
            part.split_at_checked(1)
        };
        plain.push_str(rest.map_or("", |(_, letters)| letters));
    }
    plain
}

/// The letters of a row, and the cells over which its cursor jumps. The recordings here have no wide letters.
fn cells(row: &str) -> u32 {
    let mut count = 0;
    let mut letters = row.chars();
    while let Some(letter) = letters.next() {
        if letter != '\u{1b}' {
            count += 1;
            continue;
        }
        // After the bracket come the numbers, and then one letter that says what it does.
        letters.next();
        let mut number = String::new();
        for part in letters.by_ref() {
            if part.is_ascii_alphabetic() {
                if part == 'C' {
                    count += number.parse().unwrap_or(1);
                }
                break;
            }
            number.push(part);
        }
    }
    count
}

/// None of this needs a build or a browser.
pub fn prove() {
    assert_eq!(cells("ab c"), 4);
    assert_eq!(cells("\u{1b}[1;31ma\u{1b}[3Cb\u{1b}[C\u{1b}[0m"), 6);
    let text = "a\u{1b}[1;31mb\u{1b}[?25lc\u{1b}]0;title\u{7}d\u{1b}]8;;link\u{1b}\\e\u{1b}[3~f";
    assert_eq!(plain(text), "abcdef");
    let frame = "before\u{1b}[?7lab\r\n\u{1b}[2Cc\u{1b}[?7hafter";
    assert_eq!(frame_row_widths(frame), Some(vec![2, 3]));
    assert_eq!(frame_row_widths("ab\r\nc"), None);
    let without_rows = "\u{1b}[?7l\u{1b}[?7h";
    assert_eq!(frame_row_widths(without_rows), Some(Vec::new()));
    let empty_row = "\u{1b}[?7lab\r\n\u{1b}[3;1Hc\u{1b}[?7h";
    assert_eq!(frame_row_widths(empty_row), Some(vec![2, 0, 1]));
    let in_place = "\u{1b}[?7l\u{1b}[1;1Habc\u{1b}[12;1H\u{1b}[4Cd\u{1b}[?7h";
    assert_eq!(frame_row_widths(in_place), Some(vec![3, 5]));
    let none: Replay = serde_json::from_value(json!({ "mode": Value::Null, "held": Value::Null }))
        .expect("a session that nobody plays");
    assert_eq!(none.mode, None);
}
