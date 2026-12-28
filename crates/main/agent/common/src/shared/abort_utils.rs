//! `abort-utils.ts`

use std::error::Error;

/// Work that was called off before it ended. The original gets a `DOMException` named `AbortError`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, thiserror::Error)]
#[error("This operation was aborted")]
pub struct AbortError;

/// `isAbortError(error)`. The error itself has to be one: an error that only wraps one is not.
#[must_use]
pub fn is_abort_error(error: &(dyn Error + 'static)) -> bool {
    error.is::<AbortError>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_only_the_abort_error_itself() {
        assert!(is_abort_error(&AbortError));
        assert!(!is_abort_error(&std::io::Error::other("AbortError")));
        assert!(!is_abort_error(&std::io::Error::other(AbortError)));
    }
}
