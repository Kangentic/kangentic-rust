//! Cuts of a text where JavaScript cuts it, in UTF-16 units. A cut through an emoji leaves half of it, which
//! JavaScript writes out as U+FFFD.

use kangentic_shared_domain::js;

const HALF: char = '\u{FFFD}';

/// `text.slice(0, units)`
pub(crate) fn head(text: &str, units: usize) -> String {
    let mut kept = js::first_units(text, units).to_owned();
    if kept.len() < text.len() && js::length(&kept) < units {
        kept.push(HALF);
    }
    kept
}

/// `text.slice(text.length - units)`, for a text at least that long.
pub(crate) fn tail(text: &str, units: usize) -> String {
    let kept = js::last_units(text, units);
    if kept.len() < text.len() && js::length(kept) < units {
        format!("{HALF}{kept}")
    } else {
        kept.to_owned()
    }
}
