//! Reads the paths of a text field.

use kangentic_shared_domain::js;

/// The entries between the commas, without the empty ones. A comma inside braces belongs to its glob.
#[must_use]
pub fn split_path_list(text: &str) -> Vec<String> {
    let mut depth = 0_usize;
    text.split(|character| {
        match character {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        character == ',' && depth == 0
    })
    .map(js::trim)
    .filter(|entry| !entry.is_empty())
    .map(str::to_owned)
    .collect()
}
