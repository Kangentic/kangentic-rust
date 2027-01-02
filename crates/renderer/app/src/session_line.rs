//! The window's line to the terminals of its sessions, straight from the process that holds them.
//!
//! In the original a window has one port to that process, which sends it what the sessions in view print. Here a
//! window joins each terminal by itself, and `core-link` holds the program up while the window is behind. This keeps
//! what the terminals of a page can tell of the port:
//!
//! - Output comes for the sessions in view and for no other.
//! - Earlier output is there before the output that came after it, with nothing missing and nothing twice.
//! - What is typed before the terminal is known waits, in its order.
//! - A session that gets another terminal, because it or the process that holds them started again, goes on here.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Bound;
use std::rc::{Rc, Weak};

use futures_channel::oneshot;
use kangentic_core_link::{
    Failure, JoinFrom, Request as _, SnapshotAfter, SnapshotOf, TerminalId, TerminalSnapshot,
};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::js;
use kangentic_shared_types::SessionResizeResult;
use kangentic_ui_kit::link::{Core, Joined, TerminalUpdate};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::caught;
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_text::page::{TimerId, Timers};
use kangentic_window_api::messages::sessions::Resize;

use crate::terminal_page::{
    EarlierOutput, HearOutput, ResizeThenScrollback, Scrollback, SessionLine, failed,
};

/// With this much not drawn yet, no more is taken: `BACKPRESSURE_HIGH_WATER`, in UTF-16 units.
const MOST_UNDRAWN: usize = 1024 * 1024;
/// More is taken again from here on: `BACKPRESSURE_LOW_WATER`.
const FEW_UNDRAWN: usize = 256 * 1024;

/// How long a session in view that has no terminal waits before it is asked for again. Each wait is twice the last.
const FIRST_WAIT_MS: f64 = 50.0;
const LONGEST_WAIT_MS: f64 = 1_000.0;
/// How long a session that is back in view waits for its terminal to load it again. One that is still loading from
/// before does not, and then the line draws it.
const BACK_IN_VIEW_WAIT_MS: f64 = 500.0;

/// Empties a terminal, its modes included.
const RESET: &str = "\x1bc";

/// Why a session is asked for.
enum Want {
    /// A terminal draws what was printed before, all of it or its end.
    Replay {
        is_whole: bool,
        waiting: oneshot::Sender<Result<EarlierOutput, Failure>>,
    },
    /// The last terminal is gone, or there was none yet.
    Next,
    /// Some output was no longer held, so what is shown has a hole.
    Redraw,
    /// Something was typed, and nothing shows the session.
    Type,
}

/// A size that the session gets before it is asked for, and who hears what the core says to it.
struct SizeFirst {
    size: Resize,
    resized: oneshot::Sender<Result<SessionResizeResult, Failure>>,
}

struct Line {
    number: u64,
    terminal: TerminalId,
    joined: Joined,
    undrawn: usize,
    /// Whether the next output waits for the terminal of the page.
    is_full: bool,
}

#[derive(Default)]
struct Session {
    line: Option<Line>,
    /// Where to join once the session is in view.
    place: Option<(TerminalId, JoinFrom)>,
    /// The last terminal, once it has ended.
    ended: Option<TerminalId>,
    /// What the page shows misses some output, so a line from here on is not enough. It has to be drawn anew.
    is_stale: bool,
    unsent: String,
    /// The newest question about it. An answer to one before it changes nothing.
    question: u64,
    is_asking: bool,
    wait: Option<TimerId>,
    waited_ms: f64,
}

#[derive(Default)]
struct State {
    sessions: HashMap<String, Session>,
    in_view: HashSet<String>,
    hears: BTreeMap<u64, Rc<HearOutput>>,
    last_hears: u64,
    last_line: u64,
    last_question: u64,
}

/// The page has one, for as long as it is there.
pub struct HostLine {
    itself: Weak<Self>,
    core: Core,
    spawn: Rc<dyn Spawn>,
    timers: Rc<dyn Timers>,
    state: RefCell<State>,
}

impl HostLine {
    /// `core` has to pass on the questions and the terminals of the process that holds the terminals.
    #[must_use]
    pub fn new(core: Core, spawn: Rc<dyn Spawn>, timers: Rc<dyn Timers>) -> Rc<Self> {
        Rc::new_cyclic(|itself| Self {
            itself: Weak::clone(itself),
            core,
            spawn,
            timers,
            state: RefCell::default(),
        })
    }

