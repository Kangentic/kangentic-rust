//! `src/shared/error-reporting/reported-failure-marker.ts`: the mark on an error's text that says it was
//! reported already.

use super::handled_error_copy::CaughtError;
use kangentic_shared_domain::js::trim_end;

pub const REPORTED_FAILURE_MARKER: &str = " (kangentic:reported)";

#[must_use]
pub fn has_reported_failure_marker(text: &str) -> bool {
    trim_end(text).ends_with(REPORTED_FAILURE_MARKER)
}

/// The text before the mark, or all of it when it has none.
#[must_use]
pub fn without_reported_failure_marker(text: &str) -> &str {
    trim_end(text)
        .strip_suffix(REPORTED_FAILURE_MARKER)
        .unwrap_or(text)
}

/// What the user is told of a failed call.
#[must_use]
pub fn rejection_message(error: &CaughtError) -> &str {
    if error.name.is_some() {
        without_reported_failure_marker(&error.message)
    } else {
        &error.message
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn takes_the_mark_off() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "reported-failure-marker") {
            let text: String = case.argument(0);
            let error = |name: Option<&str>| CaughtError {
                name: name.map(str::to_owned),
                message: text.clone(),
                ..CaughtError::default()
            };
            case.assert_returns(&(
                has_reported_failure_marker(&text),
                without_reported_failure_marker(&text),
                rejection_message(&error(Some("Error"))),
                rejection_message(&error(None)),
            ));
        }
    }
}
