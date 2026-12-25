//! Which lines of the activity log are drawn, and how it scrolls to one.
//!
//! This is what the log uses of `@tanstack/virtual-core` 3.22: one column of rows in an element that scrolls. Each
//! row counts as [`ROW_HEIGHT`], whatever its real height, because the original never measures one. What only
//! another browser engine needs is left out.

/// What a row counts as. A line with a badge is 24 pixels high, so what is drawn is higher than this says.
pub(crate) const ROW_HEIGHT: f64 = 20.0;
/// Rows drawn above and below the ones in view.
const OVERSCAN: usize = 12;
/// How long it goes on correcting where it scrolled to.
const CORRECTS_FOR_MS: f64 = 5000.0;
/// Frames it has to stay at a row before it stops correcting.
const STABLE_FRAMES: u32 = 2;

/// The element the log scrolls in.
pub(crate) trait Scroller {
    /// `clientHeight`
    fn outer(&self) -> f64;
    /// `scrollTop`
    fn offset(&self) -> f64;
    /// `scrollHeight - clientHeight`
    fn max_offset(&self) -> f64;
    fn scroll_to(&self, offset: f64);
}

/// The rows to draw, and the height that stands for the others.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Shown {
    pub first: usize,
    pub last: usize,
    pub before: f64,
    pub after: f64,
}

/// Where in the element a row should be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Align {
    Center,
    End,
}

/// A row it scrolls to, until it is there.
#[derive(Debug, Clone, Copy)]
struct Command {
    index: usize,
    align: Align,
    started_at: f64,
    last_target: f64,
    stable_frames: u32,
}

/// What a scroll event tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Told {
    /// Where the log scrolled to itself.
    OwnWrite,
    /// The same, stopped at the end of the element.
    OwnWriteAtTheEnd,
    /// The same once more, when the element rests.
    OwnWriteAtRest,
    /// The user, or something else.
    Other,
}

fn is_near(left: f64, right: f64) -> bool {
    (left - right).abs() < 1.01
}

/// The page rounds what was asked of it.
fn is_same_write(left: f64, right: f64) -> bool {
    (left - right).abs() < 1.5
}

#[derive(Debug, Default)]
pub(crate) struct EventRows {
    count: usize,
    /// The height of the element. Zero until it is in the page, and the last one after it left.
    outer: f64,
    offset: f64,
    is_attached: bool,
    is_scrolling: bool,
    /// What the element scrolls beyond the rows: its padding, and what the rows are higher than they count.
    trailing: f64,
    /// Where the rows ended when they were last drawn. `None` before that.
    drawn_end: Option<f64>,
    /// Whether it scrolled, and the first and the last row in view, when someone was last told.
    noted: (bool, Option<(usize, usize)>),
    /// Where it scrolled to itself, until the page says so.
    pending_write: Option<f64>,
    /// Where the page said its own write went, until it says anything else.
    own_write_at: Option<f64>,
    command: Option<Command>,
}

#[expect(clippy::cast_precision_loss, reason = "no log has that many lines")]
fn start_of(index: usize) -> f64 {
    index as f64 * ROW_HEIGHT
}

impl EventRows {
    /// The first and the last row in view.
    fn in_view(&self) -> Option<(usize, usize)> {
        if self.count == 0 || self.outer == 0.0 {
            return None;
        }
        let last = self.count - 1;
        let max_offset = (start_of(self.count) + self.trailing - self.outer).max(0.0);
        let offset = self.offset.min(max_offset);
        let mut first = 0;
        // The last row that starts at or before the offset.
        let (mut low, mut high) = (0, last);
        while low <= high {
            let middle = low.midpoint(high);
            if start_of(middle) <= offset {
                first = middle;
                low = middle + 1;
            } else if middle == 0 {
                break;
            } else {
                high = middle - 1;
            }
        }
        let mut end = first;
        while end < last && start_of(end + 1) < offset + self.outer {
            end += 1;
        }
        Some((first, end))
    }

    /// Whether to draw again: other rows are in view, or it started or stopped to scroll.
    pub fn note(&mut self) -> bool {
        let now = (self.is_scrolling, self.in_view());
        let is_new = now != self.noted;
        self.noted = now;
        is_new
    }

    /// The rows to draw now, of a log with this many.
    pub fn draw(&mut self, count: usize) -> Option<Shown> {
        self.count = count;
        let in_view = self.in_view();
        self.noted = (self.is_scrolling, in_view);
        let total = start_of(count);
        self.drawn_end = Some(total);
        let (first, last) = in_view?;
        let first = first.saturating_sub(OVERSCAN);
        let last = (last + OVERSCAN).min(count - 1);
        Some(Shown {
            first,
            last,
            before: start_of(first),
            after: total - start_of(last + 1),
        })
    }

