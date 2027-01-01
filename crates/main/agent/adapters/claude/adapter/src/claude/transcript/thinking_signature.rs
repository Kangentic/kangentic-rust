//! `thinking-signature.ts`: a thinking block can hold narration, which Claude Code shows as text. Only the block's
//! signature says so, a Protocol Buffers message in base64.

use std::sync::atomic::{AtomicBool, Ordering};

use base64::Engine;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use kangentic_shared_domain::js;
use serde_json::Value;

const SIGNATURE_PAYLOAD_FIELD: f64 = 2.0;
const PAYLOAD_METADATA_FIELD: f64 = 1.0;
const METADATA_BLOCK_KIND_FIELD: f64 = 8.0;
const NARRATION_BLOCK_KIND: &str = "narration";
const MAX_VARINT_BYTES: usize = 10;

/// `atob`, once its spaces and its padding are gone.
pub(in crate::claude) const FORGIVING: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_allow_trailing_bits(true)
        .with_decode_padding_mode(DecodePaddingMode::RequireNone),
);

/// `atob(text)`, or `None` where it throws.
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut compact: String = text
        .chars()
        .filter(|character| !matches!(character, ' ' | '\t' | '\n' | '\x0C' | '\r'))
        .collect();
    if compact.len().is_multiple_of(4) {
        let padding = compact
            .bytes()
            .rev()
            .take(2)
            .take_while(|byte| *byte == b'=');
        compact.truncate(compact.len() - padding.count());
    }
    FORGIVING.decode(compact).ok()
}

/// The number at the start of the bytes, and the bytes after it. JavaScript holds the number in an `f64`, so a
/// very long one rounds.
fn read_varint(bytes: &[u8]) -> Option<(f64, &[u8])> {
    let mut value = 0.0;
    let mut multiplier = 1.0;
    for (index, byte) in bytes.iter().take(MAX_VARINT_BYTES).enumerate() {
        value += f64::from(byte & 0x7f) * multiplier;
        if byte & 0x80 == 0 {
            return Some((value, &bytes[index + 1..]));
        }
        multiplier *= 128.0;
    }
    None
}

/// What the last field with this number holds. `None` also when any field of the message is broken.
fn read_length_delimited_field(bytes: &[u8], field_number: f64) -> Option<&[u8]> {
    let mut found = None;
    let mut rest = bytes;
    while !rest.is_empty() {
        let (tag, after_tag) = read_varint(rest)?;
        let wire_type = tag % 8.0;
        rest = if wire_type == 0.0 {
            read_varint(after_tag)?.1
        } else if wire_type == 1.0 {
            after_tag.get(8..)?
        } else if wire_type == 2.0 {
            let (length, after_length) = read_varint(after_tag)?;
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a whole number that is not negative, and one past the end stays past it"
            )]
            let (field, after_field) = after_length.split_at_checked(length as usize)?;
            if (tag / 8.0).floor() == field_number {
                found = Some(field);
            }
            after_field
        } else if wire_type == 5.0 {
            after_tag.get(4..)?
        } else {
            return None;
        };
    }
    found
}

/// The kind of block a signature is for, such as `thinking` or `narration`.
#[must_use]
pub fn decode_thinking_signature_kind(signature: &str) -> Option<String> {
    let bytes = decode_base64(signature)?;
    let payload = read_length_delimited_field(&bytes, SIGNATURE_PAYLOAD_FIELD)?;
    let metadata = read_length_delimited_field(payload, PAYLOAD_METADATA_FIELD)?;
    let kind = read_length_delimited_field(metadata, METADATA_BLOCK_KIND_FIELD)?;
    let kind = String::from_utf8_lossy(kind);
    Some(kind.strip_prefix('\u{feff}').unwrap_or(&kind).to_owned())
}

/// Whether the block with this signature is narration.
#[must_use]
pub fn is_narration_signature(signature: Option<&Value>) -> bool {
    is_narration(signature.and_then(Value::as_str))
}

pub(in crate::claude) fn is_narration(signature: Option<&str>) -> bool {
    signature
        .and_then(decode_thinking_signature_kind)
        .as_deref()
        == Some(NARRATION_BLOCK_KIND)
}

/// Says once in the log that a thinking block has a text and is no narration.
#[derive(Debug, Default)]
pub struct UnrecognizedThinkingReport {
    is_reported: AtomicBool,
}

impl UnrecognizedThinkingReport {
    /// `reportUnrecognizedTextThinking(signature)`
    pub fn report(&self, signature: Option<&str>) {
        if let Some(warning) = self.warning(signature) {
            tracing::warn!("{warning}");
        }
    }

    /// The line for the log, the first time.
    fn warning(&self, signature: Option<&str>) -> Option<String> {
        if self.is_reported.swap(true, Ordering::Relaxed) {
            return None;
        }
        let kind = signature
            .and_then(decode_thinking_signature_kind)
            .unwrap_or_else(|| "undecodable".to_owned());
        let length = signature.map_or(0, js::length);
        Some(format!(
            "[claude-transcript] A thinking block carries text but its signature is not narration \
             (kind: {kind}, signature length: {length}). It is kept as thinking, so the board trail will not \
             show it. On a current Claude model, this means Claude Code changed its signature format."
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warns_once() {
        let report = UnrecognizedThinkingReport::default();
        let warning = report.warning(None).unwrap();
        assert!(
            warning
                .contains("(kind: undecodable, signature length: 0). It is kept as thinking, so")
        );
        assert_eq!(report.warning(Some("sig")), None);
    }
}
