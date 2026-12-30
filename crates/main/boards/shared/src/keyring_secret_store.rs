//! Electron's `safeStorage` on macOS and Linux, so that each app reads what the other saved.
//!
//! The system's keyring has a password under the app's name. A secret is a tag of three bytes, and the text encrypted
//! with AES-128-CBC under a key made from the password. An empty text is an empty secret. Linux without a keyring
//! uses a password that everybody knows, and another tag, by which `secrets.rs` tells such a secret.

use std::sync::Arc;

use aes::Aes128;
use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockModeDecrypt as _, BlockModeEncrypt as _, KeyIvInit as _};
use sha1::Sha1;
use tokio::sync::OnceCell;

use crate::error::BoardError;
use crate::outside::{DecryptedText, SecretStore, random_bytes};

type Key = [u8; 16];

const SALT: &[u8] = b"saltysalt";
/// The same for every secret, as in Chromium.
const FIRST_BLOCK: [u8; 16] = [b' '; 16];
const KNOWN_TAG: &[u8] = b"v10";
const KNOWN_PASSWORD: &str = "peanuts";

/// The app's password in the system's keyring.
#[async_trait]
pub trait Keyring: Send + Sync {
    /// The password. The first use makes one.
    ///
    /// # Errors
    ///
    /// When there is no keyring, or it does not let the app in.
    async fn password(&self) -> Result<String, BoardError>;
}

/// What differs between the two systems.
struct Kind {
    tag: &'static [u8],
    rounds: u32,
    /// Whether a secret is saved without a keyring, under the password that everybody knows.
    has_known_password: bool,
}

const MACOS: Kind = Kind {
    tag: b"v10",
    rounds: 1003,
    has_known_password: false,
};
const LINUX: Kind = Kind {
    tag: b"v11",
    rounds: 1,
    has_known_password: true,
};

/// The secrets of this person on macOS or Linux.
pub struct KeyringSecretStore {
    keyring: Arc<dyn Keyring>,
    kind: Kind,
    /// None is a Linux without a keyring. It stays so until the app starts again, as in Electron.
    key: OnceCell<Option<Key>>,
}

impl KeyringSecretStore {
    /// The store whose password is in this keyring.
    #[must_use]
    pub fn new(keyring: Arc<dyn Keyring>) -> Self {
        Self::on(
            keyring,
            if cfg!(target_os = "macos") {
                MACOS
            } else {
                LINUX
            },
        )
    }

    fn on(keyring: Arc<dyn Keyring>, kind: Kind) -> Self {
        Self {
            keyring,
            kind,
            key: OnceCell::new(),
        }
    }

    async fn key(&self) -> Result<Option<Key>, BoardError> {
        let load = async || match self.keyring.password().await {
            Ok(password) => Ok(Some(key_of(&password, self.kind.rounds))),
            Err(error) if self.kind.has_known_password => {
                tracing::warn!(%error, "no keyring for the saved secrets");
                Ok(None)
            }
            Err(error) => Err(error),
        };
        self.key.get_or_try_init(load).await.copied()
    }
}

#[async_trait]
impl SecretStore for KeyringSecretStore {
    fn is_ready(&self) -> bool {
        true
    }

    async fn is_available(&self) -> bool {
        self.key().await.is_ok()
    }

    async fn encrypt(&self, text: &str) -> Result<Vec<u8>, BoardError> {
        let key = self.key().await?;
        if text.is_empty() {
            return Ok(Vec::new());
        }
        let (tag, key) = match key {
            Some(key) => (self.kind.tag, key),
            None => (KNOWN_TAG, known_key()),
        };
        let cipher = cbc::Encryptor::<Aes128>::new(&key.into(), &FIRST_BLOCK.into());
        Ok([tag, &cipher.encrypt_padded_vec::<Pkcs7>(text.as_bytes())].concat())
    }

    async fn decrypt(&self, bytes: &[u8]) -> Result<DecryptedText, BoardError> {
        let own = self.key().await?;
        let failed = || BoardError::Other("the secret could not be decrypted".to_owned());
        if bytes.is_empty() {
            return Ok(DecryptedText {
                text: String::new(),
                should_re_encrypt: false,
            });
        }
        let with_own = own.zip(bytes.strip_prefix(self.kind.tag));
        let with_known = || {
            let sealed = bytes.strip_prefix(KNOWN_TAG)?;
            self.kind.has_known_password.then(|| (known_key(), sealed))
        };
        let is_own = with_own.is_some();
        let (key, sealed) = with_own.or_else(with_known).ok_or_else(failed)?;
        let text = cbc::Decryptor::<Aes128>::new(&key.into(), &FIRST_BLOCK.into())
            .decrypt_padded_vec::<Pkcs7>(sealed)
            .map_err(|_| failed())?;
        Ok(DecryptedText {
            text: String::from_utf8_lossy(&text).into_owned(),
            // The keyring came after the secret was saved.
            should_re_encrypt: !is_own && own.is_some(),
        })
    }
}

