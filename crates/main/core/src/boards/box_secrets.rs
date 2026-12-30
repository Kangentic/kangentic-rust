//! A secret store for the test container, which has no keychain. It keeps a secret as it is, so it is made only with
//! a [`TestBox`], where every sign-in and every key is made up.

use async_trait::async_trait;
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::outside::{DecryptedText, SecretStore};
use kangentic_run_guard::TestBox;

/// Three bytes that no store of the original begins with.
const MARK: &[u8] = b"box";

/// See the module.
pub struct BoxSecrets(());

impl BoxSecrets {
    pub const fn new(_: TestBox) -> Self {
        Self(())
    }
}

#[async_trait]
impl SecretStore for BoxSecrets {
    fn is_ready(&self) -> bool {
        true
    }

    async fn is_available(&self) -> bool {
        true
    }

    async fn encrypt(&self, text: &str) -> Result<Vec<u8>, BoardError> {
        Ok([MARK, text.as_bytes()].concat())
    }

    async fn decrypt(&self, bytes: &[u8]) -> Result<DecryptedText, BoardError> {
        let text = bytes.strip_prefix(MARK).map(<[u8]>::to_vec);
        let text = text.and_then(|text| String::from_utf8(text).ok());
        let text = text
            .ok_or_else(|| BoardError::Other("the test container did not save this".to_owned()))?;
        Ok(DecryptedText {
            text,
            should_re_encrypt: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_what_the_store_saved_itself_is_read_again() {
        let store = BoxSecrets(());
        let saved = store.encrypt("made up").await.unwrap();
        assert_eq!(store.decrypt(&saved).await.unwrap().text, "made up");
        for strange in [&b"made up"[..], b"box\xFF"] {
            let refused = store.decrypt(strange).await.err().unwrap();
            assert!(matches!(refused, BoardError::Other(_)), "{refused}");
        }
    }
}
