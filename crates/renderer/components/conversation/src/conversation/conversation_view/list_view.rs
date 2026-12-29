//! The element the turns scroll in: what it tells the [`VirtualList`], and what the list and the view do to it.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use dioxus::prelude::MountedEvent;
use kangentic_ui_common::faults::Faults;
use kangentic_ui_common::page::{self, ElementRef, Frame, Listener, Resized, SizeWatch, Timeout};
use kangentic_virtual_list::rows_while_scrolling::{
    NextDrawing, SCROLL_RESTS_AFTER_MS, next_drawing, rows_while_scrolling,
};
use kangentic_virtual_list::virtual_list::{
    DrawnRows, ListOptions, ListRow, ScrollPage, VirtualList, is_webkit,
};
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement, ScrollBehavior, ScrollToOptions};

use super::ConversationViewPaging;
use crate::conversation::conversation_paging::WindowEdge;
use crate::conversation::display_rows::{DisplayRow, DisplayRows};
use crate::conversation::scrollbar_math::{
    BOTTOM_EPSILON_PX, FAR_FROM_BOTTOM_PX, MeasuredRow, ScrollGeometry, is_scrolled_to_bottom,
    shows_rail,
};
use crate::conversation::settle_scroll::{SettleAlign, compute_settle_scroll_top};
use crate::conversation::use_conversation_paging::EdgeStatus;
use crate::page::{PassiveListener, set_scroll_top, user_agent};

const WHEEL_RESTS_AFTER_MS: i32 = 150;
/// History is asked for when the reader is this many windows away from it.
const PREFETCH_VIEWPORTS: f64 = 2.0;
const MAX_SETTLE_TICKS: u32 = 12;
const SETTLE_TICK_MS: i32 = 16;
const STABLE_TICKS_NEEDED: u32 = 2;

impl ListRow for DisplayRow {
    fn key(&self) -> &str {
        &self.uuid
    }

    fn estimated_height(&self) -> f64 {
        self.estimated_height
    }
}

struct Page(Element, Faults);

impl Page {
    fn height(&self) -> f64 {
        f64::from(self.0.client_height())
    }

    fn geometry(&self) -> ScrollGeometry {
        ScrollGeometry {
            scroll_top: self.offset(),
            scroll_height: f64::from(self.0.scroll_height()),
            client_height: self.height(),
        }
    }
}

impl ScrollPage for Page {
    fn max_offset(&self) -> f64 {
        f64::from(self.0.scroll_height() - self.0.client_height())
    }

    fn offset(&self) -> f64 {
        page::scroll_offset(&self.0, "scrollTop")
    }

    fn scroll_to(&self, offset: f64, is_smooth: bool) {
        let options = ScrollToOptions::new();
        options.set_top(offset);
        if is_smooth {
            options.set_behavior(ScrollBehavior::Smooth);
        }
        self.0.scroll_to_with_scroll_to_options(&options);
    }

    fn height_unknown(&self) {
        self.1.tell("virtual_list", "height_unknown");
    }
}

fn laid_out_height(element: &Element) -> f64 {
    let element = element.dyn_ref::<HtmlElement>();
    element.map_or(0.0, |element| f64::from(element.offset_height()))
}

/// The rows among the elements that changed, by their place, and how high each is now.
fn changed_rows(changed: &[Resized]) -> Vec<(usize, f64)> {
    let row = |changed: &Resized| {
        let index = changed.element.get_attribute("data-index")?.parse().ok()?;
        // One that has just left the page says 0.
        let is_there = changed.element.is_connected();
        is_there.then_some((index, changed.height.round()))
    };
    changed.iter().filter_map(row).collect()
}

/// Where the view goes when it opens, or when somebody asks for a turn.
#[derive(Clone)]
pub enum SettleTarget {
    /// The middle of this row to the middle of the view.
    Row(String),
    Start,
    End,
}

/// A way to a [`SettleTarget`]. The rows on the way are measured as they are drawn, which moves the target.
struct Settling {
    target: SettleTarget,
    is_instant: bool,
    previous: Option<f64>,
    stable_ticks: u32,
    tick: u32,
}

/// What listens to the element. It ends when the element leaves the page.
struct Attached {
    element: Element,
    rows: Option<SizeWatch>,
    _outer: Option<SizeWatch>,
    _scroll: Listener,
    _wheel: Option<PassiveListener>,
}

