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
    fancy_regex::Regex::new(text).expect("a pattern of this program")
}
