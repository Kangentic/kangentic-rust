//! How a chart moves from one set of values to the next.
//!
//! After Recharts 3.11 (MIT, Copyright (c) 2015-present recharts): `AnimatedItems.js`,
//! `useAnimationStartSnapshot.js`, `matchBy.js`, `easing.js`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::page::{self, Frame};

/// `animationDuration` of every chart.
const DURATION_MS: f64 = 250.0;
/// `animationBegin` of a ring: how long it stands still before it moves. The other charts have none.
pub const RING_BEGIN_MS: f64 = 400.0;

/// `ease-out` as the original works it out: Newton's method, which stops early in one odd case.
#[must_use]
pub fn ease_out(time: f64) -> f64 {
    const ACCURACY: f64 = 1e-4;
    let across = |at: f64| 3.0 * 0.58 * at * at + (1.0 - 3.0 * 0.58) * at * at * at;
    let steepness = |at: f64| 2.0 * 3.0 * 0.58 * at + 3.0 * (1.0 - 3.0 * 0.58) * at * at;
    let up = |at: f64| 3.0 * at * at - 2.0 * at * at * at;
    let time = time.min(1.0);
    let mut at = time;
    for _ in 0..8 {
        let off = across(at) - time;
        let steepness = steepness(at);
        // The original compares with the time once more here, where it means the distance alone.
        if (off - time).abs() < ACCURACY || steepness < ACCURACY {
            break;
        }
        at = (at - off / steepness).clamp(0.0, 1.0);
    }
    up(at)
}

/// What became of one part of a chart.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change<'a, Part> {
    Removed(&'a Part),
    Moved(&'a Part, &'a Part),
    Added(&'a Part),
}

/// Finds each next part among the ones before by its key. Those that are gone come first.
pub fn changes<'a, Part, Key: Eq + Hash>(
    before: Option<&'a [Part]>,
    next: &'a [Part],
    key: impl Fn(&'a Part) -> Key,
) -> Vec<Change<'a, Part>> {
    let before = before.unwrap_or_default();
    let mut by_key = HashMap::new();
    let mut firsts = Vec::new();
    for part in before {
        by_key.entry(key(part)).or_insert_with(|| {
            firsts.push(part);
            part
        });
    }
    let kept: HashSet<Key> = next.iter().map(&key).collect();
    let gone = firsts
        .into_iter()
        .filter(|part| !kept.contains(&key(part)))
        .map(Change::Removed);
    let stay = next.iter().map(|part| match by_key.get(&key(part)) {
        Some(&before) => Change::Moved(before, part),
        None => Change::Added(part),
    });
    gone.chain(stay).collect()
}

/// Something that can be drawn on the way to its next state.
pub trait Moves: Clone + PartialEq + 'static {
    /// `before` is `None` for what is drawn for the first time. `progress` is 1 at the end.
    #[must_use]
    fn on_the_way(before: Option<&Self>, next: &Self, progress: f64) -> Self;
}

/// One state on its way to the next.
#[derive(Debug)]
pub struct Motion<State> {
    next: State,
    before: Option<State>,
    /// The last one drawn on the way or at the end of it. The next way starts there.
    seen: Option<State>,
    /// Whether the way that runs has drawn its own start.
    has_started: bool,
    is_active: bool,
    /// How long it stands still before it moves, in milliseconds.
    begin: f64,
    progress: f64,
    clock: Clock,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Clock {
    New,
    /// It stands still since then.
    Waiting(f64),
    Since(f64),
}

impl<State: Moves> Motion<State> {
    #[must_use]
    pub fn new(next: State, is_active: bool) -> Self {
        Self {
            next,
            before: None,
            seen: None,
            has_started: true,
            is_active,
            begin: 0.0,
            progress: if is_active { 0.0 } else { 1.0 },
            clock: Clock::New,
        }
    }

    /// Lets every way stand still this long first.
    #[must_use]
    pub fn after(self, begin: f64) -> Self {
        Self { begin, ..self }
    }

    pub fn go_to(&mut self, next: &State, is_active: bool) {
        self.set_out(next, is_active, false);
    }

    /// As `go_to`, and the way that runs starts again from what is drawn, with its whole time before it.
    pub fn go_anew(&mut self, next: &State, is_active: bool) {
        // From the end to the end nothing moves.
        let is_there = self.is_done() && self.has_started;
        self.set_out(next, is_active, !is_there);
    }