/// The list of one view. It is there as long as the view is.
pub struct ListView {
    itself: Weak<Self>,
    redraw: Arc<dyn Fn() + Send + Sync>,
    faults: Faults,
    pub container: ElementRef,
    list: RefCell<VirtualList<DisplayRows>>,
    /// As of the last drawing.
    rows: RefCell<DisplayRows>,
    paging: RefCell<Option<ConversationViewPaging>>,
    drawn: Cell<Option<DrawnRows>>,
    /// The rows that came into the page with the last drawing.
    arrived: RefCell<Vec<(usize, Element)>>,
    attached: RefCell<Option<Attached>>,
    draws_after_frame: RefCell<Option<Timeout>>,
    /// Until the first picture is out, only the rows in view are drawn.
    is_opening: Cell<bool>,
    /// The last of the rows at the top that the drawing after the first picture has as well, once. The original
    /// draws them before it goes to where it opens, and knows their heights from then on.
    top_to_measure: Cell<Option<usize>>,
    first_frame: RefCell<Option<Frame>>,
    frame: RefCell<Option<Frame>>,
    frame_at_top: RefCell<Option<Frame>>,
    rest: RefCell<Option<Timeout>>,
    wheel_rest: RefCell<Option<Timeout>>,
    settle_timer: RefCell<Option<Timeout>>,
    is_settling: Cell<bool>,
    pub is_at_bottom: Cell<bool>,
}

impl ListView {
    pub fn new(redraw: Arc<dyn Fn() + Send + Sync>, faults: Faults) -> Rc<Self> {
        Rc::new_cyclic(|itself| Self {
            itself: itself.clone(),
            redraw,
            faults,
            container: ElementRef::default(),
            list: RefCell::default(),
            rows: RefCell::default(),
            paging: RefCell::default(),
            drawn: Cell::default(),
            arrived: RefCell::default(),
            attached: RefCell::default(),
            draws_after_frame: RefCell::default(),
            is_opening: Cell::new(false),
            top_to_measure: Cell::default(),
            first_frame: RefCell::default(),
            frame: RefCell::default(),
            frame_at_top: RefCell::default(),
            rest: RefCell::default(),
            wheel_rest: RefCell::default(),
            settle_timer: RefCell::default(),
            is_settling: Cell::new(false),
            is_at_bottom: Cell::new(true),
        })
    }

    fn page(&self) -> Option<Page> {
        let element = self.container.get()?;
        Some(Page(element, self.faults.clone()))
    }

