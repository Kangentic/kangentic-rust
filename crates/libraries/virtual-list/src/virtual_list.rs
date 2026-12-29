//! Which turns are drawn, where each stands, and where the list scrolls to when a turn turns out to have another
//! height than was thought, or when history comes in above the reader.
//!
//! This is what the conversation uses of `@tanstack/virtual-core` 3.22.2: one column of rows, each known by its
//! key, in an element that scrolls. [`measured_rows`](crate::measured_rows) has less of it: no history above the rows
//! and no way to the end. Left out is what a finger on an iPhone needs.
//!
//! The list cannot always scroll its element: WebKit loses a part of the next turn of the wheel when it does, and drops
//! the write while the element bounces at an end. What the list wanted to scroll meanwhile is its `hold`. The list
//! counts as scrolled, the rows are drawn that much higher, and the element follows later.
//!
//! Nothing in here touches the page. A method that has something for its component to do leaves it in [`Asks`].

use std::collections::{HashMap, HashSet};
use std::ops::Deref;

use crate::clamped::{Clamped, is_about, is_read_back};
use crate::layout::Layout;

/// Rows drawn above and below the ones in view.
pub const OVERSCAN: usize = 8;
/// A way to the end that takes longer is given up.
const MAX_WAY_MS: f64 = 5000.0;
/// For this many frames the list has to stand at the end, until it is there.
const STABLE_FRAMES: u32 = 2;
/// At the top the hold ends after this many frames.
const HOLD_FRAMES_AT_TOP: u32 = 2;

/// Whether a page with this `navigator.userAgent` has to tell the list of the wheel.
#[must_use]
pub fn is_webkit(user_agent: &str) -> bool {
    let others = ["Chrome", "Chromium", "Android", "jsdom", "HappyDOM"];
    user_agent.contains("AppleWebKit") && !others.iter().any(|other| user_agent.contains(other))
}

/// The rows of a list.
pub trait ListRows {
    fn count(&self) -> usize;
    fn key(&self, index: usize) -> &str;
    fn estimated_height(&self, index: usize) -> f64;
}

/// One row of a list that is a `Vec` of pointers to its rows.
pub trait ListRow {
    fn key(&self) -> &str;
    fn estimated_height(&self) -> f64;
}

impl<Row: Deref<Target: ListRow>> ListRows for Vec<Row> {
    fn count(&self) -> usize {
        self.len()
    }

    fn key(&self, index: usize) -> &str {
        self[index].key()
    }

    fn estimated_height(&self, index: usize) -> f64 {
        self[index].estimated_height()
    }
}

/// A row that was measured, and where it starts in the list.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MeasuredRow {
    pub index: usize,
    pub start: f64,
    pub size: f64,
}

/// The element the list scrolls in.
pub trait ScrollPage {
    /// `scrollHeight - clientHeight`
    fn max_offset(&self) -> f64;
    /// `scrollTop`
    fn offset(&self) -> f64;
    fn scroll_to(&self, offset: f64, is_smooth: bool);
    /// The height of a row is no number, so nobody knows which rows are in view. It can come at every drawing.
    fn height_unknown(&self) {}
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ListOptions {
    pub padding_start: f64,
    pub padding_end: f64,
    /// Whether the row the reader is at stays where it is when rows come in above it: `anchorTo: 'end'`.
    pub keeps_place: bool,
}

/// What a component does after it told the list something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Asks {
    /// Draw again.
    pub redraw: bool,
    /// The drawing has to come now: the rows stand elsewhere. Without it, only others are in view, or the list
    /// started to scroll or rests.
    pub has_moved: bool,
    /// Call [`VirtualList::wheel_rested`] in 150 ms, and forget the call that was asked for before.
    pub wheel_rest: bool,
    /// Call [`VirtualList::frame_at_top`] in the next frame, before [`VirtualList::frame`].
    pub frame_at_top: bool,
    /// Call [`VirtualList::frame`] in the next frame.
    pub frame: bool,
    /// Measure every row that is in the page again.
    pub measure: bool,
}

/// The first and the last row to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrawnRows {
    pub first: usize,
    pub last: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScrollDirection {
    Forward,
    Backward,
}

/// Where the list scrolled to itself, until the page says so.
#[derive(Debug, Clone)]
struct Write {
    target: f64,
    is_smooth: bool,
    /// How far the page could scroll meanwhile, when that was less.
    low_maxes: Vec<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Instant,
    Smooth,
    SmoothLanded,
    SmoothFinishing,
}

