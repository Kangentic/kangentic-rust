//! The site shows a picture of a scene until the frame is ready, and then takes it away. Nothing may move at that moment.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use super::scene_boots::board;
use crate::expect::{expect, poll};
use crate::frame::{Demo, USUAL};
use crate::page::Open;
use crate::runner::File;
use crate::scenes::{fixture, id};
use crate::server::Reply;
use crate::terminals::{Place, replay, task_window, with_window};

pub const FILE: File = File::free(&[
    (
        "the frame a poster lifts onto > ready waits for the shipped faces, and a face that does not load is the error card",
        waits_for_the_fonts,
    ),
    (
        "the frame a poster lifts onto > every terminal keeps the grid and rect a whole ratio gives, at fractional ratios too",
        same_grid_at_each_scale,
    ),
    (
        "the frame a poster lifts onto > a looping frame reports ready on the moment the still paints, and runs from there",
        ready_at_the_opening,
    ),
    (
        "the frame a poster lifts onto > the recording between the held opening and the release reaches the terminal, though the release lands late",
        late_release,
    ),
])
.lasting(Duration::from_secs(30));

const STILL_BOARD: [(&str, &str); 3] = [("view", "board"), ("embed", "1"), ("still", "1")];

fn waits_for_the_fonts() {
    let demo = Demo::open();
    let has_come = Arc::new(AtomicBool::new(false));
    let comes = Arc::clone(&has_come);
    demo.server.answer(move |path| {
        if path.contains("/fonts/roboto-latin-500-") {
            std::thread::sleep(Duration::from_millis(1_500));
            comes.store(true, Ordering::Relaxed);
        }
        None
    });
    demo.goto_ready(&STILL_BOARD);
    assert!(has_come.load(Ordering::Relaxed), "ready before the font");
    let (loaded, used): (Vec<String>, String) = demo.page.read(
        "() => [
          [...new Set([...document.fonts].filter((face) => face.status === 'loaded').map((face) => face.family.replace(/\"/g, '')))].sort(),
          getComputedStyle(document.body).fontFamily,
        ]",
        Value::Null,
    );
    let own = ["Mono", "Sans", "Symbols"].map(|kind| format!("Kangentic Demo {kind}"));
    assert_eq!(loaded, own);
    let used = used.trim_start_matches('"');
    assert!(used.starts_with("Kangentic Demo Sans"), "{used}");

    // Else it would be drawn in a font of the visitor's computer.
    let broken = Demo::open();
    broken.server.answer(|path| {
        path.contains("/fonts/inconsolata-latin-400-")
            .then(Reply::not_there)
    });
    broken.goto(&STILL_BOARD);
    expect(&broken.error_card()).to_contain_text("Kangentic Demo Mono 400");
    expect(&broken.root())
        .not()
        .to_have_attribute("data-demo-ready", "1");
}

#[derive(Debug, Deserialize)]
struct Terminal {
    grid: (u32, u32),
    place: [f64; 4],
}

/// The grid of each terminal that can be seen, and where it is drawn. One is seen when nothing lies over it at one of 25 points.
const TERMINALS: &str = "() => [...document.querySelectorAll('.xterm')].flatMap((terminal) => {
  const parts = [0.1, 0.3, 0.5, 0.7, 0.9];
  const canvas = terminal.querySelector('.xterm-screen canvas');
  const letter = terminal.querySelector('.xterm-helper-textarea');
  if (!canvas || !letter || !terminal.checkVisibility({ opacityProperty: true, visibilityProperty: true })) return [];
  const { x, y, width, height } = canvas.getBoundingClientRect();
  const isOnTop = (across, down) => {
    const hit = document.elementFromPoint(x + width * across, y + height * down);
    return hit !== null && (terminal.contains(hit) || hit.contains(terminal));
  };
  if (!parts.some((down) => parts.some((across) => isOnTop(across, down)))) return [];
  const count = (side) => Math.round(parseFloat(canvas.style[side]) / parseFloat(letter.style[side]));
  const grid = [count('width'), count('height')];
  return width > 0 && height > 0 && grid.every((side) => side > 0) ? [{ grid, place: [x, y, width, height] }] : [];
})";

/// A letter is 12 pixels high, and some scales make 5.6 pixels of its width where others make 6. The pictures are taken with scrollbars, so
/// their room counts too.
fn same_grid_at_each_scale() {
    let terminals_at = |scale: f64| -> Vec<Terminal> {
        let demo = Demo::open_with(&Open {
            scale: Some(scale),
            without: &["--hide-scrollbars"],
            ..USUAL
        });
        demo.goto_ready(&STILL_BOARD);
        board(&demo);
        poll(|| demo.page.read(TERMINALS, Value::Null)).until(|all: &Vec<_>| !all.is_empty())
    };
    let whole = terminals_at(1.0);
    let grids = |all: &[Terminal]| -> Vec<(u32, u32)> { all.iter().map(|one| one.grid).collect() };
    assert_eq!(grids(&whole), [(206, 14)]);
    for scale in [1.25, 1.5, 1.75, 2.0] {
        let terminals = terminals_at(scale);
        assert_eq!(grids(&terminals), [(206, 14)], "at {scale}");
        for (now, before) in terminals[0].place.iter().zip(whole[0].place) {
            let has_moved = (now - before).abs() > 1.0;
            assert!(!has_moved, "at {scale}: {terminals:?} and {whole:?}");
        }
    }
}

/// Where a session is in its recording.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Clock {
    elapsed_ms: f64,
    opening_ms: f64,
    held: bool,
}

