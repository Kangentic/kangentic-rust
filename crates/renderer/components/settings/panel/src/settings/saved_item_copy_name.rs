//! The name of a copy of a saved prompt or shortcut.

use std::collections::HashSet;

use kangentic_shared_content::board::prompts::BOARD_PROMPT_NAME_MAX_CHARS;
use kangentic_shared_domain::js;

/// `base` with the suffix after it, and a number from 2 on while that name is taken.
#[must_use]
pub fn copy_name(base: &str, taken: &[String], suffix: &str) -> String {
    let used: HashSet<String> = taken
        .iter()
        .map(|name| js::trim(name).to_lowercase())
        .collect();
    let fit = |tail: String| {
        let room = BOARD_PROMPT_NAME_MAX_CHARS.saturating_sub(js::length(&tail));
        format!("{}{tail}", js::trim_end(js::first_units(base, room)))
    };
    let mut candidate = fit(format!(" {suffix}"));
    let mut number = 2;
    while used.contains(&candidate.to_lowercase()) {
        candidate = fit(format!(" {suffix} {number}"));
        number += 1;
    }
    candidate
}