/// The way to the end.
#[derive(Debug, Clone, Copy)]
struct Way {
    /// The last row when it started. Rows that came since do not change it.
    index: usize,
    started_at: f64,
    last_target: f64,
    stable_frames: u32,
    phase: Phase,
}

impl Way {
    const fn is_smooth(&self) -> bool {
        matches!(self.phase, Phase::Smooth | Phase::SmoothLanded)
    }
}

/// What a scroll event of the page is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scrolled {
    Nothing,
    OwnWrite,
    /// The own write went only as far as the page could.
    OwnWriteClamped,
    ClampedAgain,
    RestAfterOwn,
    External,
}

/// `Rows` is a pointer to [`ListRows`], and two are equal when they are the same list. The list is laid out anew for
/// one that is not equal to the last.
pub struct VirtualList<Rows> {
    rows: Rows,
    options: ListOptions,
    is_attached: bool,
    /// The measured heights, by key.
    sizes: HashMap<String, f64>,
    layout: Layout,
    /// Rows that are in the page again and were not measured since.
    remounted: HashSet<String>,
    /// The height of the element. Zero until it is in the page.
    outer: f64,
    offset: f64,
    is_scrolling: bool,
    direction: Option<ScrollDirection>,
    /// What the element scrolls beyond the rows.
    trailing: f64,
    /// Where the rows ended when they were last drawn.
    drawn_end: f64,
    /// What the component was last told, or drew.
    noted: (bool, Option<DrawnRows>),
    pending_write: Option<Write>,
    own_write_at: Option<f64>,
    clamped: Option<Clamped>,
    /// How far the list is scrolled beyond its element.
    hold: f64,
    is_wheel_turning: bool,
    /// Whether the element was last seen beyond one of its ends.
    is_bouncing: bool,
    frames_at_top: u32,
    /// By how much the reader's row moved, until the page has the new rows.
    pending_shift: Option<f64>,
    way: Option<Way>,
    waits_for_frame: bool,
    asks: Asks,
}

impl<Rows: Default> Default for VirtualList<Rows> {
    fn default() -> Self {
        Self {
            rows: Rows::default(),
            options: ListOptions::default(),
            is_attached: false,
            sizes: HashMap::new(),
            layout: Layout::default(),
            remounted: HashSet::new(),
            outer: 0.0,
            offset: 0.0,
            is_scrolling: false,
            direction: None,
            trailing: 0.0,
            drawn_end: f64::INFINITY,
            noted: (false, None),
            pending_write: None,
            own_write_at: None,
            clamped: None,
            hold: 0.0,
            is_wheel_turning: false,
            is_bouncing: false,
            frames_at_top: 0,
            pending_shift: None,
            way: None,
            waits_for_frame: false,
            asks: Asks::default(),
        }
    }
}

#[expect(clippy::float_cmp, reason = "the original compares with ===")]
fn is_same(left: f64, right: f64) -> bool {
    left == right
}

impl<Rows: Deref<Target: ListRows> + PartialEq> VirtualList<Rows> {
    /// What there is to do since this was last asked.
    pub fn take_asks(&mut self) -> Asks {
        std::mem::take(&mut self.asks)
    }

    const fn ask_to_move(&mut self) {
        self.asks.redraw = true;
        self.asks.has_moved = true;
    }

    #[must_use]
    pub const fn is_scrolling(&self) -> bool {
        self.is_scrolling
    }

    /// Where the list takes the element to be scrolled to.
    #[must_use]
    pub const fn offset(&self) -> f64 {
        self.offset
    }

    fn count(&self) -> usize {
        self.rows.count()
    }

    fn lay_out(&mut self) {
        let (rows, sizes) = (&*self.rows, &self.sizes);
        let height_of = |index| {
            let measured = sizes.get(rows.key(index)).copied();
            measured.unwrap_or_else(|| rows.estimated_height(index))
        };
        self.layout
            .reckon(rows.count(), self.options.padding_start, height_of);
    }

    fn total(&mut self) -> f64 {
        self.lay_out();
        let end = self.layout.end().unwrap_or(self.options.padding_start);
        (end + self.options.padding_end).max(0.0)
    }

    fn index_at(&mut self, offset: f64) -> Option<usize> {
        self.lay_out();
        self.layout.row_at(offset)
    }

