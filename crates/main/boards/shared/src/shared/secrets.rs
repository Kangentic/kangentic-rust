//! Encrypts what a sign-in saves, with the operating system's own secret store: `auth.ts`.

use std::fmt;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use crate::error::BoardError;
use crate::js::decode_base64;
use crate::outside::SecretStore;
use crate::shared::in_order::OnceFound;

/// What Linux without a secret store starts its encrypted bytes with. Its key is the same everywhere.
const LINUX_HARDCODED_KEY_TAG: &[u8] = b"v10";
/// The text that is encrypted to see which key the store uses.
const PROBE: &str = "kangentic-secure-storage-probe";

/// A secret that was read back.
#[derive(Clone, PartialEq, Eq)]
pub struct DecryptedSecret {
    /// The secret.
    pub plaintext: String,
    /// Whether to save it again, because it could be encrypted better now.
    pub should_rewrite: bool,
}

/// Without the secret.
impl fmt::Debug for DecryptedSecret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DecryptedSecret")
            .field("should_rewrite", &self.should_rewrite)
            .finish_non_exhaustive()
    }
}

/// Encrypts and decrypts secrets. The app has one.
pub struct SecretVault {
    store: Arc<dyn SecretStore>,
    is_linux: bool,
    linux_genuine: OnceFound<bool>,
}

impl SecretVault {
    /// The vault over this computer's secret store.
    #[must_use]
    pub fn new(store: Arc<dyn SecretStore>) -> Self {
        Self::on(store, cfg!(target_os = "linux"))
    }

    fn on(store: Arc<dyn SecretStore>, is_linux: bool) -> Self {
        Self {
            store,
            is_linux,
            linux_genuine: OnceFound::default(),
        }
    }

    /// `isGenuineEncryptionAvailable`: whether an encrypted secret is safe from another program's eyes.
    ///
    /// # Errors
    ///
    /// When the app has not started far enough.
    pub async fn is_genuine_encryption_available(&self) -> Result<bool, BoardError> {
        self.check_ready()?;
        Ok(self.is_genuine().await)
    }

    /// `encryptSecret`: a letter for the kind, `e` for encrypted and `p` for plain, and base64.
    ///
    /// # Errors
    ///
    /// When the app has not started far enough, or the store fails.
    pub async fn encrypt(&self, plaintext: &str) -> Result<String, BoardError> {
        self.check_ready()?;
        if !self.store.is_available().await {
            tracing::warn!("no encryption on this computer, so the secret is saved unencrypted");
            return Ok(format!("p{}", STANDARD.encode(plaintext)));
        }
        if !self.is_genuine().await {
            tracing::warn!(
                "no Linux secret store, so the secret is encrypted with the hardcoded fallback key"
            );
        }
        let encrypted = self.store.encrypt(plaintext).await?;
        Ok(format!("e{}", STANDARD.encode(encrypted)))
    }

    /// `decryptSecret`
    ///
    /// # Errors
    ///
    /// When the text was not written by [`encrypt`](Self::encrypt), or cannot be decrypted here.
    pub async fn decrypt(&self, ciphertext: &str) -> Result<DecryptedSecret, BoardError> {
        self.check_ready()?;
        let mut characters = ciphertext.chars();
        let body = |rest: std::str::Chars<'_>| decode_base64(rest.as_str());
        match characters.next() {
            None => Err(BoardError::Other(
                "decryptSecret called with empty ciphertext".to_owned(),
            )),
            Some('p') => Ok(DecryptedSecret {
                plaintext: String::from_utf8_lossy(&body(characters)).into_owned(),
                should_rewrite: self.is_genuine().await,
            }),
            Some('e') => {
                if !self.store.is_available().await {
                    return Err(BoardError::refusal(
                        "Stored credential is encrypted but safeStorage is unavailable in this session",
                    ));
                }
                let decrypted = self.store.decrypt(&body(characters)).await?;
                Ok(DecryptedSecret {
                    plaintext: decrypted.text,
                    should_rewrite: decrypted.should_re_encrypt,
                })
            }
            Some(sentinel) => Err(BoardError::Other(format!(
                "Unknown credential format sentinel: {sentinel}"
            ))),
        }
    }

