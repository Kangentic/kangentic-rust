//! `prompt-text.ts`: the parts of a text an agent reads.

use kangentic_shared_domain::js;

/// `block(tag, text)`
#[must_use]
pub fn block(tag: &str, text: &str) -> String {
    format!("<{tag}>\n{text}\n</{tag}>")
}

/// Which end of a text to keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    /// The start.
    Head,
    /// The end.
    Tail,
}

/// `cutText(text, maxChars, keep)`: at most that many UTF-16 units, and never half an emoji.
#[must_use]
pub fn cut_text(text: &str, max_units: usize, keep: Keep) -> &str {
    match keep {
        Keep::Head => js::first_units(text, max_units),
        Keep::Tail => js::last_units(text, max_units),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_like_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "cut-text") {
            let keep = match case.argument::<Option<String>>(2).as_deref() {
                Some("tail") => Keep::Tail,
                _ => Keep::Head,
            };
            case.assert_returns(&cut_text(
                &case.argument::<String>(0),
                case.argument(1),
                keep,
            ));
        }
    }
}
