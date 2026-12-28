//! `session-id.ts`

/// `isKiloSessionId(value)`: `ses_` and 8 to 64 letters and digits.
#[must_use]
pub fn is_kilo_session_id(text: &str) -> bool {
    text.strip_prefix("ses_").is_some_and(|id| {
        (8..=64).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
    })
}
