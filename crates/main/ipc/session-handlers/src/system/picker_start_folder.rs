//! `picker-start-folder.ts`: where the folder picker opens.

use kangentic_agent_common::Platform;

/// `resolvePickerStartFolder`
#[must_use]
pub fn resolve_picker_start_folder(
    platform: Platform,
    requested: Option<&str>,
    home: &str,
    exists: impl FnOnce(&str) -> bool,
) -> String {
    let Some(requested) = requested.filter(|requested| !requested.is_empty()) else {
        return home.to_owned();
    };
    let below_home = requested
        .strip_prefix("~/")
        .or_else(|| requested.strip_prefix("~\\"));
    let expanded = match below_home {
        Some(below) => platform.join(&[home, below]),
        None if requested == "~" => home.to_owned(),
        None => requested.to_owned(),
    };
    if exists(&expanded) {
        expanded
    } else {
        home.to_owned()
    }
}
