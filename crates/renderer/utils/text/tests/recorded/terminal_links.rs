use std::cell::{Cell, RefCell};
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, ready};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::LinkClickTarget;
use kangentic_ui_utils_board::keybindings::ClickModifiers;
use kangentic_ui_utils_board::open::FailureFields;
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_text::link_open::plan_link_actions;
use kangentic_ui_utils_text::page::Timers;
use kangentic_ui_utils_text::terminal_file_place::{
    HostFiles, TerminalFilePlace, terminal_file_place,
};
use kangentic_ui_utils_text::terminal_link_handler::TerminalLinkHandler;
use kangentic_ui_utils_text::terminal_links::buffer_line_text::{
    CellPoint, CellRange, TerminalBuffer, TerminalCell, TerminalLine, cell_range_of,
    read_logical_line, read_range_text,
};
use kangentic_ui_utils_text::terminal_links::link_gesture::{
    LinkPress, TerminalLinkGesture, held_press_after_report, is_button_report,
};
use kangentic_ui_utils_text::terminal_links::link_path_cache::{
    LinkPathCache, LookupFailed, PathAnswers,
};
use kangentic_ui_utils_text::terminal_links::link_providers::TerminalLink;
use kangentic_ui_utils_text::terminal_links::link_targets::{
    TerminalLinkBrowser, TerminalLinkTargets,
};
use kangentic_ui_utils_text::terminal_links::link_tip::{
    CellGrid, LinkHover, LinkTip, LinkTipView, ShownLinkTip, TerminalLinkKind, TerminalLinkTip,
    link_row_anchor, link_tip_content, osc8_destination,
};
use kangentic_ui_utils_text::terminal_links::parse_links::{TextSpan, parse_paths, parse_urls};
use kangentic_ui_utils_text::terminal_links::register_terminal_links::{
    SessionLinkPaths, TerminalLinkParts, link_opens_on, register_terminal_links,
};
use kangentic_ui_utils_text::tooltip::{CloseTip, TipSize, TipSlot, place_tip};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::cases;
use crate::page::{FakeSpawn, FakeTimers, KeptToasts, Log, close_tip, step_name};

/// A cell with its width, which is 1 when it is left out.
#[derive(Deserialize)]
#[serde(untagged)]
enum ShortCell {
    Narrow(String),
    Wide(String, u32),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ShortLine {
    is_wrapped: bool,
    cells: Vec<ShortCell>,
    blank: usize,
}

#[derive(Deserialize)]
struct Screen {
    columns: u32,
    lines: Vec<ShortLine>,
}

impl TerminalBuffer for Screen {
    fn columns(&self) -> u32 {
        self.columns
    }

    fn line(&self, row: u32) -> Option<TerminalLine> {
        let line = self.lines.get(usize::try_from(row).unwrap())?;
        let cell = |(text, width): (&str, u32)| TerminalCell {
            text: text.to_owned(),
            width,
        };
        let written = line.cells.iter().map(|cell| match cell {
            ShortCell::Narrow(text) => (text.as_str(), 1),
            ShortCell::Wide(text, width) => (text.as_str(), *width),
        });
        let blank = std::iter::repeat_n(("", 1), line.blank);
        Some(TerminalLine {
            is_wrapped: line.is_wrapped,
            cells: written.chain(blank).map(cell).collect(),
        })
    }
}

#[test]
fn reads_a_row_with_the_rows_that_continue_it() {
    let spans = [
        (0, 1),
        (0, 0),
        (2, 9),
        (19, 60),
        (59, 61),
        (70, 90),
        (300, 400),
    ];
    for case in cases("read-logical-line") {
        let line = read_logical_line(&case.argument::<Screen>(0), case.argument(1));
        let cells = line
            .cell_of
            .iter()
            .map(|cell| format!("{}:{}:{}", cell.row, cell.column, cell.width));
        case.assert_returns(&json!({
            "text": line.text,
            "cells": cells.collect::<Vec<_>>().join(" "),
            "ranges": spans.map(|(start, end)| cell_range_of(&line, start, end)),
        }));
    }
    for case in cases("read-range-text") {
        case.assert_returns(&read_range_text(
            &case.argument::<Screen>(0),
            &case.argument(1),
        ));
    }
}

#[test]
fn finds_links_in_a_line() {
    for case in cases("parse-links") {
        let text: String = case.argument(0);
        let urls = parse_urls(&text);
        let spans: Vec<TextSpan> = urls.iter().map(|url| url.span).collect();
        case.assert_returns(&json!({ "urls": urls, "paths": parse_paths(&text, &spans) }));
    }
}

#[test]
fn reads_mouse_reports() {
    for case in cases("mouse-reports") {
        let report: String = case.argument(0);
        case.assert_returns(&(
            is_button_report(&report),
            held_press_after_report(&report, None),
            held_press_after_report(&report, Some("held")),
        ));
    }
}

const PLAIN: ClickModifiers = ClickModifiers {
    ctrl_key: false,
    meta_key: false,
    alt_key: false,
    shift_key: false,
};
const CONTROL: ClickModifiers = ClickModifiers {
    ctrl_key: true,
    ..PLAIN
};
const SHIFT: ClickModifiers = ClickModifiers {
    shift_key: true,
    ..PLAIN
};

struct LoggedTip(Log);

impl LinkTip for LoggedTip {
    fn show(&self, hover: LinkHover) {
        self.0.add(format!("show {}", kind_name(hover.kind)));
    }