    /// The row at a scroll offset.
    pub fn item_at_offset(&mut self, offset: f64) -> Option<MeasuredRow> {
        let index = self.index_at(offset)?;
        self.item(index)
    }

    pub fn item(&mut self, index: usize) -> Option<MeasuredRow> {
        self.lay_out();
        Some(MeasuredRow {
            index,
            start: *self.layout.starts().get(index)?,
            size: *self.layout.heights().get(index)?,
        })
    }

    /// The first and the last row in view.
    pub fn in_view(&mut self) -> Option<DrawnRows> {
        let total = self.total();
        let last_row = self.count().checked_sub(1)?;
        if self.outer == 0.0 {
            return None;
        }
        if last_row == 0 {
            return Some(DrawnRows { first: 0, last: 0 });
        }
        let max_offset = (total + self.trailing - self.outer).max(0.0);
        let offset = self.offset.min(max_offset);
        let first = self.index_at(offset)?;
        let last = self.layout.last_above(first, offset + self.outer);
        Some(DrawnRows { first, last })
    }

    /// Asks for a drawing when other rows are in view than were drawn.
    fn note(&mut self) {
        let now = (self.is_scrolling, self.in_view());
        if now != self.noted {
            self.noted = now;
            self.asks.redraw = true;
        }
    }

    /// The rows for the drawing that starts now.
    pub fn set_rows(&mut self, rows: Rows, options: ListOptions) {
        if rows == self.rows && is_same(options.padding_start, self.options.padding_start) {
            self.lay_out();
            self.options = options;
            return;
        }
        let place = if self.is_attached && options.keeps_place {
            self.reader_place(&rows, options)
        } else {
            None
        };
        self.rows = rows;
        self.options = options;
        self.layout.forget();
        if let Some(place) = place.filter(|_| !self.waits_for_read_back()) {
            self.keep_place(&place);
        }
    }

    /// The row the reader is at, before other rows come.
    fn reader_place(&mut self, next: &Rows, options: ListOptions) -> Option<ReaderPlace> {
        self.lay_out();
        let (count, next_count) = (self.count(), next.count());
        let is_other_row =
            |index: usize, next_index: usize| self.rows.key(index) != next.key(next_index);
        let has_other_ends = count != next_count
            || (count > 0 && (is_other_row(0, 0) || is_other_row(count - 1, next_count - 1)));
        let is_at_rest =
            self.way.is_none() && self.pending_shift.is_none() && self.clamped.is_none();
        if !has_other_ends
            && is_same(options.padding_start, self.options.padding_start)
            && !is_at_rest
        {
            return None;
        }
        let mut index = self.index_at(self.offset)?;
        let starts = self.layout.starts();
        while index + 1 < count && is_same(starts[index + 1], starts[index]) {
            index += 1;
        }
        Some(ReaderPlace {
            key: self.rows.key(index).to_owned(),
            index,
            start: starts[index],
            has_other_ends,
        })
    }

    fn keep_place(&mut self, place: &ReaderPlace) {
        self.lay_out();
        let is_it = |index: &usize| self.rows.key(*index) == place.key;
        let index = Some(place.index).filter(|index| *index < self.count() && is_it(index));
        let Some(index) = index.or_else(|| (0..self.count()).find(is_it)) else {
            return;
        };
        let start = self.layout.starts()[index];
        if !place.has_other_ends && (start - place.start).abs() <= 0.01 {
            return;
        }
        let offset = (start + (self.offset - place.start)).max(0.0);
        if !is_same(offset, self.offset) {
            let shift = offset - self.offset;
            if self.can_write() {
                self.pending_shift = Some(shift);
            } else {
                self.hold += shift;
            }
            self.offset = offset;
        }
    }

    /// The rows to draw now.
    pub fn drawn_rows(&mut self) -> Option<DrawnRows> {
        let in_view = self.in_view();
        self.noted = (self.is_scrolling, in_view);
        let in_view = in_view?;
        Some(DrawnRows {
            first: in_view.first.saturating_sub(OVERSCAN),
            last: (in_view.last + OVERSCAN).min(self.count() - 1),
        })
    }

    /// A row where it is drawn, when it is one that would be drawn now.
    pub fn drawn_item(&mut self, index: usize) -> Option<MeasuredRow> {
        let in_view = self.in_view()?;
        let is_drawn = index + OVERSCAN >= in_view.first && index <= in_view.last + OVERSCAN;
        self.placed_item(index).filter(|_| is_drawn)
    }

