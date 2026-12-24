//! `src/shared/error-reporting/benign-renderer-errors.ts`: errors of the original's editor library that
//! change nothing for the user.

/// Each stands anywhere in the error's message.
pub const BENIGN_RENDERER_ERRORS: [&str; 2] = [
    "TextModel got disposed before DiffEditorWidget model got reset",
    "trying to pop an empty stack",
];

/// Takes the error's message, or the text of a thrown value that is no error.
#[must_use]
pub fn is_benign_renderer_error(message: &str) -> bool {
    BENIGN_RENDERER_ERRORS
        .iter()
        .any(|benign| message.contains(benign))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn has_the_same_expressions() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "benign-renderer-error-patterns") {
            case.assert_returns(&BENIGN_RENDERER_ERRORS);
        }
    }

    #[test]
    fn knows_a_benign_error() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "benign-renderer-error") {
            case.assert_returns(&is_benign_renderer_error(&case.argument::<String>(0)));
        }
    }
}
