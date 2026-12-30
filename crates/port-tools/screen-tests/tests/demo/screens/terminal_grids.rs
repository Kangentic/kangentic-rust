//! A terminal fills its place at each scale of the display, and gets the bytes of a recording only on the grid of the recording.
//!
//! The width of a letter depends on the fonts of a computer and on the scale. So no window has the same columns everywhere, and these ask
//! what the terminal really has.
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::scene_boots::{board, task};
use crate::expect::{expect, poll};
use crate::frame::{Demo, Requests, USUAL, encode_state, expect_no_errors};
use crate::locator::Find;
use crate::page::Open;
use crate::runner::{File, MadeCase};
use crate::scenes::id;
use crate::steps::set_timeout;
use crate::terminals::{
    Grid, fill_their_places, frame_row_widths, is_faithful, mounted_grid, natural_grid, replay,
    sent_grids, streamed_bytes,
};

pub const FILE: File = File::made(cases).lasting(Duration::from_secs(120));

/// The grid of the recordings that were made for one window with Claude in it.
const RECORDED: Grid = Grid {
    cols: 154,
    rows: 37,
};

/// Every scene with a terminal in it.
const WITH_TERMINALS: [&str; 11] = [
    "task",
    "windows-tiled",
    "browser",
    "browser-annotations",
    "changes",
    "command-terminal",
    "command-terminal-tiled",
    "board",
    "task-mcp",
    "terminal-find",
    "ssh-remote-project",
];

/// A desktop browser keeps room for its scrollbars. The others here hide them.
const WITH_SCROLLBARS: Open = Open {
    without: &["--hide-scrollbars"],
    ..USUAL
};

fn cases() -> Vec<MadeCase> {
    let mut cases = vec![MadeCase::new(
        "the tiled task windows take each session's tiled recording, fill their panes, on the session's own clock",
        tiled_windows,
    )];
    for scale in [1.0, 1.25, 2.0] {
        cases.push(MadeCase::new(
            format!(
                "a floating terminal window fits its recording's columns at device scale {scale}"
            ),
            move || fitted_windows(scale),
        ));
    }
    for (scale, still) in [(1.0, false), (1.25, false), (2.0, false), (2.0, true)] {
        let as_still = if still { ", as a still" } else { "" };
        cases.push(MadeCase::new(
            format!("every terminal scene fills its panes at device scale {scale}{as_still}"),
            move || filled(scale, still),
        ));
    }
    let more: [(&str, fn()); 7] = [
        (
            "a card opened on a desktop browser at 100 percent replays its terminal on the grid the terminal has",
            opened_with_scrollbars,
        ),
        (
            "a window one column short of its recording plays frames at its own grid rather than holding",
            one_column_short,
        ),
        (
            "a floating terminal window fits its recording with the scrollbar gutter a desktop browser reserves",
            fitted_with_scrollbars,
        ),
        (
            "a held terminal reporting its conformed grid is not a resize, so a finished session stays silent",
            held_and_silent,
        ),
        (
            "a display that fits another grid replays the task window on the grid it shows, and the session keeps streaming",
            another_grid,
        ),
        (
            "the site's take-control dialog at a 1440 by 900 display fills the task window",
            small_dialog,
        ),
        (
            "the board's bottom panel is live, where no grid could ever fit a recording",
            bottom_panel,
        ),
    ];
    cases.extend(more.map(|(name, test)| MadeCase::new(name, test)));
    cases
}

/// Whether a recording of this name was asked for: the one for two windows side by side, or the usual one.
fn has_asked(asked: &Requests, name: &str, tiled: bool) -> bool {
    let all = asked.containing(&format!("/recordings/{name}-"));
    all.iter()
        .any(|address| address.contains("-tiled-") == tiled)
}

#[track_caller]
fn is_working(demo: &Demo, session: &str) {
    let row = demo.monitor_row(session);
    assert_eq!(row["activity"], "thinking", "{session}");
}

