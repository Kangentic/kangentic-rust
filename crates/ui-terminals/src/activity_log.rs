//! What the agents of the bottom panel do, one line for each event, the newest at the end.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::{IndexMap, IndexSet};
use kangentic_i18n::t;
use kangentic_shared_domain::js::first_units;
use kangentic_shared_types::{EventType, IdleReason, OrUnknown, SessionEvent};
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::page::{self, ElementRef, Frame, Listener, SizeWatch, Timeout, use_element_ref};
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_stores_board::screen::{SESSIONS, use_effect_on, use_shown};
use kangentic_ui_stores_board::{Rows, Shared};
use web_sys::{Element as WebElement, ScrollBehavior, ScrollToOptions};

use crate::event_rows::{Align, EventRows, Scroller, Shown};
use crate::open::SelectField;
use crate::terminals_page::use_terminals_page;

/// How long the log waits after the pointer left it, before it goes back to the newest line.
const SCROLL_RETURN_DELAY_MS: i32 = 3000;
/// How long after the last scroll the log rests.
const SCROLL_RESTS_AFTER_MS: i32 = 150;
const HIGHLIGHT_MS: i32 = 1500;

const BADGE_COLORS: [&str; 8] = [
    "text-blue-400",
    "text-amber-400",
    "text-purple-400",
    "text-emerald-400",
    "text-rose-400",
    "text-cyan-400",
    "text-orange-400",
    "text-pink-400",
];

/// The slug of each session's task, by session.
pub type TaskLabels = Shared<IndexMap<String, String>>;

/// The element the log scrolls in.
struct PageScroller(WebElement);

impl Scroller for PageScroller {
    fn outer(&self) -> f64 {
        f64::from(self.0.client_height())
    }

    fn offset(&self) -> f64 {
        page::scroll_offset(&self.0, "scrollTop")
    }

    fn max_offset(&self) -> f64 {
        f64::from(self.0.scroll_height() - self.0.client_height())
    }

    fn scroll_to(&self, offset: f64) {
        let options = ScrollToOptions::new();
        options.set_top(offset);
        self.0.scroll_to_with_scroll_to_options(&options);
    }
}

/// The rows in view, and what in the page changes them.
struct EventList {
    rows: RefCell<EventRows>,
    element: ElementRef,
    /// The element while the log is shown.
    scroller: RefCell<Option<WebElement>>,
    rest: RefCell<Option<Timeout>>,
    next_correction: RefCell<Option<Frame>>,
    redraw: Signal<u32>,
    /// Whether it stays at the newest line.
    follows: Cell<bool>,
    /// It moves to the newest line by itself, so its scroll events are not the user's.
    is_returning: Cell<bool>,
    return_timer: RefCell<Option<Timeout>>,
    return_frame: RefCell<Option<Frame>>,
    highlight_timer: RefCell<Option<Timeout>>,
}

/// Lets go of the element when it is dropped.
struct Attached {
    list: Rc<EventList>,
    _page: Option<(Listener, SizeWatch)>,
}

impl Drop for Attached {
    fn drop(&mut self) {
        // Nothing is drawn from here: the component may be gone.
        let ended = (
            self.list.scroller.take(),
            self.list.rest.take(),
            self.list.next_correction.take(),
        );
        drop(ended);
        self.list.rows.borrow_mut().detach();
    }
}

impl EventList {
    fn new(element: ElementRef, redraw: Signal<u32>) -> Self {
        Self {
            rows: RefCell::default(),
            element,
            scroller: RefCell::default(),
            rest: RefCell::default(),
            next_correction: RefCell::default(),
            redraw,
            follows: Cell::new(true),
            is_returning: Cell::new(false),
            return_timer: RefCell::default(),
            return_frame: RefCell::default(),
            highlight_timer: RefCell::default(),
        }
    }

    fn scroller(&self) -> Option<PageScroller> {
        self.scroller.borrow().clone().map(PageScroller)
    }

