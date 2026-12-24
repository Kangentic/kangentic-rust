//! Takes a token from the website's sign-in page, encrypted so that only this attempt can read it.
//!
//! The browser carries the token in an address, which ends up in its history. So the page encrypts it for a
//! key the app made for this one sign-in: a P-256 key exchange, HKDF with SHA-256, and AES-256-GCM.

use std::fmt;

use aes_gcm::aead::{Aead as _, KeyInit as _};
use aes_gcm::{Aes256Gcm, Nonce};
use hkdf::Hkdf;
use kangentic_shared_types::Secret;
use p256::elliptic_curve::Generate as _;
use p256::elliptic_curve::subtle::ConstantTimeEq as _;
use p256::{PublicKey, SecretKey};
use serde::Serialize;
use sha2::Sha256;

use super::loopback_sign_in::CallbackQuery;
use crate::error::{BoardError, DefectKind};
use crate::js::{decode_base64, encode_base64_url};
use crate::outside::random_bytes;

/// What a Jira token is sealed for.
pub const JIRA_SEAL_INFO: &str = "kangentic-jira-oauth-v1";
/// What a Trello token is sealed for.
pub const TRELLO_SEAL_INFO: &str = "kangentic-trello-oauth-v1";
/// What a Bitbucket token is sealed for.
pub const BITBUCKET_SEAL_INFO: &str = "kangentic-bitbucket-oauth-v1";
/// The lowest port the website sends a browser back to.
pub const LOWEST_SERVICE_PORT: u16 = 1024;

const PUBLIC_KEY_BYTES: usize = 65;
const IV_BYTES: usize = 12;
const TAG_BYTES: usize = 16;

/// A payload that is not for this attempt, or was changed on the way.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct SealedPayloadError(&'static str);

/// `decodeBase64Url`: the bytes, or `None` for a text with anything else in it.
#[must_use]
pub fn decode_base64_url(text: &str) -> Option<Vec<u8>> {
    let body = text
        .strip_suffix("==")
        .or_else(|| text.strip_suffix('='))
        .unwrap_or(text);
    let is_encoded = !body.is_empty()
        && body
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
    (is_encoded && body.len() % 4 != 1).then(|| decode_base64(body))
}

/// The key and the number of one sign-in.
pub struct SealedSignInKeys {
    secret: SecretKey,
    nonce_bytes: [u8; 32],
    nonce: String,
}

/// Without the key.
impl fmt::Debug for SealedSignInKeys {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("SealedSignInKeys").finish_non_exhaustive()
    }
}

/// What the website gets, in this order.
#[derive(Serialize)]
struct State<'keys> {
    port: u16,
    #[serde(rename = "pub")]
    public_key: String,
    nonce: &'keys str,
}

impl SealedSignInKeys {
    /// `createSealedSignInKeys`
    ///
    /// # Errors
    ///
    /// When the operating system has no random bytes.
    pub fn create() -> Result<Self, BoardError> {
        let secret = SecretKey::try_generate().map_err(|error| BoardError::Other(error.to_string()))?;
        Ok(Self::from_parts(secret, random_bytes()?))
    }

    fn from_parts(secret: SecretKey, nonce_bytes: [u8; 32]) -> Self {
        Self {
            secret,
            nonce_bytes,
            nonce: encode_base64_url(&nonce_bytes),
        }
    }

    /// The number of this attempt.
    #[must_use]
    pub fn nonce(&self) -> &str {
        &self.nonce
    }

    /// What the website needs to answer this attempt on `port`.
    ///
    /// # Errors
    ///
    /// When the website would not send a browser to this port.
    pub fn state_for(&self, port: u16) -> Result<String, BoardError> {
        if port < LOWEST_SERVICE_PORT {
            return Err(BoardError::Defect {
                kind: DefectKind::Range,
                message: "loopback port out of range".to_owned(),
            });
        }
        // With 87 characters for the key and 43 for the number it stays far below the website's limit of
        // 1,024, which the original checks.
        let state = State {
            port,
            public_key: encode_base64_url(&self.secret.public_key().to_sec1_bytes()),
            nonce: &self.nonce,
        };
        let state = serde_json::to_vec(&state).map_err(|error| BoardError::Other(error.to_string()))?;
        Ok(encode_base64_url(&state))
    }

