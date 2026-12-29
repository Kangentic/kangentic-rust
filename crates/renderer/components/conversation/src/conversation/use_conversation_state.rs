//! Holds a task's conversation for the window that shows it: `use-conversation-state.ts`.
//!
//! [`Conversation`] is the hook without its screen library, as [`Pager`] is for the history. The host calls
//! [`use_conversation_state`] and draws what comes back with `ConversationBody`.

use kangentic_ui_stores_board::screen::use_effect_each_drawing;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use dioxus::core::{schedule_update, use_hook};
use indexmap::IndexSet;
use kangentic_i18n::{Locale, t};
use kangentic_shared_domain::conversation::transcript_to_markdown;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    ConversationTabRequest, Number, OrUnknown, SessionRecordStatus, TaskReportRouteColumn,
    TranscriptBlock, TranscriptDeltaResponse, TranscriptEntry, TranscriptGetRequest,
    TranscriptGetResponse, TranscriptsGetResult,
};
use kangentic_ui_hooks::reactive::Effect;
use kangentic_ui_stores_board::screen::Life;
use kangentic_ui_stores_board::sessions::PendingTuiAnchor;
use kangentic_ui_stores_board::{Shared, Subscription, start};

use super::conversation_paging::{Tail, TimeRange};
use super::conversation_view::{ConversationViewPaging, InitialPosition};
use super::display_rows::{DisplayRows, reconcile_display_rows};
use super::entry::{Entry, EntryParts};
use super::route_slice::{
    ALL_CONVERSATION_TAB, ConversationSlice, column_time_ranges, first_entry_of_stay,
    isolated_swimlane_ids_from_key, isolated_swimlane_ids_key, slice_conversation_by_route,
};
use super::tui_anchor::match_tui_viewport_to_row;
use super::use_conversation_paging::{
    ConversationPaging, ConversationPagingOptions, Pager, Transcript,
};
use super::window::{ConversationWindow, use_conversation_window};

/// How often 0.74.0 reads a conversation that is still going. Here it is the most that a new turn waits.
const LIVE_REFRESH_MS: f64 = 2500.0;
/// How long after an answer such a conversation is read again. Without news that costs a look at its files.
const LIVE_REST_MS: f64 = 500.0;
/// A read of more than 50 ms, such as one from a host, is followed by a rest of this many times its length, as long as
/// the next one then begins no later than in 0.74.0.
const LIVE_REST_FACTOR: f64 = 10.0;
/// How long after a failed first read it is tried again.
const READER_RETRY_MS: f64 = 5000.0;
const COPIED_MS: f64 = 1500.0;

type Route = Shared<Vec<TaskReportRouteColumn>>;
pub type IsTaskLive = Rc<dyn Fn(&str) -> bool>;

const fn all_selection() -> ConversationTabRequest {
    ConversationTabRequest {
        swimlane_id: None,
        visit_started_at: None,
    }
}

/// What the host gives. Each request is one object: another one is another request, even for the same tab.
#[derive(Clone, Default)]
pub struct ConversationStateOptions {
    pub project_id: Option<String>,
    /// Any session of the task.
    pub anchor_session_id: String,
    /// The window, for its reads of the history.
    pub request_key: String,
    /// The tab an open asks for.
    pub tab_request: Option<Shared<ConversationTabRequest>>,
    /// The turn a search hit asks for.
    pub scroll_target: Option<String>,
    pub on_scroll_consumed: Option<Rc<dyn Fn()>>,
    /// The lines the terminal showed, to open at the same place.
    pub tui_anchor: Option<Shared<PendingTuiAnchor>>,
    pub on_tui_anchor_consumed: Option<Rc<dyn Fn()>>,
    /// Whether an agent runs for the task. It is called while the component is drawn.
    pub is_task_live: Option<IsTaskLive>,
}