    /// The element is in the page. Like every method below that answers, it says whether to draw again.
    pub fn attach(&mut self, scroller: &impl Scroller) -> bool {
        self.is_attached = true;
        self.offset = scroller.offset();
        self.outer = scroller.outer();
        self.write(self.offset, scroller);
        self.read_trailing(scroller);
        self.note()
    }

    /// The element is gone, or hidden. It does not say whether to draw again: ask [`EventRows::note`].
    pub fn detach(&mut self) {
        self.is_attached = false;
        self.command = None;
        self.is_scrolling = false;
        self.trailing = 0.0;
        self.pending_write = None;
        self.own_write_at = None;
    }

    /// The element has another height.
    pub fn resized(&mut self, scroller: &impl Scroller) -> bool {
        self.outer = scroller.outer();
        self.note()
    }

    fn read_trailing(&mut self, scroller: &impl Scroller) {
        let drawn_end = self.drawn_end.unwrap_or(f64::INFINITY);
        self.trailing = (scroller.max_offset() + self.outer - drawn_end).max(0.0);
    }

    fn write(&mut self, target: f64, scroller: &impl Scroller) {
        self.pending_write = Some(target);
        scroller.scroll_to(target);
    }

    /// The page says where the element is scrolled to: at each step, and once more when it rests.
    pub fn scrolled(&mut self, is_scrolling: bool, scroller: &impl Scroller) -> bool {
        let mut offset = scroller.offset();
        if is_scrolling {
            self.read_trailing(scroller);
            #[expect(clippy::float_cmp, reason = "the same number as last time")]
            let is_same = offset == self.offset;
            if is_same && self.pending_write.is_none() {
                return false;
            }
        }
        let told = self.told(offset, is_scrolling, scroller);
        if let (Told::OwnWrite, Some(asked)) = (told, self.pending_write) {
            offset = asked;
        } else if self.is_taken_over(told, offset, scroller) {
            self.command = None;
        }
        self.pending_write = None;
        match told {
            Told::OwnWrite | Told::OwnWriteAtTheEnd => self.own_write_at = Some(offset),
            Told::OwnWriteAtRest => {}
            Told::Other => self.own_write_at = None,
        }
        self.offset = offset;
        self.is_scrolling = is_scrolling;
        self.note()
    }

    fn told(&self, offset: f64, is_scrolling: bool, scroller: &impl Scroller) -> Told {
        if let Some(asked) = self.pending_write {
            if is_same_write(offset, asked) {
                return Told::OwnWrite;
            }
            let max = scroller.max_offset();
            if is_scrolling && asked > max + 0.5 && is_same_write(offset, max) {
                return Told::OwnWriteAtTheEnd;
            }
        }
        if !is_scrolling && self.own_write_at.is_some_and(|at| is_same_write(offset, at)) {
            return Told::OwnWriteAtRest;
        }
        Told::Other
    }

    /// Whether something else scrolled away from the row it scrolls to.
    fn is_taken_over(&self, told: Told, offset: f64, scroller: &impl Scroller) -> bool {
        let Some(command) = &self.command else {
            return false;
        };
        if told == Told::OwnWriteAtTheEnd || is_near(offset, command.last_target) {
            return false;
        }
        let target = self
            .target(command.index, command.align, scroller)
            .unwrap_or(command.last_target);
        let is_cut_short =
            self.offset > offset && !is_near(self.offset, offset) && is_near(offset, scroller.max_offset());
        #[expect(clippy::float_cmp, reason = "the same sum when nothing changed since")]
        let is_unmoved = target == command.last_target;
        !is_near(offset, target) && !is_cut_short && (told != Told::OwnWriteAtRest || is_unmoved)
    }

    /// Where the element has to be for a row. `None` for an empty log.
    fn target(&self, index: usize, align: Align, scroller: &impl Scroller) -> Option<f64> {
        let last = self.count.checked_sub(1)?;
        let index = index.min(last);
        let (start, end) = (start_of(index), start_of(index + 1));
        let max = scroller.max_offset();
        let target = match align {
            Align::Center => start + (ROW_HEIGHT - self.outer) / 2.0,
            // To the real end of the element, which counts what the rows are higher.
            Align::End if index == last && max < end => max,
            Align::End => end - self.outer,
        };
        Some(target.min(max).max(0.0))
    }

    /// Scrolls to a row. The answer is whether to call [`EventRows::correct`] at the next frame.
    pub fn scroll_to_row(&mut self, index: usize, align: Align, now: f64, scroller: &impl Scroller) -> bool {
        let target = self.target(index, align, scroller).filter(|_| self.is_attached);
        let Some(target) = target else {
            return false;
        };
        self.command = Some(Command {
            index: index.min(self.count.saturating_sub(1)),
            align,
            started_at: now,
            last_target: target,
            stable_frames: 0,
        });
        self.write(target, scroller);
        true
    }