/// The recording for two windows is another run with its own length. The clock stays that of the usual one, so a session does not end when
/// its window opens. Both are asked for that before anything else, because one of them has only 25 seconds left.
fn tiled_windows() {
    let demo = Demo::open();
    let asked = demo.requests();
    demo.goto_ready(&[("view", "windows-tiled"), ("embed", "1")]);
    let both = [
        (id("SESSION_MIDDLEWARE"), "contoso-web-claude-middleware"),
        (id("SESSION_API_CLIENT"), "contoso-web-claude-api-client"),
    ];
    for (session, _) in both {
        is_working(&demo, session);
    }
    for (session, name) in both {
        poll(|| sent_grids(&demo, session).len())
            .timeout(10_000)
            .until(|count| *count > 0);
        is_faithful(&demo, session);
        poll(|| has_asked(&asked, name, true))
            .timeout(15_000)
            .to_be(true);
        assert!(!has_asked(&asked, name, false), "{name} was loaded too");
    }
    fill_their_places(&demo);
    expect_no_errors();
}

/// A window that is made as wide as its recording, with the visitor's own letters.
struct Fitted {
    view: &'static str,
    session: &'static str,
    recording: &'static str,
    grid: Grid,
}

fn fitted() -> [Fitted; 4] {
    let middleware = id("SESSION_MIDDLEWARE");
    let make = |view, session, recording, cols| Fitted {
        view,
        session,
        recording,
        grid: Grid { cols, ..RECORDED },
    };
    [
        make("task", middleware, "contoso-web-claude-middleware", 154),
        make(
            "command-terminal",
            id("SESSION_CONTOSO_TERMINAL"),
            "contoso-web-claude-terminal",
            154,
        ),
        make(
            "terminal-find",
            middleware,
            "contoso-web-claude-middleware",
            154,
        ),
        // Recorded narrower, so that the window leaves the first two columns free.
        make(
            "ssh-remote-project",
            id("SESSION_REDIS_EXPIRE"),
            "redis-claude-pin-expire",
            110,
        ),
    ]
}

/// The columns are waited for, because a terminal tells one size before its window has its own.
#[track_caller]
fn has_its_recording(demo: &Demo, scene: &Fitted) {
    let asked = demo.requests();
    demo.goto_ready(&[("view", scene.view), ("embed", "1")]);
    has_columns(demo, scene.session, scene.grid.cols);
    poll(|| has_asked(&asked, scene.recording, false))
        .timeout(15_000)
        .to_be(true);
    is_faithful(demo, scene.session);
}

/// These columns, and at least the rows of a recording.
#[track_caller]
fn has_columns(demo: &Demo, session: &str, columns: u32) {
    let grid = poll(|| natural_grid(demo, session))
        .timeout(10_000)
        .until(|grid| grid.is_some_and(|grid| grid.cols == columns));
    let rows = grid.map_or(0, |grid| grid.rows);
    assert!(rows >= RECORDED.rows, "it has {rows} rows");
}

/// At a fixed part of the frame the window was too wide with one font and too narrow with another. Each scale rounds a letter to other
/// pixels, which no fixed part can follow.
fn fitted_windows(scale: f64) {
    for scene in fitted() {
        let demo = Demo::open_with(&Open {
            scale: Some(scale),
            ..USUAL
        });
        has_its_recording(&demo, &scene);
        fill_their_places(&demo);
    }
    expect_no_errors();
}

/// The posters are stills at twice the scale, so those are looked at too.
fn filled(scale: f64, still: bool) {
    set_timeout(180_000);
    for view in WITH_TERMINALS {
        let demo = Demo::open_with(&Open {
            scale: Some(scale),
            ..USUAL
        });
        let wishes = [("view", view), ("embed", "1"), ("still", "1")];
        demo.goto_ready(if still { &wishes } else { &wishes[..2] });
        fill_their_places(&demo);
    }
    expect_no_errors();
}

/// The room for the scrollbar leaves the usual window one column short of a recording. Once it was held anyway, and could not be. Then
/// every row wrapped into an empty one.
fn opened_with_scrollbars() {
    for (task, session) in [
        (id("TASK_RATE_LIMIT"), id("SESSION_RATE_LIMIT")),
        (id("TASK_MIDDLEWARE"), id("SESSION_MIDDLEWARE")),
    ] {
        let demo = Demo::open_with(&WITH_SCROLLBARS);
        demo.goto_ready(&[("view", "board"), ("embed", "1")]);
        let card = format!("[data-task-id=\"{task}\"]");
        demo.page.locator(&card).first().click();
        let terminal = "[data-testid^=\"window-frame-\"] .xterm-screen";
        expect(&demo.page.locator(terminal))
            .timeout(15_000)
            .to_be_visible();
        is_faithful(&demo, session);
        fill_their_places(&demo);
    }
    expect_no_errors();
}