    /// Calls `run` with this view as long as it is there.
    fn later(&self, run: impl Fn(&Self) + 'static) -> impl Fn() + 'static {
        let itself = self.itself.clone();
        move || {
            if let Some(view) = itself.upgrade() {
                run(&view);
            }
        }
    }

    /// The rows for the drawing that starts now, and the height of all.
    pub fn draw(&self, rows: DisplayRows, options: ListOptions) -> (Vec<usize>, f64) {
        if !self.is_opening.get() {
            self.draws_after_frame.take();
        }
        let mut list = self.list.borrow_mut();
        let last_row = rows.len().saturating_sub(1);
        let has_same_rows = *self.rows.borrow() == rows;
        list.set_rows(rows, options);
        let at_rest = list.drawn_rows();
        let before = self
            .drawn
            .get()
            .filter(|_| has_same_rows && list.is_scrolling());
        let in_scroll = before
            .zip(list.in_view())
            .map(|(before, in_view)| rows_while_scrolling(before, in_view, last_row));
        let is_opening = self.is_opening.get();
        let drawn = if is_opening {
            list.in_view()
        } else {
            in_scroll.or(at_rest)
        };
        self.drawn.set(drawn);
        let total = list.total_size();
        let Some(drawn) = drawn else {
            return (Vec::new(), total);
        };
        let top = self.top_to_measure.get().filter(|_| !is_opening);
        let top = 0..top.map_or(0, |last| (last + 1).min(drawn.first));
        (top.chain(drawn.first..=drawn.last).collect(), total)
    }

    pub fn item(&self, index: usize) -> Option<MeasuredRow> {
        self.list.borrow_mut().item(index)
    }

    /// A row where the drawing puts it.
    pub fn placed_item(&self, index: usize) -> Option<MeasuredRow> {
        self.list.borrow_mut().placed_item(index)
    }

    /// [`placed_item`](Self::placed_item) for a row the original would draw now.
    fn drawn_item(&self, index: usize) -> Option<MeasuredRow> {
        self.list.borrow_mut().drawn_item(index)
    }

    pub fn item_at_offset(&self, offset: f64) -> Option<MeasuredRow> {
        self.list.borrow_mut().item_at_offset(offset)
    }

    /// The scroll offset of the end.
    pub fn end_offset(&self) -> f64 {
        let height = self.page().map_or(0.0, |page| page.height());
        (self.list.borrow_mut().total_size() - height).max(0.0)
    }

    /// `onmounted` of a row.
    pub fn row_arrived(&self, index: usize, event: &MountedEvent) {
        if let Some(row) = page::mounted(event) {
            self.arrived.borrow_mut().push((index, row));
        }
    }

    /// The page shows the last drawing. `is_shown` is false for a view with no list in it.
    pub fn after_draw(
        &self,
        rows: DisplayRows,
        paging: Option<ConversationViewPaging>,
        is_shown: bool,
    ) {
        self.rows.replace(rows);
        self.paging.replace(paging);
        let arrived = self.arrived.take();
        if !is_shown {
            self.container.set(None);
        }
        let Some(page) = self.page() else {
            if self.attached.take().is_some() {
                self.list.borrow_mut().detach();
            }
            return;
        };
        let known = self
            .attached
            .borrow()
            .as_ref()
            .map(|attached| attached.element.clone());
        let is_new = known.as_ref() != Some(&page.0);
        if is_new {
            let attached = self.listen(&page.0);
            self.attached.replace(Some(attached));
        }
        let mut heights = Vec::with_capacity(arrived.len());
        for (index, row) in arrived {
            if let Some(sizes) = self
                .attached
                .borrow()
                .as_ref()
                .and_then(|attached| attached.rows.as_ref())
            {
                sizes.watch(&row);
            }
            let height = laid_out_height(&row);
            self.list.borrow_mut().row_mounted(index, height, &page);
            heights.push((index, height));
        }
        if is_new {
            let outer = laid_out_height(&page.0);
            self.list.borrow_mut().attach(outer, page.offset(), &page);
        }
        self.list.borrow_mut().after_draw(&page);
        if self.list.borrow().is_scrolling() {
            // What the size watch says in the next frame, which then has nothing left to lay out.
            self.list.borrow_mut().measured(&heights, &page);
        }
        if !self.is_opening.get() && self.top_to_measure.take().is_some() {
            (self.redraw)();
        }
        self.follow();
    }

    /// The view was scrolled to where it opens. The list hears of it now and not from the scroll event of the
    /// next frame, so the first picture does not wait for the rows at the top.
    pub fn opened(&self) {
        let (list_offset, at_top) = {
            let mut list = self.list.borrow_mut();
            (list.offset(), list.drawn_rows())
        };
        let is_elsewhere = self
            .page()
            .is_some_and(|page| (page.offset() - list_offset).abs() > 0.0);
        if is_elsewhere {
            self.is_opening.set(true);
            self.top_to_measure.set(at_top.map(|drawn| drawn.last));
            self.scrolled(true);
            let picture_is_out = self.later(|view| {
                view.is_opening.set(false);
                view.drawn.set(None);
                (view.redraw)();
            });
            let itself = self.itself.clone();
            let frame = Frame::new(move || {
                if let Some(view) = itself.upgrade() {
                    let timer = Timeout::new(0, picture_is_out);
                    drop(view.draws_after_frame.replace(timer));
                }
            });
            drop(self.first_frame.replace(frame));
        }
    }

    /// Whether the scrollbar is going to show.
    pub fn shows_rail(&self, is_paging: bool) -> bool {
        self.page()
            .is_some_and(|page| shows_rail(page.geometry(), is_paging))
    }

    /// Draws when the rows in the page are not the ones to show.
    fn draw_again(&self, has_moved: bool) {
        let next = {
            let mut list = self.list.borrow_mut();
            let last_row = self.rows.borrow().len().saturating_sub(1);
            if has_moved || !list.is_scrolling() || self.is_opening.get() {
                NextDrawing::Now
            } else {
                next_drawing(self.drawn.get(), list.in_view(), last_row)
            }
        };
        match next {
            NextDrawing::NotYet => {}
            NextDrawing::AfterFrame => {
                let is_asked = self.draws_after_frame.borrow().is_some();
                if !is_asked {
                    let timer = Timeout::new(0, self.later(|view| (view.redraw)()));
                    drop(self.draws_after_frame.replace(timer));
                }
            }
            NextDrawing::Now => (self.redraw)(),
        }
    }

    fn listen(&self, element: &Element) -> Attached {
        let scrolled = self.later(|view| {
            view.scrolled(true);
            let rest = Timeout::new(
                SCROLL_RESTS_AFTER_MS,
                view.later(|view| view.scrolled(false)),
            );
            // Each scroll calls the timer of the one before off.
            drop(view.rest.replace(rest));
        });
        let resized = self.later(|view| {
            view.tell(|list, page| list.resize_outer(laid_out_height(&page.0)));
        });
        let outer = SizeWatch::new(resized);
        if let Some(outer) = &outer {
            outer.watch(element);
        }
        let wheel = is_webkit(&user_agent()).then(|| {
            let turned = self.later(|view| view.tell(VirtualList::wheel_turned));
            PassiveListener::new(element, "wheel", move |_| turned())
        });
        Attached {
            element: element.clone(),
            rows: self.watch_rows(),
            _outer: outer,
            _scroll: Listener::bubble(element, "scroll", move |_| scrolled()),
            _wheel: wheel,
        }
    }

    fn watch_rows(&self) -> Option<SizeWatch> {
        let itself = self.itself.clone();
        SizeWatch::of_each(move |changed| {
            if let Some(view) = itself.upgrade() {
                view.tell(|list, page| list.measured(&changed_rows(&changed), page));
            }
        })
    }

    /// Tells the list about the page, and does what it asks for then.
    fn tell(&self, news: impl FnOnce(&mut VirtualList<DisplayRows>, &Page)) {
        if let Some(page) = self.page() {
            news(&mut self.list.borrow_mut(), &page);
            self.follow();
        }
    }

    fn scrolled(&self, is_scrolling: bool) {
        self.tell(|list, page| list.scrolled(page.offset(), is_scrolling, page));
    }

    fn follow(&self) {
        let asks = self.list.borrow_mut().take_asks();
        if asks.redraw {
            self.draw_again(asks.has_moved);
        }
        if asks.wheel_rest {
            let rested = self.later(|view| view.tell(VirtualList::wheel_rested));
            drop(
                self.wheel_rest
                    .replace(Timeout::new(WHEEL_RESTS_AFTER_MS, rested)),
            );
        }
        if asks.frame_at_top {
            let frame = Frame::new(self.later(|view| view.tell(VirtualList::frame_at_top)));
            drop(self.frame_at_top.replace(frame));
        }
        if asks.frame {
            let frame = Frame::new(
                self.later(|view| view.tell(|list, page| list.frame(page::now(), page))),
            );
            drop(self.frame.replace(frame));
        }
        if asks.measure {
            // Chromium tells nothing of an element it watches already, so a new watch asks for each.
            let sizes = self.watch_rows();
            let rows = self
                .container
                .get()
                .map(|container| page::all_in(&container, ":scope > * > [data-index]"));
            if let Some(sizes) = &sizes {
                rows.iter().flatten().for_each(|row| sizes.watch(row));
            }
            if let Some(attached) = self.attached.borrow_mut().as_mut() {
                attached.rows = sizes;
            }
        }
    }

    pub fn scroll_to_end(&self, is_smooth: bool) {
        self.tell(|list, page| list.scroll_to_end(is_smooth, page::now(), page));
    }

    /// The button under the turns.
    pub fn jump_to_latest(&self) {
        let paging = self.paging.borrow().clone();
        if let Some(paging) = paging.filter(|paging| !paging.window.reaches_tail()) {
            paging.pager.jump_to_latest();
            return;
        }
        let total = self.list.borrow_mut().total_size();
        let distance = self
            .page()
            .map_or(0.0, |page| total - (page.offset() + page.height()));
        self.scroll_to_end(distance <= FAR_FROM_BOTTOM_PX);
    }

    pub fn read_is_at_bottom(&self) {
        if let Some(page) = self.page() {
            let is_at_bottom = is_scrolled_to_bottom(page.geometry(), BOTTOM_EPSILON_PX);
            self.is_at_bottom.set(is_at_bottom);
        }
    }

    /// Tells the pager where the reader is, and asks for the history they come near to.
    pub fn check_paging(&self) {
        let paging = self.paging.borrow().clone();
        let (Some(page), Some(paging)) = (self.page(), paging) else {
            return;
        };
        let viewport = page.height();
        if self.is_settling.get() || viewport <= 0.0 {
            return;
        }
        // The original asks the element alone. While WebKit's wheel turns that is at the top still, although a page of
        // history came in above the reader, and the next page would be asked for right away.
        let from_top = self.list.borrow().reader_offset(&page);
        let item = self.item_at_offset(from_top + 1.0);
        let row = item.and_then(|item| self.rows.borrow().get(item.index).cloned());
        paging
            .pager
            .reader_moved(row.as_ref().map(|row| row.uuid.as_str()));
        let near = PREFETCH_VIEWPORTS * viewport;
        let ScrollGeometry {
            scroll_top,
            scroll_height,
            ..
        } = page.geometry();
        if paging.top_edge == Some(EdgeStatus::Loading) && from_top < near {
            paging.pager.near_edge(WindowEdge::Top);
        }
        if paging.bottom_edge == Some(EdgeStatus::Loading)
            && scroll_height - scroll_top - viewport < near
        {
            paging.pager.near_edge(WindowEdge::Bottom);
        }
    }

    /// Calls `run` for a wheel or a press on the element, as long as what comes back is kept.
    pub fn on_user_scroll(&self) -> Option<[PassiveListener; 2]> {
        let element = self.container.get()?;
        let listen = |name| {
            let stop = self.later(Self::stop_settling);
            PassiveListener::new(&element, name, move |_| stop())
        };
        Some([listen("wheel"), listen("pointerdown")])
    }

    fn stop_settling(&self) {
        self.settle_timer.take();
        self.is_settling.set(false);
    }

    pub fn is_settling(&self) -> bool {
        self.is_settling.get()
    }

    /// Scrolls to a place, again and again until it stays there.
    pub fn settle_to(&self, target: SettleTarget, is_instant: bool) {
        self.stop_settling();
        self.is_settling.set(true);
        self.settle(Settling {
            target,
            is_instant,
            previous: None,
            stable_ticks: 0,
            tick: 0,
        });
    }

    fn settle(&self, mut way: Settling) {
        let Some(page) = self.page() else {
            return;
        };
        match &way.target {
            SettleTarget::End => set_scroll_top(&page.0, f64::from(page.0.scroll_height())),
            SettleTarget::Start => set_scroll_top(&page.0, 0.0),
            SettleTarget::Row(uuid) => {
                let rows = self.rows.borrow().clone();
                let Some(index) = rows.iter().position(|row| row.uuid == *uuid) else {
                    self.finish_settling();
                    return;
                };
                let drawn = self.drawn_item(index);
                let estimated_height =
                    |index: usize| rows.get(index).map(|row| row.estimated_height);
                let top = compute_settle_scroll_top(
                    SettleAlign::Center,
                    index,
                    estimated_height,
                    drawn,
                    page.height(),
                );
                set_scroll_top(&page.0, top);
            }
        }
        set_scroll_top(&page.0, page.offset().floor());
        if way.is_instant {
            self.finish_settling();
            return;
        }
        let top = page.offset();
        let is_stable = way
            .previous
            .is_some_and(|previous| (top - previous).abs() < 1.0);
        way.stable_ticks = if is_stable { way.stable_ticks + 1 } else { 0 };
        way.previous = Some(top);
        way.tick += 1;
        if way.stable_ticks >= STABLE_TICKS_NEEDED || way.tick >= MAX_SETTLE_TICKS {
            self.finish_settling();
            return;
        }
        let itself = self.itself.clone();
        let timer = Timeout::new(SETTLE_TICK_MS, move || {
            if let Some(view) = itself.upgrade() {
                view.settle(way);
            }
        });
        drop(self.settle_timer.replace(timer));
    }

    fn finish_settling(&self) {
        self.is_settling.set(false);
        self.settle_timer.take();
        self.check_paging();
    }
}
