//! The patterns that are written in this program.

/// One without a look around.
#[expect(
    clippy::expect_used,
    reason = "it is written in this program, and its test reads it"
)]
pub fn pattern(text: &str) -> regex::Regex {
    regex::Regex::new(text).expect("a pattern of this program")
}

/// One that looks around, which `regex` does not do.
#[expect(
    clippy::expect_used,
    reason = "it is written in this program, and its test reads it"
)]
pub fn looking(text: &str) -> fancy_regex::Regex {
    given_looking(text).expect("a pattern of this program")
}

/// The same for one that somebody else wrote, or none when it is no pattern. It reads a line of any length to its
/// end: the library gives up after a million steps, which are fewer than the characters of a large JSON file.
pub fn given_looking(text: &str) -> Option<fancy_regex::Regex> {
    fancy_regex::RegexBuilder::new(text)
        .backtrack_limit(usize::MAX)
        .build()
        .ok()
}