fn key_of(password: &str, rounds: u32) -> Key {
    pbkdf2::pbkdf2_hmac_array::<Sha1, 16>(password.as_bytes(), SALT, rounds)
}

fn known_key() -> Key {
    key_of(KNOWN_PASSWORD, LINUX.rounds)
}

/// What a new password looks like in Chromium.
#[cfg_attr(
    not(any(test, target_os = "linux", target_os = "macos")),
    expect(dead_code, reason = "Windows has no keyring")
)]
fn new_password() -> Result<String, BoardError> {
    Ok(STANDARD.encode(random_bytes::<16>()?))
}

#[cfg(target_os = "linux")]
pub use on_linux::SystemKeyring;
#[cfg(target_os = "macos")]
pub use on_mac::SystemKeyring;

/// The Secret Service of the desktop: GNOME's keyring, `KWallet` since 5.97, `KeePassXC`.
#[cfg(target_os = "linux")]
mod on_linux {
    use std::collections::HashMap;

    use secret_service::{Collection, EncryptionType, Error, SecretService};

    use super::{BoardError, Keyring, async_trait, new_password};

    /// The keyring, and the name of the app that has a password in it.
    pub struct SystemKeyring(pub &'static str);

    #[async_trait]
    impl Keyring for SystemKeyring {
        async fn password(&self) -> Result<String, BoardError> {
            // The error of the bus names no secret.
            let password = find_or_make(self.0).await;
            password.map_err(|error| {
                BoardError::Other(format!("the keyring gave no password: {error}"))
            })?
        }
    }

    async fn find_or_make(app: &str) -> Result<Result<String, BoardError>, Error> {
        // As Chromium asks. The bus belongs to this person alone.
        let service = SecretService::connect(EncryptionType::Plain).await?;
        let collection = default_collection(&service).await?;
        if collection.is_locked().await? {
            collection.unlock().await?;
        }
        let found = collection
            .search_items(HashMap::from([("application", app)]))
            .await?;
        if let Some(item) = found.first() {
            let password = String::from_utf8(item.get_secret().await?);
            return Ok(password
                .map_err(|_| BoardError::Other("the keyring's password is no text".to_owned())));
        }
        let password = match new_password() {
            Ok(password) => password,
            Err(error) => return Ok(Err(error)),
        };
        let attributes = HashMap::from([
            ("application", app),
            ("xdg:schema", "chrome_libsecret_os_crypt_password_v2"),
        ]);
        let label = format!("{app} Safe Storage");
        collection
            .create_item(&label, attributes, password.as_bytes(), false, "text/plain")
            .await?;
        Ok(Ok(password))
    }

    /// A person who never saved a password has none yet. The desktop asks them for the password of the new one.
    async fn default_collection<'a>(
        service: &'a SecretService<'_>,
    ) -> Result<Collection<'a>, Error> {
        match service.get_default_collection().await {
            Err(Error::NoResult) => {
                service
                    .create_collection("Default keyring", "default")
                    .await
            }
            found => found,
        }
    }
}

/// The login keychain.
#[cfg(target_os = "macos")]
mod on_mac {
    use security_framework::passwords::{get_generic_password, set_generic_password};

    use super::{BoardError, Keyring, async_trait, new_password};
    use crate::shared::in_order::blocking;

    /// `errSecItemNotFound`
    const NOT_FOUND: i32 = -25300;