    fn leave(&self) {
        self.0.add("leave");
    }
}

const fn kind_name(kind: TerminalLinkKind) -> &'static str {
    match kind {
        TerminalLinkKind::Url => "url",
        TerminalLinkKind::Path => "path",
    }
}

fn hover_of(kind: TerminalLinkKind) -> LinkHover {
    LinkHover {
        client_y: 5.0,
        range: CellRange {
            start: CellPoint { x: 1, y: 1 },
            end: CellPoint { x: 4, y: 1 },
        },
        kind,
        osc8_uri: None,
    }
}

fn targets(log: &Log, click_opens: LinkClickTarget, has_browser: bool) -> Rc<TerminalLinkTargets> {
    struct LoggedBrowser(Log);
    impl TerminalLinkBrowser for LoggedBrowser {
        fn open(&self, url: &str) {
            self.0.add(format!("kangentic {url}"));
        }
    }
    let (browser_log, log) = (log.clone(), log.clone());
    Rc::new(TerminalLinkTargets {
        get_browser: Box::new(move || {
            has_browser
                .then(|| Rc::new(LoggedBrowser(browser_log.clone())) as Rc<dyn TerminalLinkBrowser>)
        }),
        open_external: Box::new(move |url| log.add(format!("default {url}"))),
        read_click_target: Box::new(move || click_opens),
        is_mac: false,
    })
}

#[test]
fn claims_a_click_on_a_link() {
    for case in cases("link-gesture") {
        let timers = FakeTimers::new();
        let log = Log::default();
        let with_predicate: bool = case.argument(0);
        let predicate =
            with_predicate.then(|| link_opens_on(targets(&log, LinkClickTarget::Default, false)));
        let gesture =
            TerminalLinkGesture::new(Rc::clone(&timers) as Rc<dyn Timers>, false, predicate);
        let released = log.clone();
        gesture.on_claim_released(move || released.add("claim released"));
        gesture.set_tip(Rc::new(LoggedTip(log.clone())));
        let number = |value: &Value| value.as_f64().unwrap();
        let run = |step: &Value| {
            match step_name(step) {
                "hover" => {
                    let kind: Option<TerminalLinkKind> =
                        serde_json::from_value(step[1].clone()).unwrap();
                    gesture.note_link_hover(kind.map(hover_of));
                }
                "leave" => gesture.note_link_leave(),
                "press" => gesture.pressed(&LinkPress {
                    button: serde_json::from_value(step[1].clone()).unwrap(),
                    modifiers: serde_json::from_value(step[2].clone()).unwrap(),
                    client_x: number(&step[3]),
                    client_y: number(&step[4]),
                    held_keyboard: step[5].as_bool().unwrap(),
                }),
                "move" => gesture.pointer_moved(number(&step[1]), number(&step[2])),
                "release" => gesture.released(),
                _ => timers.advance(0.0),
            }
            json!({
                "log": log.take(),
                "clicking": gesture.is_clicking_link(),
                "plainOpens": gesture.opens_on_release(&PLAIN),
                "controlOpens": gesture.opens_on_release(&CONTROL),
            })
        };
        let steps: Vec<Value> = case.argument(1);
        case.assert_returns(&steps.iter().map(run).collect::<Vec<_>>());
    }
}