    /// A row where a drawing puts it, whether it would be drawn now or not.
    pub fn placed_item(&mut self, index: usize) -> Option<MeasuredRow> {
        let item = self.item(index)?;
        Some(MeasuredRow {
            start: item.start - self.hold,
            ..item
        })
    }

    /// The height of all rows, drawn or not.
    pub fn total_size(&mut self) -> f64 {
        self.drawn_end = self.shown_total();
        self.drawn_end
    }

    fn shown_total(&mut self) -> f64 {
        (self.total() - self.hold).max(0.0)
    }

    /// How far the reader is from the top. In WebKit that is more than its element says, while a write is held back.
    #[must_use]
    pub fn reader_offset(&self, page: &impl ScrollPage) -> f64 {
        page.offset() + self.hold
    }

    /// How far the list can be scrolled.
    fn max_offset(&self, page: &impl ScrollPage) -> f64 {
        page.max_offset() + self.hold
    }

    /// The element is in the page.
    pub fn attach(&mut self, outer: f64, offset: f64, page: &impl ScrollPage) {
        self.detach();
        self.is_attached = true;
        self.offset = offset;
        self.outer = outer;
        self.note();
        self.write(offset, 0.0, false, page);
        self.read_trailing(page);
        self.note();
    }

    /// The element left the page.
    pub fn detach(&mut self) {
        self.is_attached = false;
        self.set_way(None);
        self.waits_for_frame = false;
        self.is_scrolling = false;
        self.direction = None;
        self.trailing = 0.0;
        self.hold = 0.0;
        self.is_wheel_turning = false;
        self.is_bouncing = false;
        self.frames_at_top = 0;
        self.clamped = None;
        self.pending_write = None;
        self.own_write_at = None;
    }

    /// The element has another height.
    pub fn resize_outer(&mut self, outer: f64) {
        self.outer = outer;
        self.note();
    }

    /// The rows of the last drawing are in the page.
    pub fn after_draw(&mut self, page: &impl ScrollPage) {
        if !self.is_attached {
            return;
        }
        if self.layout.end().is_some_and(|end| !end.is_finite()) {
            page.height_unknown();
        }
        self.note_low_max(page);
        if let Some(shift) = self.pending_shift.take() {
            self.clamped = self.clamped_by(self.offset, page);
            let is_gliding = self.way.is_some_and(|way| {
                let had_landed =
                    way.stable_frames > 0 || is_about(self.offset - shift, way.last_target);
                way.is_smooth() && !had_landed
            });
            if !self.can_write() {
                self.hold += shift;
                self.ask_to_move();
            } else if is_gliding {
                self.clamped = None;
            } else {
                self.write(self.offset, 0.0, false, page);
            }
        }
        self.end_hold(page);
        if self.retry_clamped(page) || !self.can_write() {
            return;
        }
        let target = self.clamped.map_or(self.offset, |clamped| clamped.target);
        let is_in_place = target <= 0.0 || !is_same(self.hold, 0.0);
        if (self.clamped.is_none() && is_in_place) || !self.is_unscrollable(page) {
            return;
        }
        self.clamped = None;
        let has_moved = self.offset > 0.0;
        self.offset = 0.0;
        if let Some(write) = self
            .pending_write
            .as_mut()
            .filter(|write| is_about(write.target, target))
        {
            write.target = 0.0;
        }
        if has_moved {
            self.ask_to_move();
        }
    }

    fn is_unscrollable(&mut self, page: &impl ScrollPage) -> bool {
        let shown = self.shown_total();
        self.total() <= self.outer && is_same(self.drawn_end, shown) && page.max_offset() <= 0.5
    }

    fn read_trailing(&mut self, page: &impl ScrollPage) {
        self.trailing = (page.max_offset() + self.outer - self.drawn_end).max(0.0);
    }

