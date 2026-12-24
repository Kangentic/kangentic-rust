//! Telling the developers about a failure that is the app's own fault.
//!
//! The analytics part of the app decides what is sent, and leaves out anything the user could put right.

use crate::error::BoardError;

/// How bad a reported failure is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportLevel {
    /// Somebody is waiting for the answer.
    Error,
    /// It happened in the background.
    Warning,
}

/// What a report says beside the failure. The texts are names the code chose, never the user's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandledReport {
    /// What tells reports apart.
    pub tags: Vec<(&'static str, String)>,
    /// What only describes this one.
    pub detail_tags: Vec<(&'static str, String)>,
    /// How bad it is.
    pub level: ReportLevel,
}

/// Where the app's own failures go: a reporter `createChokepointReporter` makes.
pub trait Reporter: Send + Sync {
    /// Reports a failure, unless it is one that is expected or was reported already.
    fn report(&self, error: &BoardError, report: HandledReport);
}
