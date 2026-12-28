//! The fields that dictated text and an agent's stray keys may go into, and how text is put there.
//!
//! Places in a text count UTF-16 units. One edit can cut an emoji in half, as it does in the original. The
//! page then holds half a character, and here that half is U+FFFD.

use serde::{Deserialize, Serialize};

use crate::js;
use crate::page::{Element, Page};

/// An element inside one with this attribute takes no text.
pub const TEXT_TARGET_DENY_ATTRIBUTE: &str = "data-no-text-target";
const DENIED: &str = "[data-no-text-target]";

/// The hidden field a terminal reads keys from.
pub(crate) const XTERM_HELPER_CLASS: &str = "xterm-helper-textarea";

const ACCEPTED_INPUT_TYPES: [&str; 7] = ["", "text", "search", "url", "email", "tel", "textarea"];

const FORM_FIELD_SELECTOR: &str = "textarea, input:not([type=checkbox]):not([type=radio]):not([type=button]):not([type=submit]):not([type=reset]):not([type=hidden]):not([type=file])";

fn has_tag(element: &impl Element, tag: &str) -> bool {
    element.tag_name().to_uppercase() == tag
}

#[must_use]
pub fn is_password_field(element: Option<&impl Element>) -> bool {
    element.is_some_and(|element| {
        has_tag(element, "INPUT") && element.input_type().to_lowercase() == "password"
    })
}

/// Whether it is an editor made of ordinary elements, which has no `value`.
#[must_use]
pub fn is_content_editable_target(element: Option<&impl Element>) -> bool {
    element
        .is_some_and(|element| element.is_content_editable() && element.closest(DENIED).is_none())
}

/// Whether text may go into the element: a field of a type that holds text, or an editor.
#[must_use]
pub fn is_text_target(element: Option<&impl Element>) -> bool {
    let Some(element) = element else { return false };
    if is_content_editable_target(Some(element)) {
        return true;
    }
    let is_textarea = has_tag(element, "TEXTAREA");
    if !is_textarea && !has_tag(element, "INPUT") {
        return false;
    }
    !element.is_disabled()
        && !element.is_read_only()
        && !element.has_class(XTERM_HELPER_CLASS)
        && element.closest(DENIED).is_none()
        && (is_textarea
            || ACCEPTED_INPUT_TYPES.contains(&element.input_type().to_lowercase().as_str()))
}

/// The field that has the focus, when text may go into it.
#[must_use]
pub fn resolve_focused_text_target<PageElement: Element>(
    active: Option<PageElement>,
) -> Option<PageElement> {
    active
        .filter(|active| !is_content_editable_target(Some(active)) && is_text_target(Some(active)))
}

/// The editor that has the focus.
#[must_use]
pub fn resolve_focused_content_editable<PageElement: Element>(
    active: Option<PageElement>,
) -> Option<PageElement> {
    active.filter(|active| is_content_editable_target(Some(active)))
}

/// Types into the focused editor, over the last `previous_length` characters. False when it is gone.
pub fn write_content_editable<CurrentPage: Page>(
    page: &CurrentPage,
    element: &CurrentPage::Element,
    text: &str,
    previous_length: usize,
) -> bool {
    element.is_connected() && page.has_selection() && {
        for _ in 0..previous_length {
            page.extend_selection_backward();
        }
        if !text.is_empty() {
            return page.insert_text(text);
        }
        if previous_length > 0 {
            page.delete_selection();
        }
        true
    }
}

/// A field as it was when dictation began, and the text for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComposeTextTargetInput<'a> {
    pub base_value: &'a str,
    pub anchor_start: usize,
    pub anchor_end: usize,
    pub text: &'a str,
}

/// A field's new text, and where its cursor goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ComposedTextTarget {
    pub value: String,
    pub caret: usize,
}

/// Puts the text in place of what was selected when dictation began.
#[must_use]
pub fn compose_text_target_value(input: ComposeTextTargetInput<'_>) -> ComposedTextTarget {
    let length = js::length(input.base_value);
    let start = input.anchor_start.min(length);
    let end = input.anchor_end.min(length).max(start);
    ComposedTextTarget {
        value: js::splice(input.base_value, start, end, input.text),
        caret: start + js::length(input.text),
    }
}

/// Sets a field's text and cursor, and tells the page. False when the field is gone.
pub fn write_text_target(element: &impl Element, value: &str, caret: usize) -> bool {
    if !element.is_connected() {
        return false;
    }
    element.set_value(value);
    element.set_cursor(caret.min(js::length(value)));
    element.dispatch_input();
    true
}

/// Whether Enter may be pressed after dictation. In a form with a second field to fill in it may not.
#[must_use]
pub fn may_auto_submit(element: Option<&impl Element>) -> bool {
    let form = element.and_then(|element| element.closest("form"));
    form.is_none_or(|form| form.count(FORM_FIELD_SELECTOR) <= 1)
}

/// Presses Enter in the field. False when it is gone.
pub fn submit_text_target(element: &impl Element) -> bool {
    let is_connected = element.is_connected();
    if is_connected {
        element.dispatch_enter();
    }
    is_connected
}

/// What a key typed at an agent's terminal does in a field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TextTargetEdit {
    Insert { text: String },
    DeleteBackward,
}

/// Reads the bytes a key sends to a terminal. Only Backspace and one plain character mean something here.
#[must_use]
pub fn decode_bytes_for_text_target(bytes: &str) -> Option<TextTargetEdit> {
    if bytes == "\x7f" || bytes == "\x08" {
        return Some(TextTargetEdit::DeleteBackward);
    }
    // An emoji is two UTF-16 units, so the original leaves it out.
    (js::length(bytes) == 1 && bytes.chars().all(|character| character >= ' ')).then(|| {
        TextTargetEdit::Insert {
            text: bytes.to_owned(),
        }
    })
}

/// Does in a field what the key would have done in the terminal. False when nothing changed.
pub fn apply_bytes_to_text_target(element: &impl Element, bytes: &str) -> bool {
    if !element.is_connected() {
        return false;
    }
    let Some(edit) = decode_bytes_for_text_target(bytes) else {
        return false;
    };
    // Kept from the original: an editor made of ordinary elements counts as a text target and has no `value`,
    // so the original throws here and the key is lost.
    if !has_tag(element, "INPUT") && !has_tag(element, "TEXTAREA") {
        return false;
    }
    let value = element.value();
    let length = js::length(&value);
    let (start, end) = element.selection().unwrap_or((length, length));
    let (start, text) = match edit {
        TextTargetEdit::Insert { text } => (start, text),
        TextTargetEdit::DeleteBackward if start != end => (start, String::new()),
        TextTargetEdit::DeleteBackward if start == 0 => return false,
        TextTargetEdit::DeleteBackward => (start - 1, String::new()),
    };
    let edited = js::splice(&value, start, end, &text);
    write_text_target(element, &edited, start + js::length(&text))
}
