//! The turns of a conversation in a list that scrolls: `ConversationView.tsx`.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use dioxus::core::{Runtime, current_scope_id, queue_effect, schedule_update};
use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    TranscriptBlock, TranscriptEntry, TranscriptSource, TranscriptUnavailableReason,
};
use kangentic_ui_common::faults::Faults;
use kangentic_ui_common::page::{Frame, Listener, Timeout, focus, use_element_ref};
use kangentic_ui_hooks::input::use_keybinding::{KeybindingOptions, use_keybinding};
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{ARCHIVE, LOADER_CIRCLE, MESSAGE_SQUARE_EXCLAMATION_POINT};
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use kangentic_ui_stores_board::{Running, Shared};
use kangentic_virtual_list::virtual_list::ListOptions;
use wasm_bindgen::JsCast;

use self::list_view::{ListView, SettleTarget};
use self::rows::ConversationRow;
use super::conversation_paging::{PagingWindow, Tail, WindowEdge};
use super::conversation_scrollbar::{
    CONTENT_RIGHT_CLEARANCE_PX, ConversationScrollbar, FarSeekOutcome, ROW_LEFT_INSET_PX,
};
use super::conversation_search_bar::ConversationSearchBar;
use super::display_rows::{
    DisplayRows, SpeakerGroup, is_slash_command_row, reconcile_display_rows, speaker_group,
};
use super::entry::EntryParts;
use super::route_slice::ConversationSlice;
use super::scrollbar_math::{LoadedRows, logical_at_offset, offset_at_logical};
use super::use_conversation_paging::{ConversationPaging, EdgeStatus, Pager};
use crate::page::{self, px};

mod list_view;
pub mod rows;

const HIGHLIGHT_MS: i32 = 4000;
const EDGE_ROW_PX: f64 = 48.0;

/// Where the list opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InitialPosition {
    Bottom,
    Top,
    Uuid(String),
}

/// What the list needs of the history that is not loaded.
#[derive(Clone)]
pub struct ConversationViewPaging {
    pub top_edge: Option<EdgeStatus>,
    pub bottom_edge: Option<EdgeStatus>,
    pub window: Shared<PagingWindow>,
    pub pager: Rc<Pager>,
}

impl PartialEq for ConversationViewPaging {
    fn eq(&self, other: &Self) -> bool {
        self.top_edge == other.top_edge
            && self.bottom_edge == other.bottom_edge
            && self.window == other.window
            && Rc::ptr_eq(&self.pager, &other.pager)
    }
}

impl ConversationViewPaging {
    /// `None` for a conversation that is loaded whole.
    #[must_use]
    pub fn of(paging: &ConversationPaging) -> Option<Self> {
        Some(Self {
            top_edge: paging.top_edge,
            bottom_edge: paging.bottom_edge,
            window: paging.window.clone()?,
            pager: Rc::clone(&paging.pager),
        })
    }
}

/// The scale of the whole transcript, for the scrollbar. One value of it stands for one state of what is loaded.
#[derive(Clone)]
pub struct LogicalScroll {
    view: Rc<ListView>,
    paging: ConversationViewPaging,
    /// The place of each row.
    row_logical: Rc<Vec<f64>>,
}

impl PartialEq for LogicalScroll {
    fn eq(&self, other: &Self) -> bool {
        self.paging == other.paging && Rc::ptr_eq(&self.row_logical, &other.row_logical)
    }
}

impl LogicalScroll {
    #[must_use]
    pub fn total(&self) -> f64 {
        self.paging.window.logical_total()
    }

    /// The place a scroll offset shows.
    #[must_use]
    pub fn at_offset(&self, offset: f64) -> f64 {
        logical_at_offset(
            offset,
            &self.row_logical,
            |index| self.view.item(index),
            |offset| self.view.item_at_offset(offset),
            self.paging.window.logical_end,
        )
    }

    /// The scroll offset that shows a place. `None` when it is not loaded.
    #[must_use]
    pub fn offset_at(&self, logical: f64) -> Option<f64> {
        let rows = LoadedRows {
            row_logical: &self.row_logical,
            logical_end: self.paging.window.logical_end,
            start_loaded: self.paging.top_edge.is_none(),
            end_loaded: self.paging.bottom_edge.is_none(),
            max_offset: self.view.end_offset(),
        };
        offset_at_logical(logical, rows, |index| self.view.item(index))
    }