    /// Takes in every session the window shows, as `sessions.setFocused` tells the app.
    pub fn show(&self, session_ids: &[String]) {
        let mut arrived = Vec::new();
        let mut left = Vec::new();
        let mut waits = Vec::new();
        let mut back = Vec::new();
        {
            let mut state = self.state.borrow_mut();
            let state = &mut *state;
            state.in_view = session_ids.iter().cloned().collect();
            for (session_id, session) in &mut state.sessions {
                if state.in_view.contains(session_id) {
                    if let Some(place) = session.place.take() {
                        arrived.push((session_id.clone(), place));
                    } else if session.is_stale && !session.is_asking && session.wait.is_none() {
                        back.push(session_id.clone());
                    }
                } else {
                    let (line, wait) = (session.line.take(), session.wait.take());
                    let had_place = session.place.take().is_some();
                    session.is_stale |= had_place || line.is_some() || wait.is_some();
                    left.extend(line);
                    waits.extend(wait);
                }
            }
            let in_view = &state.in_view;
            state.sessions.retain(|session_id, session| {
                let is_waiting =
                    session.is_asking || session.is_stale || !session.unsent.is_empty();
                is_waiting || in_view.contains(session_id)
            });
        }
        // It speaks to the window, so nothing is borrowed while it goes.
        drop(left);
        for wait in waits {
            self.timers.clear_timeout(wait);
        }
        for (session_id, (terminal, from)) in arrived {
            self.join(&session_id, terminal, from);
        }
        for session_id in back {
            self.ask_in(&session_id, BACK_IN_VIEW_WAIT_MS);
        }
    }

    fn is_in_view(&self, session_id: &str) -> bool {
        self.state.borrow().in_view.contains(session_id)
    }

    fn with<T>(&self, session_id: &str, run: impl FnOnce(&mut Session) -> T) -> T {
        let mut state = self.state.borrow_mut();
        run(state.sessions.entry(session_id.to_owned()).or_default())
    }

    fn ask(&self, session_id: &str, want: Want) {
        self.ask_after(session_id, want, None);
    }

    fn ask_after(&self, session_id: &str, want: Want, first: Option<SizeFirst>) {
        let question = {
            let mut state = self.state.borrow_mut();
            state.last_question += 1;
            state.last_question
        };
        let wait = self.with(session_id, |session| {
            session.question = question;
            session.is_asking = true;
            session.wait.take()
        });
        if let Some(wait) = wait {
            self.timers.clear_timeout(wait);
        }
        let asked = SnapshotOf {
            session_id: session_id.to_owned(),
            // The original waits when the session has a program. Without one there is no redraw to wait for.
            settle: matches!(want, Want::Replay { .. }),
            // A terminal that is drawn anew behind its pane's back may have had all of it.
            whole: matches!(want, Want::Replay { is_whole: true, .. } | Want::Redraw),
        };
        let (itself, core) = (Weak::clone(&self.itself), self.core.clone());
        self.spawn.spawn(Box::pin(async move {
            let answer = match first {
                Some(first) => resize_then_ask(&core, first, &asked).await,
                None => core.request(&asked).await,
            };
            if let Some(line) = itself.upgrade() {
                line.answered(&asked.session_id, question, want, answer);
            }
        }));
    }

    fn answered(
        &self,
        session_id: &str,
        question: u64,
        want: Want,
        answer: Result<TerminalSnapshot, Failure>,
    ) {
        let is_drawn = answer.is_ok() && matches!(want, Want::Replay { .. } | Want::Redraw);
        let (is_newest, has_line) = self.with(session_id, |session| {
            let is_newest = session.question == question;
            session.is_asking &= !is_newest;
            session.is_stale &= !(is_newest && is_drawn);
            (is_newest, session.line.is_some())
        });
        let place = answer.as_ref().ok().and_then(|snapshot| snapshot.place);
        let from_here = place.map(|place| (place.terminal, JoinFrom::Offset(place.offset)));
        match want {
            Want::Replay { waiting, .. } => {
                // A line that still works goes on when the answer is a failure.
                if is_newest && (answer.is_ok() || !has_line) {
                    // Before the answer, because what an old line still brings is in it.
                    self.stand_at(session_id, from_here);
                }
                // The terminal of the page may be gone.
                let _ = waiting.send(answer.map(|snapshot| EarlierOutput {
                    text: snapshot.data,
                    is_cut: snapshot.is_cut,
                }));
            }
            _ if !is_newest => {}
            Want::Next => {
                let ended = self.with(session_id, |session| session.ended);
                let next = place.filter(|place| ended != Some(place.terminal));
                self.stand_at(
                    session_id,
                    next.map(|place| (place.terminal, JoinFrom::Oldest)),
                );
            }
            Want::Redraw => {
                self.stand_at(session_id, from_here);
                if let Ok(snapshot) = answer {
                    self.hand_on(session_id, &format!("{RESET}{}", snapshot.data));
                }
            }
            // What was typed waits for the next question.
            Want::Type if answer.is_err() && !self.is_in_view(session_id) => {}
            Want::Type => self.type_from_afar(session_id, from_here),
        }
    }

