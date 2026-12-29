//! Where the held item itself is. The original reads it again when the page changes around it.

use super::geometry::{Point, Rect};

/// `activeNodeRect` of the original, and what it works out from it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Source {
    first: Rect,
    now: Rect,
    /// The target it is over, as big as it was when the item came over it.
    over: Option<Rect>,
    scroll_start: Option<Point>,
    scroll_seen: Option<Point>,
}

impl Source {
    pub fn new(rect: Rect) -> Self {
        Self {
            first: rect,
            now: rect,
            over: None,
            scroll_start: None,
            scroll_seen: None,
        }
    }

    pub fn now(&self) -> Rect {
        self.now
    }

    pub fn first(&self) -> Rect {
        self.first
    }

    /// How far `rect` is from where the item was picked up.
    pub fn shift_to(&self, rect: Rect) -> Point {
        Point::new(rect.left - self.first.left, rect.top - self.first.top)
    }

    /// The first reading after the screen is drawn for the drag. Moves count from there.
    pub fn drawn(&mut self, rect: Rect) {
        self.first = rect;
        self.now = rect;
    }

    /// Another reading. True when it is news.
    pub fn read(&mut self, rect: Rect) -> bool {
        let is_news = rect != self.now;
        if is_news {
            self.now = rect;
            self.scroll_start = None;
        }
        is_news
    }

    /// How far the page has moved it since the first reading.
    pub fn shift(&self) -> Point {
        self.shift_to(self.now)
    }

    /// What its lists scrolled since the last reading that was news. The original counts from the first scroll
    /// after it, so that scroll itself is lost.
    pub fn scrolled(&mut self, offset: Point) -> Point {
        let by = self
            .scroll_start
            .map_or(Point::default(), |start| offset - start);
        if self.scroll_seen != Some(offset) {
            self.scroll_seen = Some(offset);
            self.scroll_start.get_or_insert(offset);
        }
        by
    }

    /// The target it is over now. The original keeps this reading until it is over another one.
    pub fn came_over(&mut self, over: Option<Rect>) {
        self.over = over;
    }

    /// How much an item without an overlay is stretched to the size of its target.
    pub fn scale(&self) -> (f64, f64) {
        self.over.map_or((1.0, 1.0), |over| {
            (over.width / self.now.width, over.height / self.now.height)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(top: f64, width: f64) -> Rect {
        Rect {
            left: 10.0,
            top,
            width,
            height: 40.0,
        }
    }

    /// `useRect` reads the item again, and `over.rect` of the original stays as it was: 208 / 200.
    #[test]
    fn a_row_that_got_narrower_is_stretched_to_the_size_of_its_target_before() {
        let mut source = Source::new(rect(100.0, 208.0));
        source.came_over(Some(rect(100.0, 208.0)));
        assert_eq!(source.scale(), (1.0, 1.0));
        assert!(source.read(rect(100.0, 200.0)));
        assert_eq!(source.scale(), (1.04, 1.0));
        assert!(!source.read(rect(100.0, 200.0)));
        // The next target is read as it is now.
        source.came_over(Some(rect(140.0, 200.0)));
        assert_eq!(source.scale(), (1.0, 1.0));
        source.came_over(None);
        assert_eq!(source.scale(), (1.0, 1.0));
    }

    /// `useScrollOffsetsDelta(scrollOffsets, [activeNodeRect])`
    #[test]
    fn a_new_reading_counts_the_scroll_anew_and_loses_the_first_one() {
        let at = |top| Point::new(0.0, top);
        let mut source = Source::new(rect(100.0, 208.0));
        source.drawn(rect(110.0, 208.0));
        assert_eq!(source.shift(), Point::default());
        assert_eq!(source.scrolled(at(5.0)), at(0.0));
        assert_eq!(source.scrolled(at(35.0)), at(30.0));
        assert!(source.read(rect(80.0, 208.0)));
        assert_eq!(source.shift(), at(-30.0));
        assert_eq!(source.scrolled(at(35.0)), at(0.0));
        assert_eq!(source.scrolled(at(45.0)), at(0.0));
        assert_eq!(source.scrolled(at(55.0)), at(10.0));
    }
}
