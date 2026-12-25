//! The browser's page for dictation: `ui-board`'s, whose elements are no Browser pane yet. Nobody speaks into one here.

use futures_util::future::LocalBoxFuture;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_board::browser_page::{BrowserElement, BrowserPage};
use kangentic_ui_helpers_board::page::{Element, GuestView, Page, Rect, ViewportSize};
use serde_json::Value;

/// Hands each of these on to what this wraps.
macro_rules! same {
    ($(fn $name:ident($($argument:ident: $given:ty),*) $(-> $answer:ty)?;)*) => {
        $(fn $name(&self, $($argument: $given),*) $(-> $answer)? {
            self.0.$name($($argument),*)
        })*
    };
}

#[derive(Clone, PartialEq)]
pub struct PageElement(BrowserElement);

impl Element for PageElement {
    same! {
        fn tag_name() -> String;
        fn is_html() -> bool;
        fn is_connected() -> bool;
        fn rect() -> Rect;
        fn client_width() -> f64;
        fn offset_width() -> f64;
        fn has_class(class: &str) -> bool;
        fn matches(selector: &str) -> bool;
        fn count(selector: &str) -> usize;
        fn focus();
        fn input_type() -> String;
        fn is_disabled() -> bool;
        fn is_read_only() -> bool;
        fn is_content_editable() -> bool;
        fn value() -> String;
        fn set_value(value: &str);
        fn selection() -> Option<(usize, usize)>;
        fn set_cursor(place: usize);
        fn dispatch_input();
        fn dispatch_enter();
    }

    fn parent(&self) -> Option<Self> {
        self.0.parent().map(Self)
    }

    fn closest(&self, selector: &str) -> Option<Self> {
        self.0.closest(selector).map(Self)
    }

    fn contains(&self, other: &Self) -> bool {
        self.0.contains(&other.0)
    }

    fn query(&self, selector: &str) -> Option<Self> {
        self.0.query(selector).map(Self)
    }
}

impl GuestView for PageElement {
    fn run_script(&self, _: &str) -> LocalBoxFuture<'static, Result<Value, CaughtError>> {
        Box::pin(std::future::pending())
    }

    fn zoom_factor(&self) -> Option<f64> {
        None
    }
}

#[derive(Clone, Copy)]
pub struct WindowPage(pub BrowserPage);

impl Page for WindowPage {
    type Element = PageElement;

    same! {
        fn escape_selector(text: &str) -> String;
        fn viewport() -> ViewportSize;
        fn has_selection() -> bool;
        fn extend_selection_backward();
        fn delete_selection();
        fn insert_text(text: &str) -> bool;
    }

    fn active_element(&self) -> Option<PageElement> {
        self.0.active_element().map(PageElement)
    }

    fn is_body(&self, element: &PageElement) -> bool {
        self.0.is_body(&element.0)
    }

    fn contains(&self, element: &PageElement) -> bool {
        self.0.contains(&element.0)
    }

    fn query(&self, selector: &str) -> Option<PageElement> {
        self.0.query(selector).map(PageElement)
    }

    fn query_all(&self, selector: &str) -> Vec<PageElement> {
        self.0.query_all(selector).into_iter().map(PageElement).collect()
    }

    fn element_from_point(&self, x: f64, y: f64) -> Option<PageElement> {
        self.0.element_from_point(x, y).map(PageElement)
    }
}