    /// Goes on from this place. With none, a session in view is asked for again in a while.
    fn stand_at(&self, session_id: &str, place: Option<(TerminalId, JoinFrom)>) {
        let is_in_view = self.is_in_view(session_id);
        let before = self.with(session_id, |session| {
            session.place = place.filter(|_| !is_in_view);
            session.line.take()
        });
        drop(before);
        match place {
            Some((terminal, from)) if is_in_view => self.join(session_id, terminal, from),
            // It is joined when it comes into view. What was typed cannot wait for that.
            Some(_) => self.type_from_afar(session_id, place),
            None => self.ask_later(session_id),
        }
    }

    /// Types what waits into a terminal that nothing shows.
    fn type_from_afar(&self, session_id: &str, place: Option<(TerminalId, JoinFrom)>) {
        if self.is_in_view(session_id) {
            return self.stand_at(session_id, place);
        }
        let unsent = self.with(session_id, |session| std::mem::take(&mut session.unsent));
        if let Some((terminal, from)) = place.filter(|_| !unsent.is_empty()) {
            // It goes out before the terminal is left.
            self.core.join(terminal, from, |_| {}).type_text(&unsent);
        }
    }

    fn ask_later(&self, session_id: &str) {
        if !self.is_in_view(session_id) {
            // The original's process has no such session either, and drops what is typed.
            let mut state = self.state.borrow_mut();
            if !state
                .sessions
                .get(session_id)
                .is_some_and(|session| session.is_stale)
            {
                state.sessions.remove(session_id);
            }
            return;
        }
        let wait_ms = self.with(session_id, |session| {
            let next = (session.waited_ms * 2.0).clamp(FIRST_WAIT_MS, LONGEST_WAIT_MS);
            session.waited_ms = next;
            next
        });
        self.ask_in(session_id, wait_ms);
    }

    fn ask_in(&self, session_id: &str, wait_ms: f64) {
        let (itself, id) = (Weak::clone(&self.itself), session_id.to_owned());
        let wait = self.timers.set_timeout(
            wait_ms,
            Box::new(move || {
                if let Some(line) = itself.upgrade() {
                    let is_stale = line.with(&id, |session| {
                        session.wait = None;
                        session.is_stale
                    });
                    line.ask(&id, if is_stale { Want::Redraw } else { Want::Next });
                }
            }),
        );
        let before = self.with(session_id, |session| session.wait.replace(wait));
        if let Some(before) = before {
            self.timers.clear_timeout(before);
        }
    }

    fn join(&self, session_id: &str, terminal: TerminalId, from: JoinFrom) {
        let number = {
            let mut state = self.state.borrow_mut();
            state.last_line += 1;
            state.last_line
        };
        let (itself, id) = (Weak::clone(&self.itself), session_id.to_owned());
        let joined = self.core.join(terminal, from, move |update| {
            if let Some(line) = itself.upgrade() {
                line.heard(&id, number, update);
            }
        });
        let before = self.with(session_id, |session| {
            let unsent = std::mem::take(&mut session.unsent);
            if !unsent.is_empty() {
                joined.type_text(&unsent);
            }
            session.waited_ms = 0.0;
            session.ended = None;
            session.line.replace(Line {
                number,
                terminal,
                joined,
                undrawn: 0,
                is_full: false,
            })
        });
        drop(before);
    }

    fn heard(&self, session_id: &str, number: u64, update: TerminalUpdate) {
        let is_current = |session: &Session| {
            session
                .line
                .as_ref()
                .is_some_and(|line| line.number == number)
        };
        if !self
            .state
            .borrow()
            .sessions
            .get(session_id)
            .is_some_and(is_current)
        {
            return;
        }
        if let TerminalUpdate::Output(data) = update {
            let length = js::length(&data);
            self.with_line(session_id, number, |line| line.undrawn += length);
            self.hand_on(session_id, &data);
            self.with_line(session_id, number, |line| {
                line.is_full = line.undrawn >= MOST_UNDRAWN;
                if !line.is_full {
                    line.joined.drawn();
                }
            });
            return;
        }
        let is_gap = update == TerminalUpdate::Gap;
        let (line, is_asking) = self.with(session_id, |session| {
            let line = session.line.take();
            session.is_stale |= is_gap;
            // A process that started again counts its terminals from the start, so an old number says nothing.
            let ended = line.as_ref().filter(|_| update == TerminalUpdate::Ended);
            session.ended = ended.map(|line| line.terminal);
            (line, session.is_asking)
        });
        drop(line);
        // The terminal of the page is loading the session, and its answer says where to go on. A second one would be
        // drawn beside it.
        if !is_asking {
            self.ask(session_id, if is_gap { Want::Redraw } else { Want::Next });
        }
    }

    /// The session's line, when it is still this one. What hears of output can end it.
    fn with_line(&self, session_id: &str, number: u64, run: impl FnOnce(&mut Line)) {
        let mut state = self.state.borrow_mut();
        let line = state
            .sessions
            .get_mut(session_id)
            .and_then(|session| session.line.as_mut());
        if let Some(line) = line.filter(|line| line.number == number) {
            run(line);
        }
    }