    /// Whether an answer names this attempt. It takes as long for a near miss as for a far one.
    #[must_use]
    pub fn nonce_matches(&self, received: Option<&str>) -> bool {
        received.is_some_and(|received| self.nonce.as_bytes().ct_eq(received.as_bytes()).into())
    }

    /// Opens what the website sealed for this attempt and this service.
    ///
    /// # Errors
    ///
    /// When it was sealed for another attempt or service, or changed.
    pub fn open(&self, payload: &str, info: &str) -> Result<Secret, SealedPayloadError> {
        let bytes = decode_base64_url(payload)
            .filter(|bytes| bytes.len() >= PUBLIC_KEY_BYTES + IV_BYTES + TAG_BYTES)
            .ok_or(SealedPayloadError("sealed payload is not well formed"))?;
        let (their_key, rest) = bytes.split_at(PUBLIC_KEY_BYTES);
        let (iv, sealed) = rest.split_at(IV_BYTES);
        self.decrypt(their_key, iv, sealed, info)
            .map(|plaintext| Secret(String::from_utf8_lossy(&plaintext).into_owned()))
            .ok_or(SealedPayloadError("sealed payload did not open"))
    }

    fn decrypt(&self, their_key: &[u8], iv: &[u8], sealed: &[u8], info: &str) -> Option<Vec<u8>> {
        let their_key = PublicKey::from_sec1_bytes(their_key).ok()?;
        let shared = self.secret.diffie_hellman(&their_key);
        let mut key = [0; 32];
        Hkdf::<Sha256>::new(Some(&self.nonce_bytes), shared.raw_secret_bytes())
            .expand(info.as_bytes(), &mut key)
            .ok()?;
        let cipher = Aes256Gcm::new_from_slice(&key).ok()?;
        cipher.decrypt(&Nonce::try_from(iv).ok()?, sealed).ok()
    }
}

/// What the browser brought back.
#[derive(Debug, Clone, PartialEq)]
pub enum SealedCallback {
    /// It is not for this attempt.
    Ignore,
    /// The website or the service said no.
    Error {
        /// Why, as a code.
        code: String,
        /// Why, in words.
        description: Option<String>,
    },
    /// It is for this attempt and cannot be read.
    Unopened,
    /// The token's text.
    Opened(Secret),
}

