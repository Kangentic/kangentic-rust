//! The monitor without its header: the numbers, the controls and the sessions.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_i18n::t;
use kangentic_shared_domain::notifications::COMMAND_TERMINAL_NOTIFICATION_TASK_ID;
use kangentic_shared_types::{
    MonitorGroupBy, MonitorLayout, MonitorSessionRow, MonitorSort, MonitorView, OrUnknown,
};
use kangentic_ui_board::card::card_message_trail::trail_mode_for;
use kangentic_ui_common::badges::count_badge::{CountBadge, CountBadgeSize, CountBadgeVariant};
use kangentic_ui_common::faults::Faults;
use kangentic_ui_common::overlays::context_menu_placement::Pointer;
use kangentic_ui_common::page::{
    self, ElementRef, Listener, Resized, SizeWatch, Timeout, use_element_ref,
};
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::SQUARE_ACTIVITY;
use kangentic_ui_stores_board::screen::{SESSIONS, use_effect_on, use_shown};
use kangentic_ui_stores_board::{Rows, Shared};
use kangentic_ui_utils_text::tasks::open_task_from_notification::TaskWindows;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use crate::monitor::monitor_card::MonitorCard;
use crate::monitor::monitor_row_context_menu::MonitorRowContextMenu;
use crate::monitor::monitor_summary_cards::MonitorSummaryCards;
use crate::monitor::monitor_table::MonitorTable;
use crate::monitor::monitor_toolbar::MonitorToolbar;
use crate::monitor::monitor_view_model::{
    GroupLabel, MonitorGroup, MonitorRenderUnit, MonitorRow, MonitorSlotKind, apply_project_scope,
    bucket_of, filter_rows, group_rows, monitor_slot_kind, sort_rows, to_render_units,
};
use crate::monitor::unit_rows::{Unit, UnitRows};
use crate::monitor::use_monitor_detail_ownership::request_monitor_detail;
use crate::monitor::use_monitor_peek_subscription::use_monitor_peek_subscription;
use crate::scroller::PageScroller;
use crate::terminals_page::{TerminalsPage, use_terminals_page};

const ESTIMATED_UNIT_HEIGHT: f64 = 148.0;
const ESTIMATED_DENSE_UNIT_HEIGHT: f64 = 40.0;
const ESTIMATED_HEADER_HEIGHT: f64 = 32.0;
/// How long after the last scroll the list rests.
const SCROLL_RESTS_AFTER_MS: i32 = 150;

/// How many cards are beside each other. The widths are those of the grid's classes.
fn columns_for_width(width: f64) -> usize {
    if width >= 2200.0 {
        5
    } else if width >= 1750.0 {
        4
    } else if width >= 1300.0 {
        3
    } else if width >= 850.0 {
        2
    } else {
        1
    }
}

/// The columns of the grid now, and again whenever it gets another width.
///
/// The original looks for the grid when it is first drawn and at another layout. Its monitor is loaded late, so the
/// first sessions are there before it is drawn. Here it is drawn before them, so it looks again once they are there.
fn use_columns(grid: ElementRef, layout: OrUnknown<MonitorLayout>, is_loading: bool) -> usize {
    let mut columns = use_signal(|| 1);
    use_effect_on((layout, is_loading), move |(layout, _)| {
        let element = grid.get()?;
        let has_cards = *layout == MonitorLayout::Cards;
        let mut resolve = {
            let element = element.clone();
            move || {
                let next = if has_cards {
                    columns_for_width(element.get_bounding_client_rect().width())
                } else {
                    1
                };
                if *columns.peek() != next {
                    columns.set(next);
                }
            }
        };
        resolve();
        let watch = SizeWatch::new(resolve)?;
        watch.watch(&element);
        Some(watch)
    });
    columns()
}

/// What the body draws of the sessions.
struct Units {
    list: Vec<MonitorRenderUnit>,
    groups: Vec<MonitorGroup>,
    filtered: Vec<MonitorRow>,
}

#[derive(Clone)]
struct ShownUnits(Rc<Units>);

