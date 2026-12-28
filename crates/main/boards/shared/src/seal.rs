//! The website's side of a sign-in, for the tests.

use aes_gcm::aead::{Aead as _, KeyInit as _};
use aes_gcm::{Aes256Gcm, Nonce};
use hkdf::Hkdf;
use p256::elliptic_curve::Generate as _;
use p256::{PublicKey, SecretKey};
use serde_json::Value;
use sha2::Sha256;

use crate::js::encode_base64_url;
use crate::outside::random_bytes;
use crate::shared::sealed_token::{IV_BYTES, decode_base64_url};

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
