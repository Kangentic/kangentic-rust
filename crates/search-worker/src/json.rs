//! `JSON.parse` for what the Electron app wrote into a database.

use std::sync::LazyLock;

use regex::{Captures, Regex};
use serde::de::DeserializeOwned;

/// `JSON.parse(text)`.
///
/// Text that was cut inside an emoji holds half of it, as `\ud83d`. JavaScript reads that, and `serde_json` refuses the
/// whole text, so such a half is read as U+FFFD.
pub(crate) fn parse<T: DeserializeOwned>(text: &str) -> serde_json::Result<T> {
    #[expect(clippy::expect_used, reason = "a constant pattern")]
    static ESCAPE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?s)\\(?:u[dD][89abAB][0-9a-fA-F]{2}\\u[dD][c-fC-F][0-9a-fA-F]{2}",
            r"|(?<half>u[dD][89a-fA-F][0-9a-fA-F]{2})|.)"
        ))
        .expect("a valid pattern")
    });
    serde_json::from_str(text).or_else(|error| {
        let whole = ESCAPE.replace_all(text, |escape: &Captures<'_>| {
            let kept = if escape.name("half").is_some() {
                r"\ufffd"
            } else {
                &escape[0]
            };
            kept.to_owned()
        });
        serde_json::from_str(&whole).map_err(|_| error)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_half_an_emoji() {
        let text = r#"["\ud83d","\uD83D\uDE00","\\ud83d","\ude00x"]"#;
        let read = ["\u{fffd}", "\u{1f600}", "\\ud83d", "\u{fffd}x"];
        assert_eq!(
            parse::<Vec<String>>(text).ok(),
            Some(read.map(str::to_owned).to_vec())
        );
        assert!(parse::<Vec<String>>(r#"["\ud83d""#).is_err());
    }
}