    #[must_use]
    pub fn time_at(&self, logical: f64) -> Option<f64> {
        self.paging.window.time_at(logical)
    }

    /// Loads the history around a place. `None` lets go of the last one asked for.
    pub fn far_seek(&self, logical: Option<f64>) -> Running<FarSeekOutcome> {
        self.paging.pager.seek_logical(logical)
    }
}

/// The place of each row in the whole transcript. It never goes back from one row to the next.
fn places_of(window: &PagingWindow, rows: &DisplayRows) -> Vec<f64> {
    let mut previous = window.logical_start;
    let place = |uuid: &str| window.logical_by_uuid.get(uuid).copied();
    let places = rows.iter().map(|row| {
        previous = place(&row.uuid).unwrap_or(previous).max(previous);
        previous
    });
    places.collect()
}

/// The row that shows a turn, and what has to be open in it. The result of a tool call is in the row of its call.
/// After a slash command, the turn it started is meant.
#[must_use]
pub fn row_of_turn(
    rows: &DisplayRows,
    entries: &Tail,
    uuid: &str,
) -> Option<(usize, Option<String>)> {
    if let Some(mut index) = rows.iter().position(|row| row.uuid == uuid) {
        let mut skipped = 0;
        while index + 1 < rows.len() && is_slash_command_row(&rows[index].entry) && skipped < 4 {
            index += 1;
            skipped += 1;
        }
        return Some((index, None));
    }
    let answered = entries.iter().find(|entry| entry.uuid() == uuid)?;
    let answered: &TranscriptEntry = answered;
    let TranscriptEntry::ToolResult { tool_use_id, .. } = answered else {
        return None;
    };
    let is_the_call = |block: &TranscriptBlock| matches!(block, TranscriptBlock::ToolUse { id, .. } if id == tool_use_id);
    let index = rows.iter().position(|row| {
        let entry: &TranscriptEntry = &row.entry;
        matches!(entry, TranscriptEntry::Assistant { blocks, .. } if blocks.iter().any(is_the_call))
    });
    let is_named = !tool_use_id.is_empty();
    index
        .filter(|_| is_named)
        .map(|index| (index, Some(tool_use_id.clone())))
}

/// What a copy of marked turns puts in the clipboard: without the gaps between them, and without what is around.
#[must_use]
pub fn copied_text(marked: &str) -> String {
    let mut text = String::with_capacity(marked.len());
    let mut breaks = 0;
    for character in marked.chars() {
        breaks = if character == '\n' { breaks + 1 } else { 0 };
        if breaks <= 2 {
            text.push(character);
        }
    }
    js::trim(&text).to_owned()
}