type Answer = Result<Vec<bool>, LookupFailed>;

/// A question to the main process that a test answers when it likes.
struct Ask {
    paths: Vec<String>,
    answer: Rc<RefCell<Option<Answer>>>,
}

#[test]
fn remembers_which_paths_exist() {
    for case in cases("link-path-cache") {
        let asks: Rc<RefCell<Vec<Ask>>> = Rc::default();
        let now = Rc::new(Cell::new(0.0));
        let ask_main = {
            let asks = Rc::clone(&asks);
            move |paths| -> PathAnswers {
                let answer = Rc::new(RefCell::new(None));
                asks.borrow_mut().push(Ask {
                    paths,
                    answer: Rc::clone(&answer),
                });
                poll_fn(move |_| answer.borrow().clone().map_or(Poll::Pending, Poll::Ready))
                    .boxed_local()
            }
        };
        let clock = Rc::clone(&now);
        let spawn = Rc::new(FakeSpawn::default());
        let cache = LinkPathCache::new(
            ask_main,
            move || clock.get(),
            Rc::clone(&spawn) as Rc<dyn Spawn>,
        );
        type Waiting = Pin<Box<dyn Future<Output = Result<(), LookupFailed>>>>;
        let mut waiting: Vec<(usize, Waiting)> = Vec::new();
        let mut resolves = 0;
        let mut results = Vec::new();
        for step in case.argument::<Vec<Value>>(0) {
            let before = asks.borrow().len();
            let mut peeked = None;
            match step_name(&step) {
                "resolve" => {
                    let paths: Vec<String> = serde_json::from_value(step[1].clone()).unwrap();
                    waiting.push((resolves, Box::pin(cache.resolve(paths))));
                    resolves += 1;
                }
                "answer" => {
                    let answer: Option<Vec<bool>> =
                        serde_json::from_value(step[2].clone()).unwrap();
                    let asks = asks.borrow();
                    if let Some(ask) = asks.get(usize::try_from(step[1].as_u64().unwrap()).unwrap())
                    {
                        ask.answer
                            .borrow_mut()
                            .get_or_insert(answer.ok_or(LookupFailed));
                    }
                }
                "wait" => now.set(now.get() + step[1].as_f64().unwrap()),
                _ => peeked = cache.peek(step[1].as_str().unwrap()),
            }
            spawn.run();
            let mut settled = Vec::new();
            waiting.retain_mut(|(index, wait)| {
                let answered = match wait.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
                    Poll::Pending => return true,
                    Poll::Ready(Ok(())) => "answered",
                    Poll::Ready(Err(LookupFailed)) => "failed",
                };
                settled.push(format!("{index} {answered}"));
                false
            });
            settled.sort();
            let asked: Vec<_> = asks.borrow()[before..]
                .iter()
                .map(|ask| ask.paths.clone())
                .collect();
            results.push(json!({ "asked": asked, "settled": settled, "peeked": peeked }));
        }
        case.assert_returns(&results);
    }
}

#[derive(Default)]
struct FakeView {
    is_detached: Cell<bool>,
    drawn: RefCell<Option<ShownLinkTip>>,
}

impl LinkTipView for FakeView {
    fn grid(&self) -> Option<CellGrid> {
        let grid = CellGrid::of_screen((0.0, 0.0), (400.0, 160.0), (40, 10), 0);
        grid.filter(|_| !self.is_detached.get())
    }

    fn draw(&self, tip: ShownLinkTip) {
        *self.drawn.borrow_mut() = Some(tip);
    }

    fn remove(&self) {
        *self.drawn.borrow_mut() = None;
    }
}

