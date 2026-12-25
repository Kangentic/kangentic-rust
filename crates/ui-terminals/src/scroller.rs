//! The element a long list scrolls in: the log's and the monitor's.

use kangentic_ui_common::page;
use web_sys::{Element as WebElement, ScrollToOptions};

/// What a list asks of the element it scrolls in.
pub(crate) trait Scroller {
    /// `scrollTop`
    fn offset(&self) -> f64;
    /// `clientHeight`
    fn outer(&self) -> f64;
    /// `scrollHeight - clientHeight`
    fn max_offset(&self) -> f64;
    fn scroll_to(&self, offset: f64);
}

/// One in the page.
pub(crate) struct PageScroller(pub WebElement);

impl Scroller for PageScroller {
    fn offset(&self) -> f64 {
        page::scroll_offset(&self.0, "scrollTop")
    }

    fn outer(&self) -> f64 {
        f64::from(self.0.client_height())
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
