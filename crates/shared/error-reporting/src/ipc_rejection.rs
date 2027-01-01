//! `src/shared/error-reporting/ipc-rejection.ts`: a failed call the main process has reported already.

use kangentic_shared_domain::js::Pattern;

/// The text Electron puts before a handler's own error. The two endings left out are failures only the
/// caller sees.
pub(crate) static IPC_REJECTION_DUPLICATE: Pattern = Pattern::new(
    r"^Error invoking remote method '[^']*': (?!Error: (?:No handler registered for |An object could not be cloned))",
);

/// Whether the main process reported this failure. The original also hands `IPC_REJECTION_DUPLICATE_PATTERN`
/// itself to its reporting library. Ask this instead.
#[must_use]
pub fn is_ipc_rejection_main_saw(message: &str) -> bool {
    IPC_REJECTION_DUPLICATE.matches(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn has_the_same_expression() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "ipc-rejection-pattern") {
            case.assert_returns(&IPC_REJECTION_DUPLICATE.source());
        }
    }

    #[test]
    fn knows_a_rejection_main_reported() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "ipc-rejection") {
            case.assert_returns(&is_ipc_rejection_main_saw(&case.argument::<String>(0)));
        }
    }
}