    fn what_scrolled(&self, offset: f64, is_scrolling: bool, page: &impl ScrollPage) -> Scrolled {
        if let Some(write) = &self.pending_write {
            if is_read_back(offset, write.target) {
                return Scrolled::OwnWrite;
            }
            let max = self.max_offset(page);
            let is_at_max = is_scrolling && write.target > max + 0.5 && is_read_back(offset, max);
            let was_at_max = || write.low_maxes.iter().any(|max| is_read_back(offset, *max));
            if !write.is_smooth && (is_at_max || was_at_max()) {
                return Scrolled::OwnWriteClamped;
            }
        } else if is_scrolling && is_same(offset, self.offset) {
            return Scrolled::Nothing;
        }
        if self
            .clamped
            .is_some_and(|clamped| is_read_back(offset, clamped.max_at_write))
        {
            Scrolled::ClampedAgain
        } else if !is_scrolling
            && self
                .own_write_at
                .is_some_and(|own| is_read_back(offset, own))
        {
            Scrolled::RestAfterOwn
        } else {
            Scrolled::External
        }
    }

    /// Whether the user scrolled away from the end the list was on its way to.
    fn ends_way(&self, kind: Scrolled, offset: f64, page: &impl ScrollPage) -> bool {
        let Some(way) = self.way else {
            return false;
        };
        let max = self.max_offset(page);
        let target = max.max(0.0);
        let is_pushed_up =
            self.offset > offset && !is_about(self.offset, offset) && is_about(offset, max);
        matches!(way.phase, Phase::Instant | Phase::SmoothLanded)
            && !is_about(offset, way.last_target)
            && !is_about(offset, target)
            && !is_pushed_up
            && match kind {
                Scrolled::External => true,
                Scrolled::RestAfterOwn => is_same(target, way.last_target),
                _ => false,
            }
    }

    /// The page says where the element is scrolled to: at each step, and once more when it rests.
    pub fn scrolled(&mut self, offset: f64, is_scrolling: bool, page: &impl ScrollPage) {
        if is_scrolling {
            self.read_trailing(page);
        }
        self.is_bouncing = offset < 0.0 || (is_scrolling && offset > page.max_offset() + 1.0);
        let mut offset = offset + self.hold + self.pending_shift.unwrap_or_default();
        let kind = self.what_scrolled(offset, is_scrolling, page);
        if kind == Scrolled::Nothing {
            return;
        }
        let write = self.pending_write.take();
        if let Some(write) = write.filter(|_| kind == Scrolled::OwnWrite) {
            offset = write.target;
        } else if kind == Scrolled::OwnWriteClamped && offset < self.max_offset(page) - 1.5 {
            if let Some(way) = &mut self.way {
                way.last_target = offset;
            }
        } else if self.ends_way(kind, offset, page) {
            self.set_way(None);
        }
        match kind {
            Scrolled::OwnWrite | Scrolled::OwnWriteClamped | Scrolled::ClampedAgain => {
                self.own_write_at = Some(offset);
            }
            Scrolled::RestAfterOwn => {}
            Scrolled::Nothing | Scrolled::External => self.own_write_at = None,
        }
        self.clamped = self
            .clamped
            .filter(|clamped| is_read_back(offset, clamped.max_at_write));
        self.direction = if !is_scrolling {
            None
        } else if self.offset < offset {
            Some(ScrollDirection::Forward)
        } else if self.offset > offset {
            Some(ScrollDirection::Backward)
        } else {
            self.direction
        };
        self.offset = offset;
        self.is_scrolling = is_scrolling;
        self.end_hold(page);
        self.end_hold_at_top(page);
        if self.way.is_some() {
            self.ask_for_frame();
        }
        self.note();
    }

    /// Whether the element would go where it is told to.
    const fn can_write(&self) -> bool {
        !self.is_bouncing && !self.is_wheel_turning
    }

    /// In WebKit: the wheel turned over the element.
    pub fn wheel_turned(&mut self, page: &impl ScrollPage) {
        self.is_wheel_turning = true;
        self.asks.wheel_rest = true;
        self.end_hold_at_top(page);
    }

    /// 150 ms after the last turn of the wheel.
    pub fn wheel_rested(&mut self, page: &impl ScrollPage) {
        if std::mem::take(&mut self.is_wheel_turning) {
            self.end_hold(page);
            self.retry_clamped(page);
        }
    }

    /// Whether the element or the list is at its top while the other has some way to go.
    fn holds_at_top(&self, page: &impl ScrollPage) -> bool {
        let offset = page.offset();
        !is_same(self.hold, 0.0) && offset.min(offset + self.hold) < 1.0
    }

    /// A wheel that never rests would leave the reader there.
    fn end_hold_at_top(&mut self, page: &impl ScrollPage) {
        if self.is_wheel_turning && self.frames_at_top == 0 && self.holds_at_top(page) {
            self.frames_at_top = HOLD_FRAMES_AT_TOP;
            self.asks.frame_at_top = true;
        }
    }

