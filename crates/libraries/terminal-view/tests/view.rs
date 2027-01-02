//! Keys, the mouse, the selection, scrolling, links and search against what the original terminal did.

use std::collections::{HashMap, VecDeque};

use kangentic_port_fixtures::{Case, load};
use kangentic_terminal_view::input::compose::TextBox;
use kangentic_terminal_view::input::keys::{Action, Key, press};
use kangentic_terminal_view::input::mouse::{Wheel, WheelUnit};
use kangentic_terminal_view::input::touch::Touch;
use kangentic_terminal_view::input::{Held, Platform};
use kangentic_terminal_view::links::{Ask, Link};
use kangentic_terminal_view::model::{Options, Terminal};
use kangentic_terminal_view::select::Point;
use kangentic_terminal_view::view::{Effect, Hit, MouseEvent, Outcome, Timer, View};
use serde_json::{Map, Value, json};

/// As `CELL` in `fixtures/page.ts`.
const CELL: (f64, f64) = (10.0, 20.0);
const FRAME: u64 = 16;
const FINDERS: usize = 2;
/// As `highlightLimit` in `fixtures/interact.ts`.
const FIND_LIMIT: usize = 20;

#[derive(Clone)]
enum Job {
    Timer(Timer, Option<u64>),
    Write(String),
    Frame,
    Glide,
}

/// From column and line to column and line, and the text.
type RecordedLink = (i32, i32, i32, i32, String);
type Answers = HashMap<(i64, i64), Vec<RecordedLink>>;

/// The part a page plays: a clock, a text box and the program at the other end.
struct Page {
    view: View,
    text_box: TextBox,
    is_box_focused: bool,
    now: u64,
    jobs: Vec<(u64, u64, Job)>,
    next_job: u64,
    log: Vec<String>,
    answers: Answers,
    has_moved_lines: bool,
    /// The page keeps its keys to itself.
    keeps_keys: bool,
    /// The finders take their time, and these questions wait.
    is_slow: bool,
    waiting: VecDeque<(Ask, Option<Vec<Link>>)>,
}

/// Enough of the browser's check for the addresses in `fixtures/acts.ts`.
fn is_web_address(address: &str) -> bool {
    ["http:", "https:"].iter().any(|start| {
        address
            .strip_prefix(start)
            .is_some_and(|rest| !rest.trim_matches('/').is_empty())
    })
}

/// As `movesLines` in `fixtures/interact.ts`.
fn moves_lines(step: &Value) -> bool {
    step.get("size").is_some()
        || step
            .get("write")
            .and_then(Value::as_str)
            .is_some_and(|text| {
                ["\x1bM", "\x1b[M", "\x1b[2J", "\x1b[3J"]
                    .iter()
                    .any(|code| text.contains(code))
            })
}

fn held(keys: &Value) -> Held {
    let keys = keys.as_str().unwrap();
    Held {
        shift: keys.contains('s'),
        alt: keys.contains('a'),
        ctrl: keys.contains('c'),
        meta: keys.contains('m'),
        alt_graph: keys.contains('g'),
    }
}

fn hit_text(hit: &Hit, is_entered: bool) -> String {
    let Link { text, start, end } = &hit.link;
    if hit.finder.is_none() && is_entered {
        format!("{text} {},{} to {},{}", start.x, start.y, end.x, end.y)
    } else {
        text.clone()
    }
}

impl Page {
    fn open([columns, rows]: [usize; 2], scrollback: usize, platform: Platform) -> Self {
        let options = Options {
            scrollback,
            ..Options::default()
        };
        let mut view = View::new(
            Terminal::new(columns, rows, options),
            platform,
            FINDERS,
            is_web_address,
        );
        view.set_find_limit(FIND_LIMIT);
        view.set_cell_size(CELL.0, CELL.1);
        let mut page = Self {
            view,
            text_box: TextBox::default(),
            is_box_focused: false,
            now: 0,
            jobs: Vec::new(),
            next_job: 0,
            log: Vec::new(),
            answers: Answers::new(),
            has_moved_lines: false,
            keeps_keys: false,
            is_slow: false,
            waiting: VecDeque::new(),
        };
        page.follow();
        page.wait(100);
        page.log.clear();
        page
    }

    fn queue(&mut self, after: u64, job: Job) {
        self.next_job += 1;
        self.jobs.push((self.now + after, self.next_job, job));
    }

    fn stop(&mut self, timer: &Timer) {
        self.jobs
            .retain(|(_, _, job)| !matches!(job, Job::Timer(waiting, _) if waiting == timer));
    }

