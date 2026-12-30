//! What the screen shows while the layout of terminals changes, frame by frame.
//!
//! A terminal that gets another size keeps its last frame until its agent has drawn a new one. So the screen shows the picture from before,
//! then the new layout with each terminal as it was, then the new frames, and nothing else in between.
//!
//! The frames are those that the browser itself drew. A screenshot would make one more, and never see a frame between two others.
mod proof;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use kangentic_browser_page::{Area, EVENTS_LOST};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::steps::from_script;

pub use proof::prove;

/// What the element around a terminal has while the terminal holds its last frame.
const HOLD: &str = "data-terminal-frame-hold";
const WATCH: &str = include_str!("layout_change/watch.js");
const PICTURES: &str = include_str!("layout_change/pictures.js");

/// How wide the pictures are that are compared. So small, the edges of the letters no longer count, and the layout does.
const WIDTH: usize = 240;
/// Below this mean difference two pictures are the same. A frozen terminal is drawn as a picture, whose letters differ from those of the live
/// one by about 0.1 on average.
const NOISE: f64 = 0.5;
/// What a layout may take on a busy computer until the terminals hold, and until they have drawn.
const LANDING: u64 = 10_000;

/// Waits until no terminal holds its frame any longer.
#[track_caller]
pub fn expect_no_frame_hold(page: &Page, limit: u64) {
    let holding = page.locator(&format!("[{HOLD}]"));
    expect(&holding).timeout(limit).to_have_count(0);
}

/// A line of the log that the page keeps about its terminals.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalEvent {
    pub ts: i64,
    pub session_id: Option<String>,
    pub event: String,
    #[serde(default)]
    pub detail: Value,
}

/// The lines with one of these names since a time of `app::page_now`, the oldest first. The page keeps the last 300, so read them soon.
#[track_caller]
pub fn read_terminal_trace(page: &Page, since: i64, events: &[&str]) -> Vec<TerminalEvent> {
    page.read(
        "({ since, events }) => window.__kangenticTerminalTrace()
          .filter((one) => one.ts >= since && events.includes(one.event))",
        json!({ "since": since, "events": events }),
    )
}

/// No terminal had to be let go by one of the ways out for when something is stuck. They would hide that the usual way is broken.
#[track_caller]
pub fn expect_no_frame_hold_recovery(page: &Page, since: i64) {
    let reasons: Vec<String> = read_terminal_trace(page, since, &["frame-hold-dropped"])
        .iter()
        .filter_map(|event| event.detail["reason"].as_str())
        .filter(|reason| ["watchdog", "send-failed", "finish-failed"].contains(reason))
        .map(str::to_owned)
        .collect();
    assert_eq!(reasons, [""; 0]);
}

/// Whether somebody is still pulling at an edge, by what the page knows. No terminal takes another size until that is over.
#[track_caller]
pub fn is_manager_resize_gate_open(page: &Page) -> bool {
    page.read(
        "() => window.__kangenticTestModules.managerResizeGate.isManagerResizeInProgress()",
        Value::Null,
    )
}

pub struct Frame {
    /// In seconds, by the clock of this computer.
    pub at: f64,
    /// One byte for each point, from black to white.
    pub picture: Vec<u8>,
    /// Whether a terminal held its frame when this one was painted.
    pub is_holding: bool,
}

/// What the screen showed around a change. The times are seconds by the clock of this computer.
pub struct Recording {
    pub frames: Vec<Frame>,
    pub acted_at: f64,
    /// When the first terminal held its frame, and when the last one had drawn.
    pub held_at: f64,
    pub drawn_at: f64,
    /// What the pictures show of the page.
    pub scope: Area,
}

/// A frame as the browser sends it.
struct Taken {
    at: f64,
    image: String,
}

#[derive(Deserialize)]
struct Decoded {
    brightness: f64,
    picture: String,
}

#[derive(Deserialize)]
struct Times {
    held: Option<f64>,
    drawn: Option<f64>,
}

fn seconds() -> f64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.expect("the clock is right").as_secs_f64()
}