    /// The frame that [`Asks::frame_at_top`] asked for.
    pub fn frame_at_top(&mut self, page: &impl ScrollPage) {
        if self.frames_at_top == 0 {
            return;
        }
        self.frames_at_top -= 1;
        if self.frames_at_top > 0 {
            self.asks.frame_at_top = true;
        } else if self.is_wheel_turning && self.holds_at_top(page) {
            self.wheel_rested(page);
        }
    }

    /// Scrolls the element to where the list is, when it can.
    fn end_hold(&mut self, page: &impl ScrollPage) {
        let is_gliding = self.way.is_some_and(|way| way.phase == Phase::Smooth);
        if is_same(self.hold, 0.0) || !self.is_attached || !self.can_write() || is_gliding {
            return;
        }
        self.hold = 0.0;
        self.offset = self.offset.max(0.0);
        self.ask_to_move();
        let write = self.pending_write.as_ref().filter(|_| self.way.is_some());
        let target = write
            .filter(|write| !write.is_smooth)
            .map_or(self.offset, |write| write.target);
        self.clamped = self.clamped_by(target, page);
        self.write(target, 0.0, false, page);
    }

    /// While the list glides, only rows near the end are measured. Others would move the end.
    fn may_measure(&self, index: usize) -> bool {
        let way = self.way.filter(|way| way.phase == Phase::Smooth);
        let (Some(way), Some(in_view)) = (way, self.noted.1) else {
            return true;
        };
        let near = OVERSCAN.max((in_view.last - in_view.first).div_ceil(2));
        index.abs_diff(way.index) <= near
    }

    /// A row is in the page. While the user scrolls it waits for [`VirtualList::measured`].
    pub fn row_mounted(&mut self, index: usize, height: f64, page: &impl ScrollPage) {
        if index >= self.count() {
            return;
        }
        let key = self.rows.key(index);
        let known = self.sizes.get(key).copied();
        if known.is_some() {
            self.remounted.insert(key.to_owned());
        }
        if (self.is_scrolling && self.way.is_none()) || !self.may_measure(index) {
            return;
        }
        if self
            .resize(index, known.unwrap_or(height), false, false, page)
            .0
        {
            self.after_resize(page);
        }
    }

    /// Rows that are in the page were measured together.
    pub fn measured(&mut self, rows: &[(usize, f64)], page: &impl ScrollPage) {
        let (mut has_changed, mut has_scrolled) = (false, false);
        for (index, height) in rows {
            if *index >= self.count() || !self.may_measure(*index) {
                continue;
            }
            let is_remounted = self.remounted.remove(self.rows.key(*index));
            let (changed, scrolled) =
                self.resize(*index, *height, is_remounted, has_scrolled, page);
            has_changed |= changed;
            has_scrolled |= scrolled;
        }
        if has_changed {
            self.after_resize(page);
        }
    }

    fn after_resize(&mut self, page: &impl ScrollPage) {
        self.ask_to_move();
        self.note_low_max(page);
        self.end_hold(page);
        self.retry_clamped(page);
    }

    /// Takes the height of a row. A row above the view that is higher than thought would push the view down,
    /// so the list scrolls along. The answer is whether the height is new, and whether it scrolled.
    fn resize(
        &mut self,
        index: usize,
        height: f64,
        is_remounted: bool,
        has_scrolled: bool,
        page: &impl ScrollPage,
    ) -> (bool, bool) {
        if self.layout.is_stale() {
            self.lay_out();
        }
        let key = self.rows.key(index);
        let measured = self.sizes.get(key).copied();
        let known = measured.unwrap_or(self.layout.heights()[index]);
        let change = height - known;
        if is_same(change, 0.0) {
            self.sizes.entry(key.to_owned()).or_insert(height);
            return (false, false);
        }
        // As in the original, rows before it count with their new height only in these cases.
        let is_gliding = self.way.is_some_and(|way| way.is_smooth());
        let counts_pending = has_scrolled || (self.options.keeps_place && !is_gliding);
        let start = self.layout.start_now(index, counts_pending);
        let is_above = if is_remounted || measured.is_none() {
            start < self.offset
        } else {
            start + known <= self.offset && self.direction != Some(ScrollDirection::Backward)
        };
        self.sizes.insert(key.to_owned(), height);
        self.layout.changed(index, change);
        let scrolls = is_above && !is_gliding && !self.waits_for_read_back();
        if scrolls && !self.can_write() {
            self.hold += change;
            self.offset += change;
        } else if scrolls {
            let target = self.offset + change;
            self.clamped = self.clamped_by(target, page);
            self.write(self.offset, change, false, page);
            self.offset = target.max(0.0);
            if let Some(write) = &mut self.pending_write {
                write.target = self.offset;
            }
        }
        (true, scrolls)
    }

