//! What was wrong with a value, in zod's own words.

use std::fmt;

use serde_json::{Map, Value};

/// One step on the way to the value an issue is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    Key(String),
    Index(usize),
}

/// Whether the checks that follow still run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum After {
    /// They run, and a union may still settle on this option.
    GoOn,
    /// Only length checks run.
    Stop,
    /// Nothing runs.
    StopAll,
}

#[derive(Debug, Clone)]
pub(crate) struct Issue {
    /// What zod says about the issue besides its path and message, in zod's order.
    pub(crate) facts: Map<String, Value>,
    pub(crate) path: Vec<Step>,
    pub(crate) message: String,
    pub(crate) after: After,
}

impl Issue {
    /// The issue as an entry of `ZodError.issues`.
    pub(crate) fn to_json(&self) -> Value {
        let mut entry = self.facts.clone();
        let path = self.path.iter().map(|step| match step {
            Step::Key(key) => Value::from(key.as_str()),
            Step::Index(index) => Value::from(*index),
        });
        entry.insert("path".to_owned(), path.collect());
        entry.insert("message".to_owned(), Value::from(self.message.as_str()));
        Value::Object(entry)
    }
}

/// Everything wrong with the arguments of a call. It prints as the lines the agent reads.
#[derive(Debug, Clone, thiserror::Error)]
pub struct Issues(pub(crate) Vec<Issue>);

impl Issues {
    /// The text of zod's own error: the issues as JSON, indented by two spaces.
    #[must_use]
    pub fn to_json_text(&self) -> String {
        let issues: Value = self.0.iter().map(Issue::to_json).collect();
        format!("{issues:#}")
    }
}

impl fmt::Display for Issues {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, issue) in self.0.iter().enumerate() {
            if index > 0 {
                formatter.write_str("\n")?;
            }
            formatter.write_str(&issue.message)?;
            for (depth, step) in issue.path.iter().enumerate() {
                match (depth, step) {
                    (0, Step::Key(key)) => write!(formatter, " at {key}")?,
                    (0, Step::Index(index)) => write!(formatter, " at {index}")?,
                    (_, Step::Key(key)) => write!(formatter, ".{key}")?,
                    (_, Step::Index(index)) => write!(formatter, "[{index}]")?,
                }
            }
        }
        Ok(())
    }
}