/// Says that it is over when it goes away, also when a case fails in the middle.
struct Over<'a>(&'a AtomicBool);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Records what is seen of `scope` while `act` changes the layout. Before it, hide the cursor of the terminals, fill them with text and turn
/// animations off, so that nothing but the change can move.
#[track_caller]
pub fn record_layout_change(page: &Page, scope: &str, act: impl FnOnce()) -> Recording {
    let area = page.locator(scope).bounding_box();
    page.evaluate_with(WATCH, json!({ "selector": scope, "hold": HOLD }));

    let (sender, frames) = channel::<Value>();
    page.engine()
        .on_event(&["Page.screencastFrame"], move |name, event| {
            let event = if name == EVENTS_LOST {
                Value::Null
            } else {
                event.clone()
            };
            // Nobody is there to hear it once the recording is over.
            let _ = sender.send(event);
        });
    let taken: Mutex<Vec<Taken>> = Mutex::default();
    let count = || taken.lock().unwrap_or_else(PoisonError::into_inner).len();
    let is_over = AtomicBool::new(false);
    let engine = page.engine().clone();
    let acted_at = std::thread::scope(|threads| {
        let over = Over(&is_over);
        let (is_over, taken) = (&is_over, &taken);
        // The browser sends the next frame only when it hears that this one has arrived, and a listener must not ask it anything.
        threads.spawn(move || {
            loop {
                // What was sent before the end is still taken, so this asks before it waits.
                let is_last = is_over.load(Ordering::Relaxed);
                let event = match frames.recv_timeout(Duration::from_millis(20)) {
                    Ok(event) => event,
                    Err(RecvTimeoutError::Timeout) if !is_last => continue,
                    Err(_) => break,
                };
                taken
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(Taken {
                        at: event["metadata"]["timestamp"].as_f64().unwrap_or_default(),
                        image: event["data"].as_str().unwrap_or_default().to_owned(),
                    });
                let heard = json!({ "sessionId": event["sessionId"] });
                // The page can go away while its last frames arrive.
                let _ = engine.send("Page.screencastFrameAck", heard);
            }
        });
        page.send(
            "Page.startScreencast",
            json!({ "format": "jpeg", "quality": 80, "maxWidth": 960, "maxHeight": 960, "everyNthFrame": 1 }),
        );
        // All is measured from the last frame before the change, so there has to be one.
        poll(count).timeout(LANDING).until(|count| *count > 0);
        std::thread::sleep(Duration::from_millis(250));
        let acted_at = seconds();
        act();
        poll(|| times(page).held)
            .timeout(LANDING)
            .until(Option::is_some);
        poll(|| times(page).drawn)
            .timeout(LANDING)
            .until(Option::is_some);
        // That the page has drawn does not mean that the frame has arrived. The gray of the marker shows which one was painted after it.
        let mut looked_at = 0;
        poll(|| {
            let fresh: Vec<String> = taken
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .skip(looked_at)
                .map(|frame| frame.image.clone())
                .collect();
            looked_at += fresh.len();
            let told: Vec<Decoded> = page.read(PICTURES, json!({ "images": fresh }));
            told.iter()
                .any(|frame| (35.0..120.0).contains(&frame.brightness))
        })
        .timeout(LANDING)
        .pauses(&[100, 250])
        .until(|is_drawn| *is_drawn);
        // Long enough to catch a picture that comes back.
        std::thread::sleep(Duration::from_millis(400));
        page.send("Page.stopScreencast", json!({}));
        drop(over);
        acted_at
    });

    let mut taken = taken.into_inner().unwrap_or_else(PoisonError::into_inner);
    // No claim about the app, so it is not counted as one.
    if taken.iter().any(|frame| frame.image.is_empty()) {
        panic!("frames were lost, so nobody knows what the screen showed");
    }
    // On a busy computer a frame can arrive after one that was painted later.
    taken.sort_by(|one, other| one.at.total_cmp(&other.at));
    let images: Vec<&str> = taken.iter().map(|frame| frame.image.as_str()).collect();
    let region = json!({ "x": area.x, "y": area.y, "width": area.width, "height": area.height });
    let decoded: Vec<Decoded> = page.read(
        PICTURES,
        json!({ "images": images, "region": region, "width": WIDTH }),
    );
    let Times { held, drawn } = times(page);
    page.evaluate(
        "() => document.querySelectorAll('[data-testid^=\"layout-change-\"]').forEach((one) => one.remove())",
    );
    // The page lives on another day than this computer.
    let shift: f64 = from_script("PORT_SPEC_DATE_SHIFT")
        .parse()
        .expect("the shift of the date is a number");
    let here = |at: Option<f64>| (at.expect("a terminal held and drew") - shift) / 1000.0;
    Recording {
        frames: taken
            .iter()
            .zip(decoded)
            .map(|(frame, decoded)| Frame {
                at: frame.at,
                picture: BASE64_STANDARD
                    .decode(decoded.picture)
                    .expect("a picture in base64"),
                is_holding: decoded.brightness > 128.0,
            })
            .collect(),
        acted_at,
        held_at: here(held),
        drawn_at: here(drawn),
        scope: area,
    }
}

#[track_caller]
fn times(page: &Page) -> Times {
    page.read("() => window.__layoutChangeTimes", Value::Null)
}

