//! Reads the history of a conversation as the reader comes near it: `use-conversation-paging.ts`.
//!
//! [`Pager`] is the hook without its screen library. The component calls [`Pager::draw`] each time it is drawn and
//! [`Pager::after_draw`] once that shows, and the pager calls `redraw` when something else would show.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

use kangentic_shared_domain::conversation::truncation_notice_text;
use kangentic_shared_types::{
    ConversationExtent, TranscriptEntry, TranscriptGetResponse, TranscriptLocateRequest,
    TranscriptLocateResponse, TranscriptPageRequest, TranscriptPageResponse,
    TranscriptPageUnavailableReason, TranscriptSystemSubtype, TranscriptTimelineRequest,
    TranscriptTimelineResponse,
};
use kangentic_ui_hooks::reactive::Effect;
use kangentic_ui_stores_board::window::Answer;
use kangentic_ui_stores_board::{Running, Shared, start};

use super::conversation_paging::{
    HeldBlock, HeldBlocks, HeldLimits, PageRequest, PagingInput, PagingWindow, Tail, TimeRange,
    TimelineSample, Timelines, WindowEdge, build_paging_window, entry_near_position, insert_block,
    is_paging_mode, page_fits_request, retain_seam,
};
use super::conversation_scrollbar::FarSeekOutcome;
use super::conversation_view::InitialPosition;
use super::entry::{Entry, EntryParts};
use super::window::ConversationWindow;

/// What stands at an edge of the window with history behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeStatus {
    Loading,
    Error,
}

/// How often a moment is looked for before the window stays where it is.
const MAX_TARGET_ATTEMPTS: u32 = 3;
const BUSY_RETRY_MS: f64 = 1000.0;
const MAX_BUSY_RETRIES: u32 = 2;
const TIMELINE_RETRY_DELAYS_MS: [f64; 2] = [1000.0, 3000.0];

/// A conversation as it is held: what the core said about it, and its turns apart from that, so a turn that did
/// not change stays the same object.
#[derive(Debug, Clone)]
pub struct Transcript {
    /// Its `entries` are empty. They are in [`Self::entries`].
    pub about: TranscriptGetResponse,
    pub entries: Tail,
}

impl From<TranscriptGetResponse> for Transcript {
    fn from(mut about: TranscriptGetResponse) -> Self {
        let entries = std::mem::take(&mut about.entries);
        Self {
            about,
            entries: Shared::new(entries.into_iter().map(Shared::new).collect()),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EdgeErrors {
    pub top: bool,
    pub bottom: bool,
}

impl EdgeErrors {
    const fn at(self, edge: WindowEdge) -> bool {
        match edge {
            WindowEdge::Top => self.top,
            WindowEdge::Bottom => self.bottom,
        }
    }

    const fn set(&mut self, edge: WindowEdge, failed: bool) {
        match edge {
            WindowEdge::Top => self.top = failed,
            WindowEdge::Bottom => self.bottom = failed,
        }
    }
}

/// A jump under way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Jump {
    /// The time it goes to, where that is known.
    pub label_ts: Option<f64>,
}

/// A moment the window has to hold.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    pub ts: f64,
    pub attempts: u32,
}

/// The turn that was looked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locate {
    pub uuid: String,
    pub done: bool,
}

#[derive(Debug, Clone)]
pub struct PagingState {
    pub key: String,
    pub blocks: HeldBlocks,
    pub anchor_ts: f64,
    /// Another number is another window, which opens at its own place.
    pub generation: u32,
    pub opening: Option<InitialPosition>,
    pub errors: EdgeErrors,
    pub jump: Option<Jump>,
    pub target: Option<Target>,
    pub seen_visit_ts: Option<f64>,
    pub seen_tail: Option<Tail>,
    pub locate: Option<Locate>,
}

#[must_use]
pub fn initial_state(
    key: &str,
    opening_ts: Option<f64>,
    generation: u32,
    seen_visit_ts: Option<f64>,
) -> PagingState {
    PagingState {
        key: key.to_owned(),
        blocks: HeldBlocks::default(),
        anchor_ts: opening_ts.unwrap_or(f64::INFINITY),
        generation,
        opening: None,
        errors: EdgeErrors::default(),
        jump: None,
        target: opening_ts.map(|ts| Target { ts, attempts: 0 }),
        seen_visit_ts,
        seen_tail: None,
        locate: None,
    }
}

/// What a drawing tells the state.
#[derive(Debug, Clone, Copy)]
pub struct StateInputs<'a> {
    pub reset_key: &'a str,
    pub opening_ts: Option<f64>,
    pub visit_ts: Option<f64>,
    pub enabled: bool,
    pub tail: Option<&'a Tail>,
}