    fn wait(&mut self, milliseconds: u64) {
        let end = self.now + milliseconds;
        while let Some((at, id)) = self.jobs.iter().map(|(at, id, _)| (*at, *id)).min()
            && at <= end
        {
            let place = self
                .jobs
                .iter()
                .position(|(_, other, _)| *other == id)
                .unwrap();
            let (_, _, job) = self.jobs.remove(place);
            self.now = self.now.max(at);
            match job {
                Job::Timer(timer, every) => {
                    if let Some(every) = every {
                        self.jobs
                            .push((at + every, id, Job::Timer(timer.clone(), Some(every))));
                    }
                    self.view.run(&timer, &self.text_box);
                }
                Job::Write(text) => self.view.write(&text),
                Job::Glide => self.view.glide(self.now as f64),
                Job::Frame => {
                    self.view.frame();
                }
            }
            self.follow();
        }
        self.now = end;
    }

    fn set_focus(&mut self, is_focused: bool) {
        if self.is_box_focused != is_focused {
            self.is_box_focused = is_focused;
            self.view.set_focus(is_focused);
            self.follow();
        }
    }

    /// Does what the view asks for.
    fn follow(&mut self) {
        for effect in self.view.take_effects() {
            match effect {
                Effect::Send(text) => self.log.push(format!("data {text}")),
                Effect::SendBytes(bytes) => {
                    let text: String = bytes.into_iter().map(char::from).collect();
                    self.log.push(format!("binary {text}"));
                }
                Effect::SelectionChanged => self.log.push("selection".to_owned()),
                Effect::Found { index, count } => {
                    let index = index.map_or("-1".to_owned(), |index| index.to_string());
                    self.log.push(format!("found {index} of {count}"));
                    self.has_moved_lines = false;
                }
                Effect::Ask(ask) => {
                    let finder = ask.finder();
                    self.log.push(format!("links {finder} on {}", ask.row()));
                    let key = (i64::from(ask.row()), i64::try_from(finder).unwrap());
                    let links = self.answers.get(&key).map(|links| {
                        links
                            .iter()
                            .map(|(x1, y1, x2, y2, text)| Link {
                                text: text.clone(),
                                start: Point { x: *x1, y: *y1 },
                                end: Point { x: *x2, y: *y2 },
                            })
                            .collect()
                    });
                    if self.is_slow {
                        self.waiting.push_back((ask, links));
                    } else {
                        self.view.answer(&ask, links);
                        self.follow();
                    }
                }
                Effect::Enter(hit) => self.log.push(format!("enter {}", hit_text(&hit, true))),
                Effect::Leave(hit) => self.log.push(format!("leave {}", hit_text(&hit, false))),
                Effect::Open(hit) => self.log.push(format!("open {}", hit_text(&hit, false))),
                Effect::SetText(text) => self.text_box.text = text.encode_utf16().collect(),
                Effect::SelectText => {
                    self.text_box.start = 0;
                    self.text_box.end = self.text_box.text.len();
                }
                Effect::Focus => self.set_focus(true),
                Effect::Start {
                    timer,
                    milliseconds,
                    repeats,
                } => {
                    if !matches!(timer, Timer::TextBox(_)) {
                        self.stop(&timer);
                    }
                    let every = repeats.then_some(u64::from(milliseconds));
                    self.queue(u64::from(milliseconds), Job::Timer(timer, every));
                }
                Effect::Stop(timer) => self.stop(&timer),
                Effect::Draw => self.queue(FRAME - self.now % FRAME, Job::Frame),
                Effect::Glide => {
                    if !self
                        .jobs
                        .iter()
                        .any(|(_, _, job)| matches!(job, Job::Glide))
                    {
                        self.queue(FRAME - self.now % FRAME, Job::Glide);
                    }
                }
                Effect::Bell
                | Effect::Title(_)
                | Effect::Clipboard(_)
                | Effect::Colors(_)
                | Effect::Cleared
                | Effect::ScreenChanged
                | Effect::Scrolled
                | Effect::PlaceTextBox { .. } => {}
            }
        }
    }