fn drawn_tip(tip: &ShownLinkTip) -> Value {
    let size = TipSize {
        width: 120.0,
        height: 24.0,
    };
    let window = TipSize {
        width: 1000.0,
        height: 800.0,
    };
    let placed = place_tip(tip.anchor, size, window, false);
    json!({
        "shape": tip.shape,
        "className": tip.class_name,
        "destination": tip.content.destination,
        "rows": tip.content.rows,
        "left": placed.left,
        "top": placed.top,
        "side": placed.side,
    })
}

#[test]
fn shows_a_tip_for_a_link() {
    let range = |x, y, end_x, end_y| CellRange {
        start: CellPoint { x, y },
        end: CellPoint { x: end_x, y: end_y },
    };
    let hover = |client_y, range, kind, osc8_uri: Option<&str>| LinkHover {
        client_y,
        range,
        kind,
        osc8_uri: osc8_uri.map(str::to_owned),
    };
    let hovers = [
        hover(5.0, range(1, 1, 4, 1), TerminalLinkKind::Url, None),
        hover(
            100.0,
            range(30, 6, 6, 8),
            TerminalLinkKind::Url,
            Some("https://example.com/a"),
        ),
        hover(
            100.0,
            range(30, 6, 6, 8),
            TerminalLinkKind::Url,
            Some("https://example.com/b"),
        ),
        hover(150.0, range(38, 10, 40, 10), TerminalLinkKind::Path, None),
        hover(5.0, range(1, 40, 4, 40), TerminalLinkKind::Url, None),
    ];
    for case in cases("link-tip") {
        let available: bool = case.argument(0);
        let timers = FakeTimers::new();
        let slot = Rc::new(TipSlot::default());
        let view = Rc::new(FakeView::default());
        let described = Rc::new(Cell::new(0));
        let describe = {
            let described = Rc::clone(&described);
            move |hover: &LinkHover| {
                described.set(described.get() + 1);
                let actions =
                    plan_link_actions(LinkClickTarget::Default, available, false).actions();
                link_tip_content(hover.kind, &actions, hover.osc8_uri.as_deref(), false)
            }
        };
        let tip = TerminalLinkTip::new(
            Rc::clone(&view) as Rc<dyn LinkTipView>,
            Rc::clone(&timers) as Rc<dyn Timers>,
            Rc::clone(&slot),
            Box::new(describe),
        );
        let closed_other = Rc::new(Cell::new(0));
        let other: CloseTip = {
            let (closed, slot, timers) = (
                Rc::clone(&closed_other),
                Rc::clone(&slot),
                Rc::clone(&timers),
            );
            close_tip(move |close| {
                closed.set(closed.get() + 1);
                slot.release(close, true, timers.now());
            })
        };
        let run = |step: &Value| {
            described.set(0);
            closed_other.set(0);
            match step_name(step) {
                "show" => {
                    tip.show(hovers[usize::try_from(step[1].as_u64().unwrap()).unwrap()].clone())
                }
                "leave" => tip.leave(),
                "press" | "wheel" => tip.close_cold(),
                // Escape outside text composition, and a scroll of something around the terminal.
                "key" if step[1] == "Escape" && step[2] == false => tip.close_shown(),
                "scroll" if step[1] != "elsewhere" => tip.close_shown(),
                "key" | "scroll" => {}
                "resize" | "blur" => tip.close_shown(),
                "wait" => timers.advance(step[1].as_f64().unwrap()),
                "dispose" => tip.dispose(),
                "claim" => slot.claim(&other),
                "detach" => view.is_detached.set(step[1] == true),
                _ => slot.release(&other, step[1] == true, timers.now()),
            }
            let drawn: Vec<Value> = view.drawn.borrow().iter().map(drawn_tip).collect();
            json!({ "described": described.get(), "closedOther": closed_other.get(), "tips": drawn })
        };
        let steps: Vec<Value> = case.argument(1);
        case.assert_returns(&steps.iter().map(run).collect::<Vec<_>>());
    }
}

#[test]
fn places_and_words_a_tip() {
    for case in cases("link-row-anchor") {
        let anchor = link_row_anchor(&case.argument(0), &case.argument(1), case.argument(2));
        case.assert_returns(
            &anchor.map(|anchor| [anchor.left, anchor.top, anchor.bottom, anchor.width]),
        );
    }
    for case in cases("osc8-destination") {
        case.assert_returns(&osc8_destination(
            &case.argument::<String>(0),
            &case.argument::<String>(1),
        ));
    }
}