/// What `ConversationBody` draws, and what it can do.
#[derive(Clone)]
pub struct ConversationState {
    pub response: Option<Shared<Transcript>>,
    pub ready: bool,
    pub task_id: Option<String>,
    pub route: Route,
    pub show_tabs: bool,
    pub active_tab: String,
    /// The column whose tab shows. `None` for all.
    pub column_on_screen: Option<TaskReportRouteColumn>,
    pub isolated_swimlane_ids: Shared<IndexSet<String>>,
    pub paging: ConversationPaging,
    pub view_paging: Option<ConversationViewPaging>,
    pub slice: Option<Shared<ConversationSlice>>,
    pub visible_entries: Tail,
    pub view_scroll_target: Option<String>,
    pub view_initial_position: InitialPosition,
    pub search_placeholder: Option<String>,
    pub copied: bool,
    conversation: Rc<Conversation>,
}

/// Never equal: the original draws the body again each time its host is drawn.
impl PartialEq for ConversationState {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

impl ConversationState {
    pub fn select_tab(&self, tab: &str) {
        self.conversation.select_tab(tab);
    }

    /// The view scrolled to what was asked for.
    pub fn consume_scroll(&self) {
        self.conversation.consume_scroll();
    }

    pub fn copy_markdown(&self) {
        self.conversation.copy_markdown();
    }
}

/// Holds a task's conversation: its tail, its route, the open tab and the pages around the reader.
///
/// Call it in the component that hosts the conversation, once. It asks the core by itself.
#[must_use]
pub fn use_conversation_state(options: ConversationStateOptions) -> ConversationState {
    let window = use_conversation_window();
    let conversation = use_hook(|| {
        let redraw = schedule_update();
        Conversation::new(window, Rc::new(move || redraw()))
    });
    let state = conversation.draw(options);
    use_effect_each_drawing(move || conversation.after_draw());
    state
}

/// Equal for the same route: a poll that brings it again keeps the one that is held.
#[must_use]
pub fn route_signature(route: &[TaskReportRouteColumn]) -> String {
    let columns = route.iter().map(|column| {
        let visits: Vec<&str> = column
            .visits
            .iter()
            .map(|visit| visit.started_at.as_str())
            .collect();
        format!(
            "{}:{}:{}:{}:{}",
            column.swimlane_id,
            column.name,
            column.color,
            column.icon.as_deref().unwrap_or_default(),
            visits.join(",")
        )
    });
    columns.collect::<Vec<_>>().join("|")
}

/// The conversation after a change of it. `None` when the change is not one of what is held.
#[must_use]
pub fn response_after_delta(
    held: Option<&Transcript>,
    delta: TranscriptDeltaResponse,
) -> Option<Transcript> {
    let held = held.filter(|held| held.about.revision == delta.base_revision)?;
    let count = |number: Number| {
        number
            .as_i64()
            .and_then(|whole| usize::try_from(whole).ok())
    };
    let mut entries: Vec<Entry> = held.entries.to_vec();
    entries.truncate(count(delta.length).unwrap_or_default());
    for (index, entry) in delta.upserts {
        let entry = Shared::new(entry);
        match count(index) {
            Some(index) if index < entries.len() => entries[index] = entry,
            Some(index) if index == entries.len() => entries.push(entry),
            // The core sends each new turn in order, so there is none past the end.
            _ => {}
        }
    }
    Some(Transcript {
        about: TranscriptGetResponse {
            session_id: delta.session_id,
            task_id: delta.task_id,
            task_title: delta.task_title,
            agent_name: delta.agent_name,
            started_at: delta.started_at,
            session_status: delta.session_status,
            source: delta.source,
            source_path: delta.source_path,
            entries: Vec::new(),
            degraded: delta.degraded,
            unavailable_reason: delta.unavailable_reason,
            sessions: delta.sessions,
            revision: delta.revision,
            archived_agent_name: delta.archived_agent_name,
            conversations: delta.conversations,
        },
        entries: Shared::new(entries),
    })
}

/// Equal for a conversation that shows the same.
///
/// The number of turns and the last one stand for all of them, as in the original. A change in the middle of the
/// conversation does not show until the end changes too.
#[must_use]
pub fn transcript_signature(response: Option<&Transcript>) -> String {
    let Some(Transcript { about, entries }) = response else {
        return "null".to_owned();
    };
    let last = entries.last();
    let last_length = last.map_or(0, |last| match &**last {
        TranscriptEntry::Assistant { blocks, .. } => {
            let lengths = blocks.iter().map(|block| match block {
                TranscriptBlock::Text { text } | TranscriptBlock::Thinking { text } => {
                    js::length(text)
                }
                _ => 0,
            });
            lengths.sum()
        }
        TranscriptEntry::ToolResult { content, .. } => js::length(content),
        TranscriptEntry::User { text, .. } | TranscriptEntry::System { text, .. } => {
            js::length(text)
        }
        TranscriptEntry::Unknown(_) => 0,
    });
    format!(
        "{}:{}:{}:{last_length}:{}:{}:{}:{}",
        entries.len(),
        last.map_or("", |last| last.uuid()),
        Number::new(last.map_or(0.0, |last| last.ts())),
        about.session_status.as_ref().map_or("", status_text),
        i32::from(about.degraded),
        about.source.as_str(),
        isolated_swimlane_ids_key(&about.sessions),
    )
}

fn status_text(status: &OrUnknown<SessionRecordStatus>) -> &str {
    match status {
        OrUnknown::Known(status) => status.as_str(),
        OrUnknown::Unknown(text) => text,
    }
}

#[derive(Clone)]
struct RouteState {
    task_id: String,
    route: Route,
    /// The read this answered, so a column that is still missing after it is not waited for.
    read_request: u32,
}

/// What `useState` holds in the original.
struct Held {
    response: Option<Shared<Transcript>>,
    /// The session and project whose first read is over.
    settled: Option<FetchKey>,
    copied: bool,
    route: Option<RouteState>,
    route_read_request: u32,
    selection: ConversationTabRequest,
    applied_tab_request: Option<Shared<ConversationTabRequest>>,
    applied_scroll: Option<String>,
    shown_tab: String,
    /// Where the conversation opens, found once.
    initial_position: Option<InitialPosition>,
}

type FetchKey = (String, Option<String>);
type RouteKey = (Option<String>, Option<String>, Option<Number>, u32);
type LiveKey = (
    bool,
    Option<OrUnknown<SessionRecordStatus>>,
    bool,
    String,
    Option<String>,
);
type AnchorKey = (Option<Shared<Transcript>>, Option<Shared<PendingTuiAnchor>>);
type RangesKey = (Route, String);
type SliceKey = (
    Shared<Transcript>,
    Tail,
    Route,
    String,
    Shared<IndexSet<String>>,
    Option<f64>,
    Locale,
);

/// What was worked out, until what it came from is another value: `useMemo`.
struct Memo<K, T>(RefCell<Option<(K, T)>>);

impl<K, T> Default for Memo<K, T> {
    fn default() -> Self {
        Self(RefCell::new(None))
    }
}

impl<K: PartialEq, T: Clone> Memo<K, T> {
    fn get(&self, of: K, compute: impl FnOnce(&K) -> T) -> T {
        if let Some((known, value)) = &*self.0.borrow()
            && *known == of
        {
            return value.clone();
        }
        let value = compute(&of);
        self.0.replace(Some((of, value.clone())));
        value
    }
}

/// What the last drawing showed.
#[derive(Clone)]
struct Drawn {
    options: ConversationStateOptions,
    response: Option<Shared<Transcript>>,
    task_id: Option<String>,
    is_live: bool,
    anchor: Option<Shared<PendingTuiAnchor>>,
    visible_entries: Tail,
    copy_notice: Option<Entry>,
}

/// One round of reads of a conversation that is still going.
struct Poll {
    life: Life,
    session_id: String,
    project_id: Option<String>,
    want_whole: Cell<bool>,
    timer: RefCell<Option<Subscription>>,
}

pub struct Conversation {
    itself: Weak<Self>,
    window: Rc<dyn ConversationWindow>,
    redraw: Rc<dyn Fn()>,
    pager: RefCell<Option<Rc<Pager>>>,
    held: RefCell<Held>,
    drawn: RefCell<Option<Drawn>>,
    isolated: Memo<String, Shared<IndexSet<String>>>,
    ranges: Memo<RangesKey, Shared<Vec<TimeRange>>>,
    slices: Memo<SliceKey, Shared<ConversationSlice>>,
    fetch_effect: Effect<FetchKey>,
    route_effect: Effect<RouteKey>,
    live_effect: Effect<LiveKey>,
    anchor_effect: Effect<AnchorKey>,
}

impl Conversation {
    /// `redraw` draws the component again. Everything under way ends when nobody holds this.
    #[must_use]
    pub fn new(window: Rc<dyn ConversationWindow>, redraw: Rc<dyn Fn()>) -> Rc<Self> {
        Rc::new_cyclic(|itself| Self {
            itself: itself.clone(),
            window,
            redraw,
            pager: RefCell::default(),
            held: RefCell::new(Held {
                response: None,
                settled: None,
                copied: false,
                route: None,
                route_read_request: 0,
                selection: all_selection(),
                applied_tab_request: None,
                applied_scroll: None,
                shown_tab: ALL_CONVERSATION_TAB.to_owned(),
                initial_position: None,
            }),
            drawn: RefCell::default(),
            isolated: Memo::default(),
            ranges: Memo::default(),
            slices: Memo::default(),
            fetch_effect: Effect::default(),
            route_effect: Effect::default(),
            live_effect: Effect::default(),
            anchor_effect: Effect::default(),
        })
    }