    fn act(&mut self, step: &Value) -> Outcome {
        let number = |value: &Value| value.as_f64().unwrap();
        let whole = |value: &Value| i32::try_from(value.as_i64().unwrap()).unwrap();
        let place = |value: &Value| (number(&value[0]), number(&value[1]));
        let step = step.as_object().unwrap();
        let (name, value) = step.iter().next().unwrap();
        match name.as_str() {
            "write" => {
                self.wait(0);
                self.queue(0, Job::Write(value.as_str().unwrap().to_owned()));
                self.wait(0);
            }
            "size" => {
                let [columns, rows] = serde_json::from_value(value.clone()).unwrap();
                self.view.resize(columns, rows);
            }
            "wait" => self.wait(value.as_u64().unwrap()),
            "key" => {
                let key = Key {
                    name: step["name"].as_str().unwrap(),
                    code: step["code"].as_str().unwrap(),
                    number: u32::try_from(whole(&step["number"])).unwrap(),
                    held: held(&step["held"]),
                };
                if value == "keydown" {
                    return self.view.key_down(&key, &self.text_box, !self.keeps_keys);
                }
                self.view.key_up(&key, !self.keeps_keys);
            }
            "press" => {
                let character = u32::try_from(whole(value)).unwrap();
                let is_allowed = !self.keeps_keys;
                self.view
                    .key_press(character, held(&step["held"]), is_allowed);
            }
            "insert" => {
                let is_composed = step["composed"].as_bool().unwrap();
                self.view.insert(value.as_str().unwrap(), is_composed);
            }
            "compose" => match value.as_str().unwrap() {
                "compositionstart" => self.view.start_composing(&self.text_box),
                "compositionupdate" => self.view.compose(step["text"].as_str().unwrap()),
                _ => self.view.finish_composing(),
            },
            "box" => {
                self.text_box = TextBox {
                    text: value[0].as_str().unwrap().encode_utf16().collect(),
                    start: usize::try_from(whole(&value[1])).unwrap(),
                    end: usize::try_from(whole(&value[2])).unwrap(),
                };
            }
            "mouse" => {
                let (x, y) = place(&step["at"]);
                let event = MouseEvent {
                    x,
                    y,
                    button: i16::try_from(whole(&step["button"])).unwrap(),
                    buttons: u16::try_from(whole(&step["buttons"])).unwrap(),
                    clicks: whole(&step["clicks"]),
                    held: held(&step["held"]),
                    time: number(&step["time"]),
                };
                let is_inside = !step["outside"].as_bool().unwrap();
                match value.as_str().unwrap() {
                    "mousedown" => return self.view.mouse_down(&event),
                    "mousemove" => return self.view.mouse_move(&event, is_inside),
                    _ => self.view.mouse_up(&event, is_inside),
                }
            }
            "wheel" => {
                let (x, y) = place(&step["at"]);
                let delta = number(value);
                let wheel = Wheel {
                    delta,
                    unit: if step["mode"] == 0 {
                        WheelUnit::Pixels
                    } else {
                        WheelUnit::Lines
                    },
                    notches: delta * -1.2,
                    sideways: step.get("sideways").map_or(0.0, number) * -1.2,
                };
                return self.view.wheel(&wheel, x, y, held(&step["held"]));
            }
            "beside" => {
                let (x, y) = place(value);
                let event = MouseEvent {
                    x,
                    y,
                    button: 0,
                    buttons: 0,
                    clicks: 0,
                    held: Held::default(),
                    time: 0.0,
                };
                let outcome = self.view.mouse_move(&event, false);
                self.view.mouse_move_beside(&event);
                return outcome;
            }
            "hidden" => self.view.set_hidden(value.as_bool().unwrap()),
            "history" => self
                .view
                .set_scrollback(usize::try_from(whole(value)).unwrap()),
            "closeFind" => self.view.close_find(),
            "menu" => {
                let (x, y) = place(value);
                self.view.open_menu(&MouseEvent {
                    x,
                    y,
                    button: 2,
                    buttons: 0,
                    clicks: 0,
                    held: Held::default(),
                    time: 0.0,
                });
            }
            "over" if value == true => self.view.mouse_enter(),
            "over" => self.view.mouse_leave(),
            "bar" => {
                let (x, y) = place(&step["at"]);
                match value.as_str().unwrap() {
                    "pointerdown" => {
                        let button = i16::try_from(whole(&step["button"])).unwrap();
                        return self.view.press_bar(x, y, button);
                    }
                    "pointermove" => return self.view.drag_bar(x, y),
                    _ => self.view.release_bar(),
                }
            }
            "fingers" => {
                let touches: Vec<Touch> = step["at"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|at| Touch {
                        id: whole(&at[0]),
                        x: number(&at[1]),
                        y: number(&at[2]),
                    })
                    .collect();
                let time = self.now as f64;
                return match value.as_str().unwrap() {
                    "touchstart" => self
                        .view
                        .touch_start(&touches, time, step["outside"] == false),
                    "touchmove" => self.view.touch_move(&touches, time),
                    _ => {
                        let ids: Vec<i32> = touches.iter().map(|touch| touch.id).collect();
                        self.view.touch_end(&ids, time)
                    }
                };
            }
            "paste" => {
                self.view.paste(value.as_str().unwrap());
                return Outcome {
                    prevent: false,
                    stop: true,
                };
            }
            "focus" => self.set_focus(value.as_bool().unwrap()),
            "call" => match value.as_str().unwrap() {
                "selectAll" => self.view.select_all(),
                "clearSelection" => self.view.clear_selection(),
                "scrollToBottom" => self.view.scroll_to_bottom(),
                _ => self.view.reset(),
            },
            "scroll" => self.view.scroll_lines(whole(value)),
            "line" => self.view.scroll_to_line(whole(value)),
            "keeps" => self.keeps_keys = value.as_bool().unwrap(),
            "slow" => self.is_slow = value.as_bool().unwrap(),
            "release" => {
                let next = if value == "first" {
                    self.waiting.pop_front()
                } else {
                    self.waiting.pop_back()
                };
                if let Some((ask, links)) = next {
                    self.view.answer(&ask, links);
                }
            }
            "select" => self
                .view
                .select(whole(&value[0]), whole(&value[1]), whole(&value[2])),
            "find" => self
                .view
                .find(value.as_str().unwrap(), step["older"].as_bool().unwrap()),
            "links" => {
                let rows: Vec<(i64, i64, Vec<RecordedLink>)> =
                    serde_json::from_value(value.clone()).unwrap();
                self.answers = rows
                    .into_iter()
                    .map(|(row, finder, links)| ((row, finder), links))
                    .collect();
            }
            other => panic!("no such act: {other}"),
        }
        Outcome::default()
    }

