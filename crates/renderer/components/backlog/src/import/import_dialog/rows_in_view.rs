//! What in the page changes the rows a long list draws, as `data_table.rs` of `ui-common` has it for a table.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::faults::Faults;
use kangentic_ui_common::layout::virtual_rows::Scroller;
use kangentic_ui_common::page::{
    self, ElementRef, Listener, Resized, SizeWatch, Timeout, use_element_ref,
};
use wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, HtmlElement, ScrollToOptions};

use crate::keyed_rows::KeyedRows;

const SCROLL_RESTS_AFTER_MS: i32 = 150;

/// The element a long list scrolls in.
struct PageScroller(WebElement, Faults);

impl PageScroller {
    fn outer(&self) -> f64 {
        f64::from(self.0.client_height())
    }

    fn offset(&self) -> f64 {
        page::scroll_offset(&self.0, "scrollTop")
    }
}

impl Scroller for PageScroller {
    fn max_offset(&self) -> f64 {
        f64::from(self.0.scroll_height() - self.0.client_height())
    }

    fn scroll_to(&self, offset: f64) {
        let options = ScrollToOptions::new();
        options.set_top(offset);
        self.0.scroll_to_with_scroll_to_options(&options);
    }

    fn height_unknown(&self) {
        self.1.tell("virtual_list", "height_unknown");
    }
}

/// Its height in the layout, whatever a dialog that opens around it is scaled to.
fn row_height(row: &WebElement) -> f64 {
    let row = row.dyn_ref::<HtmlElement>();
    row.map_or(0.0, |row| f64::from(row.offset_height()))
}

/// The rows among the elements that changed, by their place now, and how high each is.
fn changed_rows(changed: &[Resized]) -> Vec<(usize, f64)> {
    let row = |changed: &Resized| {
        let index = changed.element.get_attribute("data-index")?.parse().ok()?;
        // One that has just left the page says 0.
        changed
            .element
            .is_connected()
            .then_some((index, changed.height.round()))
    };
    changed.iter().filter_map(row).collect()
}

/// The rows of a long list that are in view.
#[derive(Clone)]
pub struct RowsInView {
    pub rows: Rc<RefCell<KeyedRows>>,
    scroller: ElementRef,
    watch: Rc<RefCell<Option<(Listener, SizeWatch)>>>,
    redraw: Signal<u32>,
    faults: Faults,
}

/// Call [`RowsInView::use_drawn`] after the rows are drawn.
pub fn use_rows_in_view() -> RowsInView {
    let scroller = use_element_ref();
    let redraw = use_signal(|| 0);
    let view = use_hook(|| RowsInView {
        rows: Rc::default(),
        scroller,
        watch: Rc::default(),
        redraw,
        faults: Faults::here(),
    });
    // What listens has the rows in it, and the rows have what listens. Neither goes by itself.
    use_drop({
        let watch = Rc::clone(&view.watch);
        move || drop(watch.take())
    });
    view
}

impl RowsInView {
    /// Draws the caller again when other rows are in view, and tells the rows when `shown` is in the page.
    pub fn use_drawn<Shown: PartialEq + Clone + 'static>(&self, shown: Shown) {
        let draws = (self.redraw)();
        let view = self.clone();
        use_effect(use_reactive!(|(shown, draws)| {
            let _ = (shown, draws);
            view.tell(|rows, scroller| rows.drawn(scroller));
        }));
    }

    /// Tells the rows about the page, and draws again when that changes them.
    fn tell(&self, news: impl FnOnce(&mut KeyedRows, &PageScroller) -> bool) {
        let Some(element) = self.scroller.get() else {
            return;
        };
        let scroller = PageScroller(element, self.faults.clone());
        let is_new = news(&mut self.rows.borrow_mut(), &scroller);
        if is_new {
            let mut redraw = self.redraw;
            redraw += 1;
        }
    }

    /// The element that scrolls is in the page.
    pub fn attach(&self, event: &MountedEvent) {
        self.scroller.keep(event);
        let Some(element) = self.scroller.get() else {
            return;
        };
        let scroll = Listener::bubble(&element, "scroll", {
            let view = self.clone();
            let rest = RefCell::new(None);
            move |_| {
                view.tell(|rows, scroller| rows.scrolled(scroller.offset(), true, scroller));
                let view = view.clone();
                let timer = Timeout::new(SCROLL_RESTS_AFTER_MS, move || {
                    view.tell(|rows, scroller| rows.scrolled(scroller.offset(), false, scroller));
                });
                // Each scroll calls the timer of the one before off.
                drop(rest.replace(timer));
            }
        });
        let sizes = SizeWatch::of_each({
            let view = self.clone();
            move |changed| {
                view.tell(|rows, scroller| {
                    let is_new = rows.resize_outer(scroller.outer());
                    rows.measured(&changed_rows(&changed), scroller) || is_new
                });
            }
        });
        if let Some(sizes) = &sizes {
            sizes.watch(&element);
        }
        *self.watch.borrow_mut() = sizes.map(|sizes| (scroll, sizes));
        self.tell(|rows, scroller| rows.attach(scroller.outer(), scroller));
    }

    /// A row is in the page.
    pub fn mounted(&self, index: usize, event: &MountedEvent) {
        let Some(row) = page::mounted(event) else {
            return;
        };
        if let Some((_, sizes)) = &*self.watch.borrow() {
            sizes.watch(&row);
        }
        self.tell(|rows, scroller| rows.mounted(index, row_height(&row), scroller));
    }
}
