use serde_json::{Value, json};

/// A text to look for: the words themselves, or a pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Text {
    Words(String),
    /// A regular expression as JavaScript writes it, without its slashes.
    Pattern {
        source: String,
        flags: String,
    },
}

impl Text {
    /// The form in which the engine takes it.
    pub(crate) fn wanted(&self) -> Value {
        match self {
            Self::Words(words) => json!(words),
            Self::Pattern { source, flags } => {
                json!({ "kind": "regex", "pattern": source, "flags": flags })
            }
        }
    }
}

impl From<&str> for Text {
    fn from(words: &str) -> Self {
        Self::Words(words.to_owned())
    }
}

impl From<String> for Text {
    fn from(words: String) -> Self {
        Self::Words(words)
    }
}

impl From<&String> for Text {
    fn from(words: &String) -> Self {
        Self::Words(words.clone())
    }
}
