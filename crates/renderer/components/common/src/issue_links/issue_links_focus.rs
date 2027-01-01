//! Opens a task to edit its issues, and gives their field the focus once it is there.

use dioxus::prelude::*;

use crate::fields::field_focus_requests::FieldFocusRequests;
use crate::outside::Outside;
use crate::page;

pub const ISSUE_LINKS_FOCUS_REQUEST_MS: f64 = 10_000.0;

static REQUESTS: GlobalSignal<FieldFocusRequests> =
    Signal::global(|| FieldFocusRequests::new(ISSUE_LINKS_FOCUS_REQUEST_MS));

pub fn request_issue_links_focus(task_id: &str) {
    REQUESTS.write().request(task_id, page::now());
}

#[must_use]
pub fn has_issue_links_focus_request(task_id: &str) -> bool {
    REQUESTS.peek().has(task_id, page::now())
}

pub fn take_issue_links_focus(task_id: &str) -> bool {
    REQUESTS.write().take(task_id, page::now())
}

pub fn open_issue_links_editor(outside: &dyn Outside, task_id: &str) {
    request_issue_links_focus(task_id);
    outside.open_task_detail_in_edit(task_id);
}
