//! What is reported of a database that does not open, and of the global one when the app cannot read it.

use std::error::Error;
use std::sync::Arc;

use kangentic_config::databases::Databases;
use kangentic_startup::program::DatabaseFailures;
use kangentic_startup::running::outside::GlobalOpenFailure;

use super::outside::Log;

/// Who asked for a database that does not open hears of it too, and it is still one report.
pub struct DatabaseReports {
    failures: DatabaseFailures,
    seen: GlobalOpenFailure,
}

impl DatabaseReports {
    /// From here on it hears of each of these databases that does not open.
    pub fn listen(databases: &Databases) -> Arc<Self> {
        let this = Arc::new(Self {
            failures: DatabaseFailures::new(Arc::new(Log)),
            seen: GlobalOpenFailure::default(),
        });
        let hears = Arc::clone(&this);
        databases.set_open_failure_notifier(Some(Arc::new(move |error| {
            // Without a step no file was tried, and the original tells nobody of that.
            if let Some((database, step)) = error.step() {
                let error = hears.seen.first(error);
                hears.failures.open_failed(&error, database, step);
            }
        })));
        this
    }

    /// A read of the global database failed.
    pub fn global_unread(&self, error: &(dyn Error + 'static), operation: &str) {
        self.failures
            .global_read_failed(&self.seen.again(error), operation);
    }
}