    fn set_out(&mut self, next: &State, is_active: bool, is_anew: bool) {
        if is_anew || self.next != *next {
            self.next = next.clone();
            self.before.clone_from(&self.seen);
            self.has_started = false;
            self.progress = if is_active { 0.0 } else { 1.0 };
            self.clock = Clock::New;
        } else if self.is_active && !is_active {
            self.progress = 1.0;
        }
        self.is_active = is_active;
    }

    #[must_use]
    pub fn is_done(&self) -> bool {
        self.progress == 1.0
    }

    /// Nothing was drawn before this.
    #[must_use]
    pub fn is_entrance(&self) -> bool {
        self.before.is_none()
    }

    #[must_use]
    pub fn progress(&self) -> f64 {
        self.progress
    }

    /// What to draw now.
    pub fn draw(&mut self) -> State {
        let drawn = State::on_the_way(self.before.as_ref(), &self.next, self.progress);
        if self.progress == 0.0 {
            self.has_started = true;
        } else {
            if self.progress == 1.0 {
                self.before = Some(drawn.clone());
            }
            // Without motion no start is drawn, so the original keeps an older state here, and the next way
            // with motion starts from that one.
            if self.has_started {
                self.seen = Some(drawn.clone());
            }
        }
        drawn
    }

    /// A frame of the page, at a time in milliseconds. The first one starts the wait, and the first one after the
    /// wait starts the way. Neither moves anything.
    pub fn frame(&mut self, now: f64) {
        self.clock = match self.clock {
            Clock::New => Clock::Waiting(now),
            Clock::Waiting(since) if now - since >= self.begin => Clock::Since(now),
            Clock::Waiting(since) => Clock::Waiting(since),
            Clock::Since(start) => {
                self.progress = ease_out(((now - start) / DURATION_MS).clamp(0.0, 1.0));
                Clock::Since(start)
            }
        };
    }
}

/// What a moving part draws now.
pub struct Drawn<State> {
    pub state: State,
    pub progress: f64,
    pub is_entrance: bool,
}

/// Draws the component again on every frame while `next` is not reached.
pub fn use_motion<State: Moves>(next: State, is_active: bool) -> Drawn<State> {
    let motion = use_hook(|| Rc::new(RefCell::new(Motion::new(next.clone(), can_move(is_active)))));
    motion.borrow_mut().go_to(&next, can_move(is_active));
    use_frames(&motion)
}

/// The motion of a ring. It stands still for a while first, and starts again whenever `look` changes: the
/// original takes all that a ring is given for what moves.
pub fn use_ring_motion<State: Moves, Look: PartialEq + 'static>(
    next: State,
    is_active: bool,
    look: Look,
) -> Drawn<State> {
    let motion = use_hook(|| {
        let motion = Motion::new(next.clone(), can_move(is_active));
        Rc::new(RefCell::new(motion.after(RING_BEGIN_MS)))
    });
    let drawn_look = use_hook(|| Rc::new(RefCell::new(None)));
    let before = drawn_look.replace(Some(look));
    let is_other = before.is_some() && before != *drawn_look.borrow();
    if is_other {
        motion.borrow_mut().go_anew(&next, can_move(is_active));
    } else {
        motion.borrow_mut().go_to(&next, can_move(is_active));
    }
    use_frames(&motion)
}

/// Where there is no page there is no frame, so it draws the end.
fn can_move(is_active: bool) -> bool {
    is_active && page::window().is_some()
}

fn use_frames<State: Moves>(motion: &Rc<RefCell<Motion<State>>>) -> Drawn<State> {
    let waiting = use_hook(|| Rc::new(RefCell::new(None::<Frame>)));
    let mut frames = use_signal(|| 0_u32);
    frames();
    let mut now = motion.borrow_mut();
    let (progress, is_entrance) = (now.progress(), now.is_entrance());
    let state = now.draw();
    if !now.is_done() && waiting.borrow().is_none() {
        let (motion, done) = (Rc::downgrade(motion), Rc::downgrade(&waiting));
        *waiting.borrow_mut() = Frame::new(move || {
            if let Some(waiting) = done.upgrade() {
                let ended = waiting.borrow_mut().take();
                drop(ended);
            }
            if let Some(motion) = motion.upgrade() {
                motion.borrow_mut().frame(page::now());
                frames += 1;
            }
        });
    }
    Drawn {
        state,
        progress,
        is_entrance,
    }
}
