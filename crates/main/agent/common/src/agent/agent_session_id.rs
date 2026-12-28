//! `agent-session-id.ts`

/// Whether it looks like an agent's own session id, and is safe as an argument and as a file's name:
/// `PLAUSIBLE_AGENT_SESSION_ID.test(id)`.
#[must_use]
pub fn is_plausible_agent_session_id(id: &str) -> bool {
    let is_inside = |byte: u8| byte.is_ascii_alphanumeric() || b"._-".contains(&byte);
    (8..=128).contains(&id.len())
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && id.bytes().all(is_inside)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn knows_an_id_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "agent-session-id") {
            case.assert_returns(&is_plausible_agent_session_id(&case.argument::<String>(0)));
        }
    }
}