    fn draw_again(&self) {
        let mut redraw = self.redraw;
        redraw += 1;
    }

    /// Tells the rows about the page, and draws again when that changes them.
    fn tell(&self, news: impl FnOnce(&mut EventRows, &PageScroller) -> bool) {
        let Some(scroller) = self.scroller() else {
            return;
        };
        let is_new = news(&mut self.rows.borrow_mut(), &scroller);
        if is_new {
            self.draw_again();
        }
    }

    fn attach(self: &Rc<Self>, element: &WebElement) -> Attached {
        self.scroller.replace(Some(element.clone()));
        // The attachment holds the list and not the other way round, so these hold no part of a circle.
        let scroll = Listener::bubble(element, "scroll", {
            let list = Rc::downgrade(self);
            move |_| {
                let Some(list) = list.upgrade() else {
                    return;
                };
                let rests = Rc::downgrade(&list);
                let timer = Timeout::new(SCROLL_RESTS_AFTER_MS, move || {
                    if let Some(list) = rests.upgrade() {
                        list.scrolled(false);
                    }
                });
                // Each scroll calls the timer of the one before off.
                drop(list.rest.replace(timer));
                list.scrolled(true);
            }
        });
        let sizes = SizeWatch::new({
            let list = Rc::downgrade(self);
            move || {
                if let Some(list) = list.upgrade() {
                    list.tell(EventRows::resized);
                }
            }
        });
        self.tell(EventRows::attach);
        if let Some(sizes) = &sizes {
            sizes.watch(element);
        }
        Attached {
            list: Rc::clone(self),
            _page: sizes.map(|sizes| (scroll, sizes)),
        }
    }

    fn scrolled(self: &Rc<Self>, is_scrolling: bool) {
        self.tell(|rows, scroller| rows.scrolled(is_scrolling, scroller));
    }

    fn scroll_to_row(self: &Rc<Self>, index: usize, align: Align) {
        let Some(scroller) = self.scroller() else {
            return;
        };
        let has_more = self
            .rows
            .borrow_mut()
            .scroll_to_row(index, align, page::now(), &scroller);
        if has_more {
            self.correct_next_frame();
        }
    }

    fn scroll_to_newest(self: &Rc<Self>, count: usize) {
        if let Some(last) = count.checked_sub(1) {
            self.scroll_to_row(last, Align::End);
        }
    }

    fn correct_next_frame(self: &Rc<Self>) {
        let list = Rc::downgrade(self);
        let frame = Frame::new(move || {
            let Some(list) = list.upgrade() else {
                return;
            };
            let Some(scroller) = list.scroller() else {
                return;
            };
            let has_more = list.rows.borrow_mut().correct(page::now(), &scroller);
            if has_more {
                list.correct_next_frame();
            }
        });
        drop(self.next_correction.replace(frame));
    }

    /// How far the newest line is below what is shown.
    fn is_at_bottom(element: &WebElement) -> bool {
        let scroller = PageScroller(element.clone());
        scroller.max_offset() - scroller.offset() < 1.0
    }

    /// `smoothScrollToBottom`
    fn return_to_newest(&self) {
        let Some(element) = self.element.get() else {
            return;
        };
        self.follows.set(true);
        if Self::is_at_bottom(&element) {
            return;
        }
        self.is_returning.set(true);
        let options = ScrollToOptions::new();
        options.set_top(f64::from(element.scroll_height()));
        options.set_behavior(ScrollBehavior::Smooth);
        element.scroll_to_with_scroll_to_options(&options);
    }

    /// `onScroll`
    fn note_place(&self) {
        if self.is_returning.get() {
            return;
        }
        if let Some(element) = self.element.get() {
            self.follows.set(Self::is_at_bottom(&element));
        }
    }

