//! `JSON.parse` for what a CLI prints, and for files the Electron app keeps to itself.

use std::sync::LazyLock;

use regex::{Captures, Regex};
use serde_json::Value;

/// `JSON.parse(text)`, or `None` where it throws.
///
/// Text that was cut inside an emoji holds half of it, as `\ud83d`. JavaScript reads that, and `serde_json`
/// refuses the whole text, so such a half is read as U+FFFD.
pub(crate) fn parse(text: &str) -> Option<Value> {
    static ESCAPE: LazyLock<Regex> = LazyLock::new(|| {
        crate::pattern(concat!(
            r"(?s)\\(?:(?<pair>u[dD][89abAB][0-9a-fA-F]{2}\\u[dD][c-fC-F][0-9a-fA-F]{2})",
            r"|(?<half>u[dD][89a-fA-F][0-9a-fA-F]{2})|.)"
        ))
    });
    let read = serde_json::from_str(text).or_else(|_| {
        let whole = ESCAPE.replace_all(text, |escape: &Captures<'_>| {
            let text = if escape.name("half").is_some() {
                r"\ufffd"
            } else {
                &escape[0]
            };
            text.to_owned()
        });
        serde_json::from_str(&whole)
    });
    read.ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_half_an_emoji_and_refuses_what_is_no_json() {
        let text = r#"["\ud83d","\uD83D\uDE00","\\ud83d","\ude00x","\ud83d\ud83d\ude00"]"#;
        let read = json!([
            "\u{fffd}",
            "\u{1f600}",
            "\\ud83d",
            "\u{fffd}x",
            "\u{fffd}\u{1f600}"
        ]);
        assert_eq!(parse(text), Some(read));
        assert_eq!(parse(r#"["\ud83d""#), None);
    }
}
