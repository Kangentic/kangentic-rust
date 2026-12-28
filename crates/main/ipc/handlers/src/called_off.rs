//! A start that is called off: how its signal reaches the crates below, and how its error is known.

use std::error::Error;

use kangentic_agent_common::shared::abort_utils::is_abort_error;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::{AbortListener, AbortSignal, AutomationError};
use kangentic_git_worktrees::WorktreeError;
use kangentic_transition_engine::transition_engine::{GroupError, StartError};
use tokio_util::sync::CancellationToken;

/// A signal as a token, for as long as this value is there.
pub(crate) struct TokenOf {
    pub(crate) token: CancellationToken,
    _listener: AbortListener,
}

impl From<&AbortSignal> for TokenOf {
    fn from(signal: &AbortSignal) -> Self {
        let token = CancellationToken::new();
        if signal.is_aborted() {
            token.cancel();
        }
        let stopped = token.clone();
        Self {
            token,
            _listener: signal.on_abort(move || stopped.cancel()),
        }
    }
}

/// `isAbortError`, for the errors of every crate a start goes through.
pub(crate) fn is_abort(error: &(dyn Error + 'static)) -> bool {
    let named = |caught: &Caught| caught.error().name.as_deref() == Some("AbortError");
    is_abort_error(error)
        || error
            .downcast_ref::<WorktreeError>()
            .is_some_and(WorktreeError::is_abort)
        || matches!(error.downcast_ref(), Some(StartError::CalledOff(_)))
        || matches!(error.downcast_ref(), Some(GroupError::Failed(caught)) if named(caught))
        || error.downcast_ref::<Caught>().is_some_and(named)
        || error
            .downcast_ref::<AutomationError>()
            .is_some_and(|error| error.name() == Some("AbortError"))
}

#[cfg(test)]
mod tests {
    use kangentic_agent_common::shared::abort_utils::AbortError;
    use kangentic_automations::AbortController;

    use super::*;

    #[test]
    fn knows_what_was_called_off_from_what_failed() {
        let of_a_group = |name: &str| GroupError::Failed(Caught::named(name, "why"));
        assert!(is_abort(&AbortError));
        assert!(is_abort(&of_a_group("AbortError")));
        assert!(is_abort(&Caught::named("AbortError", "why")));
        assert!(is_abort(&AutomationError::Aborted));
        assert!(!is_abort(&of_a_group("TypeError")));
        assert!(!is_abort(&AutomationError::Permanent(
            "AbortError".to_owned()
        )));
    }

    #[test]
    fn a_token_is_cancelled_with_its_signal() {
        let controller = AbortController::new();
        let early = TokenOf::from(controller.signal());
        assert!(!early.token.is_cancelled());
        controller.abort();
        assert!(early.token.is_cancelled());
        assert!(TokenOf::from(controller.signal()).token.is_cancelled());
    }
}