impl PartialEq for ShownUnits {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The order of the sessions, which stays until one comes, goes or gets another state.
#[derive(Default)]
struct Order {
    signature: String,
    session_ids: Vec<String>,
}

impl Order {
    fn sort(&mut self, rows: &[MonitorRow], sort: &OrUnknown<MonitorSort>) -> Vec<MonitorRow> {
        let mut sorted = sort_rows(rows, sort);
        let mut signature = String::new();
        for row in &sorted {
            // Writing to a text never fails.
            let _ = write!(signature, "{}:{}|", row.session_id, bucket_of(row).as_str());
        }
        if signature != self.signature {
            self.signature = signature;
            self.session_ids = sorted.iter().map(|row| row.session_id.clone()).collect();
            return sorted;
        }
        let ids = self.session_ids.iter().enumerate();
        let place_of: HashMap<&str, usize> = ids.map(|(place, id)| (id.as_str(), place)).collect();
        sorted.sort_by_key(|row| place_of.get(row.session_id.as_str()).copied().unwrap_or(0));
        sorted
    }
}

fn use_units(
    rows: &Rows<MonitorSessionRow>,
    view: &Shared<MonitorView>,
    columns: usize,
) -> Rc<Units> {
    let order = use_hook(|| Rc::new(RefCell::new(Order::default())));
    let of = (rows.clone(), view.clone(), columns);
    let units = use_memo_with(of, move |(rows, view, columns)| {
        let filtered = filter_rows(rows, view);
        let sorted = order.borrow_mut().sort(&filtered, &view.sort);
        let groups = group_rows(&sorted, &view.group_by);
        ShownUnits(Rc::new(Units {
            list: to_render_units(&groups, *columns),
            groups,
            filtered,
        }))
    });
    units.0
}

/// The sessions whose cards show the last lines of their terminals, sorted.
fn use_wanted_peeks(units: &Rc<Units>, has_cards: bool, shows_trail: bool) -> Vec<String> {
    let of = (ShownUnits(Rc::clone(units)), has_cards, shows_trail);
    use_shown(&SESSIONS, of, |state, (units, has_cards, shows_trail)| {
        if !has_cards {
            return Vec::new();
        }
        let shows_peek = |row: &&MonitorRow| {
            let trail = state.session_message_trails.get(&row.session_id);
            let has_trail = trail.is_some_and(|trail| !trail.is_empty());
            monitor_slot_kind(row, *shows_trail, has_trail) == MonitorSlotKind::Peek
        };
        let mut wanted: Vec<String> = units
            .0
            .filtered
            .iter()
            .filter(shows_peek)
            .map(|row| row.session_id.clone())
            .collect();
        wanted.sort();
        wanted
    })
}

/// The lines among the elements that changed, by their place, and how high each is now.
fn changed_lines(changed: &[Resized]) -> Vec<(usize, f64)> {
    let line = |changed: &Resized| {
        let index = changed.element.get_attribute("data-index")?.parse().ok()?;
        // One that has just left the page says 0.
        changed
            .element
            .is_connected()
            .then_some((index, changed.height.round()))
    };
    changed.iter().filter_map(line).collect()
}

/// The lines in view, and what in the page changes them.
#[derive(Clone)]
struct UnitsInView {
    rows: Rc<RefCell<UnitRows>>,
    scroller: ElementRef,
    watch: Rc<RefCell<Option<(Listener, SizeWatch)>>>,
    redraw: Signal<u32>,
    faults: Faults,
}

fn use_units_in_view() -> UnitsInView {
    let scroller = use_element_ref();
    let redraw = use_signal(|| 0);
    let view = use_hook(|| UnitsInView {
        rows: Rc::default(),
        scroller,
        watch: Rc::default(),
        redraw,
        faults: Faults::here(),
    });
    // What listens has the lines in it, and the lines have what listens. Neither goes by itself.
    use_drop({
        let watch = Rc::clone(&view.watch);
        move || drop(watch.take())
    });
    view
}

impl UnitsInView {
    /// Tells the lines about the page, and draws again when that changes them.
    fn tell(&self, news: impl FnOnce(&mut UnitRows, &PageScroller) -> bool) {
        let Some(element) = self.scroller.get() else {
            return;
        };
        let scroller = PageScroller {
            element,
            faults: self.faults.clone(),
        };
        let is_new = news(&mut self.rows.borrow_mut(), &scroller);
        if is_new {
            let mut redraw = self.redraw;
            redraw += 1;
        }
    }

