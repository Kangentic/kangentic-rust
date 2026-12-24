//! What the focus and dictation helpers ask of the page they run in.
//!
//! The screens' framework is not settled yet, so there is no implementation on a real page here. Whoever
//! starts the app gives one, with no decision in it: each function is one call into the page. Text places
//! and lengths count UTF-16 units, as the page does.

use futures_util::future::LocalBoxFuture;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Where something is in the window, in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    #[must_use]
    pub fn new(left: f64, top: f64, width: f64, height: f64) -> Self {
        Self {
            left,
            top,
            right: left + width,
            bottom: top + height,
            width,
            height,
        }
    }

    /// Whether it takes up room. Something hidden does not.
    #[must_use]
    pub fn has_area(&self) -> bool {
        self.width > 0.0 && self.height > 0.0
    }
}

/// One element of the page. A clone is the same element, and two are equal when they are the same one.
pub trait Element: Clone + PartialEq + 'static {
    /// The page's own spelling: `INPUT`, `WEBVIEW`.
    fn tag_name(&self) -> String;
    /// Whether it is an HTML element. A drawing inside an icon is not.
    fn is_html(&self) -> bool;
    fn is_connected(&self) -> bool;
    fn rect(&self) -> Rect;
    fn client_width(&self) -> f64;
    fn offset_width(&self) -> f64;
    fn parent(&self) -> Option<Self>;
    fn has_class(&self, class: &str) -> bool;
    fn matches(&self, selector: &str) -> bool;
    /// The nearest match, from this element outward.
    fn closest(&self, selector: &str) -> Option<Self>;
    /// Whether `other` is this element or inside it.
    fn contains(&self, other: &Self) -> bool;
    /// The first match inside.
    fn query(&self, selector: &str) -> Option<Self>;
    /// How many match inside.
    fn count(&self, selector: &str) -> usize;
    fn focus(&self);

    /// The `type` of a field, or empty.
    fn input_type(&self) -> String;
    fn is_disabled(&self) -> bool;
    fn is_read_only(&self) -> bool;
    fn is_content_editable(&self) -> bool;
    /// The text in a field.
    fn value(&self) -> String;
    fn set_value(&self, value: &str);
    /// The selected range of a field, or `None` for a type that has none, such as `email`.
    fn selection(&self) -> Option<(usize, usize)>;
    /// Moves the cursor. A type that has no selection leaves it.
    fn set_cursor(&self, place: usize);
    /// Tells the page's listeners that the value changed: `input`, which bubbles.
    fn dispatch_input(&self);
    /// Presses Enter: `keydown`, which bubbles and can be cancelled.
    fn dispatch_enter(&self);
}

/// An element whose attributes, style and children a helper changes.
pub trait StyledElement: Element {
    fn attribute(&self, name: &str) -> Option<String>;
    fn set_attribute(&self, name: &str, value: &str);
    fn remove_attribute(&self, name: &str);
    /// A property of the element's own `style`, or empty. `name` is as in a style sheet.
    fn style(&self, name: &str) -> String;
    fn set_style(&self, name: &str, value: &str);
    fn remove_style(&self, name: &str);
    fn remove_class(&self, class: &str);
    /// Every match inside, in the page's order.
    fn query_all(&self, selector: &str) -> Vec<Self>;
    /// A copy with everything in it, outside the page (`cloneNode(true)`).
    fn deep_copy(&self) -> Self;
    fn replace_children(&self, children: &[Self]);
    /// Its place in the layout, which no transform changes.
    fn offset_top(&self) -> f64;
    fn offset_height(&self) -> f64;
    /// The padding in force, in pixels. 0 when the page gives no number.
    fn padding_top(&self) -> f64;
}

/// The document and its window.
pub trait Page {
    type Element: Element;

    fn active_element(&self) -> Option<Self::Element>;
    fn is_body(&self, element: &Self::Element) -> bool;
    fn contains(&self, element: &Self::Element) -> bool;
    fn query(&self, selector: &str) -> Option<Self::Element>;
    /// Every match, in the page's order.
    fn query_all(&self, selector: &str) -> Vec<Self::Element>;
    /// Makes text safe between the quotes of a selector (`CSS.escape`).
    fn escape_selector(&self, text: &str) -> String;
    fn element_from_point(&self, x: f64, y: f64) -> Option<Self::Element>;
    fn viewport(&self) -> ViewportSize;

    /// Whether the page has a selection to work on.
    fn has_selection(&self) -> bool;
    /// Takes one more character before the cursor into the selection.
    fn extend_selection_backward(&self);
    fn delete_selection(&self);
    /// Types over the selection, as a person would. False when the page refuses.
    fn insert_text(&self, text: &str) -> bool;
}

/// The size of the window's page.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewportSize {
    pub width: f64,
    pub height: f64,
}

/// A Browser pane's page, which is an element of this page and a page of its own (`WebviewElement` in the
/// original).
pub trait GuestView: Element {
    /// Starts a script in the guest's page and gives what it answers. It is started by the call, not by the
    /// first poll.
    fn run_script(&self, script: &str) -> LocalBoxFuture<'static, Result<Value, CaughtError>>;
    /// `None` before the guest is ready.
    fn zoom_factor(&self) -> Option<f64>;
}

/// The time.
pub trait Clock {
    /// Milliseconds since 1970, UTC.
    fn now(&self) -> i64;
}

/// Runs work that nobody waits for.
pub trait Spawn {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>);
}
