//! The proof that the program that asked for a sign-in is the one that finishes it (RFC 7636).

use std::fmt;

use sha2::{Digest as _, Sha256};

use crate::error::BoardError;
use crate::js::encode_base64_url;
use crate::outside::random_bytes;

/// A secret, and what may be shown of it before it is used.
#[derive(Clone, PartialEq, Eq)]
pub struct PkcePair {
    /// The secret, sent with the code at the end.
    pub verifier: String,
    /// Its hash, sent at the start.
    pub challenge: String,
}

/// Without the secret.
impl fmt::Debug for PkcePair {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PkcePair")
            .field("challenge", &self.challenge)
            .finish_non_exhaustive()
    }
}

/// `createPkcePair`
///
/// # Errors
///
/// When the operating system has no random bytes.
pub fn create_pkce_pair() -> Result<PkcePair, BoardError> {
    Ok(pair_from(random_bytes()?))
}

fn pair_from(bytes: [u8; 32]) -> PkcePair {
    let verifier = encode_base64_url(&bytes);
    let challenge = encode_base64_url(&Sha256::digest(&verifier));
    PkcePair {
        verifier,
        challenge,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn makes_the_pair_as_the_original_does() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "pkce-pair") {
            // The recorder counts its random bytes up from 1.
            let mut bytes = [0; 32];
            bytes[31] = 1;
            let PkcePair {
                verifier,
                challenge,
            } = pair_from(bytes);
            case.assert_returns(&json!({ "verifier": verifier, "challenge": challenge }));
        }
        assert_ne!(create_pkce_pair().unwrap(), create_pkce_pair().unwrap());
    }

    #[test]
    fn keeps_the_secret_out_of_a_log() {
        let pair = pair_from([7; 32]);
        assert!(!format!("{pair:?}").contains(&pair.verifier));
    }
}