/// The state after another tab, another tail or another visit. It is the same object when nothing changed.
#[must_use]
pub fn reconcile_inputs(
    state: &Shared<PagingState>,
    inputs: &StateInputs<'_>,
) -> Shared<PagingState> {
    let mut next = state.clone();
    if next.key != inputs.reset_key {
        let generation = state.generation + 1;
        next = initial_state(
            inputs.reset_key,
            inputs.opening_ts,
            generation,
            inputs.visit_ts,
        )
        .into();
    }
    if let Some(tail) = inputs.tail.filter(|_| inputs.enabled)
        && next.seen_tail.as_ref() != Some(tail)
    {
        let blocks = match &next.seen_tail {
            Some(seen) => retain_seam(seen, tail, &next.blocks, next.anchor_ts),
            None => next.blocks.clone(),
        };
        next.change(|next| {
            next.seen_tail = Some(tail.clone());
            next.blocks = blocks;
        });
    }
    if inputs.visit_ts != next.seen_visit_ts {
        next.change(|next| {
            next.seen_visit_ts = inputs.visit_ts;
            if let Some(ts) = inputs.visit_ts {
                next.anchor_ts = ts;
                next.target = Some(Target { ts, attempts: 0 });
            }
        });
    }
    next
}

/// The state after its window was built. It is the same object when nothing changed.
#[must_use]
pub fn reconcile_window(
    state: &Shared<PagingState>,
    window: Option<&PagingWindow>,
    enabled: bool,
    turn_uuid: Option<&str>,
    tail: Option<&Tail>,
) -> Shared<PagingState> {
    let mut next = state.clone();
    let located = |state: &PagingState| state.locate.as_ref().map(|locate| locate.uuid.clone());
    if next.locate.is_some() && located(&next).as_deref() != turn_uuid {
        next.change(|next| next.locate = None);
    }
    if let (Some(target), Some(window)) = (next.target, window)
        && window.anchor_ts == target.ts
    {
        next.change(|next| next.target = None);
    }
    if let (true, Some(turn), Some(window)) = (enabled, turn_uuid, window)
        && !window.time_by_uuid.contains_key(turn)
        && located(&next).as_deref() != Some(turn)
        && tail.is_some_and(|tail| tail.iter().any(|entry| entry.uuid() == turn))
    {
        next.change(|next| {
            next.blocks = HeldBlocks::default();
            next.anchor_ts = f64::INFINITY;
            next.generation += 1;
            next.opening = None;
            next.locate = Some(Locate {
                uuid: turn.to_owned(),
                done: true,
            });
        });
    }
    next
}

#[derive(Debug, Clone, Default)]
pub struct ConversationPagingOptions {
    pub response: Option<Shared<Transcript>>,
    pub project_id: Option<String>,
    pub session_id: String,
    /// The window, so its newer request takes the place of an older one that waits.
    pub request_key: String,
    /// Another key is another tab or conversation.
    pub reset_key: String,
    /// The times the open tab shows. `None` for all.
    pub time_ranges: Option<Shared<Vec<TimeRange>>>,
    pub opening_ts: Option<f64>,
    pub visit_ts: Option<f64>,
    pub turn_uuid: Option<String>,
}

/// What shows of a conversation, and what the pager can do.
#[derive(Clone)]
pub struct ConversationPaging {
    pub enabled: bool,
    pub window: Option<Shared<PagingWindow>>,
    pub entries: Tail,
    pub top_edge: Option<EdgeStatus>,
    pub bottom_edge: Option<EdgeStatus>,
    pub generation: u32,
    pub opening: Option<InitialPosition>,
    pub jumping: bool,
    pub jump_label_ts: Option<f64>,
    pub history_unloaded: bool,
    /// The turn to scroll to, once the window holds it.
    pub turn_target: Option<String>,
    /// What a copy of the conversation starts with when its start is not loaded.
    pub copy_notice: Option<Entry>,
    pub pager: Rc<Pager>,
}

enum ReadOutcome {
    Page(HeldBlock),
    Reset,
    Failed,
    Busy,
    Superseded,
}

async fn outcome_of(asked: Answer<TranscriptPageResponse>) -> ReadOutcome {
    match asked.await {
        Ok(TranscriptPageResponse::Ok(page)) => ReadOutcome::Page(page.into()),
        Ok(TranscriptPageResponse::Reset { .. }) => ReadOutcome::Reset,
        Ok(TranscriptPageResponse::Busy) => ReadOutcome::Busy,
        Ok(TranscriptPageResponse::Superseded) => ReadOutcome::Superseded,
        Ok(TranscriptPageResponse::Unavailable { .. }) | Err(_) => ReadOutcome::Failed,
    }
}

