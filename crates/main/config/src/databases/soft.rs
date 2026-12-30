//! Reads whose failure must not take the caller down (`soft-db.ts`, and the reporter of `db-report.ts`).

use std::collections::HashSet;
use std::error::Error;
use std::sync::{Arc, Mutex, PoisonError};

use kangentic_db_repositories::{FailureLog, SoftAccess};

use crate::outside::{ErrorReports, ReportLevel, ReportTags, ShutdownState, caught_error};

/// The source of every report of this layer.
const REPORT_SOURCE: &str = "db";

/// Told of a failed read that leaves the app without what it needs. It opens the dialog, and reports the failure
/// itself.
pub type GlobalDatabaseFailureNotifier = Arc<dyn Fn(&(dyn Error + 'static), &str) + Send + Sync>;

/// How a failure is said.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SoftlyOptions {
    /// What the answer given instead means, for the log.
    pub note: Option<&'static str>,
    /// The start of the log's line. `[db]` when there is none.
    pub tag: Option<&'static str>,
    /// Whether the failure is expected, and the line only a warning.
    pub expected: bool,
    /// Whether the user has to know, because the app does not work without this read.
    pub notify: bool,
}

/// Soft access to the databases, for the whole process.
pub struct SoftDatabase {
    reports: Arc<dyn ErrorReports>,
    shutdown: Arc<dyn ShutdownState>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    logged: HashSet<String>,
    notifier: Option<GlobalDatabaseFailureNotifier>,
}

impl SoftDatabase {
    #[must_use]
    pub fn new(reports: Arc<dyn ErrorReports>, shutdown: Arc<dyn ShutdownState>) -> Self {
        Self {
            reports,
            shutdown,
            state: Mutex::new(State::default()),
        }
    }

    pub fn set_failure_notifier(&self, notifier: GlobalDatabaseFailureNotifier) {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .notifier = Some(notifier);
    }

    /// The answer of `run`, or `fallback` when it failed.
    ///
    /// Only for a read, or for a write that nobody is told of. A change the user made has to fail in the open.
    pub fn softly<T, E: Error + 'static>(
        &self,
        operation: &str,
        fallback: T,
        run: impl FnOnce() -> Result<T, E>,
        options: SoftlyOptions,
    ) -> T {
        run().unwrap_or_else(|error| {
            self.degrade(&error, operation, options);
            fallback
        })
    }

    fn degrade(&self, error: &(dyn Error + 'static), operation: &str, options: SoftlyOptions) {
        // A quit closes every connection, so whatever comes after it fails on purpose.
        if self.shutdown.is_shutting_down() {
            return;
        }
        if let Some(line) = self.first_line(operation, options) {
            if options.expected {
                tracing::warn!("{line} {error}");
            } else {
                tracing::error!("{line} {error}");
            }
        }
        if options.notify {
            let notifier = {
                let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                state.notifier.clone()
            };
            if let Some(notifier) = notifier {
                notifier(error, operation);
            }
        } else {
            self.report(error, "soft_read");
        }
    }

    /// The log's line, the first time the operation fails.
    fn first_line(&self, operation: &str, options: SoftlyOptions) -> Option<String> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !state.logged.insert(operation.to_owned()) {
            return None;
        }
        let tag = options.tag.unwrap_or("[db]");
        let note = options
            .note
            .map(|note| format!(" {note}"))
            .unwrap_or_default();
        Some(format!(
            "{tag} Database access failed ({operation}); degrading.{note}"
        ))
    }
}