    /// The element that scrolls is in the page.
    fn attach(&self, event: &MountedEvent) {
        self.scroller.keep(event);
        let Some(element) = self.scroller.get() else {
            return;
        };
        let scroll = Listener::bubble(&element, "scroll", {
            let view = self.clone();
            let rest = RefCell::new(None);
            move |_| {
                view.tell(|rows, scroller| rows.scrolled(true, scroller));
                let view = view.clone();
                let timer = Timeout::new(SCROLL_RESTS_AFTER_MS, move || {
                    view.tell(|rows, scroller| rows.scrolled(false, scroller));
                });
                // Each scroll calls the timer of the one before off.
                drop(rest.replace(timer));
            }
        });
        let sizes = SizeWatch::of_each({
            let view = self.clone();
            move |changed| {
                view.tell(|rows, scroller| {
                    let is_new = rows.resize_outer(scroller);
                    rows.measured(&changed_lines(&changed), scroller) || is_new
                });
            }
        });
        if let Some(sizes) = &sizes {
            sizes.watch(&element);
        }
        *self.watch.borrow_mut() = sizes.map(|sizes| (scroll, sizes));
        self.tell(|rows, scroller| rows.attach(scroller));
    }

    /// A line is in the page.
    fn mounted(&self, index: usize, event: &MountedEvent) {
        let Some(line) = page::mounted(event) else {
            return;
        };
        if let Some((_, sizes)) = &*self.watch.borrow() {
            sizes.watch(&line);
        }
        let height = line
            .dyn_ref::<HtmlElement>()
            .map_or(0.0, |line| f64::from(line.offset_height()));
        self.tell(|rows, scroller| rows.mounted(index, height, scroller));
    }
}

/// Opens the project of a row, unless it is open.
fn open_project_of(page: &TerminalsPage, row: &MonitorSessionRow, is_open: bool) {
    if !is_open {
        drop(page.projects.open_project(&row.project_id));
    }
}

/// Goes to the board for a row, and closes the monitor. The monitor's own window has no board, so the main one shows
/// it.
fn open_on_board(page: &TerminalsPage, row: &MonitorSessionRow) {
    if page.others.is_pop_out_window() {
        let task_id = if row.is_command_terminal {
            COMMAND_TERMINAL_NOTIFICATION_TASK_ID
        } else {
            &row.task_id
        };
        page.others.reveal_task(&row.project_id, task_id);
        return;
    }
    let is_open = page.project_id().as_deref() == Some(&row.project_id);
    if row.is_command_terminal {
        page.sessions
            .set(|state| state.pending_open_command_terminal = true);
    } else if is_open {
        page.set_detail_task_id(&row.task_id);
    } else {
        page.set_pending_open_task_id(Some(&row.task_id));
    }
    open_project_of(page, row, is_open);
    page.monitor().close();
}

/// A click on a row: the task's window, over the monitor. A Command Terminal has none, so that goes to its project.
fn open_row(page: &TerminalsPage, row: &MonitorSessionRow) {
    if row.is_command_terminal {
        open_on_board(page, row);
    } else {
        request_monitor_detail(page, &row.project_id, &row.task_id, false);
    }
}

#[component]
fn MonitorSkeleton() -> Element {
    rsx! {
        div { class: "flex-1 min-h-0 p-4 space-y-2", "data-testid": "monitor-skeleton",
            for opacity in ["1", "0.85", "0.7", "0.55"] {
                div {
                    key: "{opacity}",
                    class: "h-28 rounded-lg bg-surface-hover animate-pulse",
                    opacity,
                }
            }
        }
    }
}

#[component]
fn GroupHeader(label: GroupLabel, count: usize, class: &'static str) -> Element {
    rsx! {
        div { class, "data-testid": "monitor-group-header",
            span { class: "text-[11px] uppercase tracking-wider text-fg-muted flex-shrink-0", {label.text()} }
            CountBadge {
                count,
                variant: CountBadgeVariant::Tinted,
                size: CountBadgeSize::Pill,
                class: "text-fg-muted",
            }
            span { class: "h-px flex-1 bg-edge/60", "aria-hidden": "true" }
        }
    }
}

/// The list as tables, one for each group.
#[component]
fn GroupTables(units: ShownUnits, by_project: bool, onopen: EventHandler<MonitorRow>) -> Element {
    rsx! {
        for group in &units.0.groups {
            div { key: "{group.key}", class: "mb-4 last:mb-0",
                if !group.label.is_empty() {
                    GroupHeader {
                        label: group.label.clone(),
                        count: group.rows.len(),
                        class: "flex items-center gap-2 pb-2",
                    }
                }
                MonitorTable { rows: group.rows.clone(), onopen, hide_project_column: by_project }
            }
        }
    }
}

#[component]
pub fn MonitorBody() -> Element {
    let page = use_terminals_page();
    let state = use_store(page.monitor().store(), |state| {
        let is_loading = state.loading && !state.loaded;
        (state.rows.clone(), state.view.clone(), is_loading)
    });
    let (rows, view, is_loading) = state;
    let (label_colors, shows_trail) = use_store(page.configs.store(), |state| {
        let config = &state.config;
        let shows_trail = trail_mode_for(&config.card_preview).is_some();
        (Rc::new(config.backlog.label_colors.clone()), shows_trail)
    });
    let grid = use_element_ref();
    let columns = use_columns(grid.clone(), view.layout.clone(), is_loading);
    let units = use_units(&rows, &view, columns);
    // The same list as long as it has the same sessions, so that only a change of those draws the numbers again.
    let scoped = use_memo_with(
        (rows.clone(), view.project_filter.clone()),
        |(rows, filter)| match apply_project_scope(rows, filter) {
            Cow::Borrowed(_) => rows.clone(),
            Cow::Owned(picked) => Shared::new(picked),
        },
    );
    let has_cards = view.layout == MonitorLayout::Cards;
    use_monitor_peek_subscription(use_wanted_peeks(&units, has_cards, shows_trail));

    let in_view = use_units_in_view();
    // Read here, so that it draws this again.
    let redraws = (in_view.redraw)();
    let estimate = |unit: &MonitorRenderUnit| Unit {
        key: unit.key().to_owned(),
        estimate: match unit {
            MonitorRenderUnit::Header { .. } => ESTIMATED_HEADER_HEIGHT,
            MonitorRenderUnit::Row { .. } if view.layout == MonitorLayout::List => {
                ESTIMATED_DENSE_UNIT_HEIGHT
            }
            MonitorRenderUnit::Row { .. } => ESTIMATED_UNIT_HEIGHT,
        },
    };
    let shown = in_view
        .rows
        .borrow_mut()
        .draw(units.list.iter().map(estimate).collect());
    let drawings = use_hook(|| Rc::new(std::cell::Cell::new(0_u64)));
    drawings.set(drawings.get() + 1);
    use_effect_on((redraws, drawings.get()), {
        let in_view = in_view.clone();
        move |_| in_view.tell(|rows, scroller| rows.drawn(scroller))
    });

    let onopen = use_callback({
        let page = page.clone();
        move |row: MonitorRow| open_row(&page, &row)
    });
    let onopenonboard = use_callback(move |row: MonitorRow| open_on_board(&page, &row));
    let mut row_menu = use_signal(|| None::<(MonitorRow, Pointer)>);
    let oncontextmenu = use_callback(move |at| row_menu.set(Some(at)));
    let onclosemenu = use_callback(move |()| row_menu.set(None));

    if is_loading {
        return rsx! {
            MonitorSkeleton {}
        };
    }
    let by_project = view.group_by == MonitorGroupBy::Project;
    let is_table = view.layout == MonitorLayout::Table;
    let is_dense = view.layout == MonitorLayout::List;
    let is_empty = if is_table {
        units.groups.is_empty()
    } else {
        units.list.is_empty()
    };
    let scroller = in_view.clone();
    let grid_kept = grid;
    rsx! {
        if !scoped.is_empty() {
            MonitorSummaryCards { rows: scoped }
        }
        MonitorToolbar { view: view.clone(), rows: rows.to_vec(), visible_count: units.filtered.len() }
        div {
            onmounted: move |event| scroller.attach(&event),
            class: "flex-1 min-h-0 overflow-y-auto px-4 pt-3 pb-4",
            "data-testid": "monitor-scroll",
            div {
                onmounted: move |event| grid_kept.keep(&event),
                class: "@container",
                "data-testid": "monitor-grid",
                "data-layout": view.layout.as_str(),
                "data-columns": "{columns}",
                if is_empty {
                    EmptyState { has_rows: !rows.is_empty() }
                } else if is_table {
                    GroupTables { units: ShownUnits(Rc::clone(&units)), by_project, onopen }
                } else {
                    div { class: "relative w-full", height: "{shown.total}px",
                        for (offset , start) in shown.starts.iter().enumerate() {
                            UnitLine {
                                key: "{units.list[shown.first + offset].key()}",
                                unit: units.list[shown.first + offset].clone(),
                                index: shown.first + offset,
                                start: *start,
                                in_view: InView(in_view.clone()),
                                label_colors: Rc::clone(&label_colors),
                                is_dense,
                                by_project,
                                onopen,
                                oncontextmenu,
                            }
                        }
                    }
                }
            }
        }
        if let Some((row, position)) = row_menu() {
            MonitorRowContextMenu {
                row,
                position,
                onopenonboard,
                onclose: onclosemenu,
            }
        }
    }
}

/// [`UnitsInView`] as a property. A body has one all its life.
#[derive(Clone)]
struct InView(UnitsInView);

impl PartialEq for InView {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0.rows, &other.0.rows)
    }
}