/// `readSealedCallback`
#[must_use]
pub fn read_sealed_callback(
    query: &CallbackQuery,
    keys: &SealedSignInKeys,
    info: &str,
    log_prefix: &str,
) -> SealedCallback {
    if !keys.nonce_matches(query.get("nonce")) {
        return SealedCallback::Ignore;
    }
    if let Some(code) = query.get("error") {
        return SealedCallback::Error {
            code: code.to_owned(),
            description: query.get("error_description").map(str::to_owned),
        };
    }
    let Some(payload) = query.get("payload").filter(|payload| !payload.is_empty()) else {
        return SealedCallback::Unopened;
    };
    match keys.open(payload, info) {
        Ok(plaintext) => SealedCallback::Opened(plaintext),
        Err(error) => {
            tracing::warn!(%error, "{log_prefix} the sealed payload did not open");
            SealedCallback::Unopened
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde_json::{Value, json};

    /// What the website does with a state: `helpers/kangentic-token-service.ts`.
    pub(crate) fn seal(plaintext: &str, state: &str, info: &str) -> String {
        let state: Value = serde_json::from_slice(&decode_base64_url(state).unwrap()).unwrap();
        let bytes = |key: &str| decode_base64_url(state[key].as_str().unwrap()).unwrap();
        let ours = SecretKey::try_generate().unwrap();
        let shared = ours.diffie_hellman(&PublicKey::from_sec1_bytes(&bytes("pub")).unwrap());
        let mut key = [0; 32];
        Hkdf::<Sha256>::new(Some(&bytes("nonce")), shared.raw_secret_bytes())
            .expand(info.as_bytes(), &mut key)
            .unwrap();
        let iv: [u8; IV_BYTES] = random_bytes().unwrap();
        let sealed = Aes256Gcm::new_from_slice(&key)
            .unwrap()
            .encrypt(&Nonce::from(iv), plaintext.as_bytes())
            .unwrap();
        encode_base64_url(&[&ours.public_key().to_sec1_bytes()[..], &iv, &sealed].concat())
    }

    /// Payloads Node sealed for a known key, the good and the bad.
    #[test]
    fn opens_what_the_original_opens() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "sealed-payloads") {
            let text = |index| case.argument::<String>(index);
            let secret = SecretKey::from_slice(&decode_base64_url(&text(0)).unwrap()).unwrap();
            let nonce = decode_base64_url(&text(1)).unwrap().try_into().unwrap();
            let keys = SealedSignInKeys::from_parts(secret, nonce);
            let opened = keys.open(&text(2), &text(3)).ok().map(|secret| secret.0);
            case.assert_returns(&opened);
        }
    }

    #[test]
    fn builds_the_state_as_the_original_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "sealed-state") {
            let bytes = |index| decode_base64_url(&case.argument::<String>(index)).unwrap();
            let secret = SecretKey::from_slice(&bytes(0)).unwrap();
            let keys = SealedSignInKeys::from_parts(secret, bytes(1).try_into().unwrap());
            case.assert_result(&keys.state_for(case.argument(2)));
        }
    }

    #[test]
    fn decodes_base64url_as_the_original_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "base64url") {
            case.assert_returns(&decode_base64_url(&case.argument::<String>(0)));
        }
    }

    #[test]
    fn a_payload_opens_only_for_its_own_attempt_and_service() {
        let (mine, other) = (
            SealedSignInKeys::create().unwrap(),
            SealedSignInKeys::create().unwrap(),
        );
        let state = mine.state_for(50_001).unwrap();
        assert_ne!(state, other.state_for(50_001).unwrap());
        let payload = seal("tokens", &state, JIRA_SEAL_INFO);
        assert_eq!(
            mine.open(&payload, JIRA_SEAL_INFO),
            Ok(Secret("tokens".to_owned()))
        );
        assert!(mine.open(&payload, TRELLO_SEAL_INFO).is_err());
        assert!(other.open(&payload, JIRA_SEAL_INFO).is_err());
        let mut changed = decode_base64_url(&payload).unwrap();
        changed[PUBLIC_KEY_BYTES + IV_BYTES + 3] ^= 1;
        assert!(mine.open(&encode_base64_url(&changed), JIRA_SEAL_INFO).is_err());
    }

    #[test]
    fn reads_what_the_browser_brings_back() {
        let keys = SealedSignInKeys::create().unwrap();
        let payload = seal("tokens", &keys.state_for(50_001).unwrap(), JIRA_SEAL_INFO);
        let read = |parts: &[(&str, &str)]| {
            let query = CallbackQuery::from_pairs(parts);
            read_sealed_callback(&query, &keys, JIRA_SEAL_INFO, "[test]")
        };
        let nonce = ("nonce", keys.nonce());
        assert_eq!(
            read(&[nonce, ("payload", &payload)]),
            SealedCallback::Opened(Secret("tokens".to_owned()))
        );
        assert_eq!(read(&[nonce, ("payload", "AAAA")]), SealedCallback::Unopened);
        assert_eq!(read(&[nonce, ("payload", "")]), SealedCallback::Unopened);
        assert_eq!(read(&[nonce]), SealedCallback::Unopened);
        for parts in [
            &[("payload", payload.as_str())][..],
            &[("nonce", "")],
            &[("nonce", &format!("{}x", keys.nonce()))],
        ] {
            assert_eq!(read(parts), SealedCallback::Ignore);
        }
        let refused = [
            nonce,
            ("error", "access_denied"),
            ("error_description", "No"),
            ("payload", &payload),
        ];
        let expected = SealedCallback::Error {
            code: "access_denied".to_owned(),
            description: Some("No".to_owned()),
        };
        assert_eq!(read(&refused), expected);
    }

    #[test]
    fn keeps_the_key_and_the_token_out_of_a_log() {
        let secret = SecretKey::from_slice(&[7; 32]).unwrap();
        let keys = SealedSignInKeys::from_parts(secret, [9; 32]);
        assert_eq!(format!("{keys:?}"), "SealedSignInKeys { .. }");
        let opened = SealedCallback::Opened(Secret("the-token".to_owned()));
        assert!(!format!("{opened:?}").contains("the-token"));
        assert_eq!(json!({ "nonce": keys.nonce() })["nonce"], keys.nonce());
    }
}
