//! Checks on text that JavaScript makes in passing.

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::paths::{is_unix_like_shell, quote_multiline_arg};

/// `text.split(/\r?\n/)`
pub(crate) fn lines(text: &str) -> impl Iterator<Item = &str> {
    let mut pieces = text.split('\n').peekable();
    std::iter::from_fn(move || {
        let piece = pieces.next()?;
        // The last piece ends at the end of the text, not at a line end.
        let ends_a_line = pieces.peek().is_some();
        Some(if ends_a_line {
            piece.strip_suffix('\r').unwrap_or(piece)
        } else {
            piece
        })
    })
}

/// The text, unless JavaScript calls it false: missing or empty.
pub(crate) fn filled(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

/// A prompt as one argument. A shell of Windows cannot be trusted with a double quote inside one.
pub(crate) fn prompt_argument(prompt: &str, shell: Option<&str>, platform: Platform) -> String {
    let keeps_double_quotes = filled(shell).map_or(!platform.is_windows(), is_unix_like_shell);
    if keeps_double_quotes {
        quote_multiline_arg(prompt, shell, platform)
    } else {
        quote_multiline_arg(&prompt.replace('"', "'"), shell, platform)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_as_the_original_does() {
        let split = |text| lines(text).collect::<Vec<_>>();
        assert_eq!(split(""), [""]);
        assert_eq!(split("a\r\nb\n\r\r\nc\r"), ["a", "b", "\r", "c\r"]);
    }
}
