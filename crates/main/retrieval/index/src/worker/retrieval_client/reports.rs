//! What the app reports of the search worker, which cannot report by itself. Fixed words only: never what a
//! method's error says.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports, ReportDetails, send_handled_failure,
};
use kangentic_error_reporting::handled_error_copy::{
    CaughtError, ErrorCode, error_code_of, error_name_of, is_runtime_defect,
};

use super::RetrievalApp;
use crate::store::connection::lock;
use crate::store::vec::VecLoadCause;
use crate::worker::calls::WorkerFailure;
use crate::worker::worker_messages::{
    APP_NAP_FAILURE_CODES, HandledErrorMessage, UNPACKED_MISSING_BUCKETS, VEC_LOAD_FAILURE_CODE,
};

pub(super) struct WorkerReports {
    app: Arc<dyn RetrievalApp>,
    reports: Arc<dyn ErrorReports>,
    calls: ChokepointReporter,
    write_lock_probe: ChokepointReporter,
    /// The codes the worker relayed. Each is reported once.
    relayed: Mutex<HashSet<String>>,
}

fn caught(error: CaughtError) -> Caught {
    let facts = Facts {
        error,
        ..Facts::default()
    };
    Caught::new(facts, None)
}

fn error(message: String, name: Option<&str>, code: Option<&str>) -> CaughtError {
    CaughtError {
        name: Some(name.unwrap_or("Error").to_owned()),
        message,
        code: code.map(|code| ErrorCode::Text(code.to_owned())),
        ..CaughtError::default()
    }
}

const fn yes_or_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

fn load_cause(text: &str) -> &str {
    VecLoadCause::from_text(text).map_or("other", VecLoadCause::as_str)
}

impl WorkerReports {
    pub(super) fn new(reports: Arc<dyn ErrorReports>, app: Arc<dyn RetrievalApp>) -> Self {
        // A method that refuses on purpose, or a file that is gone, is no defect.
        let calls = ChokepointReporter::new("retrieval_call", Arc::clone(&reports)).only(|error| {
            is_runtime_defect(error.error())
                || error_code_of(error.error()).is_some_and(|code| code.starts_with("SQLITE_"))
        });
        Self {
            app,
            calls,
            write_lock_probe: ChokepointReporter::new(
                "retrieval_write_lock_probe",
                Arc::clone(&reports),
            ),
            reports,
            relayed: Mutex::default(),
        }
    }

    /// `reportFailedCall`. It groups by the method, because the error is made here and has no place of its own.
    pub(super) fn failed_call(&self, method: &str, failure: &WorkerFailure) {
        let error = error(
            failure.message.clone(),
            failure.name.as_deref(),
            failure.code.as_deref(),
        );
        let fingerprint = [
            "retrieval-call",
            method,
            error_name_of(&error),
            error_code_of(&error).unwrap_or("none"),
        ]
        .map(str::to_owned);
        let details = ChokepointDetails {
            tags: [("method".to_owned(), method.to_owned())]
                .into_iter()
                .collect(),
            fingerprint: Some(fingerprint.to_vec()),
            ..ChokepointDetails::default()
        };
        self.calls.report(&caught(error), details);
    }

    pub(super) fn failed_write_lock_probe(&self, error: CaughtError) {
        let details = ChokepointDetails {
            tags: [("stage".to_owned(), "call_timeout".to_owned())]
                .into_iter()
                .collect(),
            ..ChokepointDetails::default()
        };
        self.write_lock_probe.report(&caught(error), details);
    }

    /// `reportRetrievalWorkerFailure`
    pub(super) fn relayed(&self, message: &HandledErrorMessage) {
        let code = message.code.as_str();
        if APP_NAP_FAILURE_CODES.contains(&code) {
            self.app.note_app_nap_failure();
        }
        if !lock(&self.relayed).insert(code.to_owned()) {
            return;
        }
        let unpacked_missing = message.unpacked_missing.as_deref();
        let late_load = message.late_load.as_deref().map(|ended| match ended {
            "loaded" => ended,
            cause => load_cause(cause),
        });
        let first_run =
            (code == VEC_LOAD_FAILURE_CODE).then(|| self.app.first_run_after_update().as_str());
        let tags = [
            ("code", Some(code)),
            ("load_cause", message.load_cause.as_deref().map(load_cause)),
            ("vec_file_exists", message.file_exists.map(yes_or_no)),
            ("vec_dir_exists", message.dir_exists.map(yes_or_no)),
            (
                "unpacked_missing",
                unpacked_missing.filter(|bucket| UNPACKED_MISSING_BUCKETS.contains(bucket)),
            ),
            ("vec_file_appeared", message.file_appeared.map(yes_or_no)),
            ("vec_late_load", late_load),
            ("first_run_after_update", first_run),
        ];
        let named = message
            .error_code
            .as_deref()
            .or(message.error_name.as_deref());
        let fingerprint = ["retrieval-worker", code, named.unwrap_or("none")].map(str::to_owned);
        let details = ReportDetails {
            tags: tags
                .into_iter()
                .filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned())))
                .collect(),
            fingerprint: Some(fingerprint.to_vec()),
            ..ReportDetails::default()
        };
        let error = error(
            format!("The retrieval worker reported {code}"),
            message.error_name.as_deref(),
            message.error_code.as_deref(),
        );
        send_handled_failure(&*self.reports, "retrieval_worker", &caught(error), details);
    }
}
