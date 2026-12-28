//! What a board says when its sign-in is missing or no longer good.

use kangentic_i18n::{Text, text};

/// `notConnectedMessage`
#[must_use]
pub fn not_connected_message(service: &str) -> Text {
    text!("Not connected to {service}.", service = service)
}

/// `rejectedTokenMessage`
#[must_use]
pub fn rejected_token_message(service: &str) -> Text {
    text!("{service} rejected the saved token.", service = service)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_i18n::Locale;

    /// From `board-connect-message-language.test.ts`: the text follows the app's language.
    #[test]
    fn names_the_service_in_any_language() {
        assert_eq!(
            not_connected_message("Linear").english(),
            "Not connected to Linear."
        );
        assert_eq!(
            rejected_token_message("Jira").english(),
            "Jira rejected the saved token."
        );
        let german = not_connected_message("Linear").in_language(Locale::De);
        assert!(
            german.contains("Linear") && german != "Not connected to Linear.",
            "{german}"
        );
    }
}
