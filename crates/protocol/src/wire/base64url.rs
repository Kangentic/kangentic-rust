//! Base64url without padding (RFC 4648 section 5).

use base64::Engine;
use base64::alphabet::URL_SAFE;
use base64::engine::DecodePaddingMode;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};

/// The original never looks at the bits left over after the last whole byte, so neither does this.
const ENGINE: GeneralPurpose = GeneralPurpose::new(
    &URL_SAFE,
    GeneralPurposeConfig::new()
        .with_encode_padding(false)
        .with_decode_padding_mode(DecodePaddingMode::RequireNone)
        .with_decode_allow_trailing_bits(true),
);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Base64UrlError {
    #[error("Invalid base64url length")]
    Length,
    #[error("Invalid base64url character: \"{0}\"")]
    Character(char),
}

#[must_use]
pub fn base64_url_encode(bytes: &[u8]) -> String {
    ENGINE.encode(bytes)
}

/// Decodes `encoded`, and refuses padding, white space and anything else outside the alphabet.
///
/// # Errors
/// When one character is left over, which no encoding produces, or a character is not in the alphabet.
pub fn base64_url_decode(encoded: &str) -> Result<Vec<u8>, Base64UrlError> {
    // The original counts UTF-16 units, and checks the length first. It decides which error a text
    // outside ASCII gets.
    if encoded.encode_utf16().count() % 4 == 1 {
        return Err(Base64UrlError::Length);
    }
    let outside =
        |character: &char| !(character.is_ascii_alphanumeric() || matches!(character, '-' | '_'));
    if let Some(character) = encoded.chars().find(outside) {
        return Err(Base64UrlError::Character(character));
    }
    ENGINE.decode(encoded).map_err(|_| Base64UrlError::Length)
}
