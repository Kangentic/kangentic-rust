//! What a hook's command carries: base64 of JSON, one bare token whatever it holds.

use super::json::{Json, NotJson};

/// `Buffer.from(text, 'base64')`: both alphabets, everything else skipped, and `=` ends it.
fn decode_base64(text: &str) -> Vec<u8> {
    let sextets = text
        .bytes()
        .take_while(|byte| *byte != b'=')
        .filter_map(|byte| match byte {
            b'A'..=b'Z' => Some(byte - b'A'),
            b'a'..=b'z' => Some(byte - b'a' + 26),
            b'0'..=b'9' => Some(byte - b'0' + 52),
            b'+' | b'-' => Some(62),
            b'/' | b'_' => Some(63),
            _ => None,
        });
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    let (mut held, mut bits) = (0_u32, 0);
    for sextet in sextets {
        held = (held << 6) | u32::from(sextet);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push(u8::try_from((held >> bits) & 0xff).unwrap_or_default());
        }
    }
    bytes
}

/// `JSON.parse(Buffer.from(encoded, 'base64').toString('utf8'))`
///
/// # Errors
/// When it holds no JSON.
pub(super) fn decode(encoded: &str) -> Result<Json, NotJson> {
    Json::parse(&String::from_utf8_lossy(&decode_base64(encoded)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_base64_as_node_does() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "hook-base64") {
            case.assert_returns(&decode_base64(&case.argument::<String>(0)));
        }
    }
}