    fn write(&mut self, offset: f64, change: f64, is_smooth: bool, page: &impl ScrollPage) {
        self.pending_write = Some(Write {
            target: offset + change,
            is_smooth,
            low_maxes: Vec::new(),
        });
        // Rows can come into the page before the list knows their element. There is nothing to scroll then.
        if self.is_attached {
            page.scroll_to(offset - self.hold + change, is_smooth);
        }
    }

    fn clamped_by(&self, target: f64, page: &impl ScrollPage) -> Option<Clamped> {
        Clamped::by(target, self.max_offset(page))
    }

    /// Scrolls the rest of the way once the page is higher. The answer is whether it did.
    fn retry_clamped(&mut self, page: &impl ScrollPage) -> bool {
        let max = self.max_offset(page);
        let clamped = self.clamped.filter(|clamped| clamped.can_go_on(max));
        let Some(clamped) = clamped.filter(|_| self.can_write()) else {
            return false;
        };
        self.clamped = self.clamped_by(clamped.target, page);
        self.write(clamped.target, 0.0, false, page);
        true
    }

    /// Whether the list jumped to the end and the page has not said so yet. It moves nothing until then.
    fn waits_for_read_back(&self) -> bool {
        let write = self.pending_write.as_ref().filter(|_| self.way.is_some());
        write.is_some_and(|write| !write.is_smooth && !is_about(write.target, self.offset))
    }

    fn note_low_max(&mut self, page: &impl ScrollPage) {
        if !self.waits_for_read_back() {
            return;
        }
        let max = page.max_offset().max(0.0) + self.hold;
        if let Some(write) = &mut self.pending_write
            && max < write.target
            && write
                .low_maxes
                .last()
                .is_none_or(|last| !is_same(*last, max))
        {
            write.low_maxes.push(max);
        }
    }

    fn set_way(&mut self, next: Option<Way>) {
        let was_gliding = self.way.is_some_and(|way| way.phase == Phase::Smooth);
        let is_gliding = next.is_some_and(|way| way.phase == Phase::Smooth);
        self.asks.measure |= was_gliding && !is_gliding;
        self.way = next;
    }

    fn ask_for_frame(&mut self) {
        if !self.waits_for_frame {
            self.waits_for_frame = true;
            self.asks.frame = true;
        }
    }

    /// Goes to the end, and follows it for as long as it moves. `now` is in milliseconds.
    pub fn scroll_to_end(&mut self, is_smooth: bool, now: f64, page: &impl ScrollPage) {
        if self.count() == 0 || !self.is_attached {
            return;
        }
        let target = self.max_offset(page).max(0.0);
        // The button counts for more than the wheel.
        if std::mem::take(&mut self.is_wheel_turning) {
            self.set_way(None);
            self.end_hold(page);
        }
        self.pending_shift = None;
        self.clamped = None;
        let phase = match (is_smooth, is_about(target, self.offset)) {
            (false, _) => Phase::Instant,
            (true, true) => Phase::SmoothLanded,
            (true, false) => Phase::Smooth,
        };
        self.set_way(Some(Way {
            index: self.count() - 1,
            started_at: now,
            last_target: target,
            stable_frames: 0,
            phase,
        }));
        self.write(target, 0.0, is_smooth, page);
        self.ask_for_frame();
    }

