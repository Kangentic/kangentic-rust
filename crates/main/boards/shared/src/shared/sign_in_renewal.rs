//! When a sign-in nobody used is renewed, before the service lets it run out.

use jiff::tz::TimeZone;

use crate::js_date::parse_date;

/// A week, in milliseconds.
pub const SIGN_IN_RENEWAL_AFTER_MS: i64 = 7 * 24 * 60 * 60_000;

/// `isSignInRenewalDue`: whether a sign-in is a week old, or of unknown age. The app writes `saved_at` in
/// UTC.
#[must_use]
pub fn is_sign_in_renewal_due(saved_at: &str, now: i64) -> bool {
    parse_date(saved_at, &TimeZone::UTC)
        .is_none_or(|saved_at| now - saved_at >= SIGN_IN_RENEWAL_AFTER_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_due_as_in_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "sign-in-renewal") {
            let due = is_sign_in_renewal_due(&case.argument::<String>(0), case.argument(1));
            case.assert_returns(&due);
        }
    }
}