/// The part of the points that differ so much that one sees it.
pub fn picture_change(first: &[u8], second: &[u8]) -> f64 {
    let changed = first
        .iter()
        .zip(second)
        .filter(|(one, other)| one.abs_diff(**other) > 24)
        .count();
    changed as f64 / first.len().max(1) as f64
}

/// The mean difference, from 0 to 255.
pub fn picture_distance(first: &[u8], second: &[u8]) -> f64 {
    let total: f64 = first
        .iter()
        .zip(second)
        .map(|(one, other)| f64::from(one.abs_diff(*other)))
        .sum();
    total / first.len().max(1) as f64
}

impl Recording {
    /// The different pictures that were seen, in their order, as places in `frames`. The first one is from before the change.
    ///
    /// Two are the same by both measures, and each is taken against the whole change. The count sees a small change in high contrast, and
    /// the mean sees a blend, which moves most points by less than the count looks at.
    #[track_caller]
    pub fn stages(&self) -> Vec<usize> {
        let frames = &self.frames;
        let before = frames.iter().rposition(|frame| frame.at < self.acted_at);
        let before = before.expect("a frame from before the change");
        let last = &frames[frames.len() - 1].picture;
        let count = picture_change(&frames[before].picture, last);
        let mean = picture_distance(&frames[before].picture, last);
        let is_same = |first: &[u8], second: &[u8]| {
            picture_change(first, second) < count / 8.0
                && picture_distance(first, second) < NOISE.max(mean / 8.0)
        };
        let mut stages = vec![before];
        for place in before + 1..frames.len() {
            let seen = stages[stages.len() - 1];
            if !is_same(&frames[seen].picture, &frames[place].picture) {
                stages.push(place);
            }
        }
        stages
    }

    /// The frames that were painted while a terminal held its own, as places in `frames`. A busy computer can paint none, and then nobody
    /// knows what the hold looked like. What only such a frame can show is looked at only when there is one.
    pub fn held_frames(&self) -> Vec<usize> {
        (0..self.frames.len())
            .filter(|place| {
                let frame = &self.frames[*place];
                frame.at >= self.acted_at && frame.is_holding
            })
            .collect()
    }

    /// For the words of a failure.
    #[track_caller]
    pub fn told(&self) -> String {
        let after = |at: f64| format!("{:.0} ms", (at - self.acted_at) * 1000.0);
        let stages: Vec<String> = self
            .stages()
            .into_iter()
            .map(|place| {
                let frame = &self.frames[place];
                let holding = if frame.is_holding { " (holding)" } else { "" };
                format!("{}{holding}", after(frame.at))
            })
            .collect();
        format!(
            "stages at {}; held at {}, drawn at {}, {} frames, {} painted during the hold",
            stages.join(", "),
            after(self.held_at),
            after(self.drawn_at),
            self.frames.len(),
            self.held_frames().len()
        )
    }

    /// How many points of a picture inside this part of the page are so bright that they are text. Over the ground of a terminal, near 11, a
    /// line of text comes out at 30 to 60.
    pub fn bright_points(&self, picture: &[u8], part: Area) -> usize {
        let scale = WIDTH as f64 / self.scope.width;
        let height = picture.len() / WIDTH;
        let across = |x: f64| ((x - self.scope.x) * scale).max(0.0);
        let down = |y: f64| ((y - self.scope.y) * scale).max(0.0);
        let columns =
            across(part.x).floor() as usize..(across(part.right()).ceil() as usize).min(WIDTH);
        let rows = down(part.y).floor() as usize..(down(part.bottom()).ceil() as usize).min(height);
        rows.flat_map(|row| columns.clone().map(move |column| row * WIDTH + column))
            .filter(|place| picture[*place] > 28)
            .count()
    }

    /// The layout changes at once with each terminal as it was, and then each terminal draws its new frame in one go. Nothing is drawn in
    /// between, nothing is blended and nothing comes back. `terminals` is how many get another size, because each may draw in a frame of
    /// its own.
    #[track_caller]
    pub fn expect_hold_then_draw(&self, terminals: usize) {
        let stages = self.stages();
        let told = self.told();
        let picture = |place: usize| &self.frames[place].picture;
        let last = stages[stages.len() - 1];
        assert!(
            picture_change(picture(stages[0]), picture(last)) > 0.001,
            "{told}"
        );
        assert!(stages.len() >= 2, "{told}");
        // Else the layout itself was held back until the terminals had drawn. Without a frame from the hold each place is early enough, and
        // the claim is made all the same, so that a case makes as many on each computer.
        let held_from = self.held_frames().first().copied();
        assert!(
            stages[1] <= held_from.unwrap_or(self.frames.len()),
            "{told}"
        );
        assert!(stages.len() <= 2 + terminals, "{told}");
    }
}