    /// The same fields `interact` in `fixtures/interact.ts` writes.
    fn state(&self) -> Vec<(&'static str, Value)> {
        let view = &self.view;
        let selected = view.selection().map_or(String::new(), |range| {
            let columns = if range.is_box { " columns" } else { "" };
            format!(
                "{},{} to {},{}{columns}",
                range.start.x, range.start.y, range.end.x, range.end.y
            )
        });
        let mut look = Vec::new();
        if view.is_box_cursor() {
            look.push("column-select".to_owned());
        }
        if view.is_mouse_read() {
            look.push("enable-mouse-events".to_owned());
        }
        if view.is_focused() {
            look.push("focus".to_owned());
        }
        if view.hovered().is_some() {
            look.push("pointer".to_owned());
        }
        if let Some(text) = view.composing() {
            look.push(format!("composing {text}"));
        }
        let bar = view.scrollbar();
        let mut marks: Vec<String> = view
            .marks()
            .map(|mark| {
                let active = if mark.is_active { "*" } else { "" };
                format!("{}:{}+{}{active}", mark.line, mark.column, mark.width)
            })
            .collect();
        marks.sort();
        let TextBox { text, start, end } = &self.text_box;
        vec![
            ("top", json!(view.content().buffer().display_top)),
            ("selected", json!(selected)),
            ("text", json!(view.selected_text())),
            (
                "box",
                json!(format!("{start} {end} {}", String::from_utf16_lossy(text))),
            ),
            ("look", json!(look.join(" "))),
            (
                "slider",
                json!(format!(
                    "{}px {}px {}",
                    bar.top,
                    bar.height,
                    if bar.is_shown { "shown" } else { "" }
                )),
            ),
            (
                "marks",
                json!(if self.has_moved_lines {
                    "moved".to_owned()
                } else {
                    marks.join(" ")
                }),
            ),
        ]
    }
}

pub(super) fn run(
    size: [usize; 2],
    scrollback: usize,
    platform: Platform,
    acts: &[Value],
) -> Value {
    let mut page = Page::open(size, scrollback, platform);
    let mut last: Vec<(&str, Value)> = Vec::new();
    acts.iter()
        .map(|step| {
            page.log.clear();
            page.has_moved_lines |= moves_lines(step);
            let outcome = page.act(step);
            page.follow();
            let mut answer = Map::new();
            let kept = format!(
                "{}{}",
                if outcome.prevent { "p" } else { "" },
                if outcome.stop { "s" } else { "" }
            );
            if !kept.is_empty() {
                answer.insert("kept".to_owned(), json!(kept));
            }
            if !page.log.is_empty() {
                answer.insert("log".to_owned(), json!(page.log));
            }
            let now = page.state();
            for (index, (name, value)) in now.iter().enumerate() {
                if last.get(index).is_none_or(|(_, before)| before != value) {
                    answer.insert((*name).to_owned(), value.clone());
                }
            }
            last = now;
            Value::Object(answer)
        })
        .collect()
}