    fn pointer_left(self: &Rc<Self>) {
        if self.follows.get() {
            return;
        }
        let list = Rc::downgrade(self);
        let timer = Timeout::new(SCROLL_RETURN_DELAY_MS, move || {
            if let Some(list) = list.upgrade() {
                list.return_to_newest();
            }
        });
        drop(self.return_timer.replace(timer));
    }

    fn pointer_entered(&self) {
        drop(self.return_timer.take());
    }

    /// Ends what waits, when the component goes.
    fn end(&self) {
        let ended = (
            self.return_timer.take(),
            self.return_frame.take(),
            self.highlight_timer.take(),
        );
        drop(ended);
    }
}

/// An event and the session it is from.
type LoggedEvent = (String, Shared<SessionEvent>);

/// The events that have a line, of all these sessions, by time.
fn renderable_events(
    session_ids: &[String],
    session_events: &IndexMap<String, Rows<SessionEvent>>,
) -> Vec<LoggedEvent> {
    let mut events: Vec<LoggedEvent> = session_ids
        .iter()
        .filter_map(|id| Some((id, session_events.get(id)?)))
        .flat_map(|(id, events)| events.iter().map(move |event| (id, event)))
        .filter(|(_, event)| is_renderable_event_type(&event.r#type))
        .map(|(id, event)| (id.clone(), event.clone()))
        .collect();
    events.sort_by(|(_, left), (_, right)| {
        let (left, right) = (left.ts.get(), right.ts.get());
        left.partial_cmp(&right).unwrap_or(std::cmp::Ordering::Equal)
    });
    events
}

fn event_key(session_id: &str, event: &SessionEvent) -> String {
    format!("{session_id}-{}", event.ts)
}

/// What a session is called: the slug of its task, or the start of its id.
fn label_of(labels: &TaskLabels, session_id: &str) -> String {
    let label = labels.get(session_id).filter(|label| !label.is_empty());
    label.map_or_else(|| first_units(session_id, 8).to_owned(), String::clone)
}

#[component]
pub fn ActivityLog(
    /// The log is shown.
    active: bool,
    session_ids: Vec<String>,
    task_labels: TaskLabels,
) -> Element {
    let page = use_terminals_page();
    let session_events = use_shown(&SESSIONS, session_ids.clone(), |state, session_ids| {
        let events = |id: &String| Some((id.clone(), state.session_events.get(id)?.clone()));
        session_ids.iter().filter_map(events).collect::<IndexMap<_, _>>()
    });
    let element = use_element_ref();
    let redraw = use_signal(|| 0_u32);
    let list = use_hook(|| Rc::new(EventList::new(element, redraw)));
    // The place of each session's color. The first line drawn of a session gives it the next one.
    let colors = use_hook(|| Rc::new(RefCell::new(IndexSet::<String>::new())));
    let mut filter_session_id = use_signal(|| None::<String>);
    let filter = filter_session_id();
    use_effect_on(
        (filter.clone(), session_ids.clone()),
        move |(filter, session_ids)| {
            if filter.as_ref().is_some_and(|id| !session_ids.contains(id)) {
                filter_session_id.set(None);
            }
        },
    );

    let shown_ids = filter.clone().map_or_else(|| session_ids.clone(), |id| vec![id]);
    let events = use_memo_with((shown_ids, session_events), |(session_ids, session_events)| {
        Shared::new(renderable_events(session_ids, session_events))
    });
    let count = events.len();
    redraw();
    let shown = list.rows.borrow_mut().draw(count);

    let has_list = count > 0;
    use_effect_on((active, has_list), {
        let list = Rc::clone(&list);
        move |(active, has_list)| {
            if !has_list {
                list.element.set(None);
            }
            let Some(element) = list.element.get().filter(|_| *active) else {
                // The one before let go of the rows. A log that was scrolling is drawn at rest.
                if list.rows.borrow_mut().detach() {
                    list.draw_again();
                }
                return None;
            };
            Some(list.attach(&element))
        }
    });
    use_effect_on((active, count, shown.is_some()), {
        let list = Rc::clone(&list);
        move |(active, count, _)| {
            if *active && list.follows.get() {
                list.scroll_to_newest(*count);
            }
        }
    });
    // As in the original, a log that comes with no line in it never hears that a scroll ended.
    use_effect_on((), {
        let list = Rc::clone(&list);
        move |()| {
            let element = list.element.get()?;
            Some(Listener::bubble(&element, "scrollend", move |_| {
                list.is_returning.set(false);
            }))
        }
    });
    use_effect_on((active, count), {
        let list = Rc::clone(&list);
        move |(active, count)| {
            list.is_returning.set(false);
            if *active && !list.follows.get() {
                list.follows.set(true);
                let (later, count) = (Rc::downgrade(&list), *count);
                let frame = Frame::new(move || {
                    if let Some(list) = later.upgrade() {
                        list.scroll_to_newest(count);
                    }
                });
                drop(list.return_frame.replace(frame));
            }
        }
    });
    use_drop({
        let list = Rc::clone(&list);
        move || list.end()
    });

    let scroll_to = use_shown(&SESSIONS, (), |state, ()| state.scroll_to_event_key.clone());
    let mut highlighted = use_signal(|| None::<String>);
    use_effect_on((scroll_to, events.clone(), session_ids.clone(), active), {
        let list = Rc::clone(&list);
        move |(wanted, events, session_ids, active)| {
            let Some(wanted) = wanted.as_ref().filter(|key| !key.is_empty() && *active) else {
                return;
            };
            let forget = || page.sessions.set(|state| state.scroll_to_event_key = None);
            let session_id = wanted.rsplit_once('-').map_or("", |(session_id, _)| session_id);
            if !session_ids.iter().any(|id| id == session_id) {
                forget();
                return;
            }
            let index = events
                .iter()
                .position(|(id, event)| event_key(id, event) == *wanted);
            let Some(index) = index else {
                return;
            };
            list.follows.set(false);
            list.scroll_to_row(index, Align::Center);
            highlighted.set(Some(wanted.clone()));
            let timer = Timeout::new(HIGHLIGHT_MS, move || highlighted.set(None));
            drop(list.highlight_timer.replace(timer));
            forget();
        }
    });

    let show_label = filter.is_none() && session_ids.len() > 1;
    let (enters, leaves, scrolls) = (Rc::clone(&list), Rc::clone(&list), Rc::clone(&list));
    rsx! {
        div { class: "h-full w-full bg-surface flex flex-col font-mono px-2",
            if session_ids.len() >= 2 {
                FilterPill {
                    session_ids,
                    task_labels: task_labels.clone(),
                    filter_session_id: filter.clone(),
                    onfilter: move |id| filter_session_id.set(id),
                }
            }
            if has_list {
                div {
                    onmounted: move |event| list.element.keep(&event),
                    "data-testid": "activity-log-list",
                    onscroll: move |_| scrolls.note_place(),
                    onmouseenter: move |_| enters.pointer_entered(),
                    onmouseleave: move |_| leaves.pointer_left(),
                    class: "flex-1 min-h-0 overflow-y-auto text-xs leading-5 py-2",
                    if let Some(Shown { first, last, before, after }) = shown {
                        if before > 0.0 {
                            div { height: "{before}px" }
                        }
                        for (index , key , (session_id , event)) in keyed(&events, first, last) {
                            div {
                                key: "{key}",
                                "data-index": "{index}",
                                class: if highlighted.read().as_ref() == Some(&event_key(&session_id, &event)) {
                                    "bg-amber-400/20 ring-1 ring-amber-400/50 rounded transition-colors duration-700"
                                } else {
                                    "transition-colors duration-700"
                                },
                                EventLine {
                                    label: label_of(&task_labels, &session_id),
                                    color_class: color_of(&mut colors.borrow_mut(), &session_id),
                                    event: event.clone(),
                                    show_label,
                                }
                            }
                        }
                        if after > 0.0 {
                            div { height: "{after}px" }
                        }
                    }
                }
            } else {
                div { class: "flex-1 flex items-center justify-center text-fg-disabled text-sm",
                    if let Some(id) = &filter {
                        {t!("No activity yet for {filteredLabel}...", filteredLabel = label_of(&task_labels, id))}
                    } else {
                        {t!("Waiting for agent activity...")}
                    }
                }
            }
        }
    }
}

fn color_of(colors: &mut IndexSet<String>, session_id: &str) -> &'static str {
    let place = match colors.get_index_of(session_id) {
        Some(place) => place,
        None => colors.insert_full(session_id.to_owned()).0,
    };
    BADGE_COLORS
        .get(place % BADGE_COLORS.len())
        .copied()
        .unwrap_or_default()
}

/// The events to draw, each with its place and a key of its own. Two events of a session can have one time.
fn keyed(events: &[LoggedEvent], first: usize, last: usize) -> Vec<(usize, String, LoggedEvent)> {
    let drawn = events.iter().enumerate().take(last + 1).skip(first);
    let names: Vec<String> = drawn
        .clone()
        .map(|(_, (id, event))| event_key(id, event))
        .collect();
    let keys = unique_keys(names.iter().map(String::as_str));
    let row = |((index, logged), key): ((usize, &LoggedEvent), String)| (index, key, logged.clone());
    drawn.zip(keys).map(row).collect()
}

#[component]
fn FilterPill(
    session_ids: Vec<String>,
    task_labels: TaskLabels,
    filter_session_id: Option<String>,
    onfilter: Callback<Option<String>>,
) -> Element {
    let others = Rc::clone(use_terminals_page().terminals());
    let onchange = use_callback(move |id: String| onfilter.call(Some(id).filter(|id| !id.is_empty())));
    let mut options = vec![(String::new(), t!("All"))];
    options.extend(session_ids.into_iter().map(|id| {
        let label = label_of(&task_labels, &id);
        (id, label)
    }));
    rsx! {
        div { class: "bg-surface pt-2 pb-1.5 mb-1 border-b border-edge",
            {
                others.select(SelectField {
                    test_id: "activity-filter",
                    value: filter_session_id.unwrap_or_default(),
                    onchange,
                    class: "appearance-none bg-surface-raised text-fg-muted pl-2.5 pr-7 py-0.5 text-xs font-semibold cursor-pointer focus:outline-none focus:ring-1 focus:ring-accent",
                    wrapper_class: "relative inline-block",
                    chevron_size: 12.0,
                    chevron_class: "right-2",
                    options,
                })
            }
        }
    }
}

/// How the line of an event looks.
enum Line {
    Dim(String),
    DimWithDetail(String),
    Badge(String),
    Warning(String),
    Thinking,
}

/// What only the activity engine needs to know.
const WITHOUT_LINE: [EventType; 5] = [
    EventType::ToolEnd,
    EventType::BackgroundShellStart,
    EventType::BackgroundShellEnd,
    EventType::PlanApprovalSent,
    EventType::ToolApprovalSent,
];

/// `EVENT_RENDERERS`. `None` for an event of [`WITHOUT_LINE`].
fn line_of(event: &SessionEvent) -> Option<Line> {
    let tool = || {
        let tool = event.tool.clone().filter(|tool| !tool.is_empty());
        tool.unwrap_or_else(|| t!("Tool"))
    };
    let line = match event.r#type.known()? {
        EventType::ToolStart => Line::Badge(tool()),
        EventType::Interrupted => Line::Warning(t!("{toolName} interrupted", toolName = tool())),
        EventType::TurnFailed => Line::Warning(t!("Service error")),
        EventType::TurnRetrying => Line::Warning(t!("Retrying")),
        EventType::Idle if event.detail.as_deref() == Some(IdleReason::Timeout.as_str()) => {
            Line::Dim(t!("Idle (no activity detected)"))
        }
        EventType::Idle => Line::Dim(t!("Idle (waiting for input)")),
        EventType::Prompt => Line::Thinking,
        EventType::SessionStart => Line::Dim(t!("Session started")),
        EventType::SessionEnd => Line::Dim(t!("Session ended")),
        EventType::SubagentStart => Line::Badge(t!("Subagent")),
        EventType::SubagentStop => Line::Badge(t!("Subagent done")),
        EventType::Notification => Line::Warning(t!("Notice")),
        EventType::IdleHint => Line::Badge(t!("Waiting for input")),
        EventType::Compact => Line::Dim(t!("Compacting context...")),
        EventType::TeammateIdle => Line::DimWithDetail(t!("Teammate idle")),
        EventType::TaskCompleted => Line::Badge(t!("Task done")),
        EventType::ConfigChange => Line::Dim(t!("Config changed")),
        EventType::WorktreeCreate => Line::Badge(t!("Worktree")),
        EventType::WorktreeRemove => Line::DimWithDetail(t!("Worktree removed")),
        EventType::ModelStart => Line::Badge(t!("Model")),
        EventType::ModelEnd => Line::DimWithDetail(t!("Model done")),
        EventType::ToolSelectionStart => Line::Dim(t!("Selecting tool...")),
        EventType::PlanAutoApproved => Line::Badge(t!("Plan approved automatically")),
        EventType::ToolEnd
        | EventType::BackgroundShellStart
        | EventType::BackgroundShellEnd
        | EventType::PlanApprovalSent
        | EventType::ToolApprovalSent => return None,
    };
    Some(line)
}

