//! JavaScript's own regular expressions.

use std::sync::OnceLock;

use regress::{Match, Regex};

/// A regular expression of the original, as it was written there. It compiles on its first use.
#[derive(Debug)]
pub struct Pattern {
    source: &'static str,
    flags: &'static str,
    compiled: OnceLock<Regex>,
}

impl Pattern {
    /// `/source/`.
    #[must_use]
    pub const fn new(source: &'static str) -> Self {
        Self::with_flags(source, "")
    }

    /// `/source/flags`, without `g`: the call decides how many matches it wants.
    #[must_use]
    pub const fn with_flags(source: &'static str, flags: &'static str) -> Self {
        Self {
            source,
            flags,
            compiled: OnceLock::new(),
        }
    }

    /// The compiled expression, for a call that none of the others makes.
    #[expect(
        clippy::expect_used,
        reason = "every pattern is a constant, and the tests use each one"
    )]
    pub fn regex(&self) -> &Regex {
        self.compiled.get_or_init(|| {
            Regex::with_flags(self.source, self.flags).expect("a pattern of the original")
        })
    }

    /// `pattern.exec(text)`.
    #[must_use]
    pub fn find(&self, text: &str) -> Option<Match> {
        self.regex().find(text)
    }

    /// `text.matchAll(pattern)`.
    pub fn find_all(&self, text: &str) -> impl Iterator<Item = Match> {
        self.regex().find_iter(text)
    }

    /// `pattern.test(text)`.
    #[must_use]
    pub fn matches(&self, text: &str) -> bool {
        self.find(text).is_some()
    }

    /// `pattern.exec(text)?.[group]`.
    #[must_use]
    pub fn capture<'text>(&self, text: &'text str, group: usize) -> Option<&'text str> {
        let found = self.find(text)?;
        found.group(group).map(|range| &text[range])
    }

    /// `text.replace(pattern, ...)`, for a pattern with the `g` flag.
    pub fn replace_all(&self, text: &str, written: impl Fn(&str, &Match) -> String) -> String {
        let mut replaced = String::with_capacity(text.len());
        let mut start = 0;
        for found in self.regex().find_iter(text) {
            replaced.push_str(&text[start..found.start()]);
            replaced.push_str(&written(text, &found));
            start = found.end();
        }
        replaced.push_str(&text[start..]);
        replaced
    }

    /// `text.split(pattern)`, for a pattern with no groups that never matches nothing.
    #[must_use]
    pub fn split<'text>(&self, text: &'text str) -> Vec<&'text str> {
        let mut parts = Vec::new();
        let mut start = 0;
        for found in self.regex().find_iter(text) {
            parts.push(&text[start..found.start()]);
            start = found.end();
        }
        parts.push(&text[start..]);
        parts
    }

    /// The expression as it was written.
    #[must_use]
    pub const fn source(&self) -> &'static str {
        self.source
    }
}
