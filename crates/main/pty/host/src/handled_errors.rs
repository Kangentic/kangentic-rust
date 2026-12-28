//! `host-handled-error.ts`: a failure the host got over, told to the app once.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use kangentic_remote_link::error::RemoteError;

use crate::lock;
use crate::protocol::{HandledErrorCode, HostEvent};

/// Takes what the host tells on its own.
pub type EmitEvent = Arc<dyn Fn(HostEvent) + Send + Sync>;

/// `HostHandledErrors`: the host sends no reports itself. It passes each kind of failure on once per run, and
/// the app reports it.
pub struct HostHandledErrors {
    sent: Mutex<HashSet<HandledErrorCode>>,
    emit: EmitEvent,
}

impl HostHandledErrors {
    #[must_use]
    pub fn new(emit: EmitEvent) -> Self {
        Self {
            sent: Mutex::default(),
            emit,
        }
    }

    pub fn report(&self, code: HandledErrorCode, error: &RemoteError) {
        if lock(&self.sent).insert(code) {
            (self.emit)(HostEvent::HandledError {
                code,
                error: error.clone().into(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passes_each_code_on_once_with_the_error() {
        let emitted = Arc::new(Mutex::new(Vec::new()));
        let events = Arc::clone(&emitted);
        let errors = HostHandledErrors::new(Arc::new(move |event| lock(&events).push(event)));
        let busy = RemoteError::named("SqliteError", "SQLITE_BUSY: database is locked")
            .with_code("SQLITE_BUSY");

        errors.report(HandledErrorCode::TranscriptFlush, &busy);
        errors.report(HandledErrorCode::TranscriptFlush, &busy);
        errors.report(
            HandledErrorCode::RootPin,
            &RemoteError::named("TypeError", "x"),
        );

        let emitted = lock(&emitted);
        assert_eq!(emitted.len(), 2);
        let first = HostEvent::HandledError {
            code: HandledErrorCode::TranscriptFlush,
            error: busy.into(),
        };
        assert_eq!(emitted[0], first);
    }
}
