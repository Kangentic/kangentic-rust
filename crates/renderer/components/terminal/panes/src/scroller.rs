//! The element a long list scrolls in: the log's and the monitor's.

use kangentic_ui_common::faults::Faults;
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
    /// Told by the list when the height of its rows is no number any more.
    fn height_unknown(&self) {}
}

/// One in the page.
pub(crate) struct PageScroller {
    pub element: WebElement,
    /// Where a list says that it lost count of its rows.
    pub faults: Faults,
}

impl Scroller for PageScroller {
    fn offset(&self) -> f64 {
        page::scroll_offset(&self.element, "scrollTop")
    }

    fn outer(&self) -> f64 {
        f64::from(self.element.client_height())
    }

    fn max_offset(&self) -> f64 {
        f64::from(self.element.scroll_height() - self.element.client_height())
    }

    fn scroll_to(&self, offset: f64) {
        let options = ScrollToOptions::new();
        options.set_top(offset);
        self.element.scroll_to_with_scroll_to_options(&options);
    }

    fn height_unknown(&self) {
        self.faults.tell("virtual_list", "height_unknown");
    }
}