    /// The frame that [`Asks::frame`] asked for. `now` is in milliseconds.
    pub fn frame(&mut self, now: f64, page: &impl ScrollPage) {
        self.waits_for_frame = false;
        let Some(mut way) = self.way.filter(|_| self.is_attached) else {
            return;
        };
        if now - way.started_at > MAX_WAY_MS {
            self.set_way(None);
            return;
        }
        self.lay_out();
        let target = self.max_offset(page).max(0.0);
        let has_moved = !is_same(target, way.last_target);
        if !has_moved && is_about(target, self.offset) {
            way.phase = match way.phase {
                Phase::Smooth => Phase::SmoothLanded,
                Phase::SmoothFinishing => Phase::Instant,
                phase => phase,
            };
            way.stable_frames += 1;
            if way.stable_frames >= STABLE_FRAMES {
                if !is_same(self.offset, target) {
                    self.write(target, 0.0, false, page);
                }
                self.set_way(None);
                return;
            }
        } else {
            way.stable_frames = 0;
            if has_moved {
                let viewport = if self.outer == 0.0 { 600.0 } else { self.outer };
                let glides_on = way.is_smooth() && (target - self.offset).abs() > viewport;
                way.last_target = target;
                way.phase = match way.phase {
                    _ if glides_on => Phase::Smooth,
                    Phase::Smooth => Phase::SmoothFinishing,
                    Phase::SmoothLanded => Phase::Instant,
                    phase => phase,
                };
                self.clamped = None;
                self.write(target, 0.0, glides_on, page);
            } else if way.phase == Phase::Instant
                && self.pending_write.is_none()
                && self.can_write()
            {
                self.clamped = None;
                self.write(target, 0.0, false, page);
            }
        }
        self.set_way(Some(way));
        self.ask_for_frame();
    }
}

struct ReaderPlace {
    key: String,
    index: usize,
    start: f64,
    /// Whether rows came or went at an end, or only in the middle.
    has_other_ends: bool,
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use serde::Deserialize;

    use super::*;

    /// A scroll is told from another without a look at the rows.
    #[derive(Default, PartialEq)]
    struct NoRows;

    impl ListRows for NoRows {
        fn count(&self) -> usize {
            0
        }
        fn key(&self, _index: usize) -> &str {
            ""
        }
        fn estimated_height(&self, _index: usize) -> f64 {
            0.0
        }
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct ToldWrite {
        target: f64,
        smooth: bool,
        low_maxes: Vec<f64>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct ToldWay {
        phase: String,
        last_target: f64,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Told {
        offset: f64,
        is_scrolling: bool,
        max: f64,
        hold: f64,
        before: f64,
        write: Option<ToldWrite>,
        clamped_max: Option<f64>,
        own_write_at: Option<f64>,
        way: Option<ToldWay>,
    }

    /// An element that scrolls as far as this.
    struct ScrollsTo(f64);

    impl ScrollPage for ScrollsTo {
        fn max_offset(&self) -> f64 {
            self.0
        }
        fn offset(&self) -> f64 {
            0.0
        }
        fn scroll_to(&self, _offset: f64, _is_smooth: bool) {}
    }

    fn list_that_was_told(told: &Told) -> VirtualList<Rc<NoRows>> {
        VirtualList {
            offset: told.before,
            hold: told.hold,
            pending_write: told.write.as_ref().map(|write| Write {
                target: write.target,
                is_smooth: write.smooth,
                low_maxes: write.low_maxes.clone(),
            }),
            clamped: told.clamped_max.map(|max_at_write| Clamped {
                target: max_at_write + 100.0,
                max_at_write,
            }),
            own_write_at: told.own_write_at,
            way: told.way.as_ref().map(|way| Way {
                index: 1,
                started_at: 0.0,
                last_target: way.last_target,
                stable_frames: 0,
                phase: match way.phase.as_str() {
                    "smooth" => Phase::Smooth,
                    "smoothLanded" => Phase::SmoothLanded,
                    "smoothFinishing" => Phase::SmoothFinishing,
                    _ => Phase::Instant,
                },
            }),
            ..VirtualList::default()
        }
    }

    /// Who scrolled, and whether that ends the way to the end.
    #[test]
    fn tells_a_scroll_of_the_user_from_its_own_as_the_library_does() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "what-scrolled") {
            let told: Told = case.argument(0);
            let (list, page) = (list_that_was_told(&told), ScrollsTo(told.max));
            let kind = list.what_scrolled(told.offset, told.is_scrolling, &page);
            let name = match kind {
                Scrolled::Nothing => "spurious",
                Scrolled::OwnWrite => "readBack",
                Scrolled::OwnWriteClamped => "clampedReadBack",
                Scrolled::ClampedAgain => "clampedEcho",
                Scrolled::RestAfterOwn => "restEcho",
                Scrolled::External => "external",
            };
            let ends_way = kind != Scrolled::Nothing && list.ends_way(kind, told.offset, &page);
            case.assert_returns(&(name, ends_way));
        }
    }
}