    /// Before each frame until the row is where it should be, since drawing other rows moves it. The answer is
    /// whether to call this again.
    pub fn correct(&mut self, now: f64, scroller: &impl Scroller) -> bool {
        let Some(mut command) = self.command.take() else {
            return false;
        };
        if now - command.started_at > CORRECTS_FOR_MS {
            return false;
        }
        let Some(target) = self.target(command.index, command.align, scroller) else {
            return false;
        };
        #[expect(clippy::float_cmp, reason = "the same sum when nothing changed since")]
        let is_unmoved = target == command.last_target;
        if is_unmoved && is_near(target, self.offset) {
            command.stable_frames += 1;
            if command.stable_frames >= STABLE_FRAMES {
                #[expect(clippy::float_cmp, reason = "the page may have rounded it")]
                let is_exact = self.offset == target;
                if !is_exact {
                    self.write(target, scroller);
                }
                return false;
            }
        } else {
            command.stable_frames = 0;
            command.last_target = target;
            if !is_unmoved || self.pending_write.is_none() {
                self.write(target, scroller);
            }
        }
        self.command = Some(command);
        true
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// An element of 200 pixels, whose rows are as high as the page makes them.
    struct Element {
        offset: Cell<f64>,
        content: Cell<f64>,
    }

    impl Element {
        fn new(content: f64) -> Self {
            Self {
                offset: Cell::new(0.0),
                content: Cell::new(content),
            }
        }
    }

    impl Scroller for Element {
        fn outer(&self) -> f64 {
            200.0
        }

        fn offset(&self) -> f64 {
            self.offset.get()
        }

        fn max_offset(&self) -> f64 {
            (self.content.get() - 200.0).max(0.0)
        }

        fn scroll_to(&self, offset: f64) {
            self.offset.set(offset.clamp(0.0, self.max_offset()));
        }
    }

    /// Draws, and gives the element the height of what is drawn.
    fn draw(rows: &mut EventRows, element: &Element, count: usize, real_height: f64) -> Shown {
        let shown = rows.draw(count).unwrap();
        #[expect(clippy::cast_precision_loss, reason = "a few rows")]
        let drawn = (shown.last + 1 - shown.first) as f64;
        // 16 is the padding of the list.
        element
            .content
            .set(shown.before + shown.after + drawn * real_height + 16.0);
        shown
    }

    #[test]
    fn draws_nothing_before_the_element_is_there() {
        let mut rows = EventRows::default();
        assert_eq!(rows.draw(100), None);
        let element = Element::new(216.0);
        assert!(!rows.scroll_to_row(99, Align::End, 0.0, &element));
        assert!(rows.attach(&element));
        let shown = draw(&mut rows, &element, 100, 20.0);
        // Ten rows are in view.
        assert_eq!((shown.first, shown.last), (0, 21));
        assert!((shown.after - 78.0 * 20.0).abs() < f64::EPSILON);
    }

    #[test]
    fn follows_the_end_while_rows_are_higher_than_they_count() {
        let mut rows = EventRows::default();
        let element = Element::new(0.0);
        rows.draw(100);
        rows.attach(&element);
        draw(&mut rows, &element, 100, 24.0);
        assert!(rows.scroll_to_row(99, Align::End, 0.0, &element));
        // The event comes before the frame, and draws the last rows.
        assert!(rows.scrolled(true, &element));
        let shown = draw(&mut rows, &element, 100, 24.0);
        assert_eq!(shown.last, 99);
        let mut frames = 0;
        while rows.correct(f64::from(frames) * 16.0, &element) {
            frames += 1;
            assert!(frames < 10, "it never settles");
            rows.scrolled(true, &element);
            draw(&mut rows, &element, 100, 24.0);
        }
        assert!(is_near(element.offset(), element.max_offset()));
    }

    #[test]
    fn a_scroll_of_the_user_ends_the_way_to_a_row() {
        let mut rows = EventRows::default();
        let element = Element::new(0.0);
        rows.draw(100);
        rows.attach(&element);
        draw(&mut rows, &element, 100, 20.0);
        assert!(rows.scroll_to_row(50, Align::Center, 0.0, &element));
        assert!(is_near(element.offset(), 50.0 * 20.0 - 90.0));
        rows.scrolled(true, &element);
        assert!(rows.correct(16.0, &element));
        element.scroll_to(300.0);
        rows.scrolled(true, &element);
        assert!(!rows.correct(32.0, &element));
        assert!(is_near(element.offset(), 300.0));
    }

    #[test]
    fn hidden_rows_stay_drawn() {
        let mut rows = EventRows::default();
        let element = Element::new(0.0);
        rows.draw(5);
        rows.attach(&element);
        let shown = draw(&mut rows, &element, 5, 20.0);
        rows.detach();
        assert_eq!(rows.draw(5), Some(shown));
        assert!(!rows.scroll_to_row(4, Align::End, 0.0, &element));
    }
}