    /// The keychain, and the name of the app that has a password in it.
    pub struct SystemKeyring(pub &'static str);

    #[async_trait]
    impl Keyring for SystemKeyring {
        async fn password(&self) -> Result<String, BoardError> {
            let app = self.0;
            // It can wait for the person to answer the system's question.
            blocking(move || find_or_make(app)).await?
        }
    }

    fn find_or_make(app: &str) -> Result<String, BoardError> {
        let service = format!("{app} Safe Storage");
        let refused = |error: security_framework::base::Error| {
            BoardError::Other(format!("the keychain gave no password: {}", error.code()))
        };
        match get_generic_password(&service, app) {
            Ok(password) => String::from_utf8(password)
                .map_err(|_| BoardError::Other("the keychain's password is no text".to_owned())),
            Err(error) if error.code() == NOT_FOUND => {
                let password = new_password()?;
                set_generic_password(&service, app, password.as_bytes()).map_err(refused)?;
                Ok(password)
            }
            Err(error) => Err(refused(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::shared::secrets::SecretVault;

    /// A keyring with this password, or one that lets nobody in.
    struct FakeKeyring(Mutex<Option<&'static str>>);

    #[async_trait]
    impl Keyring for FakeKeyring {
        async fn password(&self) -> Result<String, BoardError> {
            let password = *self.0.lock().unwrap();
            password
                .map(str::to_owned)
                .ok_or_else(|| BoardError::Other("no keyring".to_owned()))
        }
    }

    fn keyring(password: Option<&'static str>) -> Arc<FakeKeyring> {
        Arc::new(FakeKeyring(Mutex::new(password)))
    }

    fn store(password: Option<&'static str>, kind: Kind) -> KeyringSecretStore {
        KeyringSecretStore::on(keyring(password), kind)
    }

    #[tokio::test]
    async fn reads_its_secrets_after_a_restart() {
        for (kind, later, tag) in [(MACOS, MACOS, "v10"), (LINUX, LINUX, "v11")] {
            let first = store(Some("cGFzc3dvcmQ="), kind);
            let later = store(Some("cGFzc3dvcmQ="), later);
            for text in ["ghp_abc123", "", "sixteen letters.", "caf\u{e9} \u{1f600}"] {
                let secret = first.encrypt(text).await.unwrap();
                assert_eq!(secret.is_empty(), text.is_empty());
                assert!(text.is_empty() || secret.starts_with(tag.as_bytes()));
                let opened = later.decrypt(&secret).await.unwrap();
                assert_eq!(
                    (opened.text.as_str(), opened.should_re_encrypt),
                    (text, false)
                );
            }
            for broken in [&b"v11"[..], b"v10short", b"v12aaaaaaaaaaaaaaaa", b"x"] {
                assert!(later.decrypt(broken).await.is_err());
            }
        }
    }

    /// Worked out with the ciphers of Node, from what Chromium says of the password, the rounds and the first block.
    #[tokio::test]
    async fn a_secret_is_the_one_that_other_ciphers_make() {
        for (password, kind, expected) in [
            (None, LINUX, "djEwgR3ThgarnJ76tPQlQLB5Qg=="),
            (Some("cGFzc3dvcmQ="), LINUX, "djExE16t337T1P2vpe9HQpHHMw=="),
            (Some("cGFzc3dvcmQ="), MACOS, "djEwLtrsgScAxLDH1GjxvAqNzw=="),
        ] {
            let secret = store(password, kind).encrypt("ghp_abc123").await.unwrap();
            assert_eq!(STANDARD.encode(secret), expected);
        }
    }

    #[tokio::test]
    async fn linux_without_a_keyring_uses_the_password_everybody_knows() {
        let without = store(None, LINUX);
        assert!(without.is_available().await);
        let secret = without.encrypt("token").await.unwrap();
        assert!(secret.starts_with(b"v10"));
        assert_eq!(without.decrypt(&secret).await.unwrap().text, "token");

        let with = store(Some("cGFzc3dvcmQ="), LINUX);
        let opened = with.decrypt(&secret).await.unwrap();
        assert_eq!(
            (opened.text.as_str(), opened.should_re_encrypt),
            ("token", true)
        );
        let better = with.encrypt("token").await.unwrap();
        assert!(without.decrypt(&better).await.is_err());
    }

    #[tokio::test]
    async fn a_mac_that_lets_nobody_in_is_asked_again() {
        let keyring = keyring(None);
        let store = KeyringSecretStore::on(keyring.clone(), MACOS);
        assert!(!store.is_available().await);
        assert!(store.encrypt("token").await.is_err());
        *keyring.0.lock().unwrap() = Some("cGFzc3dvcmQ=");
        assert!(store.is_available().await);
        assert!(store.encrypt("token").await.unwrap().starts_with(b"v10"));
    }

    #[tokio::test]
    async fn is_a_store_the_sign_ins_can_use() {
        let vault = SecretVault::new(Arc::new(store(Some("cGFzc3dvcmQ="), LINUX)));
        assert_eq!(vault.is_genuine_encryption_available().await, Ok(true));
        let secret = vault.encrypt("ghp_abc123").await.unwrap();
        assert!(secret.starts_with("edjEx"));
        assert_eq!(
            vault.decrypt(&secret).await.unwrap().plaintext,
            "ghp_abc123"
        );
    }

    #[tokio::test]
    async fn makes_a_store_that_writes_as_this_system_does() {
        let store = KeyringSecretStore::new(keyring(Some("password")));
        let sealed = store.encrypt("a secret").await.unwrap();
        let tag: &[u8] = if cfg!(target_os = "macos") {
            b"v10"
        } else {
            b"v11"
        };
        assert!(sealed.starts_with(tag), "{sealed:?}");
    }

    /// A password that could be guessed would leave every saved sign-in open.
    #[test]
    fn a_new_password_is_sixteen_random_bytes() {
        let (first, second) = (new_password().unwrap(), new_password().unwrap());
        assert_eq!(STANDARD.decode(&first).unwrap().len(), 16);
        assert_ne!(first, second);
    }
}