    /// What to draw now.
    pub fn draw(self: &Rc<Self>, options: ConversationStateOptions) -> ConversationState {
        let time = self.window.local_time();
        let mut held = self.held.borrow_mut();
        if let Some(request) = &options.tab_request
            && held.applied_tab_request.as_ref() != Some(request)
        {
            held.applied_tab_request = Some(request.clone());
            held.route_read_request += 1;
            held.selection = ConversationTabRequest::clone(request);
        }
        if options.scroll_target != held.applied_scroll {
            held.applied_scroll.clone_from(&options.scroll_target);
            if is_named(options.scroll_target.as_ref()) {
                held.selection = all_selection();
            }
        }
        let response = held.response.clone();
        let task_id = response
            .as_ref()
            .and_then(|response| response.about.task_id.clone());
        let known_route = held
            .route
            .clone()
            .filter(|route| Some(&route.task_id) == task_id.as_ref());
        let reads_route = is_named(task_id.as_ref()) && is_named(options.project_id.as_ref());
        let route_loaded = !reads_route || known_route.is_some();
        // The original compares the read of the route of any task here.
        let route_was_read = held
            .route
            .as_ref()
            .is_some_and(|route| route.read_request == held.route_read_request);
        let route = known_route.map(|known| known.route).unwrap_or_default();
        let show_tabs = route.len() >= 2;
        let column = |id: &str| {
            route
                .iter()
                .find(|column| column.swimlane_id == id)
                .cloned()
        };
        let selected = held.selection.swimlane_id.clone();
        let requested_column = selected.as_deref().and_then(column);
        let awaiting_column = selected.is_some() && requested_column.is_none() && !route_was_read;
        let column_on_screen = if awaiting_column {
            column(&held.shown_tab)
        } else {
            requested_column
        };
        let column_on_screen = column_on_screen.filter(|_| show_tabs);
        let active_tab = column_on_screen
            .as_ref()
            .map_or(ALL_CONVERSATION_TAB, |column| &column.swimlane_id)
            .to_owned();
        if !awaiting_column {
            held.shown_tab.clone_from(&active_tab);
        }

        let sessions = response
            .as_ref()
            .map_or(&[][..], |response| &response.about.sessions);
        let isolated_swimlane_ids = self
            .isolated
            .get(isolated_swimlane_ids_key(sessions), |key| {
                Shared::new(isolated_swimlane_ids_from_key(key))
            });
        let time_ranges = (active_tab != ALL_CONVERSATION_TAB).then(|| {
            self.ranges
                .get((route.clone(), active_tab.clone()), |(route, tab)| {
                    Shared::new(column_time_ranges(route, tab, &time))
                })
        });
        let shows_selected = selected.as_deref() == Some(active_tab.as_str());
        let visit = held
            .selection
            .visit_started_at
            .clone()
            .filter(|visit| shows_selected && !visit.is_empty());
        #[expect(
            clippy::cast_precision_loss,
            reason = "a time in milliseconds is exact"
        )]
        let visit_ts = visit
            .as_deref()
            .and_then(|visit| js::parse_date(visit, &time.zone))
            .map(|ts| ts as f64);
        let first_range = time_ranges.as_ref().and_then(|ranges| ranges.first());
        let opening_ts = first_range.map(|range| visit_ts.unwrap_or(range.start));

