use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_analytics::analytics::caught::Caught;

use super::caught;
use crate::app::Failure;

/// `isAbortError`: what reads the engine's error tells a start that was called off from one that failed by the name.
#[test]
fn a_start_that_was_called_off_keeps_the_name_of_an_abort() {
    let called_off = caught(Failure::from(AbortError));
    assert_eq!(called_off.error().name.as_deref(), Some("AbortError"));
    assert_eq!(called_off.error().message, "This operation was aborted");
}

/// The engine passes an error on as it got it, so what was already reported is not reported again.
#[test]
fn an_error_that_is_caught_already_is_the_same_error() {
    let first = Caught::named("TypeError", "no such column");
    let passed_on = caught(Failure::from(first.clone()));
    assert!(passed_on.is_same(&first));
}