struct FakeMain {
    log: Log,
    existing: Option<Vec<String>>,
    /// `None` for a call that fails.
    revealed: Option<bool>,
}

impl SessionLinkPaths for FakeMain {
    fn resolve_link_paths(&self, session_id: &str, paths: Vec<String>) -> PathAnswers {
        self.log
            .add(format!("ask {session_id} {}", paths.join(" ")));
        let answers = self.existing.as_ref().ok_or(LookupFailed);
        let answers =
            answers.map(|existing| paths.iter().map(|path| existing.contains(path)).collect());
        ready(answers).boxed_local()
    }

    fn reveal_link_path(&self, session_id: &str, path: &str, shown: Box<dyn FnOnce(bool)>) {
        self.log.add(format!("reveal {session_id} {path}"));
        shown(self.revealed.unwrap_or(false));
    }

    fn now(&self) -> f64 {
        0.0
    }
}

/// Writes down what a hover says, as the recorder does.
struct LoggedHovers(Log);

impl LinkTip for LoggedHovers {
    fn show(&self, hover: LinkHover) {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the recorder's places are whole"
        )]
        let mut said =
            json!({ "clientY": hover.client_y as i64, "range": hover.range, "kind": hover.kind });
        if let Some(uri) = hover.osc8_uri {
            said["osc8Uri"] = uri.into();
        }
        self.0.add(format!("hover {said}"));
    }

    fn leave(&self) {
        self.0.add("leave");
    }
}

#[test]
fn puts_the_links_of_a_terminal_together() {
    for case in cases("terminal-links") {
        let log = Log::default();
        let timers = FakeTimers::new();
        let screen: Rc<Screen> = Rc::new(case.argument(0));
        let session: Option<String> = case.argument(1);
        let targets = targets(&log, case.argument(2), case.argument(3));
        let gesture = TerminalLinkGesture::new(
            Rc::clone(&timers) as Rc<dyn Timers>,
            false,
            Some(Box::new(|_, _| true)),
        );
        // A press that is down and claimed lets a plain release open the link.
        if case.argument(4) {
            gesture.note_link_hover(Some(hover_of(TerminalLinkKind::Url)));
            gesture.pressed(&LinkPress {
                button: 0,
                modifiers: PLAIN,
                client_x: 0.0,
                client_y: 0.0,
                held_keyboard: true,
            });
        }
        gesture.set_tip(Rc::new(LoggedHovers(log.clone())));
        let toasts = Rc::new(KeptToasts::default());
        let main: Rc<dyn SessionLinkPaths> = Rc::new(FakeMain {
            log: log.clone(),
            existing: case.argument(5),
            revealed: case.argument(6),
        });
        let parts = TerminalLinkParts {
            terminal: Rc::clone(&screen) as Rc<dyn TerminalBuffer>,
            gesture: Rc::clone(&gesture),
            targets: Rc::clone(&targets),
            tip_view: None,
            tip_slot: Rc::default(),
            timers,
            spawn: Rc::new(FakeSpawn::default()),
            toasts: Rc::clone(&toasts) as Rc<_>,
        };
        let links =
            register_terminal_links(parts, session.as_deref().map(|session| (session, main)));

        let clicks = [PLAIN, CONTROL, SHIFT];
        let shown = |found: &[TerminalLink]| -> Vec<Value> {
            found
                .iter()
                .map(|link| json!({ "range": link.range, "text": link.text }))
                .collect()
        };
        let mut rows = Vec::new();
        for row in 1..=u32::try_from(screen.lines.len().min(4)).unwrap() {
            let found = links.urls.links(row);
            for link in &found {
                links.urls.hover(link, f64::from(row));
                clicks
                    .iter()
                    .for_each(|click| links.urls.activate(link, click));
            }
            rows.push(
                json!({ "row": row, "provider": 0, "links": shown(&found), "log": log.take() }),
            );
            let Some(paths) = &links.paths else {
                continue;
            };
            let found = paths
                .links(row)
                .now_or_never()
                .expect("the main process answers at once");
            for link in found.iter().flatten() {
                paths.hover(link, f64::from(row));
                clicks.iter().for_each(|click| paths.activate(link, click));
            }
            let found = found.as_deref().map(shown);
            rows.push(json!({ "row": row, "provider": 1, "links": found, "log": log.take() }));
        }

        let handler = TerminalLinkHandler {
            targets,
            gesture: Some(gesture),
        };
        for uri in [
            "https://example.com/x",
            "file:///etc/hosts",
            "nothing",
            "javascript:alert(1)",
            "vscode://file/etc/hosts",
            "https://",
            "",
        ] {
            clicks.iter().for_each(|click| handler.activate(click, uri));
        }
        let range = CellRange {
            start: CellPoint { x: 1, y: 2 },
            end: CellPoint { x: 3, y: 4 },
        };
        handler.hover(7.0, "https://example.com/x", range);
        handler.leave();
        case.assert_returns(
            &json!({ "rows": rows, "handler": log.take(), "toasts": *toasts.0.borrow() }),
        );
    }
}