        let fetch_key = (
            options.anchor_session_id.clone(),
            options.project_id.clone(),
        );
        // A target with no name asks for nothing, and still comes before the stay. The original keeps it too.
        let (nameless_scroll, scroll_target) = if options.scroll_target.as_deref() == Some("") {
            (options.scroll_target.clone(), None)
        } else {
            (None, options.scroll_target.clone())
        };
        let paging_options = ConversationPagingOptions {
            response: response.clone(),
            project_id: options.project_id.clone(),
            session_id: options.anchor_session_id.clone(),
            request_key: options.request_key.clone(),
            reset_key: format!("{fetch_key:?}|{active_tab}"),
            time_ranges,
            opening_ts,
            visit_ts,
            turn_uuid: scroll_target,
        };
        let paging = self.pager(&paging_options).draw(paging_options);
        let has_top_hole = paging
            .window
            .as_ref()
            .is_some_and(|window| window.top_hole.is_some());
        let mut times = paging.entries.iter().map(|entry| entry.ts());
        let loaded_from = has_top_hole.then(|| times.find(|ts| *ts > 0.0)).flatten();
        let slice = response.as_ref().filter(|_| show_tabs).map(|response| {
            let of = (
                response.clone(),
                paging.entries.clone(),
                route.clone(),
                active_tab.clone(),
                isolated_swimlane_ids.clone(),
                loaded_from,
                time.locale,
            );
            self.slices
                .get(of, |(_, entries, route, tab, isolated, from, _)| {
                    Shared::new(slice_conversation_by_route(
                        entries, route, tab, isolated, *from, &time,
                    ))
                })
        });
        let visible_entries = match &slice {
            Some(slice) => slice.entries.clone(),
            None => paging.entries.clone(),
        };
        let visit_scroll = match (&slice, &selected, &visit) {
            (Some(slice), Some(column), Some(visit)) => first_entry_of_stay(slice, column, visit),
            _ => None,
        };