    /// One that joins on the way hears it too, and one that has left does not.
    fn hand_on(&self, session_id: &str, data: &str) {
        let mut after = Bound::Unbounded;
        loop {
            let next = {
                let state = self.state.borrow();
                let mut rest = state.hears.range((after, Bound::Unbounded));
                rest.next().map(|(number, hear)| (*number, Rc::clone(hear)))
            };
            let Some((number, hear)) = next else { return };
            after = Bound::Excluded(number);
            hear(session_id, data);
        }
    }
}

async fn resize_then_ask(
    core: &Core,
    first: SizeFirst,
    snapshot: &SnapshotOf,
) -> Result<TerminalSnapshot, Failure> {
    let unreadable = |error: serde_json::Error| Failure::new("LinkError", error.to_string());
    let both = async {
        let (size, snapshot) = core
            .request(&SnapshotAfter {
                name: Resize::NAME.to_owned(),
                params: serde_json::to_value(&first.size).map_err(unreadable)?,
                snapshot: snapshot.clone(),
            })
            .await?;
        Ok((serde_json::from_value(size).map_err(unreadable)?, snapshot))
    };
    let (resized, snapshot) = match both.await {
        Ok((size, snapshot)) => (Ok(size), snapshot.into()),
        Err(failure) => (Err(Failure::clone(&failure)), Err(failure)),
    };
    // The terminal of the page may be gone.
    let _ = first.resized.send(resized);
    snapshot
}

/// The answer, as a terminal of the page hears it. `known_as` says what the page knows of a failure.
async fn heard_by_page<T>(
    answer: oneshot::Receiver<Result<T, Failure>>,
    known_as: fn(Failure) -> CaughtError,
) -> Result<T, CaughtError> {
    match answer.await {
        Ok(answer) => answer.map_err(known_as),
        // The line went with the window.
        Err(_) => std::future::pending().await,
    }
}

fn no_scrollback(failure: Failure) -> CaughtError {
    failed(failure.message)
}

impl SessionLine for HostLine {
    fn write(&self, session_id: &str, data: &str) {
        let is_asked = self.with(session_id, |session| {
            if let Some(line) = &session.line {
                line.joined.type_text(data);
                return true;
            }
            session.unsent.push_str(data);
            session.is_asking || session.wait.is_some()
        });
        if !is_asked {
            self.ask(session_id, Want::Type);
        }
    }

    fn ack(&self, session_id: &str, length: usize) {
        let mut state = self.state.borrow_mut();
        let session = state.sessions.get_mut(session_id);
        if let Some(line) = session.and_then(|session| session.line.as_mut()) {
            line.undrawn = line.undrawn.saturating_sub(length);
            if line.is_full && line.undrawn <= FEW_UNDRAWN {
                line.is_full = false;
                line.joined.drawn();
            }
        }
    }

    fn on_data(&self, hear: HearOutput) -> Subscription {
        let number = {
            let mut state = self.state.borrow_mut();
            state.last_hears += 1;
            let number = state.last_hears;
            state.hears.insert(number, Rc::new(hear));
            number
        };
        let line = Weak::clone(&self.itself);
        Subscription::new(move || {
            if let Some(line) = line.upgrade() {
                // Dropped after the borrow, because it can own a subscription of its own.
                let left = line.state.borrow_mut().hears.remove(&number);
                drop(left);
            }
        })
    }

    fn get_scrollback(&self, session_id: &str, is_whole: bool) -> Scrollback {
        let (waiting, answer) = oneshot::channel();
        self.ask(session_id, Want::Replay { is_whole, waiting });
        Box::pin(heard_by_page(answer, no_scrollback))
    }

