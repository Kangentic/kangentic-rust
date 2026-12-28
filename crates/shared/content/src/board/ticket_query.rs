//! `src/shared/board/ticket-query.ts`: a search for `#529`.

use kangentic_shared_types::Number;

use crate::js::trim;

/// The digits of a query that is only a ticket number.
#[must_use]
pub fn parse_ticket_query(query: &str) -> Option<&str> {
    trim(query)
        .strip_prefix('#')
        .filter(|digits| !digits.is_empty() && digits.bytes().all(|digit| digit.is_ascii_digit()))
}

#[must_use]
pub fn matches_ticket_prefix(display_id: Number, digits: &str) -> bool {
    display_id.to_string().starts_with(digits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn reads_a_ticket_number() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "ticket-query") {
            case.assert_returns(&parse_ticket_query(&case.argument::<String>(0)));
        }
    }

    #[test]
    fn matches_the_start_of_a_ticket_number() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "ticket-prefix") {
            case.assert_returns(&matches_ticket_prefix(
                case.argument(0),
                &case.argument::<String>(1),
            ));
        }
    }
}