/// Whether an event of this type has a line in the log.
#[must_use]
pub fn is_renderable_event_type(r#type: &OrUnknown<EventType>) -> bool {
    r#type.known().is_some_and(|known| !WITHOUT_LINE.contains(&known))
}

/// One line. It draws nothing for an event that has none.
#[component]
pub fn EventLine(
    event: Shared<SessionEvent>,
    label: String,
    color_class: &'static str,
    show_label: bool,
) -> Element {
    let page = use_terminals_page();
    let Some(line) = line_of(&event) else {
        return rsx! {};
    };
    let time = page.others.local_time().format_time(event.ts.get());
    let head = rsx! {
        span { class: "text-zinc-600 shrink-0", "{time}" }
        if show_label {
            span { class: "{color_class} font-semibold shrink-0", "[" "{label}" "]" }
        }
    };
    let detail = event.detail.clone().filter(|detail| !detail.is_empty());
    let detail = rsx! {
        if let Some(detail) = detail {
            span { class: "text-fg-faint truncate min-w-0", "{detail}" }
        }
    };
    let (badge_class, badge) = match line {
        Line::Dim(text) => {
            return rsx! {
                div { class: "flex items-baseline gap-1.5",
                    {head}
                    span { class: "text-fg-faint italic", "{text}" }
                }
            };
        }
        Line::Thinking => {
            return rsx! {
                div { class: "flex items-baseline gap-1.5",
                    {head}
                    span { class: "text-fg-muted", {t!("Thinking...")} }
                }
            };
        }
        Line::DimWithDetail(text) => {
            return rsx! {
                div { class: "flex items-baseline gap-1.5 min-w-0",
                    {head}
                    span { class: "text-fg-faint italic", "{text}" }
                    {detail}
                }
            };
        }
        Line::Badge(badge) => ("bg-surface-raised text-fg-secondary", badge),
        Line::Warning(badge) => ("bg-amber-900/30 text-amber-400", badge),
    };
    rsx! {
        div { class: "flex items-baseline gap-1.5 min-w-0",
            {head}
            span { class: "{badge_class} px-1.5 py-0.5 rounded text-[11px] font-medium shrink-0 select-none", "{badge}" }
            {detail}
        }
    }
}