fn time_near(page: &HeldBlock, position: f64) -> f64 {
    let near = entry_near_position(&page.entries, position).map(EntryParts::ts);
    near.filter(|ts| *ts > 0.0)
        .or_else(|| {
            let mut times = page.entries.iter().map(|entry| entry.ts());
            times.find(|ts| *ts > 0.0)
        })
        .unwrap_or(f64::INFINITY)
}

fn one_block(page: HeldBlock) -> HeldBlocks {
    Shared::new(vec![Shared::new(page)])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotKind {
    Edge,
    Jump,
    Seek,
}

/// The one read that counts. A newer one takes its place.
#[derive(Debug, Clone, Copy)]
struct Slot {
    sequence: u64,
    kind: SlotKind,
}

/// The timelines asked for so far, for one session.
#[derive(Default)]
struct RequestedTimelines {
    session_id: String,
    ids: RefCell<HashSet<String>>,
    tries: RefCell<HashMap<String, usize>>,
}

type WindowKey = (
    Shared<Transcript>,
    HeldBlocks,
    Shared<Timelines>,
    f64,
    Option<Shared<Vec<TimeRange>>>,
);

/// What the last drawing showed.
#[derive(Clone)]
struct Drawn {
    options: ConversationPagingOptions,
    enabled: bool,
    window: Option<Shared<PagingWindow>>,
    owed: Option<Target>,
    /// The turn to look for.
    locate: Option<String>,
    timelines_ready: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct OwedKey {
    owed: Option<Target>,
    timelines_ready: bool,
    key: String,
    project_id: Option<String>,
    request_key: String,
}

type LocateKey = (Option<String>, String, Option<String>, String, String);
type TimelinesKey = (
    bool,
    Option<Shared<Transcript>>,
    Option<String>,
    String,
    String,
    u32,
);

pub struct Pager {
    itself: Weak<Self>,
    window: Rc<dyn ConversationWindow>,
    redraw: Rc<dyn Fn()>,
    state: RefCell<Shared<PagingState>>,
    /// The timelines, and the session they are of.
    timelines: RefCell<(String, Shared<Timelines>)>,
    /// What another session has until it is answered. One object, so the window is not built again for it.
    no_timelines: Shared<Timelines>,
    built: RefCell<Option<(WindowKey, Shared<PagingWindow>)>>,
    drawn: RefCell<Option<Drawn>>,
    reader_uuid: RefCell<Option<String>>,
    reader_ts: Cell<f64>,
    slot: Cell<Option<Slot>>,
    sequence: Cell<u64>,
    busy_retries: Cell<u32>,
    requested: RefCell<Rc<RequestedTimelines>>,
    timeline_retries: Cell<u32>,
    timelines_effect: Effect<TimelinesKey>,
    owed_effect: Effect<OwedKey>,
    locate_effect: Effect<LocateKey>,
}

impl Pager {
    /// `redraw` draws the component again. The pager ends when nobody holds it.
    #[must_use]
    pub fn new(
        window: Rc<dyn ConversationWindow>,
        redraw: Rc<dyn Fn()>,
        options: &ConversationPagingOptions,
    ) -> Rc<Self> {
        let state = initial_state(&options.reset_key, options.opening_ts, 0, options.visit_ts);
        Rc::new_cyclic(|itself| Self {
            itself: itself.clone(),
            window,
            redraw,
            state: RefCell::new(state.into()),
            timelines: RefCell::new((options.session_id.clone(), Shared::default())),
            no_timelines: Shared::default(),
            built: RefCell::default(),
            drawn: RefCell::default(),
            reader_uuid: RefCell::default(),
            reader_ts: Cell::new(f64::INFINITY),
            slot: Cell::default(),
            sequence: Cell::default(),
            busy_retries: Cell::default(),
            requested: RefCell::new(Rc::new(RequestedTimelines {
                session_id: options.session_id.clone(),
                ..RequestedTimelines::default()
            })),
            timeline_retries: Cell::default(),
            timelines_effect: Effect::default(),
            owed_effect: Effect::default(),
            locate_effect: Effect::default(),
        })
    }

    /// What to draw now.
    pub fn draw(self: &Rc<Self>, options: ConversationPagingOptions) -> ConversationPaging {
        let response = options.response.clone();
        let conversations = conversations_of(response.as_ref());
        let enabled = is_paging_mode(conversations);
        let tail = response.as_ref().map(|response| &response.entries);
        let timelines = self.timelines_of(&options.session_id);
        let turn = options.turn_uuid.as_deref();

        let (state, window) = loop {
            let state = self.state.borrow().clone();
            let inputs = StateInputs {
                reset_key: &options.reset_key,
                opening_ts: options.opening_ts,
                visit_ts: options.visit_ts,
                enabled,
                tail,
            };
            let next = reconcile_inputs(&state, &inputs);
            let window = response.as_ref().filter(|_| enabled).map(|response| {
                self.build(response, &next, &timelines, options.time_ranges.as_ref())
            });
            let next = reconcile_window(&next, window.as_deref(), enabled, turn, tail);
            if next == state {
                break (state, window);
            }
            self.state.replace(next);
        };

        let owed = state
            .target
            .filter(|target| enabled && target.attempts < MAX_TARGET_ATTEMPTS);
        let is_held = |turn: &str| {
            window
                .as_ref()
                .is_none_or(|window| window.time_by_uuid.contains_key(turn))
        };
        let is_done = |turn: &str| {
            let locate = state.locate.as_ref();
            locate.is_some_and(|locate| locate.uuid == turn && locate.done)
        };
        let locate = turn.filter(|turn| enabled && !is_held(turn) && !is_done(turn));
        let locate = locate.map(str::to_owned);
        let timelines_ready = conversations.is_none_or(|conversations| {
            conversations.iter().all(|extent| {
                !has_timeline(extent) || timelines.contains_key(&extent.conversation_id)
            })
        });

        let edge = |hole: bool, failed: bool| {
            let status = if failed {
                EdgeStatus::Error
            } else {
                EdgeStatus::Loading
            };
            hole.then_some(status)
        };
        let (at_top, at_bottom) = window.as_ref().map_or((false, false), |window| {
            (window.top_hole.is_some(), window.bottom_hole.is_some())
        });
        let paging = ConversationPaging {
            enabled,
            entries: window
                .as_ref()
                .map(|window| window.entries.clone())
                .or_else(|| tail.cloned())
                .unwrap_or_default(),
            top_edge: edge(at_top, state.errors.top),
            bottom_edge: edge(at_bottom, state.errors.bottom),
            generation: state.generation,
            opening: state.opening.clone(),
            jumping: enabled && (state.jump.is_some() || owed.is_some() || locate.is_some()),
            jump_label_ts: state
                .jump
                .and_then(|jump| jump.label_ts)
                .or(owed.map(|owed| owed.ts)),
            history_unloaded: at_top || at_bottom,
            turn_target: options.turn_uuid.clone().filter(|_| locate.is_none()),
            copy_notice: copy_notice(window.as_deref(), conversations),
            pager: Rc::clone(self),
            window: window.clone(),
        };
        self.drawn.replace(Some(Drawn {
            options,
            enabled,
            window,
            owed,
            locate,
            timelines_ready,
        }));
        paging
    }

    /// Asks for what the last drawing has to have.
    pub fn after_draw(&self) {
        let Some(drawn) = self.drawn.borrow().clone() else {
            return;
        };
        let options = &drawn.options;
        let of_timelines = (
            drawn.enabled,
            options.response.clone(),
            options.project_id.clone(),
            options.session_id.clone(),
            options.request_key.clone(),
            self.timeline_retries.get(),
        );
        self.timelines_effect.update(of_timelines, |_| {
            self.ask_timelines(&drawn);
            None
        });
        let key = self.state.borrow().key.clone();
        let of_owed = OwedKey {
            owed: drawn.owed,
            timelines_ready: drawn.timelines_ready,
            key: key.clone(),
            project_id: options.project_id.clone(),
            request_key: options.request_key.clone(),
        };
        self.owed_effect.update(of_owed, |of| {
            if let Some(owed) = of.owed.filter(|_| of.timelines_ready) {
                self.go_to_moment(&drawn, owed.ts, &of.key);
            }
            None
        });
        let of_locate = (
            drawn.locate.clone(),
            key,
            options.project_id.clone(),
            options.session_id.clone(),
            options.request_key.clone(),
        );
        self.locate_effect.update(of_locate, |(turn, key, ..)| {
            if let Some(turn) = turn {
                self.locate(&drawn, turn, key);
            }
            None
        });
    }

    /// The history past an edge is about to show.
    pub fn near_edge(&self, edge: WindowEdge) {
        if !self.state.borrow().errors.at(edge) {
            self.read_edge(edge);
        }
    }

    pub fn retry(&self, edge: WindowEdge) {
        self.change(|state| state.errors.set(edge, false));
        self.busy_retries.set(0);
        self.read_edge(edge);
    }

    /// The row at the top of what the reader sees.
    pub fn reader_moved(&self, uuid: Option<&str>) {
        self.reader_uuid.replace(uuid.map(str::to_owned));
    }

    pub fn jump_to_latest(&self) {
        self.slot.set(None);
        self.reader_uuid.replace(None);
        self.reader_ts.set(f64::INFINITY);
        let locate = self.settled_turn();
        self.change(|state| {
            state.blocks = HeldBlocks::default();
            state.anchor_ts = f64::INFINITY;
            state.generation += 1;
            state.opening = Some(InitialPosition::Bottom);
            state.errors = EdgeErrors::default();
            state.jump = None;
            state.target = None;
            state.locate = locate;
        });
    }

    pub fn jump_to_start(&self) {
        let Some((drawn, window)) = self.shown() else {
            return;
        };
        let Some(first) = window.target_at(0.0) else {
            return;
        };
        let locate = self.settled_turn();
        let Some(request) = window.request_for_position(&first.conversation_id, first.position)
        else {
            self.slot.set(None);
            self.change(|state| {
                state.anchor_ts = f64::NEG_INFINITY;
                state.generation += 1;
                state.opening = Some(InitialPosition::Top);
                state.target = None;
                state.locate = locate;
            });
            return;
        };
        let sequence = self.take_slot(SlotKind::Jump);
        let key = self.key();
        self.change(|state| {
            state.jump = Some(Jump {
                label_ts: Some(first.ts).filter(|ts| ts.is_finite()),
            });
            state.target = None;
            state.locate = locate;
        });
        let (asked, itself) = (self.read_page(&drawn, request), self.itself.clone());
        self.go(async move {
            let outcome = outcome_of(asked).await;
            let Some(pager) = itself
                .upgrade()
                .filter(|pager| pager.release_slot(sequence, &key))
            else {
                return;
            };
            match outcome {
                ReadOutcome::Reset => pager.jump_to_latest(),
                ReadOutcome::Page(page) => {
                    pager.reader_uuid.replace(None);
                    pager.reader_ts.set(f64::NEG_INFINITY);
                    pager.change(|state| {
                        state.blocks = one_block(page);
                        state.anchor_ts = f64::NEG_INFINITY;
                        state.generation += 1;
                        state.opening = Some(InitialPosition::Top);
                        state.errors = EdgeErrors::default();
                        state.jump = None;
                    });
                }
                _ => pager.change(|state| state.jump = None),
            }
        });
    }

    /// Goes to a position of the whole transcript, as the scrollbar is dragged there. `None` lets go of it.
    pub fn seek_logical(&self, logical: Option<f64>) -> Running<FarSeekOutcome> {
        let Some(logical) = logical else {
            self.end_seek();
            return self.answered(FarSeekOutcome::Dropped);
        };
        let shown = self.shown();
        let located = shown
            .as_ref()
            .and_then(|(_, window)| window.target_at(logical));
        let (Some((drawn, window)), Some(located)) = (shown, located) else {
            return self.answered(FarSeekOutcome::Failed);
        };
        let Some(request) = window.request_for_position(&located.conversation_id, located.position)
        else {
            self.end_seek();
            self.change(|state| {
                state.anchor_ts = located.ts;
                state.target = None;
            });
            return self.answered(FarSeekOutcome::Landed);
        };
        let sequence = self.take_slot(SlotKind::Seek);
        let key = self.key();
        let (asked, itself) = (self.read_page(&drawn, request), self.itself.clone());
        self.go(async move {
            let outcome = outcome_of(asked).await;
            let Some(pager) = itself
                .upgrade()
                .filter(|pager| pager.release_slot(sequence, &key))
            else {
                return FarSeekOutcome::Dropped;
            };
            let page = match outcome {
                ReadOutcome::Reset => {
                    pager.jump_to_latest();
                    return FarSeekOutcome::Dropped;
                }
                ReadOutcome::Page(page) => page,
                _ => return FarSeekOutcome::Failed,
            };
            let anchor = time_near(&page, located.position);
            pager.reader_uuid.replace(None);
            pager.reader_ts.set(anchor);
            pager.change(|state| {
                state.blocks = one_block(page);
                state.anchor_ts = anchor;
                state.errors = EdgeErrors::default();
                state.target = None;
            });
            FarSeekOutcome::Landed
        })
    }

    fn build(
        &self,
        response: &Shared<Transcript>,
        state: &PagingState,
        timelines: &Shared<Timelines>,
        time_ranges: Option<&Shared<Vec<TimeRange>>>,
    ) -> Shared<PagingWindow> {
        let key = (
            response.clone(),
            state.blocks.clone(),
            timelines.clone(),
            state.anchor_ts,
            time_ranges.cloned(),
        );
        if let Some((known, window)) = &*self.built.borrow()
            && *known == key
        {
            return window.clone();
        }
        let window = Shared::new(build_paging_window(&PagingInput {
            tail: &response.entries,
            conversations: conversations_of(Some(response)).unwrap_or_default(),
            blocks: &state.blocks,
            timelines,
            anchor_ts: state.anchor_ts,
            time_ranges: time_ranges.map(|ranges| ranges.as_slice()),
        }));
        self.built.replace(Some((key, window.clone())));
        window
    }

    fn timelines_of(&self, session_id: &str) -> Shared<Timelines> {
        let timelines = self.timelines.borrow();
        if timelines.0 == session_id {
            timelines.1.clone()
        } else {
            self.no_timelines.clone()
        }
    }

    fn change(&self, change: impl FnOnce(&mut PagingState)) {
        let next = self.state.borrow().with(change);
        self.state.replace(next);
        (self.redraw)();
    }

    /// The last drawing, with its window.
    fn shown(&self) -> Option<(Drawn, Shared<PagingWindow>)> {
        let drawn = self.drawn.borrow().clone()?;
        let window = drawn.window.clone()?;
        Some((drawn, window))
    }

    fn key(&self) -> String {
        self.state.borrow().key.clone()
    }

    fn go<T: 'static>(&self, work: impl Future<Output = T> + 'static) -> Running<T> {
        start(|work| self.window.spawn(work), work)
    }

    fn answered(&self, outcome: FarSeekOutcome) -> Running<FarSeekOutcome> {
        self.go(async move { outcome })
    }

    fn read_page(&self, drawn: &Drawn, request: PageRequest) -> Answer<TranscriptPageResponse> {
        self.window.transcript_page(TranscriptPageRequest {
            project_id: Some(drawn.options.project_id.clone()),
            conversation_id: request.conversation_id,
            direction: request.direction,
            cursor: request.cursor,
            position: request.position.map(Into::into),
            until_position: Some(request.until_position.into()),
            source_token: request.source_token,
            request_key: Some(drawn.options.request_key.clone()),
        })
    }

    /// The time of the row the reader is at, the last known one when the window does not hold it any more.
    fn reader_time(&self) -> f64 {
        let window = self.shown().map(|(_, window)| window);
        let time_of = |uuid: &str| window.as_ref()?.time_by_uuid.get(uuid).copied();
        if let Some(ts) = self.reader_uuid.borrow().as_deref().and_then(time_of) {
            self.reader_ts.set(ts);
            return ts;
        }
        if self.reader_ts.get().is_finite() {
            return self.reader_ts.get();
        }
        let last = window.as_ref().and_then(|window| window.entries.last());
        last.and_then(|last| time_of(last.uuid()))
            .unwrap_or(f64::INFINITY)
    }

    fn take_slot(&self, kind: SlotKind) -> u64 {
        let sequence = self.sequence.get() + 1;
        self.sequence.set(sequence);
        self.slot.set(Some(Slot { sequence, kind }));
        sequence
    }

    /// Whether an answer still counts: no newer read took its place, and the window shows the same tab.
    fn release_slot(&self, sequence: u64, key: &str) -> bool {
        if self.slot.get().is_none_or(|slot| slot.sequence != sequence) {
            return false;
        }
        self.slot.set(None);
        self.state.borrow().key == key
    }

    fn end_seek(&self) {
        if self
            .slot
            .get()
            .is_some_and(|slot| slot.kind == SlotKind::Seek)
        {
            self.slot.set(None);
        }
    }

    /// The reader went somewhere by themselves, so the turn that was asked for is not looked for any more.
    fn settled_turn(&self) -> Option<Locate> {
        let drawn = self.drawn.borrow();
        let uuid = drawn.as_ref()?.options.turn_uuid.clone()?;
        Some(Locate { uuid, done: true })
    }

    fn read_edge(&self, edge: WindowEdge) {
        let Some((drawn, window)) = self.shown() else {
            return;
        };
        let Some(request) = window.request_for(edge) else {
            return;
        };
        if self.slot.get().is_some() {
            return;
        }
        // As in the original, a read goes on after its conversation closed, and asks again when the reader is busy.
        let Some(pager) = self.itself.upgrade() else {
            return;
        };
        let sequence = self.take_slot(SlotKind::Edge);
        let key = self.key();
        let asked = self.read_page(&drawn, request.clone());
        self.go(async move {
            let outcome = outcome_of(asked).await;
            if !pager.release_slot(sequence, &key) {
                return;
            }
            let page = match outcome {
                ReadOutcome::Reset => return pager.jump_to_latest(),
                ReadOutcome::Superseded => return,
                ReadOutcome::Busy if pager.busy_retries.get() < MAX_BUSY_RETRIES => {
                    pager.busy_retries.set(pager.busy_retries.get() + 1);
                    let window = Rc::clone(&pager.window);
                    window.set_timeout(BUSY_RETRY_MS, Box::new(move || pager.read_edge(edge)));
                    return;
                }
                ReadOutcome::Page(page) if page_fits_request(&request, &page) => Some(page),
                _ => None,
            };
            pager.busy_retries.set(0);
            let reader = pager.reader_time();
            pager.change(|state| match page {
                Some(page) => {
                    let limits = HeldLimits::default();
                    state.blocks = insert_block(&state.blocks, Shared::new(page), reader, limits);
                    state.anchor_ts = reader;
                    state.errors.set(edge, false);
                }
                None => state.errors.set(edge, true),
            });
        });
    }

    /// Runs `run` later, if the pager is still there.
    fn later(&self, delay_ms: f64, run: impl FnOnce(&Self) + 'static) {
        let itself = self.itself.clone();
        let run = move || {
            if let Some(pager) = itself.upgrade() {
                run(&pager);
            }
        };
        self.window.set_timeout(delay_ms, Box::new(run));
    }

    fn ask_timelines(&self, drawn: &Drawn) {
        let options = &drawn.options;
        let Some(conversations) =
            conversations_of(options.response.as_ref()).filter(|_| drawn.enabled)
        else {
            return;
        };
        if self.requested.borrow().session_id != options.session_id {
            self.requested.replace(Rc::new(RequestedTimelines {
                session_id: options.session_id.clone(),
                ..RequestedTimelines::default()
            }));
        }
        let requested = Rc::clone(&self.requested.borrow());
        for extent in conversations.iter().filter(|extent| has_timeline(extent)) {
            let id = extent.conversation_id.clone();
            if !requested.ids.borrow_mut().insert(id.clone()) {
                continue;
            }
            let asked = self.window.timeline(TranscriptTimelineRequest {
                project_id: Some(options.project_id.clone()),
                conversation_id: id.clone(),
                request_key: Some(format!("{}:timeline:{id}", options.request_key)),
            });
            let (itself, requested) = (self.itself.clone(), Rc::clone(&requested));
            self.go(async move {
                let reply = asked.await.unwrap_or(TranscriptTimelineResponse::Busy);
                if let Some(pager) = itself.upgrade() {
                    pager.keep_timeline(&requested, id, reply);
                }
            });
        }
    }

    fn keep_timeline(
        &self,
        requested: &Rc<RequestedTimelines>,
        id: String,
        reply: TranscriptTimelineResponse,
    ) {
        if reply == TranscriptTimelineResponse::Superseded
            || !Rc::ptr_eq(requested, &self.requested.borrow())
        {
            return;
        }
        let tries = {
            let mut tries = requested.tries.borrow_mut();
            let tries = tries.entry(id.clone()).or_default();
            *tries += 1;
            *tries
        };
        let can_retry = matches!(
            reply,
            TranscriptTimelineResponse::Busy
                | TranscriptTimelineResponse::Unavailable {
                    reason: TranscriptPageUnavailableReason::WorkerUnavailable
                }
        );
        if let Some(delay) = TIMELINE_RETRY_DELAYS_MS
            .get(tries - 1)
            .filter(|_| can_retry)
        {
            let requested = Rc::clone(requested);
            self.later(*delay, move |pager| {
                if Rc::ptr_eq(&requested, &pager.requested.borrow()) {
                    requested.ids.borrow_mut().remove(&id);
                    pager.timeline_retries.set(pager.timeline_retries.get() + 1);
                    (pager.redraw)();
                }
            });
            return;
        }
        let samples = match reply {
            TranscriptTimelineResponse::Ok { samples, .. } => samples,
            _ => Vec::new(),
        };
        let samples = samples.iter().map(|sample| TimelineSample {
            position: sample.position.get(),
            ts: sample.ts.get(),
        });
        let samples = samples.collect();
        let known = self.timelines_of(&requested.session_id);
        let next = known.with(|timelines| {
            timelines.insert(id, samples);
        });
        self.timelines.replace((requested.session_id.clone(), next));
        (self.redraw)();
    }

    /// Loads the history around a moment the window has to hold.
    fn go_to_moment(&self, drawn: &Drawn, ts: f64, key: &str) {
        let request = drawn
            .window
            .as_ref()
            .and_then(|window| window.request_for_time(ts));
        let sequence = self.take_slot(SlotKind::Jump);
        let Some(request) = request else {
            self.release_slot(sequence, key);
            self.settle_moment(ts, key, None);
            return;
        };
        let asked = self.read_page(drawn, request);
        let (itself, key) = (self.itself.clone(), key.to_owned());
        self.go(async move {
            let outcome = outcome_of(asked).await;
            if let Some(pager) = itself
                .upgrade()
                .filter(|pager| pager.release_slot(sequence, &key))
            {
                let page = match outcome {
                    ReadOutcome::Page(page) => Some(page),
                    _ => None,
                };
                pager.settle_moment(ts, &key, page);
            }
        });
    }

    fn settle_moment(&self, ts: f64, key: &str, page: Option<HeldBlock>) {
        let owed = {
            let state = self.state.borrow();
            state
                .target
                .filter(|target| state.key == key && target.ts == ts)
        };
        let Some(owed) = owed else {
            return;
        };
        self.change(|state| {
            if let Some(page) = page {
                state.blocks = one_block(page);
                state.generation += 1;
            }
            state.anchor_ts = ts;
            state.target = Some(Target {
                ts,
                attempts: owed.attempts + 1,
            });
        });
    }

    /// Finds the page a turn is on.
    fn locate(&self, drawn: &Drawn, turn: &str, key: &str) {
        let sequence = self.take_slot(SlotKind::Jump);
        let options = &drawn.options;
        let asked = self.window.locate_turn(TranscriptLocateRequest {
            project_id: Some(options.project_id.clone()),
            session_id: options.session_id.clone(),
            turn_uuid: turn.to_owned(),
            request_key: Some(format!("{}:locate", options.request_key)),
            turn_ts: None,
            chunk_id: None,
        });
        let (itself, key, turn) = (self.itself.clone(), key.to_owned(), turn.to_owned());
        self.go(async move {
            let reply = asked.await.unwrap_or(TranscriptLocateResponse::NotFound);
            let Some(pager) = itself
                .upgrade()
                .filter(|pager| pager.release_slot(sequence, &key))
            else {
                return;
            };
            let held = match reply {
                TranscriptLocateResponse::Found { page } => {
                    let page = HeldBlock::from(page);
                    let entry = page.entries.iter().find(|entry| entry.uuid() == turn);
                    let ts = entry.map(|entry| entry.ts()).filter(|ts| *ts > 0.0);
                    let ts = ts.unwrap_or_else(|| time_near(&page, page.start_position));
                    Some((one_block(page), ts, true))
                }
                TranscriptLocateResponse::InTail => {
                    Some((HeldBlocks::default(), f64::INFINITY, false))
                }
                _ => None,
            };
            pager.change(|state| {
                if let Some((blocks, anchor_ts, is_new_page)) = held {
                    state.blocks = blocks;
                    state.anchor_ts = anchor_ts;
                    state.generation += 1;
                    state.opening = None;
                    if is_new_page {
                        state.errors = EdgeErrors::default();
                    }
                }
                state.locate = Some(Locate {
                    uuid: turn,
                    done: true,
                });
            });
        });
    }
}

fn conversations_of(response: Option<&Shared<Transcript>>) -> Option<&[ConversationExtent]> {
    response?.about.conversations.as_deref()
}

/// Whether part of a conversation is not loaded and has times to show for it.
fn has_timeline(extent: &ConversationExtent) -> bool {
    extent.pageable && extent.has_timestamps && extent.tail_start_position > 0.0
}

fn copy_notice(
    window: Option<&PagingWindow>,
    conversations: Option<&[ConversationExtent]>,
) -> Option<Entry> {
    let hole = window?.top_hole.as_ref()?;
    let extent = conversations?
        .iter()
        .find(|extent| extent.conversation_id == hole.conversation_id)?;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "positions are whole byte counts"
    )]
    let text = truncation_notice_text(hole.end_position as u64, extent.total_position.get() as u64);
    Some(Shared::new(TranscriptEntry::System {
        uuid: format!(
            "kangentic-truncated:{}:{}",
            hole.conversation_id, hole.end_position
        ),
        ts: 0.0.into(),
        ts_precision: None,
        subtype: TranscriptSystemSubtype::Truncated.into(),
        text,
        origin: None,
        earlier_history: None,
    }))
}