/// Better than the original, which has a fault there: the number of a recorded case, the first step that differs, and what is
/// better. Up to that step the case is as recorded. `better.rs` holds what is right.
pub(super) type Better = (usize, usize, &'static str);

/// Runs every case before it fails, so one look shows how many differ.
pub(super) fn compare(
    cases: &[Case],
    better: &[Better],
    act: impl Fn(&Case) -> Value + std::panic::RefUnwindSafe,
) {
    let is_right = |index: usize, case: &Case| {
        let Some((_, step, what)) = better.iter().find(|(number, ..)| *number == index) else {
            case.assert_returns(&act(case));
            return;
        };
        let (Some(Value::Array(recorded)), Value::Array(actual)) = (case.returned(), act(case))
        else {
            panic!("case {index} has no steps");
        };
        assert_eq!(recorded[..*step], actual[..*step], "case {index}: {what}");
        assert_ne!(recorded[*step], actual[*step], "case {index}: {what}");
    };
    let failed = cases
        .iter()
        .enumerate()
        .filter(|(index, case)| std::panic::catch_unwind(|| is_right(*index, case)).is_err())
        .count();
    assert_eq!(failed, 0, "of {} cases", cases.len());
}

pub(super) const SYSTEMS: [(&str, Platform); 3] = [
    ("win32", Platform::Windows),
    ("darwin", Platform::Mac),
    ("linux", Platform::Linux),
];

const HABITS: [Better; 2] = [
    (14, 2, "another width drops the selection"),
    (75, 2, "alt and a click go left in the row they end in"),
];

#[test]
fn keeps_every_habit_of_the_original() {
    for (system, platform) in SYSTEMS {
        let cases = load(env!("CARGO_MANIFEST_DIR"), &format!("view-habits-{system}"));
        compare(&cases, &HABITS, |case| {
            let acts: Vec<Value> = case.argument(3);
            run(case.argument(1), case.argument(2), platform, &acts)
        });
    }
}

/// The programs are others on each system.
const RANDOM: [&[Better]; 3] = [
    &[
        (
            5,
            4,
            "a link that starts on the last letter of a row is found",
        ),
        (8, 3, "a line whose start left the history is searched"),
        (18, 47, "a line whose start left the history is searched"),
        (32, 2, "a search ends with the last line"),
        (
            58,
            21,
            "a link that starts on the last letter of a row is found",
        ),
        (74, 35, "a search ends with the last line"),
        (76, 17, "alt and a click go left in the row they end in"),
    ],
    &[(4, 19, "a line whose start left the history is searched")],
    &[],
];

#[test]
fn does_the_same_in_random_programs() {
    for ((system, platform), better) in SYSTEMS.into_iter().zip(RANDOM) {
        let cases = load(env!("CARGO_MANIFEST_DIR"), &format!("view-random-{system}"));
        compare(&cases, better, |case| {
            let acts: Vec<Value> = case.argument(2);
            run(case.argument(0), case.argument(1), platform, &acts)
        });
    }
}

/// What a key does with every mix of keys held, as `keyTable` in `fixtures/record.ts` writes it.
#[test]
fn sends_the_same_for_every_key() {
    let cases = load(env!("CARGO_MANIFEST_DIR"), "keys");
    compare(&cases, &[], |case| {
        let [name, code]: [String; 2] = [case.argument(0), case.argument(1)];
        let number = case.argument(2);
        (0..64_u32)
            .map(|bits| {
                let has = |bit: u32| bits & bit != 0;
                let key = Key {
                    name: &name,
                    code: &code,
                    number,
                    held: Held {
                        shift: has(1),
                        alt: has(2),
                        ctrl: has(4),
                        meta: has(8),
                        alt_graph: false,
                    },
                };
                let platform = if has(32) {
                    Platform::Mac
                } else {
                    Platform::Windows
                };
                let pressed = press(&key, has(16), platform);
                let (kind, text) = match pressed.action {
                    Action::Send(text) => (0, text),
                    Action::Nothing => (0, String::new()),
                    Action::SelectAll => (1, String::new()),
                    Action::PageUp => (2, String::new()),
                    Action::PageDown => (3, String::new()),
                };
                let cancel = if pressed.cancel { " cancel" } else { "" };
                format!("{kind}{cancel} {text}")
            })
            .collect::<Vec<_>>()
            .into()
    });
}