#[component]
pub fn ConversationView(
    entries: Tail,
    degraded: bool,
    source: TranscriptSource,
    unavailable_reason: Option<TranscriptUnavailableReason>,
    #[props(default)] agent_name: String,
    archived_agent_name: Option<String>,
    /// A turn to go to, once.
    scroll_to_turn_uuid: Option<String>,
    onconsumedscroll: Callback<()>,
    auto_follow_new_messages: bool,
    initial_position: InitialPosition,
    is_focused: bool,
    /// The visits of one column, with its rows that say where each begins.
    slice: Option<Shared<ConversationSlice>>,
    search_placeholder: Option<String>,
    paging: Option<ConversationViewPaging>,
) -> Element {
    let view = use_hook(|| ListView::new(schedule_update(), Faults::here()));
    let search_input = use_element_ref();
    let mut expanded_keys = use_signal(HashSet::<String>::new);
    let mut highlighted_uuid = use_signal(|| None::<String>);
    let mut has_scrollbar = use_signal(|| false);
    let highlight_timer = use_hook(|| Rc::new(RefCell::new(None::<Timeout>)));
    use_drop({
        let highlight_timer = Rc::clone(&highlight_timer);
        move || drop(highlight_timer.take())
    });
    let toggle_expanded = use_callback(move |key: String| {
        let mut expanded = expanded_keys.write();
        if !expanded.remove(&key) {
            expanded.insert(key);
        }
    });

    let previous_rows = use_hook(|| Rc::new(RefCell::new(DisplayRows::default())));
    let rows = use_memo_with(entries.clone(), |entries| {
        let next = reconcile_display_rows(&previous_rows.borrow(), entries);
        previous_rows.replace(next.clone());
        next
    });
    let has_rows = !rows.is_empty();
    let is_empty = source == TranscriptSource::None;
    let top_edge = paging.as_ref().and_then(|paging| paging.top_edge);
    let bottom_edge = paging.as_ref().and_then(|paging| paging.bottom_edge);
    let padding = |edge: Option<EdgeStatus>| if edge.is_some() { EDGE_ROW_PX } else { 0.0 };
    let options = ListOptions {
        padding_start: padding(top_edge),
        padding_end: padding(bottom_edge),
        keeps_place: paging.is_some(),
    };
    let (drawn_rows, total_size) = view.draw(rows.clone(), options);
    let drawing = {
        let drawings = use_hook(|| Rc::new(Cell::new(0_u32)));
        drawings.set(drawings.get().wrapping_add(1));
        drawings.get()
    };

    // `true` when the turn has a row.
    let navigate_to_uuid = {
        let (view, rows, entries) = (Rc::clone(&view), rows.clone(), entries.clone());
        use_callback(
            move |(uuid, flashes, is_instant): (String, bool, bool)| -> bool {
                let Some((index, expand_key)) = row_of_turn(&rows, &entries, &uuid) else {
                    return false;
                };
                if let Some(key) = expand_key {
                    expanded_keys.write().insert(key);
                }
                let row_uuid = rows[index].uuid.clone();
                view.settle_to(SettleTarget::Row(row_uuid.clone()), is_instant);
                if flashes {
                    highlighted_uuid.set(Some(row_uuid));
                    let timer = Timeout::new(HIGHLIGHT_MS, move || highlighted_uuid.set(None));
                    drop(highlight_timer.replace(timer));
                }
                true
            },
        )
    };
    let navigate_from_search = use_callback(move |uuid: String| {
        navigate_to_uuid.call((uuid, true, true));
    });

    let screens = use_hook(Screens::here);
    use_keybinding(
        "conversation.find",
        {
            let search_input = search_input.clone();
            move |_| {
                let _screens = screens.enter();
                if let Some(input) = search_input.get() {
                    focus(&input);
                    page::select_all(&input);
                }
            }
        },
        KeybindingOptions {
            capture: true,
            enabled: is_focused,
            stop_propagation: true,
            // A terminal searches its own text with these keys.
            when: Some(Rc::new(|event| {
                let target = event.page_event().and_then(web_sys::Event::target);
                let element = target.and_then(|target| target.dyn_into::<web_sys::Element>().ok());
                let terminal = element
                    .and_then(|element| element.closest("[data-terminal-host]").ok().flatten());
                terminal.is_none()
            })),
            ..KeybindingOptions::default()
        },
    );

    // The turn the view opened at. It is asked for a second time by the drawing before the host knows.
    let opened_at = use_hook(|| Rc::new(RefCell::new(None::<String>)));
    let has_opened = use_hook(|| Rc::new(Cell::new(false)));
    let is_paging = paging.is_some();
    // After each drawing, before every other effect.
    {
        let (view, rows, paging) = (Rc::clone(&view), rows.clone(), paging.clone());
        let (opened_at, scroll_to, initial) = (
            Rc::clone(&opened_at),
            scroll_to_turn_uuid.clone(),
            initial_position,
        );
        let scope = current_scope_id();
        let run = move || {
            view.after_draw(rows, paging, has_rows && !is_empty);
            if !has_rows || has_opened.replace(true) {
                return;
            }
            // The rows are drawn for the first time after this, so they get their width before it.
            if view.shows_rail(is_paging) {
                has_scrollbar.set(true);
            }
            let go_to_opening_place = || {
                if let Some(uuid) = scroll_to.filter(|uuid| !uuid.is_empty()) {
                    opened_at.replace(Some(uuid.clone()));
                    let found = navigate_to_uuid.call((uuid, true, false));
                    onconsumedscroll.call(());
                    if found {
                        return;
                    }
                }
                let is_there = match initial {
                    InitialPosition::Uuid(uuid) => navigate_to_uuid.call((uuid, false, false)),
                    InitialPosition::Top => {
                        view.settle_to(SettleTarget::Start, false);
                        true
                    }
                    InitialPosition::Bottom => false,
                };
                if !is_there {
                    view.settle_to(SettleTarget::End, false);
                }
            };
            go_to_opening_place();
            view.opened();
        };
        queue_effect(move || Runtime::current().in_scope(scope, run));
    }
    // As in the original this runs once, so a view that opens with no turns never hears the wheel.
    use_effect_on((), {
        let view = Rc::clone(&view);
        move |()| view.on_user_scroll()
    });
    use_effect_on(
        (scroll_to_turn_uuid, rows.clone(), entries),
        move |(uuid, _, _)| {
            let uuid = uuid.clone().filter(|uuid| !uuid.is_empty());
            let is_new = |uuid: &String| opened_at.borrow().as_ref() != Some(uuid);
            if let Some(uuid) = uuid.filter(is_new) {
                navigate_to_uuid.call((uuid, true, false));
                onconsumedscroll.call(());
            }
        },
    );
    use_effect_on(has_rows, {
        let view = Rc::clone(&view);
        move |_| {
            let element = view.container.get()?;
            view.read_is_at_bottom();
            Some(Listener::bubble(&element, "scroll", move |_| {
                view.read_is_at_bottom()
            }))
        }
    });
    let reaches_tail = paging
        .as_ref()
        .is_none_or(|paging| paging.window.reaches_tail());
    let tail_uuid = rows
        .last()
        .filter(|_| is_paging && reaches_tail)
        .map(|row| row.uuid.clone());
    let last_seen = use_hook(|| Rc::new(RefCell::new(None::<(usize, Option<String>)>)));
    use_effect_on(
        (rows.len(), tail_uuid, is_paging, auto_follow_new_messages),
        {
            let view = Rc::clone(&view);
            move |(count, tail_uuid, is_paging, follows)| {
                let previous = last_seen.replace(Some((*count, tail_uuid.clone())));
                let has_new = previous.is_some_and(|(previous_count, previous_tail)| {
                    if *is_paging {
                        previous_tail.is_some()
                            && tail_uuid.is_some()
                            && *tail_uuid != previous_tail
                    } else {
                        *count > previous_count
                    }
                });
                if has_new && *follows && view.is_at_bottom.get() && !view.is_settling() {
                    view.scroll_to_end(true);
                }
            }
        },
    );
    use_effect_on((has_rows, is_paging), {
        let view = Rc::clone(&view);
        move |(_, is_paging)| {
            let element = view.container.get().filter(|_| *is_paging)?;
            let frame = Rc::new(RefCell::new(None::<Frame>));
            let waiting = Rc::downgrade(&frame);
            let scroll = Listener::bubble(&element, "scroll", move |_| {
                let Some(frame) = waiting.upgrade().filter(|frame| frame.borrow().is_none()) else {
                    return;
                };
                let (view, waiting) = (Rc::clone(&view), Rc::downgrade(&frame));
                let next = Frame::new(move || {
                    if let Some(frame) = waiting.upgrade() {
                        frame.take();
                    }
                    view.check_paging();
                });
                frame.replace(next);
            });
            Some((scroll, frame))
        }
    });
    use_effect_on((rows.clone(), top_edge, bottom_edge), {
        let view = Rc::clone(&view);
        move |_| view.check_paging()
    });

    let handle_copy = move |event: ClipboardEvent| {
        let marked = page::selected_text();
        if !marked.is_empty() {
            event.prevent_default();
            page::put_copied_text(&event, &copied_text(&marked));
        }
    };
    let jump_to_latest = {
        let view = Rc::clone(&view);
        use_callback(move |()| view.jump_to_latest())
    };
    let show_rail_changed = use_callback(move |shows_rail| {
        if *has_scrollbar.peek() != shows_rail {
            has_scrollbar.set(shows_rail);
        }
    });
    let places_key = (
        paging.as_ref().map(|paging| paging.window.clone()),
        rows.clone(),
    );
    let row_logical = use_memo_with(places_key, |(window, rows)| {
        window
            .as_ref()
            .map(|window| Rc::new(places_of(window, rows)))
    });
    let logical = paging
        .clone()
        .zip(row_logical)
        .map(|(paging, row_logical)| LogicalScroll {
            view: Rc::clone(&view),
            paging,
            row_logical,
        });

    if is_empty {
        return rsx! {
            div {
                class: "flex-1 min-h-0 flex items-center justify-center px-6 text-center",
                "data-testid": "conversation-empty",
                p { class: "text-sm text-fg-muted max-w-md", {empty_reason_text(unavailable_reason)} }
            }
        };
    }
    let row_right = if has_scrollbar() {
        CONTENT_RIGHT_CLEARANCE_PX
    } else {
        ROW_LEFT_INSET_PX
    };
    let last = rows.len().saturating_sub(1);
    let shown: Vec<(usize, f64)> = drawn_rows
        .into_iter()
        .filter_map(|index| Some((index, view.placed_item(index)?.start)))
        .collect();
    let archived_agent_name = archived_agent_name.filter(|name| !degraded && !name.is_empty());
    let container = view.container.clone();
    rsx! {
        div {
            class: "flex-1 min-h-0 flex flex-col overflow-hidden",
            "data-testid": "conversation-view",
            oncopy: handle_copy,
            if degraded {
                div {
                    class: "flex items-center gap-2 px-4 py-2 text-xs text-amber-300 bg-amber-500/10 border-b border-amber-500/20",
                    "data-testid": "conversation-degraded-banner",
                    Icon { icon: MESSAGE_SQUARE_EXCLAMATION_POINT, size: 14.0, class: "flex-shrink-0" }
                    span { {t!("Original transcript file is gone - showing indexed text.")} }
                }
            }
            if let Some(name) = archived_agent_name {
                div {
                    class: "flex items-center gap-2 px-4 py-2 text-xs text-fg-muted bg-surface-raised border-b border-edge",
                    "data-testid": "conversation-archive-banner",
                    Icon { icon: ARCHIVE, size: 14.0, class: "flex-shrink-0" }
                    span {
                        {t!("{archivedAgentName} deleted the original file. Showing Kangentic's saved copy.", archivedAgentName = name)}
                    }
                }
            }
            ConversationSearchBar {
                rows: rows.clone(),
                onnavigate: navigate_from_search,
                placeholder: search_placeholder,
                input: search_input,
            }
            if has_rows {
                div { class: "relative flex-1 min-h-0",
                    div {
                        onmounted: {
                            let container = container.clone();
                            move |event| container.keep(&event)
                        },
                        class: "conversation-scroll-hide-native h-full overflow-y-auto",
                        "data-testid": "conversation-scroll-container",
                        div { style: "height:{px(total_size)};position:relative;width:100%",
                            if let Some((paging, status)) = paging.clone().zip(top_edge) {
                                EdgeRow {
                                    edge: WindowEdge::Top,
                                    status,
                                    top: 0.0,
                                    onretry: {
                                        let pager = Rc::clone(&paging.pager);
                                        move |edge| pager.retry(edge)
                                    },
                                    onjumptostart: move |()| paging.pager.jump_to_start(),
                                }
                            }
                            if let Some((paging, status)) = paging.clone().zip(bottom_edge) {
                                EdgeRow {
                                    edge: WindowEdge::Bottom,
                                    status,
                                    top: total_size - EDGE_ROW_PX,
                                    onretry: move |edge| paging.pager.retry(edge),
                                }
                            }
                            for (index , start) in shown {
                                div {
                                    key: "{rows[index].uuid}",
                                    "data-index": "{index}",
                                    "data-turn-uuid": rows[index].uuid.clone(),
                                    onmounted: {
                                        let view = Rc::clone(&view);
                                        move |event| view.row_arrived(index, &event)
                                    },
                                    style: "position:absolute;top:0;left:0;width:100%;transform:translateY({start}px)",
                                    div {
                                        class: gap_class(index == 0 && top_edge.is_none(), index == last && bottom_edge.is_none()),
                                        style: "padding-right:{row_right}px",
                                        "data-testid": "conversation-row-gap",
                                        if speaker_group(&rows[index].entry) == SpeakerGroup::System {
                                            ConversationRow {
                                                row: rows[index].clone(),
                                                agent_name: agent_name.clone(),
                                                expanded_keys,
                                                ontoggleexpanded: toggle_expanded,
                                                divider_column: slice
                                                    .as_ref()
                                                    .and_then(|slice| slice.divider_columns.get(&rows[index].uuid).cloned()),
                                                divider_isolated: slice
                                                    .as_ref()
                                                    .is_some_and(|slice| slice.isolated_dividers.contains(&rows[index].uuid)),
                                            }
                                        } else {
                                            div {
                                                "data-highlighted": is_highlighted(&highlighted_uuid, &rows[index].uuid).then_some("true"),
                                                class: if is_highlighted(&highlighted_uuid, &rows[index].uuid) {
                                                    "group/message rounded-lg border px-3 py-2 transition-colors duration-700 border-amber-400/60 bg-amber-400/10"
                                                } else if speaker_group(&rows[index].entry) == SpeakerGroup::User {
                                                    "group/message rounded-lg border px-3 py-2 transition-colors duration-700 border-accent/40 bg-accent/10"
                                                } else {
                                                    "group/message rounded-lg border px-3 py-2 transition-colors duration-700 border-edge bg-fg/[0.05]"
                                                },
                                                ConversationRow {
                                                    row: rows[index].clone(),
                                                    agent_name: agent_name.clone(),
                                                    expanded_keys,
                                                    ontoggleexpanded: toggle_expanded,
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    ConversationScrollbar {
                        container: container.clone(),
                        rows: rows.clone(),
                        onjumptolatest: jump_to_latest,
                        onshowrailchange: show_rail_changed,
                        logical,
                        window_reaches_tail: reaches_tail,
                        drawing,
                    }
                }
            } else {
                div { class: "flex-1 min-h-0 flex items-center justify-center text-sm text-fg-muted",
                    {t!("This conversation has no messages yet.")}
                }
            }
        }
    }
}

fn is_highlighted(highlighted: &Signal<Option<String>>, uuid: &str) -> bool {
    highlighted.read().as_deref() == Some(uuid)
}

/// The room around a row: more of it before the first and after the last turn of the conversation.
const fn gap_class(is_first: bool, is_last: bool) -> &'static str {
    match (is_first, is_last) {
        (true, true) => "pl-3 pt-3 pb-3",
        (true, false) => "pl-3 pt-3 pb-1.5",
        (false, true) => "pl-3 pt-1.5 pb-3",
        (false, false) => "pl-3 pt-1.5 pb-1.5",
    }
}

#[component]
pub fn EdgeRow(
    edge: WindowEdge,
    status: EdgeStatus,
    top: f64,
    onretry: Callback<WindowEdge>,
    onjumptostart: Option<Callback<()>>,
) -> Element {
    let has_failed = status == EdgeStatus::Error;
    let is_top = edge == WindowEdge::Top;
    let label = match (is_top, has_failed) {
        (true, true) => t!("Couldn't load earlier messages"),
        (true, false) => t!("Loading earlier messages"),
        (false, true) => t!("Couldn't load later messages"),
        (false, false) => t!("Loading later messages"),
    };
    rsx! {
        div {
            class: "absolute left-0 flex w-full items-center justify-center gap-2 text-xs text-fg-muted",
            style: "top:{px(top)};height:{EDGE_ROW_PX}px",
            "data-testid": if is_top { "conversation-edge-top" } else { "conversation-edge-bottom" },
            "data-status": if has_failed { "error" } else { "loading" },
            if !has_failed {
                Icon { icon: LOADER_CIRCLE, size: 13.0, class: "animate-spin" }
            }
            span { {label} }
            if has_failed {
                button {
                    r#type: "button",
                    onclick: move |_| onretry.call(edge),
                    class: "text-accent hover:underline",
                    "data-testid": if is_top { "conversation-edge-top-retry" } else { "conversation-edge-bottom-retry" },
                    {t!("Retry", context: "Action")}
                }
            }
            if let Some(jump_to_start) = onjumptostart.filter(|_| !has_failed) {
                button {
                    r#type: "button",
                    onclick: move |_| jump_to_start.call(()),
                    class: "text-accent hover:underline",
                    "data-testid": "conversation-edge-jump-to-start",
                    {t!("Jump to start")}
                }
            }
        }
    }
}

fn empty_reason_text(reason: Option<TranscriptUnavailableReason>) -> String {
    match reason {
        Some(TranscriptUnavailableReason::UnsupportedAgent) => {
            t!("Structured transcripts aren't available for this agent.")
        }
        Some(TranscriptUnavailableReason::NoAgentSessionId) => {
            t!("This session's history hasn't been written yet.")
        }
        Some(TranscriptUnavailableReason::FileMissing) => {
            t!("The transcript file no longer exists.")
        }
        None => t!("No conversation is available for this session."),
    }
}