impl Clock {
    #[track_caller]
    fn read(demo: &Demo) -> Self {
        demo.page.read(
            "(session) => window.__demoSessionClock(session)",
            id("SESSION_MIDDLEWARE"),
        )
    }

    fn since_opening(&self) -> f64 {
        self.elapsed_ms - self.opening_ms
    }
}

/// Counted from the start of the page, it was already some seconds further when the picture went away.
fn ready_at_the_opening() {
    let demo = Demo::open();
    demo.goto_ready(&[("view", "board"), ("embed", "1"), ("loop", "1")]);
    let at_ready = Clock::read(&demo);
    assert!(!at_ready.held, "{at_ready:?}");
    assert!(at_ready.since_opening() < 1_000.0, "{at_ready:?}");
    poll(|| Clock::read(&demo).since_opening()).until(|time| *time > 1_500.0);
}

/// How late the clock is let go here.
const LATE: f64 = 300.0;

/// Takes the place of the listener for ready. It waits for the terminal, and then says that the frame was ready some time ago, as a
/// slow computer would.
const LETS_GO_LATE: &str = "window.__received = '';
let boot;
let isListening = false;
Object.defineProperty(window, '__demoBoot', {
  configurable: true,
  get: () => boot,
  set: (value) => {
    boot = value;
    const original = value.onReady;
    value.onReady = (callback) => original.call(value, () => {
      const letGo = () => {
        if (window.__demoReplayMode?.[session] !== 'bytes') { setTimeout(letGo, 20); return; }
        if (!isListening) {
          isListening = true;
          window.electronAPI.sessions.onData((id, data) => { if (id === session) window.__received += data; });
        }
        callback(Date.now() - late);
      };
      letGo();
    });
  },
});";

/// What the recording has between its opening and the moment of the release once never came. The window has just the grid of the
/// recording, because only then its bytes can be read.
fn late_release() {
    let session = id("SESSION_MIDDLEWARE");
    let demo = Demo::open();
    demo.page.add_init_script(&format!(
        "(() => {{ const session = {}; const late = {LATE}; {LETS_GO_LATE} }})();",
        json!(session)
    ));
    let place = Place {
        x: 0.18,
        y: 0.13,
        w: 0.64,
        h: 0.684,
    };
    let mut window = task_window(id("TASK_MIDDLEWARE"), "Extract auth middleware", place);
    window["fitToRecording"] = json!(session);
    let state = with_window(&window);
    demo.goto_ready(&[
        ("view", "task"),
        ("embed", "1"),
        ("loop", "1"),
        ("state", &state),
    ]);
    let clock = poll(|| Clock::read(&demo))
        .timeout(15_000)
        .until(|clock| !clock.held);
    assert_eq!(replay(&demo, session).mode.as_deref(), Some("bytes"));
    let recording = fixture("contoso-web-claude-middleware.json");
    let chunks = recording["stream"].as_array().expect("its chunks");
    let missed = clock.opening_ms..=clock.opening_ms + LATE;
    let wanted: String = chunks
        .iter()
        .filter(|chunk| {
            let time = chunk["t"].as_f64().expect("a time");
            time > clock.opening_ms && missed.contains(&time)
        })
        .filter_map(|chunk| chunk["data"].as_str())
        .collect();
    assert!(!wanted.is_empty(), "the recording has nothing there");
    let received = poll(|| -> String { demo.page.read("() => window.__received", Value::Null) })
        .timeout(10_000)
        .until(|received| received.len() >= wanted.len());
    assert!(received.starts_with(&wanted), "{received:?}\n{wanted:?}");
}
