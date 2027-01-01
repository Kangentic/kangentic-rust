//! What a run says went wrong, and which types of automation a user can add.

use std::rc::Rc;

use kangentic_agent_common::shared::abort_utils::is_abort_error;
use kangentic_shared_types::{AutomationConfig, AutomationType};

use crate::adapters::registry::AutomationRegistry;
use crate::adapters::{LegacySpawnAgentAdapter, NotifyAdapter};
use crate::runner::abort::AbortReason;
use crate::runner::errors::{AutomationError, database_not_open, thrown};
use crate::turn_end::{RecapKind, RecapTurns};

#[test]
fn each_failure_of_an_automation_has_the_name_the_original_gave_it() {
    let text = || "no".to_owned();
    let cases = [
        (
            AutomationError::retryable(text()),
            Some("AutomationRetryableError"),
        ),
        (
            AutomationError::Permanent(text()),
            Some("AutomationPermanentError"),
        ),
        (
            AutomationError::Timeout(text()),
            Some("AutomationTimeoutError"),
        ),
        (AutomationError::Superseded, Some("AbortError")),
        (AutomationError::Aborted, Some("AbortError")),
        (AutomationError::Other(text()), Some("Error")),
        // A thrown text is no error, so it has no name.
        (AutomationError::Thrown(text()), None),
    ];
    for (error, name) in cases {
        assert_eq!(error.name(), name, "{error:?}");
    }
}

#[test]
fn work_that_was_called_off_throws_what_it_was_called_off_with() {
    let unspecified = thrown(AbortReason::Unspecified);
    assert!(is_abort_error(&*unspecified));
    let told = thrown(AbortReason::Text("the card moved".into()));
    assert_eq!(told.to_string(), "the card moved");
    assert_eq!(
        database_not_open().to_string(),
        "The project's database is not open."
    );
}

#[test]
fn a_type_of_an_older_board_cannot_be_added_and_no_other_than_a_message_owes_a_prompt() {
    let mut registry = AutomationRegistry::new();
    registry.register(Rc::new(NotifyAdapter)).unwrap();
    registry.register(Rc::new(LegacySpawnAgentAdapter)).unwrap();
    let stable: Vec<AutomationType> = registry.stable().map(|adapter| adapter.id()).collect();
    assert_eq!(stable, [AutomationType::Notify]);
    for adapter in registry.list() {
        assert!(
            adapter
                .pending_prompt(&AutomationConfig::default())
                .is_none()
        );
    }
}

/// The wait for a time that can no longer come must not count as that time having passed.
#[test]
fn a_wait_whose_timers_are_gone_never_ends() {
    use futures_util::FutureExt as _;
    let bench = super::bench::Bench::new();
    let wait = crate::runner::started::sleep(&bench.timers, 1.0);
    drop(bench);
    assert!(wait.now_or_never().is_none());
}

/// While the agent waits for the user, nothing that waits for its recap goes ahead of the answer.
#[test]
fn a_paused_recap_wait_is_not_given_up_when_its_time_is_over() {
    use futures_util::FutureExt as _;
    let bench = super::bench::Bench::new();
    let recaps = RecapTurns::new(bench.timers.clone());
    recaps.mark("session", RecapKind::Return);
    recaps.pause_wait("session");
    let mut ended = recaps.ended("session", 1_000.0);
    bench.tick(60_000.0);
    assert!((&mut ended).now_or_never().is_none());
}
