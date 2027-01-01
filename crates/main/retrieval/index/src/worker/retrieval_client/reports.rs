//! What the app reports of the search worker, which cannot report by itself. Fixed words only: never what a
//! method's error says.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports, ReportDetails, ReportLevel,
    send_handled_failure,
};
use kangentic_database::is_statement_defect;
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

/// The methods only the app's own passes call: indexing, the archive, the upkeep of the files, embedding, writing
/// summaries and naming regions of the map. No person and no agent waits for one, and each caller goes on after a
/// failure. Only the summaries show anything: Settings says that a call failed and when it is tried again. A method
/// that is not here has somebody waiting for it, or nobody has sorted it yet, and its failure stays an error.
const BACKGROUND_METHODS: [&str; 15] = [
    "index.session",
    "index.sweep",
    "index.commandTerminalConversation",
    "index.offTaskAgentTurns",
    "index.buildWhenQuiet",
    "archive.session",
    "archive.sweep",
    "transcripts.convertLegacy",
    "vec.migrateLayout",
    "embed.nextBatch",
    "embed.write",
    "summary.fingerprint",
    "summary.candidates",
    "summary.save",
    "graph.requestRegionNames",
];

/// What a fingerprint ends with when the report is a warning, so that it shares no issue with an error.
const WARNING: &str = "warning";

pub(super) struct WorkerReports {
    app: Arc<dyn RetrievalApp>,
    reports: Arc<dyn ErrorReports>,
    calls: ChokepointReporter,
    write_lock_probe: ChokepointReporter,
    /// The codes the worker relayed, and whether the worker got over it. Each pair is reported once.
    relayed: Mutex<HashSet<(String, bool)>>,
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

/// Nobody waited for it, and the machine stopped it: a lock, a full disk, a file that would not open.
fn is_stopped_in_background(method: &str, code: Option<&str>) -> bool {
    BACKGROUND_METHODS.contains(&method)
        && code.is_some_and(|code| code.starts_with("SQLITE_") && !is_statement_defect(code))
}

const fn level_of(is_warning: bool) -> ReportLevel {
    if is_warning {
        ReportLevel::Warning
    } else {
        ReportLevel::Error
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

    /// It groups by the method, because the error is made here and has no place of its own. The level follows who
    /// was waiting.
    pub(super) fn failed_call(
        &self,
        method: &str,
        failure: &WorkerFailure,
        db_file_exists: Option<bool>,
    ) {
        let error = error(
            failure.message.clone(),
            failure.name.as_deref(),
            failure.code.as_deref(),
        );
        let code = error_code_of(&error);
        let is_warning = is_stopped_in_background(method, code);
        let fingerprint = [
            "retrieval-call",
            method,
            error_name_of(&error),
            code.unwrap_or("none"),
        ]
        .into_iter()
        .chain(is_warning.then_some(WARNING))
        .map(str::to_owned)
        .collect();
        let details = ChokepointDetails {
            tags: [("method".to_owned(), method.to_owned())]
                .into_iter()
                .collect(),
            detail_tags: db_file_exists
                .map(|exists| ("db_file_exists".to_owned(), yes_or_no(exists).to_owned()))
                .into_iter()
                .collect(),
            fingerprint: Some(fingerprint),
            level: level_of(is_warning),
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

    /// A library for vectors that came late and was loaded is a warning: search by meaning works, and nobody saw the
    /// gap. That is kept apart, because a worker that starts again loads again, and a load that worked in the end
    /// must not silence one that did not.
    pub(super) fn relayed(&self, message: &HandledErrorMessage) {
        let code = message.code.as_str();
        if APP_NAP_FAILURE_CODES.contains(&code) {
            self.app.note_app_nap_failure();
        }
        let got_over_it =
            code == VEC_LOAD_FAILURE_CODE && message.late_load.as_deref() == Some("loaded");
        if !lock(&self.relayed).insert((code.to_owned(), got_over_it)) {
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
        let fingerprint = ["retrieval-worker", code, named.unwrap_or("none")]
            .into_iter()
            .chain(got_over_it.then_some(WARNING))
            .map(str::to_owned)
            .collect();
        let details = ReportDetails {
            tags: tags
                .into_iter()
                .filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned())))
                .collect(),
            fingerprint: Some(fingerprint),
            level: level_of(got_over_it),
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
