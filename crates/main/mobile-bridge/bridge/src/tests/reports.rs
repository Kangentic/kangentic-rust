//! What the phone link reports when an answer to a phone cannot be made.

use std::rc::Rc;
use std::sync::{Arc, Mutex};

use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_mobile_bridge_relay::transport::relay_client::{
    RelayClientError, RelayDialCause, RelayDialError,
};

use crate::report::{HandlerReports, MobileBridgeReporter, PhoneReports, caught_error};
use crate::testing::PlainFacts;

type Tags = Vec<(String, String)>;

/// The name and the tags of each report that left.
#[derive(Default)]
struct Left(Mutex<Vec<(Option<String>, Tags)>>);

impl ErrorReports for Left {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        let tags = details
            .tags
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()));
        let left = (error.error().name.clone(), tags.collect());
        self.0.lock().unwrap().push(left);
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

#[test]
fn a_handlers_failure_leaves_once_with_the_place_it_happened() {
    let left = Arc::new(Left::default());
    let reports = HandlerReports {
        reporter: Arc::new(MobileBridgeReporter::new(left.clone())),
        facts: Rc::new(PlainFacts),
    };
    let error = Caught::named("TypeError", "secret text");
    reports.failed(&error, &[("area", "read_board")]);
    reports.failed(&error, &[("area", "read_board")]);
    reports.failed(
        &Caught::named("RangeError", "secret text"),
        &[("area", "read_diff")],
    );
    let left = left.0.lock().unwrap();
    assert_eq!(left.len(), 2);
    let expected = [("TypeError", "read_board"), ("RangeError", "read_diff")];
    for (report, (name, area)) in left.iter().zip(expected) {
        assert_eq!(report.0.as_deref(), Some(name));
        assert!(report.1.contains(&("area".to_owned(), area.to_owned())));
        let source = ("source".to_owned(), "mobile_bridge".to_owned());
        assert!(report.1.contains(&source));
    }
}

/// The names are what tells these failures apart where they arrive.
#[test]
fn a_failure_of_the_relay_keeps_the_name_the_original_throws() {
    let name = |error: &(dyn std::error::Error + 'static)| {
        caught_error(error, &PlainFacts)
            .error()
            .name
            .clone()
            .unwrap()
    };
    let dial = RelayDialError {
        dial_cause: RelayDialCause::Aborted { stack: None },
    };
    assert_eq!(name(&dial), "RelayDialError");
    let address = url::Url::parse("no address").unwrap_err();
    assert_eq!(name(&RelayClientError::InvalidUrl(address)), "TypeError");
}