/// A window's place, as parts of the frame.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
struct Place {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// Where a window opens when nobody has moved it.
const USUAL_PLACE: Place = Place {
    x: 0.21,
    y: 0.15,
    w: 0.58,
    h: 0.7,
};

/// One window of a task at this place, as `state=` takes it.
fn window_at(task: &str, title: &str, place: Place) -> String {
    let window = json!({
        "taskId": task,
        "kind": "task-detail",
        "title": title,
        "geometry": place,
        "restoreGeometry": null,
        "state": "floating",
    });
    let workspace = json!({
        "version": 1,
        "windows": [window],
        "tileTree": null,
        "tileTreeRect": { "x": 0, "y": 0, "w": 1, "h": 1 },
        "focusedTaskId": task,
    });
    let by_project = json!({ id("PROJECT_CONTOSO"): workspace });
    encode_state(&json!({ "config": { "workspaceByProject": by_project } }))
}

/// A usual window is one short on one font alone. So this takes the fitted one and makes it a letter narrower, which is one short on any.
/// A smaller type is not worth one column.
fn one_column_short() {
    let demo = Demo::open();
    let [fitted, ..] = fitted();
    has_its_recording(&demo, &fitted);
    let task = id("TASK_MIDDLEWARE");
    let (place, width): (Place, f64) = demo.page.read(
        "async ({ project, task }) => {
          const { workspaceByProject } = await window.electronAPI.config.getGlobal();
          const own = workspaceByProject[project].windows.find((window) => window.taskId === task);
          const screen = document.querySelector('[data-testid=\"task-detail-dialog\"] .xterm-screen');
          return [own.geometry, screen.getBoundingClientRect().width];
        }",
        json!({ "project": id("PROJECT_CONTOSO"), "task": task }),
    );
    let letter = width / f64::from(RECORDED.cols);
    let narrower = place.w - letter / 1600.0;
    let place = Place {
        x: (1.0 - narrower) / 2.0,
        w: narrower,
        ..place
    };
    drop(demo);

    let demo = Demo::open();
    let state = window_at(task, "Extract auth middleware", place);
    demo.goto_ready(&[("view", "task"), ("embed", "1"), ("state", &state)]);
    let session = id("SESSION_MIDDLEWARE");
    has_columns(&demo, session, RECORDED.cols - 1);
    poll(|| replay(&demo, session))
        .timeout(15_000)
        .until(|replay| replay.mode.as_deref() == Some("frames") && replay.held.is_none());
    expect_no_errors();
}

fn fitted_with_scrollbars() {
    let demo = Demo::open_with(&WITH_SCROLLBARS);
    let [fitted, ..] = fitted();
    has_its_recording(&demo, &fitted);
    // Else the browser would have kept no room, and this would be the case above once more.
    let room: f64 = demo.page.read(
        "() => {
          const viewport = document.querySelector('[data-testid=\"task-detail-dialog\"] .xterm-viewport');
          return viewport.offsetWidth - viewport.clientWidth;
        }",
        Value::Null,
    );
    assert!(room > 0.0, "the browser keeps no room for a scrollbar");
    expect_no_errors();
}

/// A held terminal tells the core its new grid. That is no visitor who moves the window, and a session at its end would get a whole
/// picture for it. The window has a width at which every font is held.
fn held_and_silent() {
    let demo = Demo::open_with(&Open {
        size: Some((1233, 771)),
        ..USUAL
    });
    let session = id("SESSION_RATE_LIMIT");
    let place = Place {
        x: 0.16,
        y: 0.15,
        w: 0.68,
        h: 0.7,
    };
    let state = window_at(id("TASK_RATE_LIMIT"), "Add rate limiting", place);
    demo.goto_ready(&[
        ("view", "task"),
        ("embed", "1"),
        ("loop", "1"),
        ("state", &state),
    ]);
    expect(&demo.page.get_by_test_id("task-title-text")).to_have_text("Add rate limiting");
    let replay = is_faithful(&demo, session);
    assert!(replay.held.is_some(), "the window is not held");
    let first = sent_grids(&demo, session)[0];
    assert!(first.cols < RECORDED.cols, "{first:?}");
    fill_their_places(&demo);
    assert_eq!(streamed_bytes(&demo, session, 15_000, None), 0);
    expect_no_errors();
}