impl FailureLog for SoftDatabase {
    fn report(&self, error: &(dyn Error + 'static), stage: &'static str) {
        let tags = ReportTags::from([("stage", stage.to_owned())]);
        self.reports.report(
            REPORT_SOURCE,
            &caught_error(error),
            tags,
            ReportLevel::Error,
        );
    }

    fn degraded(&self, error: &(dyn Error + 'static), access: SoftAccess) {
        let options = SoftlyOptions {
            note: Some(access.note).filter(|note| !note.is_empty()),
            tag: Some(access.tag),
            expected: access.expected,
            notify: false,
        };
        self.degrade(error, access.operation, options);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{Quitting, Reports};
    use std::sync::atomic::Ordering;

    struct Setup {
        reports: Arc<Reports>,
        quitting: Arc<Quitting>,
        told: Arc<Mutex<Vec<String>>>,
        database: SoftDatabase,
    }

    fn setup() -> Setup {
        let (reports, quitting) = (Arc::new(Reports::default()), Arc::new(Quitting::default()));
        let database = SoftDatabase::new(reports.clone(), quitting.clone());
        let told: Arc<Mutex<Vec<String>>> = Arc::default();
        let log = Arc::clone(&told);
        database.set_failure_notifier(Arc::new(move |error, operation| {
            log.lock().unwrap().push(format!("{operation}: {error}"));
        }));
        Setup {
            reports,
            quitting,
            told,
            database,
        }
    }

    fn fails() -> rusqlite::Result<Vec<u8>> {
        Err(rusqlite::Error::QueryReturnedNoRows)
    }

    const NOTIFY: SoftlyOptions = SoftlyOptions {
        note: None,
        tag: None,
        expected: false,
        notify: true,
    };

    #[test]
    fn an_answer_is_passed_on_and_a_failure_is_replaced() {
        let setup = setup();
        let answer = setup.database.softly(
            "op",
            vec![],
            || rusqlite::Result::<Vec<u8>>::Ok(vec![1]),
            NOTIFY,
        );
        assert_eq!(answer, [1]);
        assert_eq!(setup.database.softly("op", vec![7], fails, NOTIFY), [7]);
    }

    #[test]
    fn a_failure_goes_to_the_notifier_or_to_a_report() {
        let setup = setup();
        for _ in 0..2 {
            setup.database.softly("project:list", vec![], fails, NOTIFY);
        }
        assert_eq!(
            *setup.told.lock().unwrap(),
            ["project:list: Query returned no rows"; 2]
        );
        assert!(setup.reports.caught().is_empty());

        setup
            .database
            .softly("listForTask", vec![], fails, SoftlyOptions::default());
        assert_eq!(setup.told.lock().unwrap().len(), 2);
        assert_eq!(setup.reports.caught(), ["db SqliteError stage=soft_read"]);
    }

    #[test]
    fn a_quitting_app_says_nothing() {
        let setup = setup();
        setup.quitting.0.store(true, Ordering::Relaxed);
        assert!(
            setup
                .database
                .softly("project:list", vec![], fails, NOTIFY)
                .is_empty()
        );
        setup
            .database
            .softly("listForTask", vec![], fails, SoftlyOptions::default());
        assert!(setup.told.lock().unwrap().is_empty() && setup.reports.caught().is_empty());
        // Nothing was logged either, so the first failure after this still is.
        assert!(setup.database.first_line("project:list", NOTIFY).is_some());
    }

    #[test]
    fn an_expected_failure_is_a_warning_and_any_other_an_error() {
        let log = kangentic_port_fixtures::Log::listen();
        let database = setup().database;
        let expected = SoftlyOptions {
            expected: true,
            ..SoftlyOptions::default()
        };
        database.softly("quiet", vec![], fails, expected);
        database.softly("loud", vec![], fails, SoftlyOptions::default());
        log.assert_says(&["WARN", "(quiet)", "Query returned no rows"], &[]);
        log.assert_says(&["ERROR", "(loud)", "Query returned no rows"], &[]);
    }

    #[test]
    fn each_operation_is_logged_once() {
        let database = setup().database;
        assert_eq!(
            database.first_line("project:list", NOTIFY).as_deref(),
            Some("[db] Database access failed (project:list); degrading.")
        );
        assert_eq!(database.first_line("project:list", NOTIFY), None);
        let ledger = SoftlyOptions {
            note: Some("The list reads as empty."),
            tag: Some("[dev-ports]"),
            ..SoftlyOptions::default()
        };
        assert_eq!(
            database.first_line("listAll", ledger).as_deref(),
            Some(
                "[dev-ports] Database access failed (listAll); degrading. The list reads as empty."
            )
        );
    }
}