    fn check_ready(&self) -> Result<(), BoardError> {
        if self.store.is_ready() {
            Ok(())
        } else {
            Err(BoardError::Other(
                "Board auth helpers require app.whenReady() before use.".to_owned(),
            ))
        }
    }

    async fn is_genuine(&self) -> bool {
        if !self.store.is_available().await {
            return false;
        }
        if !self.is_linux {
            return true;
        }
        let probe = async {
            match self.store.encrypt(PROBE).await {
                Ok(probe) => Some(!probe.starts_with(LINUX_HARDCODED_KEY_TAG)),
                Err(error) => {
                    tracing::warn!(%error, "could not probe the Linux secret store, so it counts as missing");
                    None
                }
            }
        };
        // After a failure the next call asks again.
        self.linux_genuine
            .get_or_find(probe)
            .await
            .copied()
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeSecretStore;
    use std::sync::Mutex;
    use tracing::field::{Field, Visit};
    use tracing::span;

    /// Keeps the message of each line of the log.
    #[derive(Clone, Default)]
    struct LogLines(Arc<Mutex<Vec<String>>>);

    impl Visit for LogLines {
        fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
            if field.name() == "message" {
                self.0.lock().unwrap().push(format!("{value:?}"));
            }
        }
    }

    impl tracing::Subscriber for LogLines {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }

        fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
            span::Id::from_u64(1)
        }

        fn record(&self, _: &span::Id, _: &span::Record<'_>) {}

        fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}

        fn event(&self, event: &tracing::Event<'_>) {
            event.record(&mut self.clone());
        }

        fn enter(&self, _: &span::Id) {}

        fn exit(&self, _: &span::Id) {}
    }

    fn plain(text: &str) -> String {
        format!("p{}", STANDARD.encode(text))
    }

    fn vault(is_linux: bool, tag: &'static str) -> (Arc<FakeSecretStore>, SecretVault) {
        let store = Arc::new(FakeSecretStore::with_tag(tag));
        (store.clone(), SecretVault::on(store, is_linux))
    }

    fn secret(plaintext: &str, should_rewrite: bool) -> DecryptedSecret {
        DecryptedSecret {
            plaintext: plaintext.to_owned(),
            should_rewrite,
        }
    }

    /// These are the cases of `boards-auth.test.ts`.
    #[tokio::test]
    async fn needs_the_app_to_be_ready() {
        let (store, vault) = vault(false, "v11");
        store.set(|state| state.ready = false);
        let errors = [
            vault.encrypt("secret").await.unwrap_err(),
            vault.decrypt(&plain("x")).await.unwrap_err(),
            vault.is_genuine_encryption_available().await.unwrap_err(),
        ];
        for error in errors {
            assert_eq!(
                error.to_string(),
                "Board auth helpers require app.whenReady() before use."
            );
        }
    }

    #[tokio::test]
    async fn writes_and_reads_an_encrypted_secret() {
        let (store, vault) = vault(false, "v11");
        let encrypted = vault.encrypt("ghp_abc123").await.unwrap();
        assert_eq!(encrypted, format!("e{}", STANDARD.encode("v11:ghp_abc123")));
        assert_eq!(
            vault.decrypt(&encrypted).await,
            Ok(secret("ghp_abc123", false))
        );
        store.set(|state| state.should_re_encrypt = true);
        assert_eq!(
            vault.decrypt(&encrypted).await,
            Ok(secret("ghp_abc123", true))
        );
        assert_eq!(store.encrypted(), ["ghp_abc123"]);
        store.set(|state| state.available = false);
        assert_eq!(
            vault.decrypt(&encrypted).await,
            Err(BoardError::refusal(
                "Stored credential is encrypted but safeStorage is unavailable in this session"
            ))
        );
    }

    #[tokio::test]
    async fn writes_a_plain_secret_without_encryption_and_asks_to_rewrite_it_later() {
        let (store, vault) = vault(false, "v11");
        store.set(|state| state.available = false);
        assert_eq!(
            vault.encrypt("fallback-secret").await,
            Ok(plain("fallback-secret"))
        );
        assert_eq!(
            vault.decrypt(&plain("hello")).await,
            Ok(secret("hello", false))
        );
        store.set(|state| state.available = true);
        assert_eq!(
            vault.decrypt(&plain("hello")).await,
            Ok(secret("hello", true))
        );
        assert!(store.encrypted().is_empty());
    }

    #[tokio::test]
    async fn a_secret_that_is_not_really_encrypted_says_so_in_the_log() {
        let log = LogLines::default();
        kangentic_port_fixtures::keep_every_line();
        let _watching = tracing::subscriber::set_default(log.clone());
        let written = || std::mem::take(&mut *log.0.lock().unwrap());

        let (store, vault) = vault(true, "v10");
        vault.encrypt("ghp_abc123").await.unwrap();
        let fallback_key =
            "no Linux secret store, so the secret is encrypted with the hardcoded fallback key";
        assert_eq!(written(), [fallback_key]);
        store.set(|state| state.available = false);
        vault.encrypt("ghp_abc123").await.unwrap();
        let plain_text = "no encryption on this computer, so the secret is saved unencrypted";
        assert_eq!(written(), [plain_text]);
    }

    #[tokio::test]
    async fn refuses_what_it_did_not_write() {
        let (_, vault) = vault(false, "v11");
        for (ciphertext, message) in [
            ("", "decryptSecret called with empty ciphertext"),
            ("xZ2FyYmFnZQ==", "Unknown credential format sentinel: x"),
            ("eZ2FyYmFnZQ==", "invalid ciphertext"),
        ] {
            assert_eq!(
                vault.decrypt(ciphertext).await.unwrap_err().to_string(),
                message
            );
        }
    }

    #[tokio::test]
    async fn knows_a_real_linux_key_from_the_hardcoded_one() {
        for (tag, genuine) in [("v10", false), ("v11", true), ("v12", true)] {
            let (store, linux) = vault(true, tag);
            let both = tokio::join!(
                linux.is_genuine_encryption_available(),
                linux.is_genuine_encryption_available()
            );
            assert_eq!(both, (Ok(genuine), Ok(genuine)), "{tag}");
            assert_eq!(store.encrypted(), [PROBE], "one probe for the whole run");
            assert_eq!(
                linux.decrypt(&plain("hello")).await,
                Ok(secret("hello", genuine))
            );
            let written = linux.encrypt("token").await.unwrap();
            assert_eq!(
                written,
                format!("e{}", STANDARD.encode(format!("{tag}:token")))
            );

            let (store, elsewhere) = vault(false, tag);
            assert_eq!(elsewhere.is_genuine_encryption_available().await, Ok(true));
            assert!(store.encrypted().is_empty());
            store.set(|state| state.available = false);
            assert_eq!(elsewhere.is_genuine_encryption_available().await, Ok(false));
        }
    }

    #[tokio::test]
    async fn probes_again_after_a_probe_that_failed() {
        let (store, vault) = vault(true, "v11");
        store.set(|state| state.fail_next_encrypt = true);
        let both = tokio::join!(
            vault.is_genuine_encryption_available(),
            vault.is_genuine_encryption_available()
        );
        assert_eq!(
            both,
            (Ok(false), Ok(false)),
            "they share the probe that failed"
        );
        assert_eq!(vault.is_genuine_encryption_available().await, Ok(true));
        assert_eq!(vault.is_genuine_encryption_available().await, Ok(true));
        assert_eq!(store.encrypted().len(), 2);
    }

    #[test]
    fn keeps_the_secret_out_of_a_log() {
        assert!(!format!("{:?}", secret("ghp_abc123", true)).contains("ghp_abc123"));
    }
}