/// One line of the list: the name of a group, or the cards beside each other.
#[component]
fn UnitLine(
    unit: MonitorRenderUnit,
    index: usize,
    start: f64,
    in_view: InView,
    label_colors: Rc<IndexMap<String, String>>,
    is_dense: bool,
    by_project: bool,
    onopen: EventHandler<MonitorRow>,
    oncontextmenu: EventHandler<(MonitorRow, Pointer)>,
) -> Element {
    let header_class = if index == 0 {
        "flex items-center gap-2 pb-2 pt-0"
    } else {
        "flex items-center gap-2 pb-2 pt-5"
    };
    let content = match unit {
        MonitorRenderUnit::Header { label, count, .. } => rsx! {
            GroupHeader {
                label,
                count,
                class: header_class,
            }
        },
        MonitorRenderUnit::Row { rows, .. } => rsx! {
            div {
                class: if is_dense {
                    "grid gap-2 pb-2 grid-cols-1"
                } else {
                    "grid gap-2 pb-2 grid-cols-1 @[850px]:grid-cols-2 @[1300px]:grid-cols-3 @[1750px]:grid-cols-4 @[2200px]:grid-cols-5"
                },
                for row in rows {
                    MonitorCard {
                        key: "{row.session_id}",
                        row,
                        label_colors: Rc::clone(&label_colors),
                        dense: is_dense,
                        onopen,
                        oncontextmenu,
                        hide_project: by_project,
                    }
                }
            }
        },
    };
    rsx! {
        div {
            onmounted: move |event| in_view.0.mounted(index, &event),
            "data-index": "{index}",
            class: "absolute left-0 w-full",
            transform: "translateY({start}px)",
            {content}
        }
    }
}

#[component]
fn EmptyState(has_rows: bool) -> Element {
    if has_rows {
        return rsx! {
            div {
                class: "px-3 py-8 text-center text-fg-disabled text-sm",
                "data-testid": "monitor-empty-filtered",
                {t!("No sessions match the current filters.")}
            }
        };
    }
    rsx! {
        div {
            class: "flex flex-col items-center justify-center py-16 text-fg-faint gap-4",
            "data-testid": "monitor-empty",
            Icon { icon: SQUARE_ACTIVITY, size: 48.0, stroke_width: 1.0 }
            div { class: "text-center",
                div { class: "text-lg font-medium text-fg-muted", {t!("No agents running")} }
                div { class: "text-sm mt-1",
                    {t!("Sessions from every project appear here as soon as an agent starts.")}
                }
            }
        }
    }
}