    fn resize_and_get_scrollback(
        &self,
        size: &Resize,
        is_whole: bool,
    ) -> Option<ResizeThenScrollback> {
        let (resized, size_answer) = oneshot::channel();
        let (waiting, answer) = oneshot::channel();
        let first = SizeFirst {
            size: size.clone(),
            resized,
        };
        let want = Want::Replay { is_whole, waiting };
        self.ask_after(&size.session_id, want, Some(first));
        Some(ResizeThenScrollback {
            // As any question to the core: what the core has seen or refused, the page does not report.
            resized: Box::pin(heard_by_page(size_answer, caught)),
            scrollback: Box::pin(heard_by_page(answer, no_scrollback)),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::task::{Context, Poll, Waker};

    use futures_util::future::LocalBoxFuture;
    use kangentic_core_link::{SnapshotOrFailure, TerminalPlace};
    use kangentic_shared_types::SeenByCore;
    use kangentic_ui_kit::link::{Answer, CoreLink, FakeCore, Following, RawUpdate, TerminalEnds};
    use serde_json::{Value, json};

    use super::*;

    fn terminal(number: u64) -> TerminalId {
        serde_json::from_value(number.into()).unwrap()
    }

    /// The fake core, and what it does not say of itself: from where a terminal was joined, and what was drawn.
    #[derive(Clone, Default)]
    struct Host {
        fake: FakeCore,
        log: Rc<RefCell<Vec<String>>>,
        /// Work that waits for [`Rig::run`], so that answers can come in another order.
        work: Rc<RefCell<VecDeque<LocalBoxFuture<'static, ()>>>>,
        timers: Rc<RefCell<Vec<Waiting>>>,
    }

    /// A timer, when it rings, and what it does then.
    type Waiting = (TimerId, f64, Box<dyn FnOnce()>);

    struct Ends {
        joined: Joined,
        terminal: TerminalId,
        log: Rc<RefCell<Vec<String>>>,
    }

    impl TerminalEnds for Ends {
        fn drawn(&self) {
            self.log
                .borrow_mut()
                .push(format!("drawn {}", self.terminal));
        }

        fn type_text(&self, text: &str) {
            self.joined.type_text(text);
        }

        fn leave(&self) {
            self.log
                .borrow_mut()
                .push(format!("leave {}", self.terminal));
        }
    }

    impl CoreLink for Host {
        fn request(&self, name: &'static str, params: Value) -> Answer {
            self.fake.request(name, params)
        }

        fn follow(&self, topic: &'static str, hear: Box<dyn FnMut(RawUpdate)>) -> Following {
            self.fake.follow(topic, hear)
        }

        fn join(
            &self,
            terminal: TerminalId,
            from: JoinFrom,
            hear: Box<dyn FnMut(TerminalUpdate)>,
        ) -> Joined {
            let from_byte = match from {
                JoinFrom::Oldest => "the oldest".to_owned(),
                JoinFrom::Offset(offset) => offset.to_string(),
            };
            self.log
                .borrow_mut()
                .push(format!("join {terminal} from {from_byte}"));
            Joined::new(Ends {
                joined: self.fake.join(terminal, from, hear),
                terminal,
                log: Rc::clone(&self.log),
            })
        }
    }

    impl Spawn for Host {
        fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
            self.work.borrow_mut().push_back(work);
        }
    }

    impl Timers for Host {
        fn now(&self) -> f64 {
            0.0
        }

        fn set_timeout(&self, delay_ms: f64, run: Box<dyn FnOnce()>) -> TimerId {
            let mut timers = self.timers.borrow_mut();
            let number =
                TimerId::try_from(self.log.borrow().len()).unwrap() * 100 + timers.len() as TimerId;
            timers.push((number, delay_ms, run));
            number
        }

        fn clear_timeout(&self, timer: TimerId) {
            self.timers
                .borrow_mut()
                .retain(|(number, ..)| *number != timer);
        }
    }

    struct Rig {
        host: Host,
        line: Rc<HostLine>,
        heard: Rc<RefCell<Vec<String>>>,
        _hears: Subscription,
    }

    fn poll<T>(work: &mut LocalBoxFuture<'static, T>) -> Option<T> {
        match work.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(value) => Some(value),
            Poll::Pending => None,
        }
    }

    impl Rig {
        fn new() -> Self {
            let host = Host::default();
            let line = HostLine::new(
                Core::new(host.clone()),
                Rc::new(host.clone()),
                Rc::new(host.clone()),
            );
            let heard = Rc::<RefCell<Vec<String>>>::default();
            let hears = Rc::clone(&heard);
            let subscription = line.on_data(Box::new(move |session_id, data| {
                hears.borrow_mut().push(format!("{session_id}: {data}"));
            }));
            Self {
                host,
                line,
                heard,
                _hears: subscription,
            }
        }

        /// From now on every session answers this.
        fn holds(&self, data: &str, place: Option<(u64, u64)>) {
            let data = data.to_owned();
            self.host.fake.answer::<SnapshotOf>(move |_| {
                Ok(TerminalSnapshot {
                    data: data.clone(),
                    is_cut: false,
                    place: place.map(|(number, offset)| TerminalPlace {
                        terminal: terminal(number),
                        offset,
                    }),
                })
            });
        }

        fn show(&self, session_ids: &[&str]) {
            self.line.show(
                &session_ids
                    .iter()
                    .map(|id| (*id).to_owned())
                    .collect::<Vec<_>>(),
            );
        }

        fn run(&self) {
            while let Some(mut work) = self.host.work.borrow_mut().pop_front() {
                assert!(poll(&mut work).is_some());
            }
        }

        fn replay(&self, session_id: &str) -> Result<String, String> {
            let mut answer = self.line.get_scrollback(session_id, false);
            self.run();
            let answer = poll(&mut answer).unwrap();
            answer
                .map(|earlier| earlier.text)
                .map_err(|error| error.message)
        }

        fn print(&self, number: u64, data: &str) {
            let output = TerminalUpdate::Output(data.to_owned());
            self.host.fake.tell_terminal(terminal(number), &output);
        }

        fn log(&self) -> Vec<String> {
            std::mem::take(&mut *self.host.log.borrow_mut())
        }

        fn heard(&self) -> Vec<String> {
            std::mem::take(&mut *self.heard.borrow_mut())
        }

        fn typed(&self) -> Vec<String> {
            let typed = self.host.fake.typed();
            typed
                .into_iter()
                .map(|(terminal, text)| format!("{terminal}: {text}"))
                .collect()
        }

        /// Lets the only timer ring, and gives how long it had waited.
        fn ring(&self) -> f64 {
            let timer = self.host.timers.borrow_mut().pop();
            assert!(self.host.timers.borrow().is_empty());
            let (_, delay, run) = timer.unwrap();
            run();
            self.run();
            delay
        }
    }

    #[test]
    fn output_goes_on_where_the_earlier_output_ends() {
        let rig = Rig::new();
        rig.show(&["a"]);
        rig.holds("before", Some((7, 40)));
        assert_eq!(rig.replay("a"), Ok("before".to_owned()));
        rig.print(7, "after");
        assert_eq!(rig.log(), ["join 7 from 40", "drawn 7"]);
        assert_eq!(rig.heard(), ["a: after"]);
        // A reload takes another place, and nothing comes from the one before.
        rig.holds("before after", Some((7, 45)));
        assert_eq!(rig.replay("a"), Ok("before after".to_owned()));
        assert_eq!(rig.log(), ["leave 7", "join 7 from 45"]);
        rig.print(7, "!");
        assert_eq!(rig.heard(), ["a: !"]);
    }

    #[test]
    fn a_session_is_only_heard_while_it_is_in_view() {
        let rig = Rig::new();
        rig.holds("", Some((7, 3)));
        assert_eq!(rig.replay("a"), Ok(String::new()));
        assert_eq!(
            rig.log(),
            [""; 0],
            "nobody would draw it, and its program would wait for that"
        );
        rig.show(&["a", "b"]);
        assert_eq!(rig.log(), ["join 7 from 3"]);
        rig.show(&["b"]);
        assert_eq!(rig.log(), ["leave 7"]);
        rig.print(7, "x");
        assert_eq!(rig.heard(), [""; 0]);
    }

    #[test]
    fn what_is_typed_waits_for_the_terminal_and_keeps_its_order() {
        let rig = Rig::new();
        rig.show(&["a"]);
        rig.holds("", Some((7, 0)));
        let answer = rig.line.get_scrollback("a", false);
        rig.line.write("a", "l");
        rig.line.write("a", "s");
        assert_eq!(rig.typed(), [""; 0]);
        rig.run();
        rig.line.write("a", "\r");
        assert_eq!(rig.typed(), ["7: ls", "7: \r"]);
        assert_eq!(rig.host.fake.asked().len(), 1);
        drop(answer);
    }

    #[test]
    fn typing_into_a_session_that_is_not_in_view_leaves_no_line() {
        let rig = Rig::new();
        rig.holds("", Some((7, 9)));
        rig.line.write("a", "hi");
        rig.run();
        assert_eq!(rig.typed(), ["7: hi"]);
        assert_eq!(rig.log(), ["join 7 from 9", "leave 7"]);
        rig.holds("", None);
        rig.line.write("gone", "hi");
        rig.run();
        assert_eq!(rig.typed(), ["7: hi"]);
        assert!(rig.host.timers.borrow().is_empty());
    }

    #[test]
    fn a_terminal_that_comes_later_is_joined_from_its_start() {
        let rig = Rig::new();
        rig.show(&["a"]);
        rig.holds("restored", None);
        assert_eq!(rig.replay("a"), Ok("restored".to_owned()));
        assert_eq!([rig.ring(), rig.ring()], [50.0, 100.0]);
        rig.holds("restored", Some((8, 20)));
        assert_eq!(rig.ring(), 200.0);
        assert_eq!(rig.log(), ["join 8 from the oldest"]);
        assert!(rig.host.timers.borrow().is_empty());
    }

    #[test]
    fn a_session_that_starts_again_goes_on_with_its_next_terminal() {
        let rig = Rig::new();
        rig.show(&["a"]);
        rig.holds("", Some((7, 0)));
        rig.replay("a").unwrap();
        rig.host
            .fake
            .tell_terminal(terminal(7), &TerminalUpdate::Ended);
        // The process still knows the old one.
        rig.run();
        assert_eq!(rig.log(), ["join 7 from 0", "leave 7"]);
        rig.holds("", Some((8, 5)));
        rig.ring();
        assert_eq!(rig.log(), ["join 8 from the oldest"]);
        // After a restart the numbers start again, so this 8 is another one.
        rig.host
            .fake
            .tell_terminal(terminal(8), &TerminalUpdate::Lost);
        rig.run();
        assert_eq!(rig.log(), ["leave 8", "join 8 from the oldest"]);
    }

    #[test]
    fn a_hole_is_drawn_anew() {
        let rig = Rig::new();
        rig.show(&["a"]);
        rig.holds("", Some((7, 0)));
        rig.replay("a").unwrap();
        rig.log();
        rig.holds("the screen", Some((7, 900)));
        rig.host
            .fake
            .tell_terminal(terminal(7), &TerminalUpdate::Gap);
        rig.run();
        assert_eq!(rig.log(), ["leave 7", "join 7 from 900"]);
        assert_eq!(rig.heard(), ["a: \x1bcthe screen"]);
    }

    #[test]
    fn a_page_that_is_far_behind_gets_no_more() {
        let rig = Rig::new();
        rig.show(&["a"]);
        rig.holds("", Some((7, 0)));
        rig.replay("a").unwrap();
        rig.log();
        rig.print(7, &"x".repeat(MOST_UNDRAWN - 1));
        assert_eq!(rig.log(), ["drawn 7"]);
        rig.print(7, "xx");
        rig.line.ack("a", MOST_UNDRAWN - FEW_UNDRAWN);
        assert_eq!(rig.log(), [""; 0]);
        rig.line.ack("a", 1);
        assert_eq!(rig.log(), ["drawn 7"]);
    }

    #[test]
    fn only_the_newest_question_moves_the_line() {
        let rig = Rig::new();
        rig.show(&["a"]);
        rig.holds("new", Some((7, 10)));
        let (mut first, mut second) = (
            rig.line.get_scrollback("a", false),
            rig.line.get_scrollback("a", false),
        );
        rig.host.work.borrow_mut().rotate_left(1);
        rig.run();
        assert_eq!(rig.log(), ["join 7 from 10"]);
        assert!(poll(&mut first).unwrap().is_ok() && poll(&mut second).unwrap().is_ok());
    }

    #[test]
    fn a_refused_question_reaches_who_asked() {
        let rig = Rig::new();
        rig.show(&["a"]);
        rig.host.fake.answer::<SnapshotOf>(|_| {
            Err(Failure::new("Error", "The pty host is not initialized"))
        });
        assert_eq!(
            rig.replay("a"),
            Err("The pty host is not initialized".to_owned())
        );
        assert_eq!(SnapshotOf::NAME, "pty-host:snapshot");
        rig.holds("", Some((7, 0)));
        rig.ring();
        assert_eq!(rig.log(), ["join 7 from the oldest"]);
    }

    fn size_of(session_id: &str) -> Resize {
        Resize {
            session_id: session_id.to_owned(),
            cols: 109.into(),
            rows: 33.into(),
        }
    }

    #[test]
    fn a_size_and_the_earlier_output_are_one_question() {
        let rig = Rig::new();
        rig.show(&["a"]);
        rig.host.fake.answer::<SnapshotAfter>(|asked| {
            assert_eq!(asked.name, "session:resize");
            assert_eq!(
                asked.params,
                json!({ "sessionId": "a", "cols": 109, "rows": 33 })
            );
            assert!(asked.snapshot.settle, "the program draws for its new size");
            let place = TerminalPlace {
                terminal: terminal(7),
                offset: 40,
            };
            let snapshot = TerminalSnapshot {
                data: "before".to_owned(),
                is_cut: true,
                place: Some(place),
            };
            let snapshot = SnapshotOrFailure::Snapshot(snapshot);
            Ok((json!({ "colsChanged": true }), snapshot))
        });
        let mut both = rig
            .line
            .resize_and_get_scrollback(&size_of("a"), false)
            .unwrap();
        rig.run();
        let resized = poll(&mut both.resized).unwrap().unwrap();
        assert!(resized.cols_changed);
        let earlier = poll(&mut both.scrollback).unwrap().unwrap();
        assert_eq!((earlier.text.as_str(), earlier.is_cut), ("before", true));
        assert_eq!(rig.log(), ["join 7 from 40"]);
        assert_eq!(rig.host.fake.asked().len(), 1);
    }

    #[test]
    fn all_of_the_earlier_output_is_asked_for_only_where_it_is_needed() {
        let rig = Rig::new();
        rig.show(&["a"]);
        rig.holds("", Some((7, 0)));
        let whole = |rig: &Rig| {
            let asked = rig.host.fake.asked();
            asked.last().unwrap().1.get("whole") == Some(&json!(true))
        };
        rig.replay("a").unwrap();
        assert!(!whole(&rig), "a terminal that opens");
        drop(rig.line.get_scrollback("a", true));
        rig.run();
        assert!(whole(&rig), "one that is scrolled up");
        rig.host
            .fake
            .tell_terminal(terminal(7), &TerminalUpdate::Gap);
        rig.run();
        assert!(whole(&rig), "one that lost some output");
    }

    #[test]
    fn a_size_that_is_refused_ends_both_waits() {
        let rig = Rig::with_a_line();
        rig.host.fake.answer::<SnapshotAfter>(|_| {
            Err(Failure {
                seen: SeenByCore::Reported,
                ..Failure::new("RefusalError", "no such session")
            })
        });
        let mut both = rig
            .line
            .resize_and_get_scrollback(&size_of("a"), false)
            .unwrap();
        rig.run();
        let error = poll(&mut both.resized).unwrap().unwrap_err();
        assert_eq!(error.message, "no such session");
        // By these two the page knows that it has nothing to report.
        assert_eq!(error.name.as_deref(), Some("RefusalError"));
        assert_eq!(error.seen, SeenByCore::Reported);
        let error = poll(&mut both.scrollback).unwrap().unwrap_err();
        assert_eq!(error.message, "no such session");
        rig.print(7, "x");
        assert_eq!(rig.heard(), ["a: x"], "the line it had goes on");
    }

    #[test]
    fn a_size_that_was_taken_is_told_without_the_earlier_output() {
        let rig = Rig::with_a_line();
        rig.host.fake.answer::<SnapshotAfter>(|_| {
            let failure = Failure::new("Error", "The pty host is not initialized");
            let no_snapshot = SnapshotOrFailure::Failed { failure };
            Ok((json!({ "colsChanged": true }), no_snapshot))
        });
        let mut both = rig
            .line
            .resize_and_get_scrollback(&size_of("a"), false)
            .unwrap();
        rig.run();
        assert!(poll(&mut both.resized).unwrap().unwrap().cols_changed);
        let error = poll(&mut both.scrollback).unwrap().unwrap_err();
        assert_eq!(error.message, "The pty host is not initialized");
        rig.print(7, "x");
        assert_eq!(rig.heard(), ["a: x"], "the line it had goes on");
    }

    impl Rig {
        fn refuses(&self) {
            self.host.fake.answer::<SnapshotOf>(|_| {
                Err(Failure::new("Error", "The pty host is not initialized"))
            });
        }

        /// A session in view with a line to terminal 7, and nothing logged yet.
        fn with_a_line() -> Self {
            let rig = Self::new();
            rig.show(&["a"]);
            rig.holds("", Some((7, 0)));
            rig.replay("a").unwrap();
            rig.log();
            rig
        }
    }

    #[test]
    fn a_session_back_in_view_that_nothing_loads_is_drawn_anew() {
        let rig = Rig::with_a_line();
        rig.show(&[]);
        rig.show(&["a"]);
        rig.line.write("a", "ls");
        rig.holds("the screen", Some((7, 900)));
        assert_eq!(rig.ring(), BACK_IN_VIEW_WAIT_MS);
        assert_eq!(rig.log(), ["leave 7", "join 7 from 900"]);
        assert_eq!(rig.heard(), ["a: \x1bcthe screen"]);
        assert_eq!(rig.typed(), ["7: ls"]);
    }

    #[test]
    fn a_session_back_in_view_that_its_terminal_loads_is_asked_for_once() {
        let rig = Rig::with_a_line();
        rig.show(&[]);
        rig.show(&["a"]);
        rig.replay("a").unwrap();
        assert!(rig.host.timers.borrow().is_empty());
        assert_eq!(rig.log(), ["leave 7", "join 7 from 0"]);
        assert_eq!(rig.heard(), [""; 0]);
        // It has its line, so the next look at the window asks for nothing.
        rig.show(&["a", "b"]);
        assert!(rig.host.timers.borrow().is_empty());
    }

    #[test]
    fn a_hole_while_the_terminal_loads_waits_for_that_answer() {
        let rig = Rig::with_a_line();
        rig.holds("the screen", Some((7, 900)));
        let mut answer = rig.line.get_scrollback("a", false);
        rig.host
            .fake
            .tell_terminal(terminal(7), &TerminalUpdate::Gap);
        rig.run();
        assert_eq!(rig.host.fake.asked().len(), 2);
        assert_eq!(rig.log(), ["leave 7", "join 7 from 900"]);
        assert_eq!(rig.heard(), [""; 0], "the terminal draws it itself");
        assert!(poll(&mut answer).unwrap().is_ok());
    }

    #[test]
    fn a_hole_is_drawn_anew_after_answers_that_failed() {
        let rig = Rig::with_a_line();
        rig.refuses();
        let mut answer = rig.line.get_scrollback("a", false);
        rig.host
            .fake
            .tell_terminal(terminal(7), &TerminalUpdate::Gap);
        rig.run();
        assert!(poll(&mut answer).unwrap().is_err());
        rig.ring();
        rig.holds("the screen", Some((7, 900)));
        rig.ring();
        assert_eq!(rig.log(), ["leave 7", "join 7 from 900"]);
        assert_eq!(rig.heard(), ["a: \x1bcthe screen"]);
    }

    #[test]
    fn a_failed_answer_ends_no_line_and_loses_nothing_typed() {
        let rig = Rig::with_a_line();
        rig.refuses();
        assert!(rig.replay("a").is_err());
        rig.print(7, "x");
        assert_eq!(rig.heard(), ["a: x"]);
        assert!(rig.host.timers.borrow().is_empty());

        rig.line.write("hidden", "l");
        rig.run();
        rig.holds("", Some((9, 0)));
        rig.line.write("hidden", "s");
        rig.run();
        assert_eq!(rig.typed(), ["9: ls"]);
    }
}