        let anchor = options
            .tui_anchor
            .clone()
            .filter(|anchor| anchor.session_id == options.anchor_session_id);
        if let (None, Some(response)) = (&held.initial_position, &response) {
            held.initial_position = Some(opening_place(anchor.as_deref(), &response.entries));
        }
        let first_shown = visible_entries
            .first()
            .filter(|_| column_on_screen.is_some());
        let view_initial_position = match (&paging.opening, first_shown) {
            (Some(opening), _) => opening.clone(),
            (None, Some(first)) => InitialPosition::Uuid(first.uuid().to_owned()),
            (None, None) => held
                .initial_position
                .clone()
                .unwrap_or(InitialPosition::Bottom),
        };
        let search_placeholder = match (&column_on_screen, paging.history_unloaded) {
            (Some(column), true) => Some(t!(
                "Search loaded {columnName} messages",
                columnName = &*column.name
            )),
            (None, true) => Some(t!("Search loaded messages")),
            (Some(column), false) => Some(t!("Search {columnName}", columnName = &*column.name)),
            (None, false) => None,
        };
        let is_live = match (&task_id, &options.is_task_live) {
            (Some(task_id), Some(is_task_live)) if !task_id.is_empty() => is_task_live(task_id),
            _ => false,
        };
        self.drawn.replace(Some(Drawn {
            response: response.clone(),
            task_id: task_id.clone(),
            is_live,
            anchor,
            visible_entries: visible_entries.clone(),
            copy_notice: paging.copy_notice.clone(),
            options,
        }));
        ConversationState {
            ready: held.settled.as_ref() == Some(&fetch_key) && response.is_some() && route_loaded,
            response,
            task_id,
            route,
            show_tabs,
            active_tab,
            column_on_screen,
            isolated_swimlane_ids,
            view_paging: ConversationViewPaging::of(&paging),
            slice,
            visible_entries,
            view_scroll_target: nameless_scroll
                .or_else(|| paging.turn_target.clone())
                .or(visit_scroll),
            view_initial_position,
            search_placeholder,
            copied: held.copied,
            paging,
            conversation: Rc::clone(self),
        }
    }

    /// Asks for what the last drawing has to have.
    pub fn after_draw(&self) {
        let Some(drawn) = self.drawn.borrow().clone() else {
            return;
        };
        let options = &drawn.options;
        let of = (
            options.anchor_session_id.clone(),
            options.project_id.clone(),
        );
        self.fetch_effect.update(of.clone(), |of| {
            let (life, ends) = life();
            self.fetch_whole(of.clone(), life);
            Some(ends)
        });
        let about = drawn.response.as_ref().map(|response| &response.about);
        let route_read_request = self.held.borrow().route_read_request;
        let of_route = (
            drawn.task_id.clone(),
            options.project_id.clone(),
            about.map(|about| about.revision),
            route_read_request,
        );
        self.route_effect
            .update(of_route, |(task_id, project_id, _, read_request)| {
                let task_id = task_id.clone().filter(|id| !id.is_empty())?;
                let project_id = project_id.clone().filter(|id| !id.is_empty())?;
                Some(self.read_route(project_id, task_id, *read_request))
            });
        let pager = self.pager.borrow().clone();
        if let Some(pager) = pager {
            pager.after_draw();
        }
        let status = about.and_then(|about| about.session_status.clone());
        let is_live = drawn.is_live
            || matches!(
                status,
                Some(OrUnknown::Known(
                    SessionRecordStatus::Running | SessionRecordStatus::Queued
                ))
            );
        let of_live = (is_live, status, drawn.is_live, of.0, of.1);
        self.live_effect
            .update(of_live, |(is_live, _, _, session_id, project_id)| {
                is_live.then(|| self.poll(session_id.clone(), project_id.clone()))
            });
        let of_anchor = (drawn.response.clone(), drawn.anchor.clone());
        self.anchor_effect.update(of_anchor, |(response, anchor)| {
            if response.is_some()
                && anchor.is_some()
                && let Some(consumed) = &options.on_tui_anchor_consumed
            {
                consumed();
            }
            None
        });
    }

    fn pager(&self, options: &ConversationPagingOptions) -> Rc<Pager> {
        let mut pager = self.pager.borrow_mut();
        let pager = pager.get_or_insert_with(|| {
            Pager::new(Rc::clone(&self.window), Rc::clone(&self.redraw), options)
        });
        Rc::clone(pager)
    }

    fn change(&self, change: impl FnOnce(&mut Held)) {
        change(&mut self.held.borrow_mut());
        (self.redraw)();
    }

    fn go(&self, work: impl Future<Output = ()> + 'static) {
        // Nobody waits for it.
        let _running = start(|work| self.window.spawn(work), work);
    }

    /// Runs `run` later, if this is still there, unless what comes back is dropped first.
    fn later(&self, delay_ms: f64, run: impl FnOnce(&Self) + 'static) -> Subscription {
        let itself = self.itself.clone();
        let run = move || {
            if let Some(conversation) = itself.upgrade() {
                run(&conversation);
            }
        };
        let timer = self.window.set_timeout(delay_ms, Box::new(run));
        let window = Rc::clone(&self.window);
        Subscription::new(move || window.clear_timeout(timer))
    }

    fn select_tab(&self, tab: &str) {
        let swimlane_id = (tab != ALL_CONVERSATION_TAB).then(|| tab.to_owned());
        self.change(|held| {
            held.selection = ConversationTabRequest {
                swimlane_id,
                visit_started_at: None,
            };
        });
    }

    fn consume_scroll(&self) {
        let options = self
            .drawn
            .borrow()
            .as_ref()
            .map(|drawn| drawn.options.clone());
        if let Some(options) = options.filter(|options| is_named(options.scroll_target.as_ref())) {
            if let Some(consumed) = options.on_scroll_consumed {
                consumed();
            }
            return;
        }
        if self.held.borrow().selection.visit_started_at.is_some() {
            self.change(|held| held.selection.visit_started_at = None);
        }
    }

    fn copy_markdown(&self) {
        let Some(drawn) = self.drawn.borrow().clone() else {
            return;
        };
        if drawn.response.is_none() {
            return;
        }
        let entries = drawn.copy_notice.iter().chain(drawn.visible_entries.iter());
        let entries: Vec<&TranscriptEntry> = entries.map(|entry| &**entry).collect();
        let copied = self.window.copy_text(transcript_to_markdown(&entries));
        let itself = self.itself.clone();
        self.go(async move {
            if copied.await
                && let Some(conversation) = itself.upgrade()
            {
                conversation.change(|held| held.copied = true);
                let itself = conversation.itself.clone();
                let ends = move || {
                    if let Some(conversation) = itself.upgrade() {
                        conversation.change(|held| held.copied = false);
                    }
                };
                conversation.window.set_timeout(COPIED_MS, Box::new(ends));
            }
        });
    }

    /// Reads the whole tail, and again later when that fails.
    fn fetch_whole(&self, of: FetchKey, life: Life) {
        let asked = self.window.transcript(TranscriptGetRequest {
            session_id: of.0.clone(),
            project_id: Some(of.1.clone()),
            known_revision: None,
        });
        let itself = self.itself.clone();
        self.go(async move {
            let answer = asked.await;
            let Some(conversation) = itself.upgrade().filter(|_| !life.is_over()) else {
                return;
            };
            let failed = answer.is_err();
            conversation.change(|held| {
                match answer {
                    Ok(TranscriptsGetResult::TranscriptGetResponse(response)) => {
                        held.response = Some(Shared::new(response.into()));
                    }
                    Ok(TranscriptsGetResult::TranscriptUnchangedResponse(_)) => {}
                    // A change of nothing that is held.
                    Ok(TranscriptsGetResult::TranscriptDeltaResponse(_)) | Err(_) => {
                        held.response = None
                    }
                }
                held.settled = Some(of.clone());
            });
            if failed {
                let again = life.clone();
                life.keep(conversation.later(READER_RETRY_MS, move |conversation| {
                    conversation.fetch_whole(of, again);
                }));
            }
        });
    }

    fn read_route(&self, project_id: String, task_id: String, read_request: u32) -> Subscription {
        let (life, ends) = life();
        let asked = self.window.task_route(project_id, task_id.clone());
        let itself = self.itself.clone();
        self.go(async move {
            let answer = asked.await;
            let Some(conversation) = itself.upgrade().filter(|_| !life.is_over()) else {
                return;
            };
            conversation.change(|state| {
                let held = state.route.take().filter(|route| route.task_id == task_id);
                let known = held.map(|held| held.route);
                let is_same = |known: &Route, next: &[TaskReportRouteColumn]| {
                    route_signature(known) == route_signature(next)
                };
                let route = match (known, answer) {
                    (Some(known), Ok(next)) if is_same(&known, &next) => known,
                    (_, Ok(next)) => Shared::new(next),
                    (known, Err(_)) => known.unwrap_or_default(),
                };
                state.route = Some(RouteState {
                    task_id,
                    route,
                    read_request,
                });
            });
        });
        ends
    }

    /// Reads what changed, again and again, until what comes back is dropped.
    fn poll(&self, session_id: String, project_id: Option<String>) -> Subscription {
        let (life, ends) = life();
        let poll = Rc::new(Poll {
            life,
            session_id,
            project_id,
            want_whole: Cell::new(false),
            timer: RefCell::default(),
        });
        self.poll_later(&poll, LIVE_REST_MS);
        Subscription::new(move || {
            drop(ends);
            drop(poll.timer.take());
        })
    }

    fn poll_later(&self, poll: &Rc<Poll>, delay_ms: f64) {
        let next = Rc::downgrade(poll);
        let timer = self.later(delay_ms, move |conversation| {
            if let Some(poll) = next.upgrade() {
                conversation.read_change(&poll);
            }
        });
        // The one before has run.
        drop(poll.timer.replace(Some(timer)));
    }

    /// Reads what changed, and sets the time of the next read once the answer is there.
    fn read_change(&self, poll: &Rc<Poll>) {
        let revision = self
            .held
            .borrow()
            .response
            .as_ref()
            .map(|held| held.about.revision);
        let asked = self.window.transcript(TranscriptGetRequest {
            session_id: poll.session_id.clone(),
            project_id: Some(poll.project_id.clone()),
            known_revision: revision.filter(|_| !poll.want_whole.get()),
        });
        let (itself, poll) = (self.itself.clone(), Rc::clone(poll));
        let window = Rc::clone(&self.window);
        let asked_at = window.now();
        self.go(async move {
            let answer = asked.await;
            let rest_ms = match &answer {
                Ok(_) => live_rest_ms(window.now() - asked_at),
                // Each failure is a report, so there are no more of them than in the original.
                Err(_) => LIVE_REFRESH_MS,
            };
            let conversation = itself.upgrade().filter(|_| !poll.life.is_over());
            if let Some(conversation) = &conversation {
                conversation.poll_later(&poll, rest_ms);
            }
            match (answer, conversation) {
                (Ok(answer), Some(conversation)) => conversation.keep_change(&poll, answer),
                (Ok(_), None) => {}
                // As in the original, also when the conversation has closed since.
                (Err(error), _) => window.report_failure("conversation", "live_poll", &error),
            }
        });
    }

    fn keep_change(&self, poll: &Poll, answer: TranscriptsGetResult) {
        let held = self.held.borrow().response.clone();
        let next = match answer {
            TranscriptsGetResult::TranscriptUnchangedResponse(_) => return,
            TranscriptsGetResult::TranscriptGetResponse(response) => Some(response.into()),
            TranscriptsGetResult::TranscriptDeltaResponse(delta) => {
                response_after_delta(held.as_deref(), delta)
            }
        };
        poll.want_whole.set(next.is_none());
        let Some(next) = next else {
            return;
        };
        if transcript_signature(held.as_deref()) != transcript_signature(Some(&next)) {
            self.change(|held| held.response = Some(Shared::new(next)));
        }
    }
}

/// How long to wait after an answer that took `took_ms`. From 227 ms on the next read begins 2.5 s after this one began,
/// as in 0.74.0. A read of more than 2 s still gets its half second, so the next one begins a little later than there.
fn live_rest_ms(took_ms: f64) -> f64 {
    (took_ms * LIVE_REST_FACTOR)
        .min(LIVE_REFRESH_MS - took_ms)
        .max(LIVE_REST_MS)
}

/// Whether a text is there and not empty: what `if (text)` asks.
fn is_named(text: Option<&String>) -> bool {
    text.is_some_and(|text| !text.is_empty())
}

/// A life, and what ends it when it is dropped.
fn life() -> (Life, Subscription) {
    let life = Life::default();
    let ends = life.clone().end_on_drop();
    (life, Subscription::new(move || drop(ends)))
}

/// Where the terminal was, or the end.
fn opening_place(anchor: Option<&PendingTuiAnchor>, entries: &[Entry]) -> InitialPosition {
    let row = anchor.and_then(|anchor| {
        let rows = reconcile_display_rows(&DisplayRows::default(), entries);
        match_tui_viewport_to_row(&anchor.visible_lines, &rows)
    });
    row.map_or(InitialPosition::Bottom, InitialPosition::Uuid)
}
