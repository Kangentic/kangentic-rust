//! Whether an Escape key belongs to something else on the page, so a screen leaves it alone.

use crate::page::{Element, Page};

/// `is_handled` is whether another listener took the key already, and `target` is where it was pressed.
#[must_use]
pub fn escape_owned_elsewhere<CurrentPage: Page>(
    page: &CurrentPage,
    is_handled: bool,
    target: Option<&CurrentPage::Element>,
) -> bool {
    let is_typing = || {
        page.active_element().is_some_and(|active| {
            active.is_html()
                && (matches!(active.tag_name().as_str(), "INPUT" | "TEXTAREA")
                    || active.is_content_editable())
        })
    };
    let is_in_own_view = || {
        target.is_some_and(|target| {
            target.is_html() && target.closest(".xterm, .find-widget").is_some()
        })
    };
    is_handled
        || is_typing()
        || page.query("[data-dismissable-layer]").is_some()
        || is_in_own_view()
}