/// The tip goes with the terminal, and says what the settings say when it opens.
#[test]
fn a_terminal_takes_its_tip_with_it() {
    let log = Log::default();
    let timers = FakeTimers::new();
    let view = Rc::new(FakeView::default());
    let gesture = TerminalLinkGesture::new(Rc::clone(&timers) as Rc<dyn Timers>, false, None);
    let screen = Screen {
        columns: 40,
        lines: Vec::new(),
    };
    let parts = TerminalLinkParts {
        terminal: Rc::new(screen),
        gesture: Rc::clone(&gesture),
        targets: targets(&log, LinkClickTarget::Default, true),
        tip_view: Some(Rc::clone(&view) as Rc<dyn LinkTipView>),
        tip_slot: Rc::default(),
        timers: Rc::clone(&timers) as Rc<dyn Timers>,
        spawn: Rc::new(FakeSpawn::default()),
        toasts: Rc::new(KeptToasts::default()),
    };
    let links = register_terminal_links(parts, None);
    gesture.note_link_hover(Some(LinkHover {
        osc8_uri: Some("https://example.com/a".to_owned()),
        ..hover_of(TerminalLinkKind::Url)
    }));
    timers.advance(400.0);
    let drawn = view.drawn.borrow().as_ref().map(drawn_tip).unwrap();
    assert_eq!(drawn["destination"], "https://example.com/a");
    assert_eq!(drawn["rows"].as_array().map(Vec::len), Some(2));
    drop(links);
    assert!(view.drawn.borrow().is_none());
}

struct FakeHost {
    log: RefCell<Vec<Vec<String>>>,
    copy: Result<Option<TerminalFilePlace>, CaughtError>,
}

impl HostFiles for FakeHost {
    fn copy_file_to_host(
        &self,
        session_id: &str,
        file_path: &str,
    ) -> LocalBoxFuture<'static, Result<Option<TerminalFilePlace>, CaughtError>> {
        self.log
            .borrow_mut()
            .push(vec![session_id.to_owned(), file_path.to_owned()]);
        ready(self.copy.clone()).boxed_local()
    }
}

#[test]
fn finds_a_file_for_a_terminal() {
    let failure_fields = |error: &CaughtError| FailureFields {
        message: error.message.clone(),
        reported: false,
    };
    for case in cases("terminal-file-place") {
        let copy: Value = case.argument(1);
        let copy = if copy == "fails" {
            Err(serde_json::from_value(json!({ "message": "The host is not connected." })).unwrap())
        } else {
            Ok(serde_json::from_value(copy).unwrap())
        };
        let host = FakeHost {
            log: RefCell::default(),
            copy,
        };
        let toasts = KeptToasts::default();
        let platform: String = case.argument(0);
        let (session, shell): (Option<String>, Option<String>) =
            (case.argument(2), case.argument(4));
        let file_path: String = case.argument(3);
        let place = terminal_file_place(
            (&host, &toasts, failure_fields),
            session.as_deref(),
            &file_path,
            shell.as_deref(),
            &platform,
        );
        let place = place.now_or_never().expect("the host answers at once");
        case.assert_returns(
            &json!({ "place": place, "calls": *host.log.borrow(), "toasts": *toasts.0.borrow() }),
        );
    }
}
