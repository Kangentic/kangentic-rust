//! Copies what is selected in a diff.

/// One side of a diff.
pub trait DiffSide {
    fn has_text_focus(&self) -> bool;
    /// The selected text, or empty.
    fn selected_text(&self) -> String;
}

/// The selected text: of `preferred` if it has any, else of the side with the focus, else of the new side
/// before the old one.
#[must_use]
pub fn get_diff_selection_text(
    modified: &dyn DiffSide,
    original: &dyn DiffSide,
    preferred: Option<&dyn DiffSide>,
) -> String {
    let some_text =
        |side: &dyn DiffSide| Some(side.selected_text()).filter(|text| !text.is_empty());
    if let Some(text) = preferred.and_then(some_text) {
        text
    } else if modified.has_text_focus() {
        modified.selected_text()
    } else if original.has_text_focus() {
        original.selected_text()
    } else {
        some_text(modified).unwrap_or_else(|| original.selected_text())
    }
}

/// Copies the selected text through `write_text`, and nothing when there is none.
pub fn copy_diff_selection(
    modified: &dyn DiffSide,
    original: &dyn DiffSide,
    preferred: Option<&dyn DiffSide>,
    write_text: impl FnOnce(&str),
) {
    let text = get_diff_selection_text(modified, original, preferred);
    if !text.is_empty() {
        write_text(&text);
    }
}