/// Its bytes arrive, and the Monitor's lines change with them.
#[track_caller]
fn goes_on(demo: &Demo, session: &str) {
    assert!(streamed_bytes(demo, session, 30_000, Some(1)) > 0);
    is_working(demo, session);
}

/// The window has fewer columns than the recording. It is held, or gets the narrower recording, and goes on working either way.
fn another_grid() {
    let demo = Demo::open_with(&Open {
        scale: Some(1.25),
        ..USUAL
    });
    let state = window_at(
        id("TASK_MIDDLEWARE"),
        "Extract auth middleware",
        USUAL_PLACE,
    );
    demo.goto_ready(&[
        ("view", "task"),
        ("embed", "1"),
        ("loop", "1"),
        ("state", &state),
    ]);
    task(&demo);
    let session = id("SESSION_MIDDLEWARE");
    let first = first_grid(&demo, session);
    assert!(first.cols < RECORDED.cols, "{first:?}");
    is_faithful(&demo, session);
    fill_their_places(&demo);
    goes_on(&demo, session);
    let peek = || demo.monitor_row(session)["outputPeek"].clone();
    let before = peek();
    poll(peek).timeout(30_000).until(|now| *now != before);
    is_working(&demo, session);
    expect_no_errors();
}

#[track_caller]
fn first_grid(demo: &Demo, session: &str) -> Grid {
    let sent = poll(|| sent_grids(demo, session))
        .timeout(10_000)
        .until(|sent| !sent.is_empty());
    sent[0]
}

/// The website gives its dialog this size on such a display.
fn small_dialog() {
    let demo = Demo::open_with(&Open {
        size: Some((1233, 771)),
        ..USUAL
    });
    demo.goto_ready(&[("view", "task"), ("embed", "1")]);
    task(&demo);
    let session = id("SESSION_MIDDLEWARE");
    let first = first_grid(&demo, session);
    assert!(
        f64::from(first.cols) < f64::from(RECORDED.cols) * 0.9,
        "{first:?}"
    );
    assert_eq!(is_faithful(&demo, session).mode.as_deref(), Some("frames"));
    fill_their_places(&demo);
    goes_on(&demo, session);
    expect_no_errors();
}

/// The panel has some 14 rows and the recording has 37, so no type is small enough. Each picture is cut to the panel: a row that is too
/// wide would wrap and push all others down.
fn bottom_panel() {
    let demo = Demo::open();
    demo.goto_ready(&[("view", "board"), ("embed", "1")]);
    board(&demo);
    let session = id("SESSION_MIDDLEWARE");
    let grid = mounted_grid(&demo, session).expect("the terminal is there");
    assert!(grid.rows > 0);
    assert!(
        f64::from(grid.rows) / f64::from(RECORDED.rows) < 0.6,
        "{grid:?} could be held"
    );
    assert!(!sent_grids(&demo, session).contains(&RECORDED));
    let heard: Vec<String> = demo.page.read(
        "(session) => new Promise((resolve) => {
          const heard = [];
          const stop = window.electronAPI.sessions.onData((id, data) => { if (id === session) heard.push(data); });
          setTimeout(() => { stop(); resolve(heard); }, 8_000);
        })",
        session,
    );
    let pictures: Vec<Vec<u32>> = heard
        .iter()
        .filter_map(|data| frame_row_widths(data))
        .collect();
    assert!(!pictures.is_empty(), "nothing was painted");
    for rows in pictures {
        assert!(!rows.is_empty());
        let widest = rows.into_iter().max().unwrap_or_default();
        assert!(widest <= grid.cols, "a row of {widest} in {grid:?}");
    }
    is_working(&demo, session);
    expect_no_errors();
}
