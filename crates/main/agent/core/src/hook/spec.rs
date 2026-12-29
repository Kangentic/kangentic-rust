//! What a hook's command carries: base64 of JSON, one bare token whatever it holds.

use kangentic_shared_domain::js;

use super::json::{Json, NotJson};

/// `JSON.parse(Buffer.from(encoded, 'base64').toString('utf8'))`
///
/// # Errors
/// When it holds no JSON.
pub(super) fn decode(encoded: &str) -> Result<Json, NotJson> {
    Json::parse(&String::from_utf8_lossy(&js::from_base64(encoded)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_base64_as_node_does() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "hook-base64") {
            case.assert_returns(&js::from_base64(&case.argument::<String>(0)));
        }
    }
}
